//! v1 argument assembly: `winws.exe` / `nfqws`.
//!
//! The head takes the filter ports on Windows, or a desync-marked packet mark
//! and the queue on Linux. The TTL is pinned with global desync options before
//! every `--new` and after an unclosed group — the only place v1 accepts it.
//! The strategy's own tokens are passed through untouched: v1 ran byte-for-byte
//! like this before this program knew v2 existed, and it must keep doing so,
//! including an option whose value an expanded placeholder left empty.

use super::{GenerationArgs, ParsedStrategy, FWMARK, QUEUE_ARGS};

/// v1's answers to the [`GenerationArgs`] questions.
pub(super) struct Args;

impl GenerationArgs for Args {
    fn head(parsed: &ParsedStrategy) -> Vec<String> {
        if cfg!(target_os = "windows") {
            vec![
                format!("--wf-tcp={}", parsed.tcp_ports),
                format!("--wf-udp={}", parsed.udp_ports),
            ]
        } else {
            vec![format!("--dpi-desync-fwmark={FWMARK}"), QUEUE_ARGS.to_string()]
        }
    }

    /// v1 writes nothing into the group's tokens: the TTL rides on the global
    /// flags around `--new`, and a token whose value collapsed to empty is the
    /// one the daemon always received — keep it byte-for-byte.
    fn prepare_token(token: String, _ttl: Option<u8>) -> Option<String> {
        Some(token)
    }

    /// The two flags that pin the DPI TTL of the desync'd packets.
    ///
    /// A fixed lower bound, not a fixed value: the desync is told to start at
    /// `ttl` and walk up to 20, so the sweep measures the lowest hop count that
    /// survives without also giving up the room winws would otherwise have to
    /// adapt. A fixed value has to be written into every profile, and before
    /// the `--new` that closes it — the caller decides both.
    fn global_ttl_flags(ttl: Option<u8>) -> Vec<String> {
        let Some(ttl) = ttl else {
            return Vec::new();
        };
        vec![
            format!("--dpi-desync-autottl=1:{}-{}", ttl, 20),
            format!("--dpi-desync-autottl6=1:{}-{}", ttl, 20),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::super::build_args;
    use crate::strategy::parser::ParsedStrategy;
    use zapret_gen::Generation;

    fn parsed(groups: &[&str]) -> ParsedStrategy {
        ParsedStrategy {
            tcp_ports: "80,443".into(),
            udp_ports: "443".into(),
            nfqws_params: groups.iter().map(|g| g.to_string()).collect(),
            generation: Generation::V1,
        }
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
}
