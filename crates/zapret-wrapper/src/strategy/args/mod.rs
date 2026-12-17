//! Turning a parsed strategy into a command line for the daemon.
//!
//! The game-filter defaults and the argument list live together because they are
//! the two halves of the same conversion: the parser needs to know which
//! placeholders to expand, and the expansion needs the platform head.
//!
//! Both daemon generations share this loop and they are not interchangeable:
//! the head differs per generation and platform, and the TTL is written in
//! completely different places — v1 has global desync options, v2 only accepts
//! TTL as an argument of its lua desync functions. The loop here knows only the
//! shape of a group; each generation answers its own head, its own token
//! rewrite and its own global-TTL policy through [`GenerationArgs`], so the
//! differences stay in `v1.rs` and `v2.rs` instead of branching at each call
//! site. A new format difference belongs in the generation's file.

mod v1;
mod v2;

use super::parser::{GameFilterPorts, ParsedStrategy};
use zapret_gen::Generation;

/// Packet mark used to tell the daemon's own reinjected packets apart from
/// originals. It has to agree with the firewall rules in `zapret_core::
/// firewall` (iptables/nftables), which exclude exactly this mark.
pub(super) const FWMARK: &str = "0x40000000";

/// nfqueue number. One queue for both generations: the queue belongs to the
/// kernel, not to the daemon that is currently listening on it.
pub(super) const QUEUE_ARGS: &str = "--qnum=200";

/// Privilege target, written ahead of everything else and for every strategy
/// of both generations: it is a daemon switch, not a strategy parameter.
pub(super) const UID_ARG: &str = "--uid=0:0";

/// The per-generation decisions [`build_args`] cannot make itself.
///
/// Implemented once per generation, in `v1.rs` and `v2.rs`. Adding a branch
/// here instead of filling this in there is the mistake this trait exists to
/// prevent.
pub(super) trait GenerationArgs {
    /// The arguments that come before the strategy's own parameters.
    ///
    /// Linux marks its packets and picks the queue number; Windows takes the
    /// WinDivert filter ports, which are therefore not part of the strategy at
    /// all. Both differ again per generation in how the mark and the ports are
    /// spelled.
    fn head(parsed: &ParsedStrategy) -> Vec<String>;

    /// What to do with one token of a group before it reaches the argument
    /// vector: `None` drops it, `Some(t)` replaces it. A fixed TTL reaches the
    /// daemon inside the tokens that can carry it on this generation.
    fn prepare_token(token: String, ttl: Option<u8>) -> Option<String>;

    /// The global TTL flags this generation pins before every `--new` and
    /// after a group the file did not close. An empty answer means the
    /// generation refuses such flags and carries the TTL elsewhere.
    fn global_ttl_flags(ttl: Option<u8>) -> Vec<String>;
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
            ' ' | '\t' if !quoted => {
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

/// Render the daemon arguments for a parsed strategy.
pub fn build_args(parsed: &ParsedStrategy, ttl: Option<u8>) -> Vec<String> {
    match parsed.generation {
        Generation::V1 => build_args_for::<v1::Args>(parsed, ttl),
        Generation::V2 => build_args_for::<v2::Args>(parsed, ttl),
    }
}

/// The one loop every generation runs through: a head, then every token of
/// every group, then the close-out of a group the file left open.
fn build_args_for<A: GenerationArgs>(parsed: &ParsedStrategy, ttl: Option<u8>) -> Vec<String> {
    // The daemon switch goes before the head of either generation: binary,
    // then this, then everything the strategy and the platform contribute.
    let mut args = vec![UID_ARG.to_string()];
    args.extend(A::head(parsed));
    // Stripping only makes sense when a hop count is actually being asked for.
    // Without this guard an ordinary run would lose the strategy's own autottl
    // just because a fixed TTL was configured.
    let strip = ttl.is_some();

    // Each strategy group is a separate desync profile: `--new` finalizes the
    // current profile and starts a fresh one, so TTL options must be injected
    // into every group (not just at the end of the whole command line).
    for param in &parsed.nfqws_params {
        let mut injected = false;
        for p in split_args(param) {
            if p.is_empty() || p == "^" {
                continue;
            }
            // Unresolved batch placeholders (e.g. %YoutubeWSOptions%) are not
            // real daemon options; passing them through breaks launch.
            if p.starts_with('%') && p.ends_with('%') && p.len() > 2 {
                continue;
            }
            // A fixed TTL overrides any TTL/autottl settings baked into the
            // strategy file, otherwise they would shadow our values.
            if strip && (p.starts_with("--dpi-desync-ttl") || p.starts_with("--dpi-desync-autottl")) {
                continue;
            }
            let Some(p) = A::prepare_token(p, ttl) else {
                continue;
            };
            // `--new` closes this profile and opens the next one, so a flag
            // written after it becomes an option of the *following* profile.
            // Injecting there shifted every fixed TTL one group along, leaving
            // the first profile — the one the probe domains actually ride on —
            // with the strategy's own TTL, and a sweep that then changed
            // nothing between iterations.
            if p == "--new" {
                let flags = A::global_ttl_flags(ttl);
                if !flags.is_empty() {
                    injected = true;
                    args.extend(flags);
                }
            }
            args.push(p);
        }
        // The last profile of a strategy is not closed by `--new`; its TTL
        // still has to be written out or the last group is left unpinned.
        if !injected {
            args.extend(A::global_ttl_flags(ttl));
        }
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::strategy::parser::ParsedStrategy;

    fn parsed_with(gen: Generation, groups: &[&str]) -> ParsedStrategy {
        ParsedStrategy {
            tcp_ports: "80,443".into(),
            udp_ports: "443".into(),
            nfqws_params: groups.iter().map(|g| g.to_string()).collect(),
            generation: gen,
        }
    }

    #[test]
    fn the_uid_switch_leads_every_generation() {
        for gen in [Generation::V1, Generation::V2] {
            let args = build_args(&parsed_with(gen, &["--filter-tcp=443 --new"]), None);
            assert_eq!(args[0], UID_ARG, "{gen:?}");
        }
    }

    /// A disabled game filter leaves the group's filter switch with nothing
    /// after the `=`. Only v2 sheds such an option, because v2 is what logs
    /// `Invalid port filter` for it. v1 never saw this before and must keep
    /// receiving exactly the arguments it always did, so an empty option — and
    /// a value that merely ends in `=` — both stay untouched there.
    #[test]
    fn only_v2_drops_an_empty_valued_option() {
        let v2 = build_args(
            &parsed_with(
                Generation::V2,
                &["--name=GameFilter TCP --filter-tcp= --out-range=x= --new"],
            ),
            None,
        );
        assert!(!v2.iter().any(|a| a == "--filter-tcp="), "{v2:?}");
        assert!(v2.iter().any(|a| a == "--out-range=x="), "{v2:?}");

        let v1 = build_args(
            &parsed_with(
                Generation::V1,
                &["--name=GameFilter TCP --filter-tcp= --out-range=x= --new"],
            ),
            None,
        );
        assert!(
            v1.iter().any(|a| a == "--filter-tcp="),
            "v1 must keep the empty option: {v1:?}"
        );
        assert!(v1.iter().any(|a| a == "--out-range=x="), "{v1:?}");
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
}
