//! Built-in Solver profiles (YouTube, Discord, Games, Social, Custom) and
//! hostlist membership checks. See `SolverProfiles.md`.

use std::collections::HashSet;
use std::fs;

use super::types::{SolverPresetKind, SolverTarget};

/// Concrete execution profile assembled for a Solver run.
#[derive(Debug, Clone)]
pub struct SolverProfile {
    pub kind: SolverPresetKind,
    pub name: String,
    pub targets: Vec<SolverTarget>,
    pub try_youtube_ws: bool,
    pub try_discord_voice: bool,
    pub try_gamefilter_tcp: bool,
    pub try_gamefilter_udp: bool,
}

/// Parse user-supplied custom domains from a comma/space/newline-separated string,
/// stripping URL schemes, paths, ports, and duplicates.
pub fn parse_custom_domains(raw: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for token in raw.split(|c: char| c == ',' || c == ';' || c.is_whitespace()) {
        if let Some(domain) = normalize_domain(token) {
            if seen.insert(domain.clone()) {
                out.push(domain);
            }
        }
    }
    out
}

/// Normalize a single user input like `https://Example.COM/watch?v=1` -> `example.com`.
pub fn normalize_domain(raw: &str) -> Option<String> {
    let mut s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    for prefix in ["https://", "http://"] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.to_string();
        }
    }
    if let Some((host, _)) = s.split_once('/') {
        s = host.to_string();
    }
    if let Some((host, _)) = s.split_once('?') {
        s = host.to_string();
    }
    if let Some((host, _)) = s.split_once(':') {
        s = host.to_string();
    }
    let s = s.trim_matches('.');
    if s.is_empty() || !s.contains('.') || s.contains(char::is_whitespace) {
        return None;
    }
    Some(s.to_string())
}

/// Build the full [`SolverProfile`] for a preset + optional custom domains.
pub fn build_profile(kind: SolverPresetKind, custom_domains: &[String]) -> SolverProfile {
    match kind {
        SolverPresetKind::YouTube => SolverProfile {
            kind,
            name: kind.display_name(),
            targets: vec![
                SolverTarget::web("youtube.com").with_quic(),
                SolverTarget::web("youtubei.googleapis.com"),
                SolverTarget::web("i.ytimg.com"),
                SolverTarget::media("googlevideo.com"),
            ],
            try_youtube_ws: true,
            try_discord_voice: false,
            try_gamefilter_tcp: false,
            try_gamefilter_udp: false,
        },
        SolverPresetKind::Discord => SolverProfile {
            kind,
            name: kind.display_name(),
            targets: vec![
                SolverTarget::web("discord.com").with_quic(),
                SolverTarget::web("gateway.discord.gg"),
                SolverTarget::web("cdn.discordapp.com"),
                SolverTarget::web("discord.media"),
                SolverTarget::web("updates.discord.com"),
                // Voice / WebRTC UDP reachability (STUN over UDP)
                SolverTarget::voice_udp("stun.l.google.com", 19302),
                SolverTarget::voice_udp("stun.cloudflare.com", 3478),
            ],
            try_youtube_ws: false,
            try_discord_voice: true,
            try_gamefilter_tcp: false,
            try_gamefilter_udp: true,
        },
        SolverPresetKind::Games => SolverProfile {
            kind,
            name: kind.display_name(),
            targets: vec![
                SolverTarget::web("store.steampowered.com"),
                SolverTarget::web("steamcommunity.com"),
                SolverTarget::web("cloudflare.com").with_quic(),
                SolverTarget::voice_udp("stun.cloudflare.com", 3478),
            ],
            try_youtube_ws: false,
            try_discord_voice: false,
            try_gamefilter_tcp: true,
            try_gamefilter_udp: true,
        },
        SolverPresetKind::Social => SolverProfile {
            kind,
            name: kind.display_name(),
            targets: vec![
                SolverTarget::web("t.me").with_http(),
                SolverTarget::web("telegram.org"),
                SolverTarget::web("x.com"),
                SolverTarget::web("reddit.com"),
                SolverTarget::web("instagram.com"),
                SolverTarget::web("whatsapp.com"),
            ],
            try_youtube_ws: false,
            try_discord_voice: false,
            try_gamefilter_tcp: false,
            try_gamefilter_udp: false,
        },
        SolverPresetKind::Custom => {
            let targets = custom_domains
                .iter()
                .filter_map(|d| normalize_domain(d))
                .map(|domain| {
                    // Media/CDN-like custom domains get the 16KB stream check automatically.
                    let looks_media = domain.contains("video")
                        || domain.contains("cdn")
                        || domain.contains("media")
                        || domain.contains("stream");
                    if looks_media {
                        SolverTarget::media(domain).with_http()
                    } else {
                        SolverTarget::web(domain).with_http().with_quic()
                    }
                })
                .collect();
            SolverProfile {
                kind,
                name: kind.display_name(),
                targets,
                try_youtube_ws: false,
                try_discord_voice: false,
                try_gamefilter_tcp: false,
                try_gamefilter_udp: false,
            }
        }
    }
}

/// Load all active hostlist domains from `lists/` (`list-general.txt`,
/// `list-general-user.txt`, `list-google.txt`).
pub fn load_active_hostlist_domains() -> HashSet<String> {
    let dir = crate::paths::lists_dir();
    let mut set = HashSet::new();
    for file in ["list-general.txt", "list-general-user.txt", "list-google.txt"] {
        let path = dir.join(file);
        if let Ok(content) = fs::read_to_string(&path) {
            for line in content.lines() {
                let trimmed = line.trim().to_ascii_lowercase();
                if !trimmed.is_empty() && !trimmed.starts_with('#') {
                    set.insert(trimmed);
                }
            }
        }
    }
    set
}

/// True if `domain` or any of its parent suffixes (e.g. `example.com` for
/// `sub.example.com`) appears in `hostlist`.
pub fn is_covered_by_hostlist(domain: &str, hostlist: &HashSet<String>) -> bool {
    if hostlist.is_empty() {
        // When strategies/lists are not installed yet, don't falsely flag D1.
        return true;
    }
    let lower = domain.trim().to_ascii_lowercase();
    if hostlist.contains(&lower) {
        return true;
    }
    let mut rest = lower.as_str();
    while let Some((_, suffix)) = rest.split_once('.') {
        if hostlist.contains(suffix) {
            return true;
        }
        rest = suffix;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_and_dedups_custom_domains() {
        let parsed = parse_custom_domains("https://Example.com/foo, bar.org; https://example.com:443/baz  invalid");
        assert_eq!(parsed, vec!["example.com", "bar.org"]);
    }

    #[test]
    fn hostlist_matches_parent_domain() {
        let mut set = HashSet::new();
        set.insert("discord.com".to_string());
        assert!(is_covered_by_hostlist("discord.com", &set));
        assert!(is_covered_by_hostlist("cdn.discord.com", &set));
        assert!(!is_covered_by_hostlist("notdiscord.com", &set));
    }
}
