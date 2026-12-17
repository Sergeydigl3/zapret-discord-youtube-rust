//! The v1 strategy format: profiles opened by `--filter-(tcp|udp)=<ports>`.
//!
//! Everything in this file is v1: its head regexes, its group splitter, its
//! error wording. It receives the already-normalized file body and returns the
//! parsed parts; the `generation` field is set by the dispatcher that chose
//! this module. A v1 profile's only way to select traffic is a `--filter-`
//! prefix, so that prefix doubles as the group boundary and a profile whose
//! ports collapsed to nothing never matches and is dropped.

use regex::Regex;
use std::sync::OnceLock;

use super::extract_ports;
use super::ParsedParts;

static RE_WF_TCP: OnceLock<Regex> = OnceLock::new();
static RE_WF_UDP: OnceLock<Regex> = OnceLock::new();
static RE_GROUP_START: OnceLock<Regex> = OnceLock::new();

/// Split a normalized v1 file into port lists and argument groups.
pub(super) fn parse(content: &str, source_label: &str) -> Result<ParsedParts, String> {
    let tcp_re = RE_WF_TCP.get_or_init(|| Regex::new(r"--wf-tcp=([0-9,-]+)").unwrap());
    let udp_re = RE_WF_UDP.get_or_init(|| Regex::new(r"--wf-udp=([0-9,-]+)").unwrap());
    let (tcp_ports, udp_ports) = extract_ports(content, tcp_re, "--wf-tcp", udp_re, "--wf-udp", source_label)?;

    // Every profile opens on `--filter-(tcp|udp)=<ports>` and closes at the
    // next `--new`. A profile whose ports collapsed to nothing (a game filter
    // the user switched off) has no number after the `=`, never matches, and is
    // dropped here — exactly the desync profile it would otherwise have run on
    // every port. This is the shape v1 always had.
    //
    // We slice by group starts instead of a single multiline regex: the final
    // group may not end with `--new` and its parameters may span multiple
    // lines, so a `.`-based fallback would silently drop everything after the
    // first line.
    let start_re = RE_GROUP_START.get_or_init(|| Regex::new(r"--filter-(tcp|udp)=([0-9,-]+)").unwrap());
    let starts: Vec<usize> = start_re.find_iter(content).map(|m| m.start()).collect();
    let mut nfqws_params = Vec::new();
    for (i, &start) in starts.iter().enumerate() {
        let end = starts.get(i + 1).copied().unwrap_or(content.len());
        let chunk = &content[start..end];
        let group = match chunk.find("--new") {
            Some(pos) => &chunk[..pos + "--new".len()],
            None => chunk,
        };
        nfqws_params.push(
            group
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .replace("=^!", "=!"),
        );
    }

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
        let content = "--wf-tcp=80,443 --wf-udp=443 \
--filter-tcp=80,443 --dpi-desync=fake --dpi-desync-ttl=5 \
--hostlist=lists/list-general.txt --new \
--filter-udp=443 --dpi-desync=fake \
--dpi-desync-repeats=6 --dpi-desync-any-protocol=1
";
        let parts = parse(content, "test.bat").unwrap();
        assert_eq!(parts.tcp_ports, "80,443");
        assert_eq!(parts.udp_ports, "443");
        assert_eq!(parts.nfqws_params.len(), 2);
        assert_eq!(
            parts.nfqws_params[0],
            "--filter-tcp=80,443 --dpi-desync=fake --dpi-desync-ttl=5 --hostlist=lists/list-general.txt --new"
        );
        assert_eq!(
            parts.nfqws_params[1],
            "--filter-udp=443 --dpi-desync=fake --dpi-desync-repeats=6 --dpi-desync-any-protocol=1"
        );
    }
}
