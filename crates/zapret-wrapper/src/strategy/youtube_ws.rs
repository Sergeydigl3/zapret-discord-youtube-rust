//! YouTube WS: the `%YoutubeWSOptions%` and `%YoutubeWSProfile%` placeholders
//! that strategy pack 2.0.0 splices into every `general*` profile.
//!
//! The feature does not live in the strategy files — those carry only two
//! placeholders. The arguments live in the repository's own `service.bat`
//! (`:youtube_ws_status`), which reads the chosen mode from
//! `utils/youtube_ws.enabled` and lets `cmd` expand the placeholders at
//! launch. We do not run `service.bat`, and the daemon gets the parsed groups
//! straight from the parser, so this module reproduces that one decision:
//! the mode table, the two expansions, and the state file.
//!
//! The state lives in upstream's own file, at upstream's own path: the mode
//! stays where every tool of the repository knows to look, and the original
//! `service.bat` menu (item 7 in 2.0.0) reads and writes the same thing.
//!
//! The table below is data of one strategy release (2.0.0), mirrored from
//! `service.bat` line for line — not inferred. Like `parser::v1` versus
//! `parser::v2`, a future strategy generation gets its own file rather than a
//! branch in this one.

use std::fs;
use std::path::PathBuf;

use crate::paths;

/// The two placeholders a 2.0.0 `general*` file carries. Owned here because
/// this module is the only one that knows both the words and their expansions;
/// the parser looks for the words to know whether a file wants the feature at
/// all — an older pack has neither the words nor the `wssize` lua files the
/// expansions load.
pub const OPTIONS_PLACEHOLDER: &str = "%YoutubeWSOptions%";
pub const PROFILE_PLACEHOLDER: &str = "%YoutubeWSProfile%";

/// What to do about the googlevideo WebSocket handshake, as upstream names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YoutubeWsMode {
    Disabled,
    WsFake,
    WsDisorder,
    WsDisorder2,
}

impl YoutubeWsMode {
    /// Cycles in upstream's order, so the TUI and the `service.bat` menu walk
    /// the same ring.
    pub const ALL: [Self; 4] = [Self::Disabled, Self::WsFake, Self::WsDisorder, Self::WsDisorder2];

    /// Upstream's answer when `utils/youtube_ws.enabled` does not exist yet.
    pub const DEFAULT: Self = Self::WsDisorder;

    /// The spelling this mode carries on disk and on the command line.
    pub fn name(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::WsFake => "ws-fake",
            Self::WsDisorder => "ws-disorder",
            Self::WsDisorder2 => "ws-disorder2",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|mode| mode.name() == name.trim().to_ascii_lowercase())
    }

    /// Names for a message that has to list what is accepted.
    pub fn valid_names() -> Vec<&'static str> {
        Self::ALL.iter().map(|mode| mode.name()).collect()
    }

    /// The global arguments upstream adds to the daemon's command line, right
    /// after the firewall head and before every group. `None` when off — an
    /// empty variable expands to nothing in `cmd` and to nothing here.
    ///
    /// The paths are pre-normalized: the daemon runs with `repo_dir` as its
    /// working directory, so upstream's `..\lua\` (the bat `cd /d %BIN%` first)
    /// is this program's `lua/`, and nothing needs the quotes the bat uses to
    /// survive `cmd`'s parser.
    pub fn options(self) -> Option<String> {
        match self {
            Self::Disabled => None,
            mode => Some(match mode.extra() {
                Some(extra) => format!("{OPTIONS_BASE} {extra}"),
                None => OPTIONS_BASE.to_string(),
            }),
        }
    }

    /// The extra group upstream splices in before `Domain Quic`: a profile of
    /// its own, closed by its own `--new`. `None` when off, which is a
    /// collapsed line in `cmd` and a skipped line in the parser.
    pub fn profile(self) -> Option<String> {
        match self {
            Self::Disabled => None,
            mode => Some(format!("{PROFILE_HEAD} {} --new", mode.actions())),
        }
    }

    /// The client-hello desync of the profile, `%YoutubeWSActions%` upstream.
    fn actions(self) -> &'static str {
        match self {
            Self::Disabled => "",
            Self::WsFake => ACTIONS_WS_FAKE,
            Self::WsDisorder => ACTIONS_WS_DISORDER,
            Self::WsDisorder2 => ACTIONS_WS_DISORDER2,
        }
    }

    /// The mode's global blob, `%YoutubeWSExtra%` upstream — it joins the
    /// options, not the profile.
    fn extra(self) -> Option<&'static str> {
        match self {
            Self::WsFake => Some(EXTRA_WS_FAKE),
            _ => None,
        }
    }
}

// Mirrored from `service.bat` (strategies 2.0.0) lines 893-895, 901 and 903,
// verbatim except the two spellings this program normalizes: `lua/` paths for
// a daemon whose cwd is the repository root, and no cmd-only quoting.
//
// `--wf-tcp-empty=1` is winws2's WinDivert capture switch — the Linux build of
// nfqws2 has no such option and would abort on it. It stays in the table
// because the table mirrors upstream; `args::v2` sheds it on non-Windows,
// where the firewall rules feed the queue from the same ports anyway.
const OPTIONS_BASE: &str =
    "--wf-tcp-empty=1 --ipcache-hostname=1 --lua-init=@lua/wssize-compensate.lua --lua-init=@lua/wssize-retry.lua";
const EXTRA_WS_FAKE: &str = "--blob=gz:0x00000000";
const ACTIONS_WS_FAKE: &str =
    "--lua-desync=fake:blob=gz:tcp_seq=-10000:tcp_ack=-66000:ip_id=zero:repeats=5 --lua-desync=multidisorder:pos=1,midsld:ip_id=zero";
const ACTIONS_WS_DISORDER: &str = "--lua-desync=multidisorder:pos=1,midsld-1:ip_id=zero";
const ACTIONS_WS_DISORDER2: &str = "--lua-desync=multidisorder:pos=1,sld+2,midsld+2,endhost-3:ip_id=zero";
const PROFILE_HEAD: &str = "--name=GooglevideoWS --filter-tcp=443 --hostlist-domains=googlevideo.com --payload=all --in-range=-s1 --lua-desync=wssize_first_retry --lua-desync=wssize_compensate --in-range=x --lua-desync=wssize:wsize=1:scale=1 --payload=tls_client_hello";

/// The file upstream stores the mode in, and that the TUI writes to keep the
/// two tools agreeing on one setting.
fn state_path() -> PathBuf {
    paths::repo_dir().join("utils").join("youtube_ws.enabled")
}

/// The mode saved on disk.
///
/// A missing or unreadable file is not an error: it is the state of a fresh
/// download, and a fresh download runs `ws-disorder` — the same answer
/// upstream's own script gives before it ever creates the file.
pub fn current() -> YoutubeWsMode {
    fs::read_to_string(state_path())
        .map(|text| parse_state(&text))
        .unwrap_or(YoutubeWsMode::DEFAULT)
}

/// Save the mode where upstream reads it, creating the directory if the
/// strategies were never downloaded. A fresh download that has never been
/// switched stays at the default; saving is the user's decision, not a
/// migration.
///
/// # Errors
/// Propagates the reason the file could not be written, so the caller can
/// show it instead of silently losing the setting.
pub fn save(mode: YoutubeWsMode) -> Result<(), String> {
    let path = state_path();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    fs::write(&path, format!("mode={}\n", mode.name())).map_err(|e| e.to_string())
}

/// The last valid `mode=<name>` line decides, matching upstream's
/// `findstr /i /r /x` loop: the pattern and the compare are case-insensitive,
/// and an unparseable value lands on `disabled`.
fn parse_state(text: &str) -> YoutubeWsMode {
    let mut last = None;
    for line in text.lines() {
        let Some((key, value)) = line.trim().split_once('=') else {
            continue;
        };
        if !key.eq_ignore_ascii_case("mode") {
            continue;
        }
        // `[a-z][a-z0-9-]*` with /i: a letter first, then letters, digits and
        // hyphens, and nothing else about it. The case test is deliberately
        // blind, as `/i` makes the whole pattern so.
        let value = value.trim().to_ascii_lowercase();
        let valid = {
            let mut chars = value.chars();
            match chars.next() {
                Some(c) if c.is_ascii_lowercase() => value
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
                _ => false,
            }
        };
        if !valid {
            continue;
        }
        last = Some(value);
    }
    match last {
        Some(name) => YoutubeWsMode::from_name(&name).unwrap_or(YoutubeWsMode::Disabled),
        None => YoutubeWsMode::Disabled,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_names_survive_the_round_trip() {
        for mode in YoutubeWsMode::ALL {
            assert_eq!(YoutubeWsMode::from_name(mode.name()), Some(mode), "{mode:?}");
        }
        assert_eq!(YoutubeWsMode::from_name("WS-Fake"), Some(YoutubeWsMode::WsFake));
        assert_eq!(YoutubeWsMode::from_name("nope"), None);
    }

    #[test]
    fn the_default_and_the_order_match_upstream() {
        assert_eq!(YoutubeWsMode::DEFAULT, YoutubeWsMode::WsDisorder);
        assert_eq!(
            YoutubeWsMode::valid_names(),
            vec!["disabled", "ws-fake", "ws-disorder", "ws-disorder2"],
            "the order `service.bat` calls :youtube_ws_mode in"
        );
    }

    #[test]
    fn disabled_expands_to_nothing_and_enabled_to_the_upstream_text() {
        assert_eq!(YoutubeWsMode::Disabled.options(), None);
        assert_eq!(YoutubeWsMode::Disabled.profile(), None);

        let options = YoutubeWsMode::WsDisorder.options().unwrap();
        assert_eq!(
            options, OPTIONS_BASE,
            "the disorder modes change nothing global: {options}"
        );
        assert!(options.contains("--lua-init=@lua/wssize-retry.lua"));

        let fake_options = YoutubeWsMode::WsFake.options().unwrap();
        assert!(
            fake_options.starts_with(OPTIONS_BASE) && fake_options.ends_with(EXTRA_WS_FAKE),
            "the fake mode only adds its blob to the same base: {fake_options}"
        );

        let profile = YoutubeWsMode::WsDisorder.profile().unwrap();
        assert!(profile.contains("--name=GooglevideoWS"));
        assert!(profile.contains(ACTIONS_WS_DISORDER));
        assert!(
            profile.ends_with("--new"),
            "the expansion is a closed profile of its own"
        );
    }

    #[test]
    fn the_state_file_parses_like_the_upstream_findstr_loop() {
        assert_eq!(parse_state("mode=ws-fake\n"), YoutubeWsMode::WsFake);
        assert_eq!(parse_state("MODE=WS-DISORDER2\n"), YoutubeWsMode::WsDisorder2);
        // Last valid line wins, exactly as the loop over findstr output does.
        assert_eq!(parse_state("mode=ws-fake\nmode=disabled\n"), YoutubeWsMode::Disabled);
        // A present file whose value nothing recognizes lands on disabled —
        // upstream's `:youtube_ws_mode` leaves the first call (disabled) set
        // when no requested name ever matches.
        assert_eq!(parse_state("mode=foo\n"), YoutubeWsMode::Disabled);
        assert_eq!(parse_state("garbage\n"), YoutubeWsMode::Disabled);
        assert_eq!(parse_state("mode=\n"), YoutubeWsMode::Disabled);
    }
}
