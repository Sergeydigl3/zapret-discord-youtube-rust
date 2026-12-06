//! v2 argument assembly: `winws2.exe` / `nfqws2`.
//!
//! The head filters the `-out` direction on Windows and took the mark option
//! out of the desync family. The TTL has no global flag at all here: it is
//! rewritten into every `--lua-desync=` token, and nothing v1-shaped may appear
//! in the command line because nfqws2 rejects options it does not know —
//! including winws2's `--wf-*` capture filters, which the Linux build does not
//! even compile in. A switch whose value came only from a disabled placeholder
//! is no filter at all and makes nfqws2 log `Invalid port filter`, so it is
//! shed here too.

use super::{GenerationArgs, ParsedStrategy, FWMARK, QUEUE_ARGS};

/// v2's answers to the [`GenerationArgs`] questions.
pub(super) struct Args;

impl GenerationArgs for Args {
    fn head(parsed: &ParsedStrategy) -> Vec<String> {
        if cfg!(target_os = "windows") {
            vec![
                format!("--wf-tcp-out={}", parsed.tcp_ports),
                format!("--wf-udp-out={}", parsed.udp_ports),
            ]
        } else {
            vec![format!("--fwmark={FWMARK}"), QUEUE_ARGS.to_string()]
        }
    }

    /// What v2 does with a token before it is pushed:
    ///
    /// - `--wf-*` are winws2's WinDivert capture switches; the Linux build of
    ///   nfqws2 does not compile them in at all and quits on the first one with
    ///   `unrecognized option`. Our nftables rules feed the queue from the same
    ///   port list, so the packets such a switch would filter are already
    ///   there. The YouTube WS options of the 2.0.0 pack carry one.
    /// - A switch whose value came only from a placeholder (a disabled game
    ///   filter turns `--filter-tcp=%GameFilterTCP%` into `--filter-tcp=`) is no
    ///   filter at all, and nfqws2 answers it with `Invalid port filter`. Drop
    ///   it.
    /// - The TTL rides inside the desync function itself: rewrite the token in
    ///   place rather than adding a global flag none of them have.
    fn prepare_token(token: String, ttl: Option<u8>) -> Option<String> {
        if !cfg!(target_os = "windows") && token.starts_with("--wf-") {
            return None;
        }
        if let Some((_, value)) = token.strip_prefix("--").and_then(|name| name.split_once('=')) {
            if value.is_empty() {
                return None;
            }
        }
        if let (Some(ttl), true) = (ttl, token.starts_with("--lua-desync=")) {
            return Some(lua_desync_ttl(&token, ttl));
        }
        Some(token)
    }

    /// nfqws2 has no global TTL options: every desync function gets the floor
    /// inside its own token, and a v1-shaped flag here would make it refuse to
    /// start. An empty answer is the prohibition.
    fn global_ttl_flags(_ttl: Option<u8>) -> Vec<String> {
        Vec::new()
    }
}

/// Rewrite one v2 `--lua-desync=` token with the fixed TTL floor.
///
/// Same floor semantics as v1's global flags: autottl with the tested value as
/// the lower bound. Any TTL argument baked into the token is dropped first so
/// it cannot shadow ours.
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

#[cfg(test)]
mod tests {
    use super::super::build_args;
    use crate::strategy::parser::ParsedStrategy;
    use zapret_gen::Generation;

    fn parsed_with(gen: Generation, groups: &[&str]) -> ParsedStrategy {
        ParsedStrategy {
            tcp_ports: "80,443".into(),
            udp_ports: "443".into(),
            nfqws_params: groups.iter().map(|g| g.to_string()).collect(),
            generation: gen,
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_v2_linux_head_uses_the_renamed_fwmark_flag() {
        let args = build_args(&parsed_with(Generation::V2, &["--lua-desync=fake:blob=x --new"]), None);
        assert_eq!(args[0], "--uid=0:0");
        assert_eq!(args[1], "--fwmark=0x40000000");
        assert_eq!(args[2], "--qnum=200");
        assert!(
            !args.iter().any(|a| a.starts_with("--dpi-desync-fwmark")),
            "nfqws2 has no such option: {args:?}"
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn the_v2_windows_head_filters_the_out_direction() {
        let args = build_args(&parsed_with(Generation::V2, &["--new"]), None);
        assert_eq!(args[0], "--uid=0:0");
        assert_eq!(args[1], "--wf-tcp-out=80,443");
        assert_eq!(args[2], "--wf-udp-out=443");
    }

    /// v2 has no global TTL flags: every desync function gets the floor
    /// inside its own token, and nothing v1-shaped may leak into the command.
    #[test]
    fn the_v2_ttl_lands_inside_every_lua_desync_token() {
        let args = build_args(
            &parsed_with(
                Generation::V2,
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
                Generation::V2,
                &["--lua-desync=udplen:autottl2=9:ip_autottl=2,10-20:blob=x --new"],
            ),
            Some(3),
        );
        let token = args
            .iter()
            .find(|a| a.starts_with("--lua-desync="))
            .expect("the token must still be there")
            .clone();
        assert_eq!(
            token,
            "--lua-desync=udplen:autottl2=9:blob=x:ip_autottl=1,3-20:ip6_autottl=1,3-20"
        );
    }

    /// A v2 group that carries no desync function must not receive the v1
    /// global flags — the daemon rejects options it does not know.
    #[test]
    fn a_v2_group_without_desync_gets_no_ttl_flags() {
        let args = build_args(
            &parsed_with(
                Generation::V2,
                &["--lua-init=@lua/blobs.lua --template=i --new", "--out-range=-n4"],
            ),
            Some(6),
        );
        assert!(!args.iter().any(|a| a.starts_with("--dpi-desync-")));
    }

    /// v2 labels groups with quoted names that contain spaces; a naive split
    /// would leak a bare token and the daemon would refuse the whole line.
    #[test]
    fn a_quoted_value_survives_the_split_as_one_token() {
        let args = build_args(
            &parsed_with(
                Generation::V2,
                &["--lua-desync=fake:blob=x --name=\"Discord media\" --new"],
            ),
            None,
        );
        assert!(args.iter().any(|a| a == "--name=Discord media"), "{args:?}");
        assert!(!args.iter().any(|a| a == "media"), "{args:?}");
    }

    /// `--wf-*` are compiled into winws2 only; the Linux nfqws2 does not know
    /// the name and aborts the whole strategy on it. The YouTube WS options of
    /// the 2.0.0 pack carry `--wf-tcp-empty=1`, so it must be shed here.
    #[cfg(not(target_os = "windows"))]
    #[test]
    fn the_v2_linux_command_carries_no_windivert_capture_switch() {
        let args = build_args(
            &parsed_with(
                Generation::V2,
                &["--wf-tcp-empty=1 --ipcache-hostname=1 --lua-init=@lua/wssize-retry.lua --new"],
            ),
            None,
        );
        assert!(args.iter().all(|a| !a.starts_with("--wf-")), "{args:?}");
        assert!(args.iter().any(|a| a == "--ipcache-hostname=1"), "{args:?}");
        assert!(args.iter().any(|a| a == "--lua-init=@lua/wssize-retry.lua"), "{args:?}");
    }

    /// On Windows the same token is what makes the WS compensation see empty
    /// ACKs at all: winws2 knows it and must keep it.
    #[cfg(target_os = "windows")]
    #[test]
    fn the_v2_windows_command_keeps_the_capture_switch_it_filters_with() {
        let args = build_args(&parsed_with(Generation::V2, &["--wf-tcp-empty=1 --new"]), None);
        assert!(args.iter().any(|a| a == "--wf-tcp-empty=1"), "{args:?}");
    }
}
