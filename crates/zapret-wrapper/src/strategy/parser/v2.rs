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

/// True when a line is a bare Windows batch variable placeholder such as
/// `%SomeProfile%`. Upstream scripts inject optional profiles via such
/// placeholders; skipping an unexpanded one keeps group splitting from
/// truncating every desync profile that follows it.
fn is_batch_placeholder(line: &str) -> bool {
    line.len() > 2 && line.starts_with('%') && line.ends_with('%') && !line.contains(char::is_whitespace)
}

/// Split the argument block after the daemon command line into groups.
///
/// After line continuations are collapsed, every option of the daemon command
/// sits on its own line and `--new` closes a group. The command ends at the
/// first line that is neither empty nor an option, which is where the batch
/// script's own code resumes. The firewall head (`--wf-*-out`) is rebuilt from
/// the parsed port lists, so it must not reach a group: a head left inside a
/// group would intercept the ports twice.
fn split_groups(lines: &[&str]) -> Vec<String> {
    let mut groups = Vec::new();
    let mut current = String::new();
    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() || is_batch_placeholder(trimmed) {
            continue;
        }
        if !trimmed.starts_with("--") {
            break;
        }
        if trimmed.starts_with("--wf-tcp") || trimmed.starts_with("--wf-udp") {
            continue;
        }
        if !current.is_empty() {
            current.push(' ');
        }
        current.push_str(trimmed);
        if trimmed.ends_with("--new") {
            push_group(&mut groups, current);
            current = String::new();
        }
    }
    push_group(&mut groups, current);
    groups
}

/// Split a normalized v2 file into port lists and argument groups.
pub(super) fn parse(content: &str, source_label: &str) -> Result<ParsedParts, String> {
    let tcp_re = RE_WF_TCP_OUT.get_or_init(|| Regex::new(r"--wf-tcp-out=([0-9,-]+)").unwrap());
    let udp_re = RE_WF_UDP_OUT.get_or_init(|| Regex::new(r"--wf-udp-out=([0-9,-]+)").unwrap());
    let (tcp_ports, udp_ports) = extract_ports(content, tcp_re, "--wf-tcp-out", udp_re, "--wf-udp-out", source_label)?;

    // The daemon command names `winws2.exe`; everything option-shaped after it
    // (minus the rebuilt `--wf-*-out` head) is args.
    let lines: Vec<&str> = content.lines().collect();
    let start_idx = lines
        .iter()
        .position(|line| line.contains("winws2.exe"))
        .ok_or_else(|| format!("No strategy command line (winws2.exe) found in '{source_label}'"))?;
    let nfqws_params = split_groups(&lines[start_idx + 1..]);

    Ok(ParsedParts {
        tcp_ports,
        udp_ports,
        nfqws_params,
    })
}

#[cfg(test)]
mod tests {
    use super::super::parse_bat_content;
    use zapret_gen::Generation;

    #[test]
    fn youtube_ws_placeholders_do_not_truncate_v2_profiles() {
        let bat = r#"@echo off
start "zapret: %~n0" /min "%BIN%winws2.exe" --wf-tcp-out=80,443,%GameFilterTCP% --wf-udp-out=443,%GameFilterUDP% %YoutubeWSOptions% ^

--lua-init=@"%LUA%blobs.lua" ^
--template=i ^
--ipset-exclude="%LISTS%ipset-exclude.txt" ^
--new ^

--template=h ^
--hostlist-exclude="%LISTS%list-exclude.txt" ^
--import=i ^
--new ^

%YoutubeWSProfile% ^
--name="Domain Quic" ^
--filter-udp=443 ^
--hostlist="%LISTS%list-general.txt" ^
--import=h ^
--payload=quic_initial ^
--lua-desync=fake:blob=quic_google:repeats=6 ^
--new ^

%SomeFutureProfile% ^
--name="Domain TLS" ^
--filter-tcp=80,443 ^
--hostlist="%LISTS%list-general.txt" ^
--import=h ^
--payload=tls_client_hello ^
--lua-desync=fake:blob=tls_google:repeats=6
"#;

        let parsed = parse_bat_content(bat, None, "test.bat").expect("strategy should parse");
        assert_eq!(parsed.generation, Generation::V2);
        assert_eq!(parsed.tcp_ports, "80,443");
        assert_eq!(parsed.udp_ports, "443");
        assert_eq!(parsed.nfqws_params.len(), 4, "{:?}", parsed.nfqws_params);
        assert!(parsed.nfqws_params[2].contains("--name=\"Domain Quic\""));
        assert!(parsed.nfqws_params[2].contains("--lua-desync=fake:blob=quic_google:repeats=6"));
        assert!(parsed.nfqws_params[3].contains("--name=\"Domain TLS\""));
        assert!(parsed.nfqws_params[3].contains("--lua-desync=fake:blob=tls_google:repeats=6"));
    }
}
