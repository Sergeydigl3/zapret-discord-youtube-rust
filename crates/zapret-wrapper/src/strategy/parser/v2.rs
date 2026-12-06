//! The v2 strategy format: profiles opened by whatever they do, closed by `--new`.
//!
//! Everything in this file is v2: its head regexes, its group splitter, its
//! error wording. It receives the already-normalized file body and returns the
//! parsed parts; the `generation` field is set by the dispatcher that chose
//! this module. A v2 profile can open on `--lua-init=`, `--lua-desync=`, a
//! `--template=` or anything else, so no prefix can mark a boundary — the
//! `--new` token is the only one.
//!
//! This generation also owns the two placeholders strategy pack 2.0.0 splices
//! into every `general*` profile. They are not path variables like `%BIN%` —
//! they stand for a whole feature the user switched on or off — so the
//! expansion happens here, where the group structure is known, rather than in
//! the text-replacing normalization of `mod.rs`.

use regex::Regex;
use std::sync::OnceLock;

use crate::strategy::youtube_ws::{YoutubeWsMode, OPTIONS_PLACEHOLDER, PROFILE_PLACEHOLDER};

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
        if trimmed.is_empty() {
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
///
/// `youtube_ws` answers what the two placeholders of strategy pack 2.0.0
/// should expand to; every other v2 file simply does not mention them and the
/// answer is never asked.
pub(super) fn parse(content: &str, source_label: &str, youtube_ws: YoutubeWsMode) -> Result<ParsedParts, String> {
    let tcp_re = RE_WF_TCP_OUT.get_or_init(|| Regex::new(r"--wf-tcp-out=([0-9,-]+)").unwrap());
    let udp_re = RE_WF_UDP_OUT.get_or_init(|| Regex::new(r"--wf-udp-out=([0-9,-]+)").unwrap());
    let (tcp_ports, udp_ports) = extract_ports(content, tcp_re, "--wf-tcp-out", udp_re, "--wf-udp-out", source_label)?;

    // The profile placeholder sits on a line of its own and its expansion is
    // a profile closed by its own `--new`, so substituting the text is all the
    // splitter needs. Switched off, the variable expands to nothing — the
    // same empty line `cmd` hands the daemon, which the splitter then skips.
    let body = content.replace(PROFILE_PLACEHOLDER, &youtube_ws.profile().unwrap_or_default());

    // The daemon command names `winws2.exe`; everything option-shaped after it
    // (minus the rebuilt `--wf-*-out` head) is args.
    let lines: Vec<&str> = body.lines().collect();
    let start_idx = lines
        .iter()
        .position(|line| line.contains("winws2.exe"))
        .ok_or_else(|| format!("No strategy command line (winws2.exe) found in '{source_label}'"))?;
    let mut nfqws_params = split_groups(&lines[start_idx + 1..]);

    // The other placeholder is not in the argument block at all: it rides on
    // the daemon command line itself, right behind the firewall head. The head
    // here is rebuilt from the port lists, so the closest position the group
    // list can express is the front of the first group — which is where the
    // options then reach the daemon, ahead of every `--new`.
    //
    // A file that never names the placeholder gets nothing: `cmd` expands a
    // variable only where a file asks for it, and so do we — a `discord.bat`
    // must not start loading the feature's lua files.
    if content.contains(OPTIONS_PLACEHOLDER) {
        if let Some(options) = youtube_ws.options() {
            if let Some(first) = nfqws_params.first_mut() {
                *first = format!("{options} {first}");
            }
        }
    }

    Ok(ParsedParts {
        tcp_ports,
        udp_ports,
        nfqws_params,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A normalized `general.bat` of strategy pack 2.0.0: the head carries
    /// `%YoutubeWSOptions%`, and `%YoutubeWSProfile%` is spliced in front of
    /// the last group. Trailing carets and quotes are gone, as `mod.rs` has
    /// already normalized them away.
    const FIXTURE: &str = r#"
call service.bat load_youtube_ws
set "BIN=bin\"
cd /d bin/
start "zapret: general" /min "bin/winws2.exe" --wf-tcp-out=80,443 --wf-udp-out=443 %YoutubeWSOptions% 

--lua-init=@lua/blobs.lua

--template=i
--new

%YoutubeWSProfile% 
--name="Domain Quic"
--filter-udp=443
--new
"#;

    fn groups_of(mode: YoutubeWsMode) -> Vec<String> {
        parse(FIXTURE, "general.bat", mode)
            .expect("fixture parses")
            .nfqws_params
    }

    #[test]
    fn a_switched_off_feature_leaves_the_file_exactly_as_it_is() {
        let groups = groups_of(YoutubeWsMode::Disabled);
        assert_eq!(groups.len(), 2, "{groups:?}");
        assert!(
            groups
                .iter()
                .all(|g| !g.contains("GooglevideoWS") && !g.contains("wssize")),
            "disabled expands to nothing: {groups:?}"
        );
        assert!(groups[0].starts_with("--lua-init=@lua/blobs.lua"), "{groups:#?}");
    }

    #[test]
    fn the_options_land_on_the_head_side_of_the_first_group() {
        let groups = groups_of(YoutubeWsMode::WsDisorder);
        assert_eq!(groups.len(), 3, "{groups:?}");
        assert!(groups[0].starts_with("--wf-tcp-empty=1"), "{groups:?}");
        assert!(
            groups[0].contains("--lua-init=@lua/wssize-retry.lua --lua-init=@lua/blobs.lua"),
            "the feature's lua files load before the strategy's own: {groups:#?}"
        );
        // Options are global, so they appear once and only in the first group.
        // The profile below uses the same lua functions; it does not load them.
        assert!(
            groups[1..].iter().all(|g| !g.contains("--lua-init=@lua/wssize")),
            "{groups:#?}"
        );
    }

    #[test]
    fn the_profile_keeps_its_position_in_the_file() {
        let groups = groups_of(YoutubeWsMode::WsDisorder2);
        let quic = groups
            .iter()
            .position(|g| g.contains("--name=\"Domain Quic\""))
            .expect("the last group survives");
        assert_eq!(quic, 2, "{groups:?}");

        let ws = &groups[quic - 1];
        assert!(ws.contains("--name=GooglevideoWS"), "{ws}");
        assert!(
            ws.contains("--lua-desync=multidisorder:pos=1,sld+2,midsld+2,endhost-3"),
            "{ws}"
        );
        assert!(ws.ends_with("--new"), "{ws}");
    }

    #[test]
    fn the_fake_mode_carries_its_blob_with_the_options() {
        let groups = groups_of(YoutubeWsMode::WsFake);
        assert!(groups[0].contains("--blob=gz:0x00000000"), "{groups:#?}");
        assert!(
            groups[1].contains("--lua-desync=fake:blob=gz:tcp_seq=-10000"),
            "{groups:#?}"
        );
    }

    #[test]
    fn a_file_that_never_named_the_feature_gets_nothing() {
        let plain = FIXTURE
            .replace("%YoutubeWSOptions% ", "")
            .replace("%YoutubeWSProfile% \n", "");
        let groups = parse(&plain, "discord.bat", YoutubeWsMode::WsDisorder)
            .expect("fixture parses")
            .nfqws_params;
        assert_eq!(groups.len(), 2, "{groups:?}");
        assert!(
            groups.iter().all(|g| !g.contains("wssize")),
            "a strategy that never asked for the feature must not start loading its lua: {groups:?}"
        );
    }
}
