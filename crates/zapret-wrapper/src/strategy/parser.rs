//! Reading a strategy `.bat` file.
//!
//! Two generations of strategy files exist and they are not compatible:
//!
//! - v1 drives `winws.exe` / `nfqws` and has a head like `--wf-tcp=… --wf-udp=…`,
//!   with every filter group starting on a `--filter-` option.
//! - v2 drives `winws2.exe` / `nfqws2`, has a head like `--wf-tcp-out=…
//!   --wf-udp-out=…`, and opens each group with whatever the group does —
//!   `--template=`, `--lua-desync=`, `--filter-` — so a group boundary is a
//!   `--new` token, never a prefix.
//!
//! The parser's job is to tell the two apart and reduce either to the same
//! shape: a port list for the firewall and a list of argument groups that the
//! caller hands to the daemon unchanged. All the format differences are
//! resolved here; downstream code only ever sees `ParsedStrategy::generation`.

use regex::Regex;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use zapret_core::process::ZapretGen;

static RE_LINE_CONTINUATION: OnceLock<Regex> = OnceLock::new();
static RE_QUOTED_VALUE: OnceLock<Regex> = OnceLock::new();
static RE_WF_TCP: OnceLock<Regex> = OnceLock::new();
static RE_WF_UDP: OnceLock<Regex> = OnceLock::new();
static RE_WF_TCP_OUT: OnceLock<Regex> = OnceLock::new();
static RE_WF_UDP_OUT: OnceLock<Regex> = OnceLock::new();
static RE_V1_GROUPS: OnceLock<Regex> = OnceLock::new();

/// Parsed output from a strategy `.bat` script.
#[derive(Debug, Default)]
pub struct ParsedStrategy {
    /// TCP ports extracted from `--wf-tcp=<ports>` (v1) or `--wf-tcp-out=` (v2).
    pub tcp_ports: String,
    /// UDP ports extracted from `--wf-udp=<ports>` (v1) or `--wf-udp-out=` (v2).
    pub udp_ports: String,
    /// Per-group nfqws/winws argument strings, in file order, each usually
    /// closed by a `--new` token.
    pub nfqws_params: Vec<String>,
    /// Which daemon generation this command line is written for. Decided by
    /// the strategy file itself; the daemon that gets started has to match.
    pub generation: ZapretGen,
}

/// Which game-filter protocols the user turned on.
///
/// TCP and UDP are independent switches, so the parser has to be able to strip
/// only the placeholder that is off. Keeping the whole port range here would
/// silently turn UDP on when only TCP was requested.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameFilterPorts {
    pub tcp: bool,
    pub udp: bool,
}

/// Expand one game-filter placeholder, or remove it together with the comma
/// that joins it to the surrounding port list.
fn expand_game_filter(content: String, placeholder: &str, enabled: bool) -> String {
    if enabled {
        return content.replace(placeholder, "1024-65535");
    }
    let mut content = content;
    for pattern in [format!(",{}", placeholder), format!("{},", placeholder)] {
        content = content.replace(&pattern, "");
    }
    content.replace(placeholder, "")
}

/// The generation a normalized strategy file is written for.
///
/// The binary name on the `start` line is the deciding mark; the v2 head
/// flags are a fallback for files that reference the daemon by variable.
fn detect_generation(content: &str) -> ZapretGen {
    if content.contains("winws2.exe") || content.contains("nfqws2") || content.contains("--wf-tcp-out=") {
        ZapretGen::V2
    } else {
        ZapretGen::V1
    }
}

/// Split the argument block of a strategy file into groups.
///
/// After line continuations are collapsed, every option of the daemon command
/// sits on its own line and `--new` closes a group. Both generations obey
/// that, which is why this works for either: v1 happens to always put a
/// `--filter-` option at the head of a group, v2 does not. The command ends
/// at the first line that is neither empty nor an option, which is where the
/// batch script's own code resumes.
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

fn split_groups(lines: &[&str]) -> Vec<String> {
    let mut groups = Vec::new();
    let mut current = String::new();
    for line in lines {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !trimmed.starts_with("--") {
            break;
        }
        // The firewall head (`--wf-tcp=`, `--wf-udp=`, and their v2 `-out`
        // forms) is rebuilt from the parsed port lists, so it must not reach a
        // group: a head left inside a group would intercept the ports twice.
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

/// Parse a normalized strategy file body.
///
/// `source_label` is only there to name the file in error messages.
fn parse_bat_content(raw: &str, game_filter: Option<&GameFilterPorts>, source_label: &str) -> Result<ParsedStrategy, String> {
    let mut content = raw.replace('\r', "");

    let re_continuation = RE_LINE_CONTINUATION.get_or_init(|| Regex::new(r"\^\s*\n").unwrap());
    content = re_continuation.replace_all(&content, "\n").to_string();

    // Replace static path placeholders. `%LUA%` is v2 only; expanding it
    // unconditionally is harmless for a v1 file, which never mentions it.
    content = content.replace("%BIN%", "bin/");
    content = content.replace("%LISTS%", "lists/");
    content = content.replace("%LUA%", "lua/");

    // Drop the double quotes the scripts put around simple path and hostlist
    // values. They only exist to survive `cmd`'s parser and the daemon value is
    // unquoted, so we build the argv without them. Only a quoted segment with
    // no whitespace inside is stripped: a real quote around a value that holds
    // spaces (a v2 group name, say) must stay so `split_args` keeps it together.
    let re_quoted = RE_QUOTED_VALUE.get_or_init(|| Regex::new("\"([^\"\\s]*)\"").unwrap());
    content = re_quoted.replace_all(&content, "$1").to_string();

    // Resolve (or strip) game-filter port placeholders. TCP and UDP are
    // separate switches, so one being on must not fill in the other.
    let (tcp, udp) = game_filter.map(|gf| (gf.tcp, gf.udp)).unwrap_or((false, false));
    content = expand_game_filter(content, "%GameFilter%", tcp || udp);
    content = expand_game_filter(content, "%GameFilterTCP%", tcp);
    content = expand_game_filter(content, "%GameFilterUDP%", udp);

    let generation = detect_generation(&content);

    // --- port extraction -------------------------------------------------
    let (tcp_re, udp_re, tcp_flag, udp_flag) = match generation {
        ZapretGen::V1 => (
            RE_WF_TCP.get_or_init(|| Regex::new(r"--wf-tcp=([0-9,-]+)").unwrap()),
            RE_WF_UDP.get_or_init(|| Regex::new(r"--wf-udp=([0-9,-]+)").unwrap()),
            "--wf-tcp",
            "--wf-udp",
        ),
        ZapretGen::V2 => (
            RE_WF_TCP_OUT.get_or_init(|| Regex::new(r"--wf-tcp-out=([0-9,-]+)").unwrap()),
            RE_WF_UDP_OUT.get_or_init(|| Regex::new(r"--wf-udp-out=([0-9,-]+)").unwrap()),
            "--wf-tcp-out",
            "--wf-udp-out",
        ),
    };

    let tcp_matches: Vec<_> = tcp_re.find_iter(&content).collect();
    let udp_matches: Vec<_> = udp_re.find_iter(&content).collect();

    if tcp_matches.is_empty() || udp_matches.is_empty() {
        return Err(format!("{} or {} not found in '{}'", tcp_flag, udp_flag, source_label));
    }
    if tcp_matches.len() > 1 {
        return Err(format!("Multiple {} entries found in '{}'", tcp_flag, source_label));
    }
    if udp_matches.len() > 1 {
        return Err(format!("Multiple {} entries found in '{}'", udp_flag, source_label));
    }

    let tcp_ports = tcp_re.captures(&content).unwrap()[1].to_string();
    let udp_ports = udp_re.captures(&content).unwrap()[1].to_string();

    // --- per-group argument extraction -----------------------------------
    let nfqws_params = match generation {
        // v1 opens every profile on `--filter-(tcp|udp)=<ports>` and closes it
        // at the next `--new`. A group whose ports collapsed to nothing (a game
        // filter the user switched off) has no number after the `=`, never
        // matches, and is dropped — exactly the desync profile it would
        // otherwise have run on every port. This is the shape v1 always had.
        ZapretGen::V1 => RE_V1_GROUPS
            .get_or_init(|| Regex::new(r"--filter-(tcp|udp)=([0-9,-]+)\s+([\s\S]*?--new|.*)").unwrap())
            .captures_iter(&content)
            .map(|caps| {
                caps[0]
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
                    .replace("=^!", "=!")
            })
            .collect(),
        // v2 opens a profile on whatever it does — `--lua-init=`,
        // `--lua-desync=`, `--filter-` — so the boundary is a `--new` token,
        // not a prefix. The daemon command names `winws2.exe`; everything
        // option-shaped after it (minus the rebuilt `--wf-*-out` head) is args.
        ZapretGen::V2 => {
            let lines: Vec<&str> = content.lines().collect();
            let start_idx = lines
                .iter()
                .position(|line| line.contains("winws2.exe"))
                .ok_or_else(|| format!("No strategy command line (winws2.exe) found in '{source_label}'"))?;
            split_groups(&lines[start_idx + 1..])
        }
    };

    Ok(ParsedStrategy {
        tcp_ports,
        udp_ports,
        nfqws_params,
        generation,
    })
}

/// Parse a Zapret strategy `.bat` file into its constituent parts.
///
/// # Errors
/// Returns an error string when:
/// - The file does not exist.
/// - The version-specific `--wf-*` port flags are missing or appear more than once.
/// - The file contains no daemon command line.
pub fn parse_bat_file(file_path: &str, game_filter: Option<&GameFilterPorts>) -> Result<ParsedStrategy, String> {
    if !Path::new(file_path).exists() {
        return Err(format!("Strategy file not found: {}", file_path));
    }

    let raw = fs::read_to_string(file_path).map_err(|e| e.to_string())?;
    parse_bat_content(&raw, game_filter, file_path)
}

#[cfg(test)]
mod tests {
    use super::*;

    const V1_SAMPLE: &str = concat!(
        "@echo off\r\n",
        "start \"zapret: test\" /min \"%BIN%winws.exe\" --wf-tcp=80,443,2053 ^\r\n",
        " --wf-udp=443,50000-50100 ^\r\n",
        " --filter-tcp=80,443 --hostlist=\"%LISTS%list-general.txt\" --dpi-desync=fake ^\r\n",
        " --dpi-desync-repeats=6 --new ^\r\n",
        " --filter-udp=443 --hostlist=\"%LISTS%list-general.txt\" --dpi-desync=fake --new ^\r\n",
        " --filter-tcp=443 --hostlist-domains=discord.media --dpi-desync=multisplit\r\n",
        ":check_updates_switch_status\r\n",
        "call service.bat status_zapret\r\n",
    );

    const V2_SAMPLE: &str = concat!(
        "@echo off\r\n",
        "start \"zapret: test\" /min \"%BIN%winws2.exe\" --debug=0 ^\r\n",
        " --wf-tcp-out=80,443,2053 --wf-udp-out=443,19294-19344 ^\r\n",
        " --lua-init=@\"%LUA%blobs.lua\" ^\r\n",
        " --lua-init=@\"%LUA%zapret-lib.lua\" ^\r\n",
        " --template=i --ipset-exclude=\"%LISTS%ipset-exclude.txt\" ^\r\n",
        " --new ^\r\n",
        "\r\n",
        " --lua-desync=fake:blob=quic_initial ^\r\n",
        " --filter-udp=443 --hostlist-domains=discord.media ^\r\n",
        " --payload=quic_initial,unknown --new ^\r\n",
        "\r\n",
        " --out-range=-n4\r\n",
        "exit /b 0\r\n",
    );

    #[test]
    fn a_disabled_gamefilter_placeholder_leaves_a_clean_port_list() {
        let content = "--wf-tcp=80,443,%GameFilterTCP% --filter-tcp=80,443,%GameFilterTCP%".to_string();

        let tcp_only = expand_game_filter(content.clone(), "%GameFilterTCP%", true);
        assert_eq!(tcp_only, "--wf-tcp=80,443,1024-65535 --filter-tcp=80,443,1024-65535");

        let udp_only = expand_game_filter(content, "%GameFilterTCP%", false);
        assert_eq!(udp_only, "--wf-tcp=80,443 --filter-tcp=80,443");
    }

    #[test]
    fn a_v1_strategy_is_recognized_and_split_per_filter_line() {
        let parsed = parse_bat_content(V1_SAMPLE, None, "v1.bat").unwrap();

        assert_eq!(parsed.generation, ZapretGen::V1);
        assert_eq!(parsed.tcp_ports, "80,443,2053");
        assert_eq!(parsed.udp_ports, "443,50000-50100");
        assert_eq!(
            parsed.nfqws_params,
            vec![
                "--filter-tcp=80,443 --hostlist=lists/list-general.txt --dpi-desync=fake --dpi-desync-repeats=6 --new",
                "--filter-udp=443 --hostlist=lists/list-general.txt --dpi-desync=fake --new",
                "--filter-tcp=443 --hostlist-domains=discord.media --dpi-desync=multisplit",
            ]
        );
    }

    #[test]
    fn a_v2_strategy_is_recognized_and_split_on_new_alone() {
        let parsed = parse_bat_content(V2_SAMPLE, None, "v2.bat").unwrap();

        assert_eq!(parsed.generation, ZapretGen::V2);
        // The plain --wf-tcp= regex must never see the -out flags: they are a
        // different filter, and grabbing it would double-intercept.
        assert_eq!(parsed.tcp_ports, "80,443,2053");
        assert_eq!(parsed.udp_ports, "443,19294-19344");
        assert_eq!(
            parsed.nfqws_params,
            vec![
                "--lua-init=@lua/blobs.lua --lua-init=@lua/zapret-lib.lua --template=i --ipset-exclude=lists/ipset-exclude.txt --new",
                "--lua-desync=fake:blob=quic_initial --filter-udp=443 --hostlist-domains=discord.media --payload=quic_initial,unknown --new",
                "--out-range=-n4",
            ]
        );
    }

    #[test]
    fn gamefilter_placeholders_expand_inside_the_v2_out_flags() {
        let with_filter = parse_bat_content(
            V2_SAMPLE.replace("--wf-tcp-out=80,443,2053", "--wf-tcp-out=80,%GameFilterTCP%").as_str(),
            Some(&GameFilterPorts { tcp: true, udp: false }),
            "v2.bat",
        )
        .unwrap();
        assert_eq!(with_filter.tcp_ports, "80,1024-65535");

        let without = parse_bat_content(
            V2_SAMPLE.replace("--wf-udp-out=443,19294-19344", "--wf-udp-out=443,%GameFilterUDP%").as_str(),
            Some(&GameFilterPorts { tcp: false, udp: false }),
            "v2.bat",
        )
        .unwrap();
        assert_eq!(without.udp_ports, "443");
    }

    #[test]
    fn a_v1_gamefilter_profile_is_dropped_when_the_filter_is_off() {
        let file = concat!(
            "start \"x\" /min \"%BIN%winws.exe\" --wf-tcp=80,443,%GameFilterTCP% --wf-udp=443 ^\r\n",
            " --filter-tcp=80,443 --dpi-desync=fake --new ^\r\n",
            " --filter-tcp=%GameFilterTCP% --dpi-desync=multisplit --new\r\n",
        );
        // The game-filter group collapses to `--filter-tcp=` (no port). v1 had
        // never run it — the group never matched — and still must not.
        let off = parse_bat_content(file, None, "v1.bat").unwrap();
        assert_eq!(
            off.nfqws_params,
            vec!["--filter-tcp=80,443 --dpi-desync=fake --new"],
            "a v1 profile gated on a disabled game filter must not run"
        );
        let on = parse_bat_content(file, Some(&GameFilterPorts { tcp: true, udp: false }), "v1.bat").unwrap();
        assert_eq!(
            on.nfqws_params,
            vec![
                "--filter-tcp=80,443 --dpi-desync=fake --new",
                "--filter-tcp=1024-65535 --dpi-desync=multisplit --new",
            ],
        );
    }

    #[test]
    fn a_v2_gamefilter_profile_is_dropped_when_the_filter_is_off() {
        let file = concat!(
            "start \"x\" /min \"%BIN%winws2.exe\" --wf-tcp-out=80,443 --wf-udp-out=443 ^\r\n",
            " --lua-desync=fake --filter-tcp=80,443 --new ^\r\n",
            " --name=\"GameFilter TCP\" ^\r\n",
            " --filter-tcp=%GameFilterTCP% ^\r\n",
            " --lua-desync=fake:blob=g --new\r\n",
        );
        let off = parse_bat_content(file, None, "v2.bat").unwrap();
        assert_eq!(
            off.nfqws_params,
            vec!["--lua-desync=fake --filter-tcp=80,443 --new"],
            "a v2 profile gated on a disabled game filter has no filter and must not run"
        );
        let on = parse_bat_content(file, Some(&GameFilterPorts { tcp: true, udp: false }), "v2.bat").unwrap();
        assert_eq!(on.nfqws_params.len(), 2);
        assert!(
            on.nfqws_params.iter().any(|g| g.contains("--filter-tcp=1024-65535")),
            "the game-filter profile returns once its ports are supplied"
        );
    }
}
