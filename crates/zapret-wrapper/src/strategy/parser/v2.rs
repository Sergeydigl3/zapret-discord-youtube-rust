//! The v2 strategy format: profiles opened by whatever they do, closed by `--new`.
//!
//! Everything in this file is v2: its head regexes, its group splitter, its
//! error wording. It receives the already-normalized file body and returns the
//! parsed parts; the `generation` field is set by the dispatcher that chose
//! this module. A v2 profile can open on `--lua-init=`, `--lua-desync=`, a
//! `--template=` or anything else, so no prefix can mark a boundary — the
//! `--new` token is the only one.

use regex::Regex;
use std::sync::OnceLock;

use super::extract_ports;
use super::ParsedParts;

static RE_WF_TCP_OUT: OnceLock<Regex> = OnceLock::new();
static RE_WF_UDP_OUT: OnceLock<Regex> = OnceLock::new();

/// True when a group's only way to pick traffic is a `--filter-tcp`/`--filter-udp`
/// whose value collapsed to nothing — the profile was gated behind a game
/// filter the user turned off. Running it would make the daemon either refuse
/// the empty filter or desync every port, so the whole group is dropped.
fn group_only_empty_filter(group: &str) -> bool {
    let mut saw_empty = false;
    for tok in group.split_whitespace() {
        if let Some(v) = tok
            .strip_prefix("--filter-tcp=")
            .or_else(|| tok.strip_prefix("--filter-udp="))
        {
            if v.is_empty() {
                saw_empty = true;
            } else {
                return false;
            }
        }
    }
    saw_empty
}

fn push_group(groups: &mut Vec<String>, current: String) {
    if current.is_empty() || group_only_empty_filter(&current) {
        return;
    }
    groups.push(current.replace("=^!", "=!"));
}

/// Find `token` as a standalone whitespace-delimited token, ignoring quotes.
fn find_token(s: &str, token: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let t = token.as_bytes();
    let mut i = 0;
    let mut quoted = false;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            quoted = !quoted;
            i += 1;
            continue;
        }
        if !quoted && i + t.len() <= bytes.len() && &bytes[i..i + t.len()] == t {
            let before_ok = i == 0 || bytes[i - 1] == b' ' || bytes[i - 1] == b'\t';
            let after = i + t.len();
            let after_ok = after == bytes.len() || bytes[after] == b' ' || bytes[after] == b'\t';
            if before_ok && after_ok {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

/// Split the argument block after the daemon command line into groups.
///
/// After line continuations are collapsed, every option of the daemon command
/// sits on its own line and `--new` closes a group. The command ends at the
/// first line that is neither empty nor an option, which is where the batch
/// script's own code resumes. The firewall head (`--wf-*-out`) is rebuilt from
/// the parsed port lists, so it must not reach a group: a head left inside a
/// group would intercept the ports twice.
fn strip_wf_head_tokens(line: &str) -> String {
    // Remove only firewall-head port options (rebuilt from parsed ports).
    // Do not drop other wf options like --wf-tcp-empty / --wf-udp-empty.
    let mut out: Vec<&str> = Vec::new();
    for tok in line.split_whitespace() {
        if tok.starts_with("--wf-tcp-out=")
            || tok.starts_with("--wf-udp-out=")
            || tok.starts_with("--wf-tcp=")
            || tok.starts_with("--wf-udp=")
        {
            continue;
        }
        // Windows-only winws2 options not supported by nfqws2.
        if cfg!(not(target_os = "windows")) && (tok == "--wf-tcp-empty=1" || tok == "--wf-udp-empty=1") {
            continue;
        }
        out.push(tok);
    }
    out.join(" ")
}

fn split_groups(lines: &[String]) -> Vec<String> {
    let mut groups = Vec::new();
    let mut current = String::new();
    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !trimmed.starts_with("--") {
            // Unresolved batch placeholders (e.g. %YoutubeWSOptions%) should not
            // truncate parsing of the remaining groups.
            if trimmed.starts_with('%') {
                continue;
            }
            break;
        }
        let cleaned = strip_wf_head_tokens(trimmed);
        let cleaned = cleaned.trim();
        if cleaned.is_empty() {
            continue;
        }
        // A single-line command may carry several groups; split on --new tokens.
        let mut rest = cleaned;
        while let Some(pos) = find_token(rest, "--new") {
            let before = rest[..pos].trim();
            let after = rest[pos + "--new".len()..].trim_start();
            if !before.is_empty() {
                if !current.is_empty() {
                    current.push(' ');
                }
                current.push_str(before);
            }
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str("--new");
            let finished = current.trim().to_string();
            current.clear();
            push_group(&mut groups, finished);
            rest = after;
        }
        let rest = rest.trim();
        if !rest.is_empty() {
            if !current.is_empty() {
                current.push(' ');
            }
            current.push_str(rest);
        }
    }
    let tail = current.trim().to_string();
    if !tail.is_empty() {
        push_group(&mut groups, tail);
    }
    groups
}

/// Split a normalized v2 file into port lists and argument groups.
pub(super) fn parse(content: &str, source_label: &str) -> Result<ParsedParts, String> {
    let tcp_re = RE_WF_TCP_OUT.get_or_init(|| Regex::new(r"--wf-tcp-out=([0-9,-]+)").unwrap());
    let udp_re = RE_WF_UDP_OUT.get_or_init(|| Regex::new(r"--wf-udp-out=([0-9,-]+)").unwrap());
    let (tcp_ports, udp_ports) = extract_ports(content, tcp_re, "--wf-tcp-out", udp_re, "--wf-udp-out", source_label)?;

    // The daemon command names `winws2.exe`/`nfqws2`; everything option-shaped
    // after it (minus the rebuilt `--wf-*-out` head) is args.
    let lines: Vec<&str> = content.lines().collect();
    let start_idx = lines
        .iter()
        .position(|line| line.contains("winws2.exe") || line.contains("nfqws2"))
        .ok_or_else(|| format!("No strategy command line (winws2/nfqws2) found in '{source_label}'"))?;

    let mut arg_lines: Vec<String> = Vec::new();
    // Args may share the executable line (single-line strategies).
    let start_line = lines[start_idx];
    let exe_pos = start_line
        .find("winws2.exe")
        .or_else(|| start_line.find("nfqws2"))
        .unwrap();
    let after_exe = &start_line[exe_pos..];
    if let Some(rest) = after_exe.find(char::is_whitespace).map(|p| &after_exe[p..]) {
        let rest = rest.trim();
        if !rest.is_empty() {
            arg_lines.push(rest.to_string());
        }
    }
    for line in &lines[start_idx + 1..] {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !trimmed.starts_with("--") {
            // Unresolved batch placeholders (e.g. %YoutubeWSOptions%) should not
            // truncate parsing of the remaining groups.
            if trimmed.starts_with('%') {
                continue;
            }
            break;
        }
        arg_lines.push(trimmed.to_string());
    }
    let nfqws_params = split_groups(&arg_lines);

    Ok(ParsedParts {
        tcp_ports,
        udp_ports,
        nfqws_params,
    })
}

#[cfg(test)]
mod tests {
    use super::parse;

    #[test]
    fn multiline_last_group_keeps_all_params() {
        // parse() receives already-normalized content (line continuations collapsed).
        let content = "\
start \"\" winws2.exe --wf-tcp-out=80,443 --wf-udp-out=443
--lua-init=@lua/blobs.lua --new
--filter-tcp=443 --hostlist=lists/list.txt
--lua-desync=fake:blob=fake_default_tls --lua-desync-repeats=6
";
        let parts = parse(content, "test.bat").unwrap();
        assert_eq!(parts.tcp_ports, "80,443");
        assert_eq!(parts.udp_ports, "443");
        assert_eq!(parts.nfqws_params.len(), 2);
        assert_eq!(parts.nfqws_params[0], "--lua-init=@lua/blobs.lua --new");
        assert_eq!(
            parts.nfqws_params[1],
            "--filter-tcp=443 --hostlist=lists/list.txt --lua-desync=fake:blob=fake_default_tls --lua-desync-repeats=6"
        );
    }

    #[test]
    fn single_line_command_splits_groups() {
        let content = "start \"\" winws2.exe --wf-tcp-out=80,443 --wf-udp-out=443 --filter-tcp=80 --lua-desync=fake --new --filter-udp=443 --lua-desync=fake:blob=quic";
        let parts = parse(content, "test.bat").unwrap();
        assert_eq!(parts.nfqws_params.len(), 2);
        assert_eq!(parts.nfqws_params[0], "--filter-tcp=80 --lua-desync=fake --new");
        assert_eq!(parts.nfqws_params[1], "--filter-udp=443 --lua-desync=fake:blob=quic");
    }
}
