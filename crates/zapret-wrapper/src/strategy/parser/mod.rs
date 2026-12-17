//! Reading a strategy `.bat` file.
//!
//! Two generations of strategy files exist and they are not compatible:
//!
//! - v1 drives `winws.exe` / `nfqws` and has a head like `--wf-tcp=… --wf-udp=…`,
//!   with every filter group starting on a `--filter-` option.
//! - v2 drives `winws2.exe` / `nfqws2`, has a head like `--wf-tcp-out=…
//!   --wf-udp-out=…`, and opens each group with whatever the group does —
//!   `--template=`, `--lua-desync=`, `--filter-` — so a group boundary is a
//!   `--new` token, never a prefix.
//!
//! The shape of the parsing is the point of the module: everything the two
//! formats have in common — reading, normalising, detecting which format this
//! is — happens here, then one `match` hands the normalised text to `v1::parse`
//! or `v2::parse`. The two generation modules never see the other's format and
//! the common code contains no `if generation` at all. A new format difference
//! gets fixed in its generation's file, not by adding a branch here.

mod v1;
mod v2;

use regex::Regex;
use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use zapret_gen::Generation;

static RE_LINE_CONTINUATION: OnceLock<Regex> = OnceLock::new();
static RE_QUOTED_VALUE: OnceLock<Regex> = OnceLock::new();
static RE_SET_VAR: OnceLock<Regex> = OnceLock::new();
static RE_PERCENT_VAR: OnceLock<Regex> = OnceLock::new();

/// Parsed output from a strategy `.bat` script.
#[derive(Debug, Default)]
pub struct ParsedStrategy {
    /// TCP ports extracted from `--wf-tcp=<ports>` (v1) or `--wf-tcp-out=` (v2).
    pub tcp_ports: String,
    /// UDP ports extracted from `--wf-udp=<ports>` (v1) or `--wf-udp-out=` (v2).
    pub udp_ports: String,
    /// Per-group nfqws/winws argument strings, in file order, each usually
    /// closed by a `--new` token.
    pub nfqws_params: Vec<String>,
    /// Which daemon generation this command line is written for. Decided by
    /// the strategy file itself; the daemon that gets started has to match.
    pub generation: Generation,
}

/// The three things a generation parser has to agree on, whatever its format.
/// `v1::parse` and `v2::parse` fill one of these and the dispatcher wraps it
/// with the `generation` it already chose.
pub(super) struct ParsedParts {
    pub(super) tcp_ports: String,
    pub(super) udp_ports: String,
    pub(super) nfqws_params: Vec<String>,
}

/// Which game-filter protocols the user turned on.
///
/// TCP and UDP are independent switches, so the parser has to be able to strip
/// only the placeholder that is off. Keeping the whole port range here would
/// silently turn UDP on when only TCP was requested.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameFilterPorts {
    pub tcp: bool,
    pub udp: bool,
}

/// The image names a v2 launch line carries.
///
/// The deciding mark of a v2 file. A v1 script may mention `nfqws2` in a
/// comment, but the only file that starts a `nfqws2`/`winws2` daemon is a v2
/// script, so the marker is checked on the launch line only. The single owner
/// of the mark; a generation module must not re-check it.
const V2_IMAGE_MARKERS: &[&str] = &["winws2.exe", "nfqws2"];

/// The v2 directional firewall head, used as the fallback for files that call
/// the daemon through a variable and name no image at all. v1 spells these
/// flags without `-out`, so seeing one is unambiguous.
const V2_HEAD_MARKERS: &[&str] = &["--wf-tcp-out=", "--wf-udp-out="];

/// The generation a normalized strategy file is written for.
fn detect_generation(content: &str) -> Generation {
    let is_v2_line = |line: &str| {
        let lower = line.to_lowercase();
        let trimmed = lower.trim_start();
        trimmed.starts_with("start") && V2_IMAGE_MARKERS.iter().any(|marker| trimmed.contains(marker))
            || V2_HEAD_MARKERS.iter().any(|marker| lower.contains(marker))
    };
    if content.lines().any(is_v2_line) {
        Generation::V2
    } else {
        Generation::V1
    }
}

/// Expand one game-filter placeholder, or remove it together with the comma
/// that joins it to the surrounding port list.
fn expand_game_filter(content: String, placeholder: &str, enabled: bool) -> String {
    if enabled {
        return content.replace(placeholder, "1024-65535");
    }
    let mut content = content;
    for pattern in [format!(",{}", placeholder), format!("{},", placeholder)] {
        content = content.replace(&pattern, "");
    }
    content.replace(placeholder, "")
}

/// Collect simple batch `set` assignments (`set NAME=value`, `set "NAME=value"`).
fn collect_bat_vars(content: &str) -> std::collections::HashMap<String, String> {
    let re = RE_SET_VAR.get_or_init(|| {
        Regex::new(r#"(?mi)^\s*@?set\s+(?:"([A-Za-z_][A-Za-z0-9_]*)\s*=\s*([^"]*)"|([A-Za-z_][A-Za-z0-9_]*)\s*=\s*([^\r\n]*))\s*$"#).unwrap()
    });
    let mut vars = std::collections::HashMap::new();
    for caps in re.captures_iter(content) {
        let (name, value) = if let Some(n) = caps.get(1) {
            (
                n.as_str().to_string(),
                caps.get(2).map(|m| m.as_str()).unwrap_or("").to_string(),
            )
        } else {
            (
                caps.get(3).map(|m| m.as_str()).unwrap_or("").to_string(),
                caps.get(4).map(|m| m.as_str()).unwrap_or("").trim().to_string(),
            )
        };
        if !name.is_empty() {
            vars.insert(name.to_ascii_lowercase(), value);
        }
    }
    // Fallback: line-based scan for uncommon formatting.
    for line in content.lines() {
        let t = line.trim().trim_start_matches('@');
        let tl = t.to_ascii_lowercase();
        if !tl.starts_with("set ") {
            continue;
        }
        let rest = t[4..].trim();
        let rest = rest.strip_prefix('"').unwrap_or(rest);
        if let Some(eq) = rest.find('=') {
            let name = rest[..eq].trim().trim_matches('"');
            let mut value = rest[eq + 1..].trim().to_string();
            if value.ends_with('"') && !value.starts_with('"') {
                value.pop();
            }
            if !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                vars.entry(name.to_ascii_lowercase()).or_insert(value);
            }
        }
    }
    vars
}

/// Expand `%NAME%` placeholders using collected batch vars and built-in paths.
/// Unknown vars are left as-is (but built-ins/game-filter are handled separately).
fn expand_percent_vars(content: String, vars: &std::collections::HashMap<String, String>) -> String {
    let re = RE_PERCENT_VAR.get_or_init(|| Regex::new(r"%([A-Za-z_][A-Za-z0-9_]*)%").unwrap());
    // A few passes to resolve simple chained vars.
    let mut out = content;
    for _ in 0..5 {
        let mut changed = false;
        let next = re
            .replace_all(&out, |caps: &regex::Captures| {
                let name = caps[1].to_ascii_lowercase();
                match name.as_str() {
                    "bin" => {
                        changed = true;
                        "bin/".to_string()
                    }
                    "lists" => {
                        changed = true;
                        "lists/".to_string()
                    }
                    "lua" => {
                        changed = true;
                        "lua/".to_string()
                    }
                    "gamefilter" | "gamefiltertcp" | "gamefilterudp" => caps[0].to_string(),
                    _ => {
                        if let Some(v) = vars.get(&name) {
                            changed = true;
                            v.clone()
                        } else {
                            caps[0].to_string()
                        }
                    }
                }
            })
            .to_string();
        out = next;
        if !changed {
            break;
        }
    }
    out
}

fn resolve_youtube_ws_vars(source_label: &str) -> std::collections::HashMap<String, String> {
    let mut out = std::collections::HashMap::new();
    let Some(dir) = Path::new(source_label).parent() else {
        return out;
    };
    // service.bat stores mode in utils/youtube_ws.enabled; default is ws-disorder.
    let mode_path = dir.join("utils").join("youtube_ws.enabled");
    let mut mode = "ws-disorder".to_string();
    if let Ok(text) = fs::read_to_string(&mode_path) {
        for line in text.lines() {
            let line = line.trim();
            if let Some(v) = line.strip_prefix("mode=") {
                let v = v.trim();
                if !v.is_empty() {
                    mode = v.to_string();
                }
            }
        }
    }
    let (actions, extra) = match mode.as_str() {
        "disabled" => {
            out.insert("youtubewsoptions".into(), String::new());
            out.insert("youtubewsprofile".into(), String::new());
            return out;
        }
        "ws-fake" => (
            "--lua-desync=fake:blob=gz:tcp_seq=-10000:tcp_ack=-66000:ip_id=zero:repeats=5 --lua-desync=multidisorder:pos=1,midsld:ip_id=zero".to_string(),
            Some("--blob=gz:0x00000000".to_string()),
        ),
        "ws-disorder2" => (
            "--lua-desync=multidisorder:pos=1,sld+2,midsld+2,endhost-3:ip_id=zero".to_string(),
            None,
        ),
        _ => (
            "--lua-desync=multidisorder:pos=1,midsld-1:ip_id=zero".to_string(),
            None,
        ),
    };
    let mut options = String::new();
    // winws2 on Windows uses --wf-tcp-empty; nfqws2 (Linux) does not support it.
    if cfg!(target_os = "windows") {
        options.push_str("--wf-tcp-empty=1 ");
    }
    options
        .push_str("--ipcache-hostname=1 --lua-init=@../lua/wssize-compensate.lua --lua-init=@../lua/wssize-retry.lua");
    if let Some(extra) = extra {
        options.push(' ');
        options.push_str(&extra);
    }
    let profile = format!(
        "--name=GooglevideoWS --filter-tcp=443 --hostlist-domains=googlevideo.com --payload=all --in-range=-s1 --lua-desync=wssize_first_retry --lua-desync=wssize_compensate --in-range=x --lua-desync=wssize:wsize=1:scale=1 --payload=tls_client_hello {} --new",
        actions
    );
    out.insert("youtubewsoptions".into(), options);
    out.insert("youtubewsprofile".into(), profile);
    out
}

/// Pull the one TCP and one UDP port list out of the firewall head.
///
/// Each generation parser passes its own head regexes and flag names; the
/// single-or-nothing rule and the wording of the failures are the same for
/// both, so they live here. `unwrap`s below are guarded by the counts.
fn extract_ports(
    content: &str,
    tcp_re: &Regex,
    tcp_flag: &str,
    udp_re: &Regex,
    udp_flag: &str,
    source_label: &str,
) -> Result<(String, String), String> {
    if tcp_re.find(content).is_none() || udp_re.find(content).is_none() {
        return Err(format!("{} or {} not found in '{}'", tcp_flag, udp_flag, source_label));
    }
    for (re, flag) in [(tcp_re, tcp_flag), (udp_re, udp_flag)] {
        if re.find_iter(content).count() > 1 {
            return Err(format!("Multiple {} entries found in '{}'", flag, source_label));
        }
    }
    let tcp_ports = tcp_re.captures(content).unwrap()[1].to_string();
    let udp_ports = udp_re.captures(content).unwrap()[1].to_string();
    Ok((tcp_ports, udp_ports))
}

/// Parse a normalized strategy file body.
///
/// `source_label` is only there to name the file in error messages.
fn parse_bat_content(
    raw: &str,
    game_filter: Option<&GameFilterPorts>,
    source_label: &str,
) -> Result<ParsedStrategy, String> {
    let mut content = raw.replace('\r', "");

    // Batch line continuation: "^" escapes the newline. Join continued lines so
    // both multiline `set` values and multiline command args are preserved.
    let re_continuation = RE_LINE_CONTINUATION.get_or_init(|| Regex::new(r"\^\s*\n").unwrap());
    content = re_continuation.replace_all(&content, " ").to_string();

    // Collect simple batch variables (e.g. set "YoutubeWSOptions=...") so
    // strategy templates that factor common options via %VARS% keep them.
    let mut vars = collect_bat_vars(&content);
    // v2 general strategies reference YoutubeWS* vars that are defined by
    // service.bat (Windows) based on utils/youtube_ws.enabled. Resolve them
    // from the strategy directory so Linux runs keep those profile options.
    if content.contains("%YoutubeWSOptions%") || content.contains("%YoutubeWSProfile%") {
        for (k, v) in resolve_youtube_ws_vars(source_label) {
            vars.entry(k).or_insert(v);
        }
    }
    content = expand_percent_vars(content, &vars);
    // Normalize Windows-style relative lua paths from service.bat values.
    content = content.replace("@\"..\\lua\\", "@lua/");
    content = content.replace("@..\\lua\\", "@lua/");
    content = content.replace("@\"../lua/", "@lua/");
    content = content.replace("@../lua/", "@lua/");
    // Safety net: split accidentally merged --lua-init tokens.
    content = content.replace(" --lua-init=@", "\n--lua-init=@");

    // Replace static path placeholders. `%LUA%` is v2 only; expanding it
    // unconditionally is harmless for a v1 file, which never mentions it.
    content = content.replace("%BIN%", "bin/");
    content = content.replace("%LISTS%", "lists/");
    content = content.replace("%LUA%", "lua/");

    // Drop the double quotes the scripts put around simple path and hostlist
    // values. They only exist to survive `cmd`'s parser and the daemon value is
    // unquoted, so we build the argv without them. Only a quoted segment with
    // no whitespace inside is stripped: a real quote around a value that holds
    // spaces (a v2 group name, say) must stay so `split_args` keeps it together.
    let re_quoted = RE_QUOTED_VALUE.get_or_init(|| Regex::new("\"([^\"\\s]*)\"").unwrap());
    content = re_quoted.replace_all(&content, "$1").to_string();

    // Resolve (or strip) game-filter port placeholders. TCP and UDP are
    // separate switches, so one being on must not fill in the other.
    let (tcp, udp) = game_filter.map(|gf| (gf.tcp, gf.udp)).unwrap_or((false, false));
    content = expand_game_filter(content, "%GameFilter%", tcp || udp);
    content = expand_game_filter(content, "%GameFilterTCP%", tcp);
    content = expand_game_filter(content, "%GameFilterUDP%", udp);

    let generation = detect_generation(&content);
    let parts = match generation {
        Generation::V1 => v1::parse(&content, source_label)?,
        Generation::V2 => v2::parse(&content, source_label)?,
    };

    Ok(ParsedStrategy {
        tcp_ports: parts.tcp_ports,
        udp_ports: parts.udp_ports,
        nfqws_params: parts.nfqws_params,
        generation,
    })
}

/// Parse a Zapret strategy `.bat` file into its constituent parts.
///
/// # Errors
/// Returns an error string when:
/// - The file does not exist.
/// - The version-specific `--wf-*` port flags are missing or appear more than once.
/// - The file contains no daemon command line.
pub fn parse_bat_file(file_path: &str, game_filter: Option<&GameFilterPorts>) -> Result<ParsedStrategy, String> {
    if !Path::new(file_path).exists() {
        return Err(format!("Strategy file not found: {}", file_path));
    }

    let raw = fs::read_to_string(file_path).map_err(|e| e.to_string())?;
    parse_bat_content(&raw, game_filter, file_path)
}

#[cfg(test)]
mod tests {
    use super::parse_bat_content;

    #[test]
    fn real_cache_strategy_has_no_unresolved_placeholders() {
        let p = "/var/cache/zapret/zapret-discord-youtube-linux/general (ALT2).bat";
        if !std::path::Path::new(p).exists() {
            return;
        }
        let raw = std::fs::read_to_string(p).unwrap();
        let parsed = parse_bat_content(&raw, None, p).unwrap();
        let all = parsed.nfqws_params.join(" ");
        assert!(!all.contains("%YoutubeWSOptions%"), "{}", all);
        assert!(!all.contains("%YoutubeWSProfile%"), "{}", all);
        assert!(all.contains("--name=GooglevideoWS"), "{}", all);
        assert!(all.contains("--lua-init=@lua/wssize-compensate.lua"), "{}", all);
        assert!(
            all.contains("--lua-desync=multidisorder:pos=1,midsld-1:ip_id=zero"),
            "{}",
            all
        );
        // wf-tcp-empty is winws2-only; on linux must be absent
        if cfg!(not(target_os = "windows")) {
            assert!(!all.contains("--wf-tcp-empty"), "{}", all);
        }
    }

    #[test]
    fn expands_bat_set_vars_in_v2_command() {
        let raw = r#"
@set "YoutubeWSOptions=--dpi-desync=fake --dpi-desync-repeats=6"
set "YoutubeWSProfile=--hostlist=lists/youtube.txt --hostlist=lists/youtube-user.txt"
start "" winws2.exe --wf-tcp-out=80,443 --wf-udp-out=443 ^
--lua-init=@lua/blobs.lua --new ^
%YoutubeWSOptions% ^
--new ^
%YoutubeWSProfile% ^
--filter-tcp=443 --lua-desync=fake
"#;
        let p = parse_bat_content(raw, None, "test.bat").unwrap();
        let all = p.nfqws_params.join(" ");
        assert!(!all.contains("%YoutubeWSOptions%"), "{all}");
        assert!(!all.contains("%YoutubeWSProfile%"), "{all}");
        assert!(all.contains("--dpi-desync=fake --dpi-desync-repeats=6"), "{all}");
        assert!(all.contains("--hostlist=lists/youtube.txt"), "{all}");
    }
}
