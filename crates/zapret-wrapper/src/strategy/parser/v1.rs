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
static RE_GROUPS: OnceLock<Regex> = OnceLock::new();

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
    let nfqws_params = RE_GROUPS
        .get_or_init(|| Regex::new(r"--filter-(tcp|udp)=([0-9,-]+)\s+([\s\S]*?--new|.*)").unwrap())
        .captures_iter(content)
        .map(|caps| {
            caps[0]
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .replace("=^!", "=!")
        })
        .collect();

    Ok(ParsedParts {
        tcp_ports,
        udp_ports,
        nfqws_params,
    })
}
