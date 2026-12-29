use std::fs;

use crate::paths;

/// Runtime configuration assembled from CLI flags or a config file.
///
/// `interface` is Linux-only and is compiled out everywhere else: nftables and
/// iptables can bind rules to one output device, WinDivert cannot, so on Windows
/// the setting does not exist rather than existing and doing nothing.
#[derive(Debug)]
pub struct RunConfig {
    #[cfg(target_os = "linux")]
    pub interface: String,
    /// Make this machine a gateway for another device. Linux-only, like
    /// `interface`: the forwarding and masquerade rules only exist there.
    #[cfg(target_os = "linux")]
    pub router: bool,
    pub strategy: String,
    pub gamefilter_tcp: bool,
    pub gamefilter_udp: bool,
    pub backend: String,
    pub active_discord_fake: String,
    pub active_gamefilter_fake: String,
    pub dpi_desync_ttl: Option<u8>,
    pub dns_proxy: bool,
    pub dns_upstream: String,
    pub dns_scope: String,
}

impl Default for RunConfig {
    fn default() -> Self {
        Self {
            #[cfg(target_os = "linux")]
            interface: "any".to_string(),
            #[cfg(target_os = "linux")]
            router: false,
            strategy: String::new(),
            gamefilter_tcp: false,
            gamefilter_udp: false,
            backend: "nftables".to_string(),
            active_discord_fake: "quic_initial_steamcommunity_com.bin".to_string(),
            active_gamefilter_fake: "quic_initial_4pda_to.bin".to_string(),
            dpi_desync_ttl: None,
            dns_proxy: false,
            dns_upstream: "auto".to_string(),
            dns_scope: "lists".to_string(),
        }
    }
}

/// Parse a simple `key=value` env-style config file.
pub fn load_config(file: &str) -> Result<RunConfig, String> {
    let content = fs::read_to_string(file).map_err(|e| format!("Cannot read config '{}': {}", file, e))?;

    let mut cfg = RunConfig::default();

    for line in content.lines() {
        let line = line.trim();
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        match key {
            #[cfg(target_os = "linux")]
            "interface" => cfg.interface = value.trim().to_string(),
            #[cfg(target_os = "linux")]
            "router" if value == "true" => cfg.router = true,
            "strategy" => cfg.strategy = value.trim().to_string(),
            "gamefiltertcp" if value == "true" => cfg.gamefilter_tcp = true,
            "gamefilterudp" if value == "true" => cfg.gamefilter_udp = true,
            "backend" => cfg.backend = value.trim().to_string(),
            "active_discord_fake" => cfg.active_discord_fake = value.trim().to_string(),
            "active_gamefilter_fake" => cfg.active_gamefilter_fake = value.trim().to_string(),
            "dpi_desync_ttl" => cfg.dpi_desync_ttl = value.trim().parse::<u8>().ok(),
            "dns_proxy" if value == "true" => cfg.dns_proxy = true,
            "dns_upstream" => cfg.dns_upstream = value.trim().to_string(),
            "dns_scope" => cfg.dns_scope = value.trim().to_string(),
            _ => {}
        }
    }

    Ok(cfg)
}

/// The keys a config file is expected to hold, in write order.
///
/// A function rather than a const because the interface key only exists on Linux.
fn default_config_lines() -> Vec<&'static str> {
    #[cfg(target_os = "linux")]
    let mut lines = vec!["interface=any", "router=false"];
    #[cfg(not(target_os = "linux"))]
    let mut lines: Vec<&'static str> = Vec::new();

    lines.extend([
        "strategy=",
        "gamefiltertcp=false",
        "gamefilterudp=false",
        "backend=nftables",
        "active_discord_fake=quic_initial_steamcommunity_com.bin",
        "active_gamefilter_fake=quic_initial_4pda_to.bin",
        "dpi_desync_ttl=",
        "dns_proxy=false",
        "dns_upstream=auto",
        "dns_scope=lists",
    ]);
    lines
}

pub fn config_path() -> std::path::PathBuf {
    paths::config_path()
}

pub fn save_config(cfg: &RunConfig) -> Result<(), String> {
    save_config_to(&config_path(), cfg)
}

/// Write the configuration to `path`.
///
/// The CLI accepts `--config FILE` for both reading and writing, while the TUI
/// always uses [`config_path`]. Keeping the body here means the two entry points
/// cannot drift apart.
pub fn save_config_to(path: &std::path::Path, cfg: &RunConfig) -> Result<(), String> {
    if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Cannot create config directory '{}': {}", parent.display(), e))?;
    }
    let ttl = cfg.dpi_desync_ttl.map(|v| v.to_string()).unwrap_or_default();
    let mut content = String::new();
    #[cfg(target_os = "linux")]
    content.push_str(&format!("interface={}\nrouter={}\n", cfg.interface, cfg.router));
    content.push_str(&format!(
        "strategy={}\ngamefiltertcp={}\ngamefilterudp={}\nbackend={}\nactive_discord_fake={}\nactive_gamefilter_fake={}\ndpi_desync_ttl={}\ndns_proxy={}\ndns_upstream={}\ndns_scope={}\n",
        cfg.strategy, cfg.gamefilter_tcp, cfg.gamefilter_udp, cfg.backend, cfg.active_discord_fake,
        cfg.active_gamefilter_fake, ttl, cfg.dns_proxy, cfg.dns_upstream, cfg.dns_scope,
    ));
    fs::write(path, &content).map_err(|e| format!("Cannot write config '{}': {}", path.display(), e))?;
    Ok(())
}

/// Load the fixed DPI TTL value, if any.
pub fn load_ttl() -> Option<u8> {
    load_config(&config_path().to_string_lossy())
        .ok()
        .and_then(|cfg| cfg.dpi_desync_ttl)
}

/// Persist the fixed DPI TTL value (None = off / autottl).
pub fn save_ttl(ttl: Option<u8>) -> Result<(), String> {
    let path = config_path();
    let mut cfg = load_config(&path.to_string_lossy()).unwrap_or_default();
    cfg.dpi_desync_ttl = ttl;
    save_config(&cfg)
}

/// Persist ZapretDoH DNS proxy settings.
pub fn save_dns_proxy(enabled: bool, upstream: &str, scope: &str) -> Result<(), String> {
    let path = config_path();
    let mut cfg = load_config(&path.to_string_lossy()).unwrap_or_default();
    cfg.dns_proxy = enabled;
    cfg.dns_upstream = upstream.to_string();
    cfg.dns_scope = scope.to_string();
    save_config(&cfg)
}

/// Persist whether router mode is on.
#[cfg(target_os = "linux")]
pub fn save_router(router: bool) -> Result<(), String> {
    let path = config_path();
    let mut cfg = load_config(&path.to_string_lossy()).unwrap_or_default();
    cfg.router = router;
    save_config(&cfg)
}

/// Persist what the TUI has the user choosing: the run parameters.
pub fn save_tui_state(
    #[cfg(target_os = "linux")] interface: &str,
    strategy: &str,
    tcp: bool,
    udp: bool,
    backend: &str,
) -> Result<(), String> {
    let path = config_path();
    let mut cfg = load_config(&path.to_string_lossy()).unwrap_or_default();
    #[cfg(target_os = "linux")]
    {
        cfg.interface = interface.to_string();
    }
    cfg.strategy = strategy.to_string();
    cfg.gamefilter_tcp = tcp;
    cfg.gamefilter_udp = udp;
    cfg.backend = backend.to_string();
    save_config(&cfg)
}

pub fn ensure_default_config() -> Result<(), String> {
    let path = config_path();
    if path.exists() {
        return validate_config();
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Cannot create config directory: {}", e))?;
    }
    save_config(&RunConfig::default())?;
    validate_config()
}

fn validate_config() -> Result<(), String> {
    let path = config_path();
    let mut content =
        fs::read_to_string(&path).map_err(|e| format!("Cannot read config '{}': {}", path.display(), e))?;

    let existing_keys: Vec<&str> = content
        .lines()
        .filter_map(|line| line.trim().split_once('=').map(|(k, _)| k.trim()))
        .collect();

    let mut missing = Vec::new();
    for default_line in default_config_lines() {
        let Some((key, _)) = default_line.split_once('=') else {
            continue;
        };
        if !existing_keys.contains(&key.trim()) {
            missing.push(default_line);
        }
    }

    let mut updated = false;
    if !missing.is_empty() {
        if !content.ends_with('\n') {
            content.push('\n');
        }
        for line in &missing {
            content.push_str(line);
            content.push('\n');
        }
        updated = true;
    }

    let defaults = [
        ("active_discord_fake=", "quic_initial_steamcommunity_com.bin"),
        ("active_gamefilter_fake=", "quic_initial_4pda_to.bin"),
    ];

    for (key, default_val) in &defaults {
        let needs_fix = content
            .lines()
            .any(|line| line.trim().strip_prefix(*key).is_some_and(|val| val.trim().is_empty()));
        if needs_fix {
            content = content.replace(*key, &format!("{}{}", key, default_val));
            updated = true;
        }
    }

    // Migrate configs written before the GameFilter default fake filename was
    // corrected (dot in "quic_initial_4pda.to.bin" -> underscore on disk).
    let legacy_gamefilter_fake = "active_gamefilter_fake=quic_initial_4pda.to.bin";
    if content.contains(legacy_gamefilter_fake) {
        content = content.replace(
            legacy_gamefilter_fake,
            "active_gamefilter_fake=quic_initial_4pda_to.bin",
        );
        updated = true;
    }

    if updated {
        fs::write(&path, &content).map_err(|e| format!("Cannot write config '{}': {}", path.display(), e))?;
    }

    Ok(())
}

pub fn load_active_fakes() -> (String, String) {
    let cfg = load_config(&config_path().to_string_lossy()).unwrap_or_default();
    (cfg.active_discord_fake, cfg.active_gamefilter_fake)
}

pub fn save_active_fakes(discord: &str, game: &str) -> Result<(), String> {
    let path = config_path();
    let mut cfg = load_config(&path.to_string_lossy()).unwrap_or_default();
    cfg.active_discord_fake = discord.to_string();
    cfg.active_gamefilter_fake = game.to_string();
    save_config(&cfg)
}
