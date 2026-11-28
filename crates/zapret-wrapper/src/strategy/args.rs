//! Turning a parsed strategy into a command line for the daemon.
//!
//! The game-filter defaults and the argument list live together because they are
//! the two halves of the same conversion: the parser needs to know which
//! placeholders to expand, and the expansion needs the platform head.
//!
//! Both daemon generations share this code and they are not interchangeable:
//! the head differs per generation and platform, and the TTL is written in
//! completely different places — v1 has global desync options, v2 only accepts
//! TTL as an argument of its lua desync functions.

use super::parser::{GameFilterPorts, ParsedStrategy};
use zapret_core::process::ZapretGen;

/// Packet mark used to tell the daemon's own reinjected packets apart from
/// originals. It has to agree with the firewall rules in `zapret_core::
/// firewall` (iptables/nftables), which exclude exactly this mark.
const FWMARK: &str = "0x40000000";

/// nfqueue number. One queue for both generations: the queue belongs to the
/// kernel, not to the daemon that is currently listening on it.
const QUEUE_ARGS: &str = "--qnum=200";

/// The arguments that come before the strategy's own parameters.
///
/// Linux marks its packets and picks the queue number; Windows takes the
/// WinDivert filter ports, which are therefore not part of the strategy at
/// all. v2 spells its filter ports directionally (`-out`) and renamed the
/// mark option, so both differ again per generation.
fn platform_head(parsed: &ParsedStrategy) -> Vec<String> {
    if cfg!(target_os = "windows") {
        match parsed.generation {
            ZapretGen::V1 => vec![
                format!("--wf-tcp={}", parsed.tcp_ports),
                format!("--wf-udp={}", parsed.udp_ports),
            ],
            ZapretGen::V2 => vec![
                format!("--wf-tcp-out={}", parsed.tcp_ports),
                format!("--wf-udp-out={}", parsed.udp_ports),
            ],
        }
    } else {
        match parsed.generation {
            ZapretGen::V1 => vec![format!("--dpi-desync-fwmark={FWMARK}"), QUEUE_ARGS.to_string()],
            ZapretGen::V2 => vec![format!("--fwmark={FWMARK}"), QUEUE_ARGS.to_string()],
        }
    }
}

/// The game-filter switches the user asked for, or `None` when both are off.
pub fn game_filter(use_tcp: bool, use_udp: bool) -> Option<GameFilterPorts> {
    (use_tcp || use_udp).then_some(GameFilterPorts {
        tcp: use_tcp,
        udp: use_udp,
    })
}

/// Split an argument group into tokens, honoring double quotes.
///
/// v2 strategies label their desync groups (`--name="Discord media"`), and a
/// naive whitespace split would hand the daemon a stray `media` token that
/// every generation rejects as an unknown option.
fn split_args(group: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut has = false;
    for ch in group.chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                has = true;
            }
            ' ' | '\t' if !quoted =>
                {
                    if has {
                        out.push(std::mem::take(&mut current));
                    }
                    has = false;
                }
            _ => {
                current.push(ch);
                has = true;
            }
        }
    }
    if has {
        out.push(current);
    }
    out
}

/// The two flags that pin the DPI TTL of the desync'd packets.
///
/// A fixed lower bound, not a fixed value: the desync is told to start at `ttl`
/// and walk up to 20, so the sweep measures the lowest hop count that survives
/// without also giving up the room winws would otherwise have to adapt.
///
/// A fixed value has to be written into every profile, and before the `--new`
/// that closes it — see [`build_args`].
fn push_ttl(args: &mut Vec<String>, ttl: u8) {
    args.push(format!("--dpi-desync-autottl=1:{}-{}", ttl, 20));
    args.push(format!("--dpi-desync-autottl6=1:{}-{}", ttl, 20));
}

/// Rewrite one v2 `--lua-desync=` token with the fixed TTL floor.
///
/// v2 has no global TTL option at all: TTL fooling is an argument of each desync
/// function (`--lua-desync=fake:blob=x:ip_autottl=1,3-20`), and a group needs it
/// exactly where the desync happens. Same floor semantics as [`push_ttl`]:
/// autottl with the tested value as the lower bound. Any TTL argument baked
/// into the token is dropped first so it cannot shadow ours.
fn lua_desync_ttl(token: &str, ttl: u8) -> String {
    let Some((flag, value)) = token.split_once('=') else {
        return token.to_string();
    };
    let mut kept: Vec<String> = value
        .split(':')
        .filter(|part| {
            let key = part.split('=').next().unwrap_or("");
            !matches!(key, "ip_autottl" | "ip6_autottl" | "ip_ttl" | "ip6_ttl")
        })
        .map(str::to_string)
        .collect();
    kept.push(format!("ip_autottl=1,{}-20", ttl));
    kept.push(format!("ip6_autottl=1,{}-20", ttl));
    format!("{}={}", flag, kept.join(":"))
}

/// Render the daemon arguments for a parsed strategy.
pub fn build_args(parsed: &ParsedStrategy, ttl: Option<u8>) -> Vec<String> {
    let mut args = platform_head(parsed);
    // Stripping only makes sense when a hop count is actually being asked for.
    // Without this guard an ordinary run would lose the strategy's own autottl
    // just because a fixed TTL was configured.
    let strip = ttl.is_some();
    // v1 pins the TTL globally before each `--new`; v2 has no such options, it
    // gets the TTL inside every `--lua-desync=` token instead.
    let global_ttl = parsed.generation == ZapretGen::V1;

    // Each strategy group is a separate desync profile: `--new` finalizes the
    // current profile and starts a fresh one, so TTL options must be injected
    // into every group (not just at the end of the whole command line).
    for param in &parsed.nfqws_params {
        let mut injected = false;
        for p in split_args(param) {
            if p.is_empty() || p == "^" {
                continue;
            }
            // v2-only: a switch whose value came only from a placeholder (a
            // disabled game filter turns `--filter-tcp=%GameFilterTCP%` into
            // `--filter-tcp=`) is no filter at all, and nfqws2 answers it with
            // `Invalid port filter`. v1 ran fine before this project's v2
            // support, so v1's argument vector is left byte-for-byte as it was
            // and only v2 sheds the empty option.
            if parsed.generation == ZapretGen::V2 {
                if let Some((_, value)) = p.strip_prefix("--").and_then(|name| name.split_once('=')) {
                    if value.is_empty() {
                        continue;
                    }
                }
            }
            // A fixed TTL overrides any TTL/autottl settings baked into the
            // strategy file, otherwise they would shadow our values.
            if strip && (p.starts_with("--dpi-desync-ttl") || p.starts_with("--dpi-desync-autottl")) {
                continue;
            }
            // v2: the TTL rides inside the desync function itself, so there is
            // no global flag to inject and none may appear at all.
            if parsed.generation == ZapretGen::V2 {
                if let (Some(t), true) = (ttl, p.starts_with("--lua-desync=")) {
                    args.push(lua_desync_ttl(&p, t));
                    continue;
                }
            }
            // `--new` closes this profile and opens the next one, so a flag
            // written after it becomes an option of the *following* profile.
            // Injecting there shifted every fixed TTL one group along, leaving
            // the first profile — the one the probe domains actually ride on —
            // with the strategy's own TTL, and a sweep that then changed
            // nothing between iterations.
            if global_ttl && p == "--new" {
                if let Some(t) = ttl {
                    push_ttl(&mut args, t);
                    injected = true;
                }
            }
            args.push(p);
        }
        // The last profile of a strategy is not closed by `--new`; its TTL
        // still has to be written out or the last group is left unpinned.
        // A v2 group without a desync function has nowhere to carry the TTL,
        // and v1 globals in a v2 command line would make it refuse to start.
        if let (Some(t), true) = (ttl, global_ttl) {
            if !injected {
                push_ttl(&mut args, t);
            }
        }
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strategy::parser::ParsedStrategy;

    fn parsed_with(gen: ZapretGen, groups: &[&str]) -> ParsedStrategy {
        ParsedStrategy {
            tcp_ports: "80,443".into(),
            udp_ports: "443".into(),
            nfqws_params: groups.iter().map(|g| g.to_string()).collect(),
            generation: gen,
        }
    }

    fn parsed(groups: &[&str]) -> ParsedStrategy {
        parsed_with(ZapretGen::V1, groups)
    }

    /// How many fixed-TTL flags each `--filter-` profile received, in order.
    fn ttl_per_profile(args: &[String]) -> Vec<usize> {
        let mut counts = Vec::new();
        for a in args {
            if a.starts_with("--filter-") {
                counts.push(0);
            }
            if a.starts_with("--dpi-desync-autottl=") {
                let last = counts.last_mut().expect("a TTL flag before any profile");
                *last += 1;
            }
        }
        counts
    }

    /// The TTL has to belong to the profile it was written into. `--new` closes
    /// a profile, so a flag after it silently becomes an option of the next one
    /// — which left the first profile unpinned and made the sweep measure
    /// nothing.
    #[test]
    fn the_fixed_ttl_lands_inside_its_own_profile() {
        let args = build_args(
            &parsed(&[
                "--filter-tcp=80,443 --dpi-desync=multisplit --new",
                "--filter-udp=443 --dpi-desync=fake --new",
                // A strategy's last profile is not closed by `--new`.
                "--filter-tcp=443 --hostlist-domains=discord.media --dpi-desync=multisplit",
            ]),
            Some(4),
        );

        assert_eq!(ttl_per_profile(&args), vec![1, 1, 1]);
        // Nothing may open a profile after the last TTL, or the flags would
        // have been attributed to it.
        assert_eq!(args.last().map(String::as_str), Some("--dpi-desync-autottl6=1:4-20"));
    }

    /// A fixed lower bound, not a fixed value: the sweep measures the lowest
    /// hop count that survives, and winws keeps its own room to walk up.
    #[test]
    fn a_fixed_ttl_is_a_lower_bound_not_a_fixed_value() {
        let args = build_args(&parsed(&["--filter-udp=443 --dpi-desync=fake --new"]), Some(3));
        assert!(args.iter().any(|a| a == "--dpi-desync-autottl=1:3-20"));
        assert!(args.iter().any(|a| a == "--dpi-desync-autottl6=1:3-20"));
        assert!(
            !args.iter().any(|a| a.starts_with("--dpi-desync-ttl=")),
            "a pinned value would take away the room winws adapts in: {args:?}"
        );
    }

    #[test]
    fn no_fixed_ttl_means_no_injected_flags() {
        let args = build_args(&parsed(&["--filter-tcp=80,443 --dpi-desync=multisplit --new"]), None);
        assert!(!args.iter().any(|a| a.starts_with("--dpi-desync-autottl")));
        assert!(!args.iter().any(|a| a.starts_with("--dpi-desync-ttl")));
    }

    #[test]
    fn gamefilter_tcp_and_udp_are_independent() {
        assert_eq!(
            game_filter(true, false),
            Some(GameFilterPorts { tcp: true, udp: false })
        );
        assert_eq!(
            game_filter(false, true),
            Some(GameFilterPorts { tcp: false, udp: true })
        );
        assert_eq!(game_filter(true, true), Some(GameFilterPorts { tcp: true, udp: true }));
        assert_eq!(game_filter(false, false), None);
    }

    /// A strategy that pins its own TTL must not shadow the one being tested.
    #[test]
    fn a_fixed_ttl_replaces_the_strategys_own() {
        let args = build_args(
            &parsed(&["--filter-udp=443 --dpi-desync-ttl=9 --dpi-desync-autottl=2 --new"]),
            Some(6),
        );
        assert!(!args.iter().any(|a| a == "--dpi-desync-ttl=9"));
        assert!(!args.iter().any(|a| a == "--dpi-desync-autottl=2"));
        assert!(args.iter().any(|a| a == "--dpi-desync-autottl=1:6-20"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_v2_linux_head_uses_the_renamed_fwmark_flag() {
        let args = build_args(&parsed_with(ZapretGen::V2, &["--lua-desync=fake:blob=x --new"]), None);
        assert_eq!(args[0], "--fwmark=0x40000000");
        assert_eq!(args[1], "--qnum=200");
        assert!(
            !args.iter().any(|a| a.starts_with("--dpi-desync-fwmark")),
            "nfqws2 has no such option: {args:?}"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn the_v2_windows_head_filters_the_out_direction() {
        let args = build_args(&parsed_with(ZapretGen::V2, &["--new"]), None);
        assert_eq!(args[0], "--wf-tcp-out=80,443");
        assert_eq!(args[1], "--wf-udp-out=443");
    }

    /// v2 has no global TTL flags: every desync function gets the floor
    /// inside its own token, and nothing v1-shaped may leak into the command.
    #[test]
    fn the_v2_ttl_lands_inside_every_lua_desync_token() {
        let args = build_args(
            &parsed_with(
                ZapretGen::V2,
                &[
                    "--lua-init=@lua/blobs.lua --template=i --new",
                    "--lua-desync=fake:blob=quic_google --filter-udp=443 --new",
                    "--lua-desync=multisplit:repeats=2 --filter-tcp=443",
                ],
            ),
            Some(5),
        );

        assert!(
            args.iter()
                .any(|a| a == "--lua-desync=fake:blob=quic_google:ip_autottl=1,5-20:ip6_autottl=1,5-20"),
            "{args:?}"
        );
        assert!(
            args.iter()
                .any(|a| a == "--lua-desync=multisplit:repeats=2:ip_autottl=1,5-20:ip6_autottl=1,5-20"),
            "{args:?}"
        );
        assert!(
            !args.iter().any(|a| a.starts_with("--dpi-desync-")),
            "v1 TTL globals would make nfqws2 refuse to start: {args:?}"
        );
        // The header group has no desync function: no TTL belongs in it.
        assert!(args.iter().any(|a| a == "--template=i"));
    }

    /// A baked-in TTL argument in the token is ours to replace, not to stack.
    #[test]
    fn the_v2_ttl_replaces_a_baked_ttl_subargument() {
        let args = build_args(
            &parsed_with(
                ZapretGen::V2,
                &["--lua-desync=udplen:autottl2=9:ip_autottl=2,10-20:blob=x --new"],
            ),
            Some(3),
        );
        let token = args
            .iter()
            .find(|a| a.starts_with("--lua-desync="))
            .expect("the token must still be there")
            .clone();
        assert_eq!(token, "--lua-desync=udplen:autottl2=9:blob=x:ip_autottl=1,3-20:ip6_autottl=1,3-20");
    }

    /// A v2 group that carries no desync function must not receive the v1
    /// global flags — the daemon rejects options it does not know.
    #[test]
    fn a_v2_group_without_desync_gets_no_ttl_flags() {
        let args = build_args(
            &parsed_with(ZapretGen::V2, &["--lua-init=@lua/blobs.lua --template=i --new", "--out-range=-n4"]),
            Some(6),
        );
        assert!(!args.iter().any(|a| a.starts_with("--dpi-desync-")));
    }

    /// v2 labels groups with quoted names that contain spaces; a naive split
    /// would leak a bare token and the daemon would refuse the whole line.
    #[test]
    fn a_quoted_value_survives_the_split_as_one_token() {
        let args = build_args(
            &parsed_with(ZapretGen::V2, &["--lua-desync=fake:blob=x --name=\"Discord media\" --new"]),
            None,
        );
        assert!(args.iter().any(|a| a == "--name=Discord media"), "{args:?}");
        assert!(!args.iter().any(|a| a == "media"), "{args:?}");
    }

    /// A disabled game filter leaves the group's filter switch with nothing
    /// after the `=`. Only v2 sheds such an option, because v2 is what logs
    /// `Invalid port filter` for it. v1 never saw this before and must keep
    /// receiving exactly the arguments it always did, so an empty option — and
    /// a value that merely ends in `=` — both stay untouched there.
    #[test]
    fn only_v2_drops_an_empty_valued_option() {
        let v2 = build_args(
            &parsed_with(ZapretGen::V2, &["--name=GameFilter TCP --filter-tcp= --out-range=x= --new"]),
            None,
        );
        assert!(!v2.iter().any(|a| a == "--filter-tcp="), "{v2:?}");
        assert!(v2.iter().any(|a| a == "--out-range=x="), "{v2:?}");

        let v1 = build_args(
            &parsed_with(ZapretGen::V1, &["--name=GameFilter TCP --filter-tcp= --out-range=x= --new"]),
            None,
        );
        assert!(v1.iter().any(|a| a == "--filter-tcp="), "v1 must keep the empty option: {v1:?}");
        assert!(v1.iter().any(|a| a == "--out-range=x="), "{v1:?}");
    }
}
