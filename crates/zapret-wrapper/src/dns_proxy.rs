//! ZapretDoH: built-in local DNS-over-HTTPS (RFC 8484) proxy and upstream
//! benchmarker.
//!
//! Runs *only* while zapret is active and cleans up completely on stop:
//! - On Linux: listens on `127.0.0.1:15353` (UDP + TCP) and installs an isolated
//!   NAT redirect (`nftables` table `ip zapret_dns` or `iptables -t nat` chain
//!   `zapret_dns`) for outgoing non-loopback port 53 -> local proxy port.
//!   Never touches `/etc/resolv.conf` or NetworkManager.
//! - On Windows: listens on `127.0.0.1:53` (UDP + TCP), saves active adapter DNS
//!   servers, points them at `127.0.0.1`, and restores them on stop.
//!
//! Every DoH upstream is addressed by literal IP (`1.1.1.1`, `8.8.8.8`,
//! `9.9.9.9`, `94.140.14.14`, `194.242.2.2`), so the proxy itself never makes a
//! port-53 DNS lookup and cannot trigger a redirect loop.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const DOH_TIMEOUT: Duration = Duration::from_secs(3);
const PASSTHROUGH_TIMEOUT: Duration = Duration::from_secs(2);
const CACHE_TTL: Duration = Duration::from_secs(60);
const CACHE_MAX_ENTRIES: usize = 512;

/// fwmark shared with nfqws so passthrough DNS packets skip our NAT redirect rule.
#[cfg(target_os = "linux")]
const ZAPRET_FWMARK: u32 = 0x4000_0000;

type DnsCacheKey = (Vec<u8>, u16);
type DnsCacheEntry = (Vec<u8>, Instant);
type DnsCache = Mutex<HashMap<DnsCacheKey, DnsCacheEntry>>;

#[cfg(target_os = "linux")]
const PREFERRED_PORT: u16 = 15353;
#[cfg(not(target_os = "linux"))]
const PREFERRED_PORT: u16 = 53;

#[cfg(target_os = "linux")]
const NFT_DNS_TABLE: &str = "zapret_dns";
#[cfg(target_os = "linux")]
const IPT_DNS_CHAIN: &str = "zapret_dns";

/// Which DNS queries ZapretDoH sends through encrypted DoH.
///
/// - `Lists` (default, safest): Split-DNS — only domains covered by zapret's
///   hostlists (`list-general.txt`, `list-general-user.txt`, `list-google.txt`)
///   go through DoH; everything else (LAN, corporate VPN, local CDNs) passes
///   straight through to the system's original upstream DNS.
/// - `All`: every intercepted port-53 DNS query goes through DoH.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DnsScope {
    #[default]
    Lists,
    All,
}

impl DnsScope {
    pub const ALL: [Self; 2] = [Self::Lists, Self::All];

    pub fn keyword(self) -> &'static str {
        match self {
            Self::Lists => "lists",
            Self::All => "all",
        }
    }

    pub fn from_keyword(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "lists" | "split" | "hostlist" => Some(Self::Lists),
            "all" | "global" => Some(Self::All),
            _ => None,
        }
    }

    pub fn valid_names() -> Vec<&'static str> {
        Self::ALL.iter().map(|s| s.keyword()).collect()
    }

    pub fn display_name(self) -> String {
        let key = match self {
            Self::Lists => "dns_scope_lists",
            Self::All => "dns_scope_all",
        };
        rust_i18n::t!(key).into_owned()
    }
}

/// Selectable DoH upstream providers for ZapretDoH.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DnsUpstream {
    Auto,
    Cloudflare,
    Google,
    Quad9,
    AdGuard,
    Mullvad,
}

impl DnsUpstream {
    /// All selectable choices (in menu order).
    pub const ALL: [Self; 6] = [
        Self::Auto,
        Self::Cloudflare,
        Self::Google,
        Self::Quad9,
        Self::AdGuard,
        Self::Mullvad,
    ];

    /// Concrete DoH servers tested by Solver and used for failover.
    pub const CONCRETE: [Self; 5] = [
        Self::Cloudflare,
        Self::Google,
        Self::Quad9,
        Self::AdGuard,
        Self::Mullvad,
    ];

    pub fn keyword(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Cloudflare => "cloudflare",
            Self::Google => "google",
            Self::Quad9 => "quad9",
            Self::AdGuard => "adguard",
            Self::Mullvad => "mullvad",
        }
    }

    pub fn from_keyword(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "cloudflare" | "cf" | "1.1.1.1" => Some(Self::Cloudflare),
            "google" | "8.8.8.8" => Some(Self::Google),
            "quad9" | "9.9.9.9" => Some(Self::Quad9),
            "adguard" | "94.140.14.14" => Some(Self::AdGuard),
            "mullvad" | "194.242.2.2" => Some(Self::Mullvad),
            _ => None,
        }
    }

    pub fn valid_names() -> Vec<&'static str> {
        Self::ALL.iter().map(|u| u.keyword()).collect()
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Auto => "Auto (fastest)",
            Self::Cloudflare => "Cloudflare (1.1.1.1)",
            Self::Google => "Google (8.8.8.8)",
            Self::Quad9 => "Quad9 (9.9.9.9)",
            Self::AdGuard => "AdGuard (94.140.14.14)",
            Self::Mullvad => "Mullvad (194.242.2.2)",
        }
    }

    /// Literal-IP RFC 8484 DoH endpoint URL (zero DNS bootstrap).
    pub fn url(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::Cloudflare => Some("https://1.1.1.1/dns-query"),
            Self::Google => Some("https://8.8.8.8/dns-query"),
            Self::Quad9 => Some("https://9.9.9.9/dns-query"),
            Self::AdGuard => Some("https://94.140.14.14/dns-query"),
            Self::Mullvad => Some("https://194.242.2.2/dns-query"),
        }
    }
}

/// Result of testing one concrete DoH server against a target domain.
#[derive(Debug, Clone)]
pub struct DohBenchmark {
    pub upstream: DnsUpstream,
    pub ok: bool,
    pub latency_ms: u64,
    pub ips: Vec<IpAddr>,
    pub detail: String,
}

/// Test every concrete DoH server in [`DnsUpstream::CONCRETE`] concurrently
/// against `test_domain`, verifying that the server answers cleanly with
/// non-sinkhole public IP(s), and return results sorted fastest-first.
pub fn benchmark_upstreams(test_domain: &str) -> Vec<DohBenchmark> {
    let query = match build_a_query(test_domain) {
        Some(q) => q,
        None => return Vec::new(),
    };

    let mut results: Vec<DohBenchmark> = thread::scope(|scope| {
        let handles: Vec<_> = DnsUpstream::CONCRETE
            .iter()
            .copied()
            .map(|upstream| {
                let q = query.clone();
                scope.spawn(move || probe_one_upstream(upstream, &q))
            })
            .collect();
        handles.into_iter().filter_map(|h| h.join().ok()).collect()
    });

    results.sort_by(|a, b| match (a.ok, b.ok) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => a.latency_ms.cmp(&b.latency_ms),
    });
    results
}

/// Pick the fastest working DoH upstream for `test_domain`.
pub fn pick_best_upstream(test_domain: &str) -> Option<DohBenchmark> {
    benchmark_upstreams(test_domain).into_iter().find(|r| r.ok)
}

fn probe_one_upstream(upstream: DnsUpstream, query: &[u8]) -> DohBenchmark {
    let Some(url) = upstream.url() else {
        return DohBenchmark {
            upstream,
            ok: false,
            latency_ms: u64::MAX,
            ips: Vec::new(),
            detail: "no URL".to_string(),
        };
    };

    let agent = ureq::AgentBuilder::new()
        .timeout(DOH_TIMEOUT)
        .max_idle_connections(0)
        .build();
    let started = Instant::now();

    let resp = match agent
        .post(url)
        .set("Content-Type", "application/dns-message")
        .set("Accept", "application/dns-message")
        .send_bytes(query)
    {
        Ok(r) => r,
        Err(e) => {
            return DohBenchmark {
                upstream,
                ok: false,
                latency_ms: started.elapsed().as_millis() as u64,
                ips: Vec::new(),
                detail: e.to_string(),
            };
        }
    };

    let mut wire = Vec::with_capacity(512);
    if let Err(e) = resp.into_reader().take(4096).read_to_end(&mut wire) {
        return DohBenchmark {
            upstream,
            ok: false,
            latency_ms: started.elapsed().as_millis() as u64,
            ips: Vec::new(),
            detail: e.to_string(),
        };
    }

    let elapsed = started.elapsed().as_millis() as u64;
    let ips = parse_ips_from_wire(&wire).unwrap_or_default();
    let has_clean_ip = ips.iter().any(|ip| !is_private_or_sinkhole(*ip));

    if has_clean_ip {
        DohBenchmark {
            upstream,
            ok: true,
            latency_ms: elapsed,
            ips,
            detail: format!("{} ms", elapsed),
        }
    } else {
        DohBenchmark {
            upstream,
            ok: false,
            latency_ms: elapsed,
            ips,
            detail: "empty or sinkhole answer".to_string(),
        }
    }
}

// ---------------------------------------------------------------------------
// Running local DoH DNS proxy
// ---------------------------------------------------------------------------

/// Summary returned when ZapretDoH successfully starts.
#[derive(Debug, Clone)]
pub struct StartedProxy {
    pub listen_addr: SocketAddr,
    pub upstream: DnsUpstream,
    pub scope: DnsScope,
}

/// Shared runtime routing context passed to every UDP/TCP worker thread.
struct ProxyCtx {
    urls: Vec<&'static str>,
    scope: DnsScope,
    hostlist: HashSet<String>,
    passthrough_dns: Vec<IpAddr>,
    cache: DnsCache,
    agent: ureq::Agent,
}

struct ActiveProxy {
    stop_flag: Arc<AtomicBool>,
    udp_thread: Option<JoinHandle<()>>,
    tcp_thread: Option<JoinHandle<()>>,
    #[cfg(target_os = "linux")]
    backend: String,
    #[cfg(target_os = "windows")]
    saved_dns: Vec<(String, Vec<String>)>,
}

static PROXY: Mutex<Option<ActiveProxy>> = Mutex::new(None);

/// Whether ZapretDoH is currently active in this process.
pub fn is_active() -> bool {
    PROXY.lock().ok().is_some_and(|g| g.is_some())
}

/// Read the saved ZapretDoH configuration from `conf.env`.
pub fn configured() -> (bool, DnsUpstream, DnsScope) {
    let cfg = crate::config::load_config(&crate::paths::config_path().to_string_lossy()).unwrap_or_default();
    let upstream = DnsUpstream::from_keyword(&cfg.dns_upstream).unwrap_or(DnsUpstream::Auto);
    let scope = DnsScope::from_keyword(&cfg.dns_scope).unwrap_or_default();
    (cfg.dns_proxy, upstream, scope)
}

/// Start the local DoH DNS proxy and install transparent port-53 redirection.
pub fn start(
    requested_upstream: DnsUpstream,
    scope: DnsScope,
    #[cfg(target_os = "linux")] backend_name: &str,
    #[cfg(target_os = "linux")] router: bool,
) -> Result<StartedProxy, String> {
    stop();

    let resolved_upstream = match requested_upstream {
        DnsUpstream::Auto => pick_best_upstream("youtube.com")
            .or_else(|| pick_best_upstream("cloudflare.com"))
            .map(|b| b.upstream)
            .unwrap_or(DnsUpstream::Cloudflare),
        concrete => concrete,
    };

    // Bind UDP first (fall back to ephemeral port on Linux if preferred port is taken).
    let udp = UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], PREFERRED_PORT)))
        .or_else(|_| {
            #[cfg(target_os = "linux")]
            {
                UdpSocket::bind(SocketAddr::from(([127, 0, 0, 1], 0)))
            }
            #[cfg(not(target_os = "linux"))]
            {
                Err(std::io::Error::new(
                    std::io::ErrorKind::AddrInUse,
                    "port 53 is already in use on 127.0.0.1",
                ))
            }
        })
        .map_err(|e| format!("ZapretDoH UDP bind failed: {}", e))?;

    let listen_addr = udp
        .local_addr()
        .map_err(|e| format!("ZapretDoH local_addr failed: {}", e))?;
    let _ = udp.set_read_timeout(Some(Duration::from_millis(250)));

    // Best-effort TCP listener on the same port (handles large truncated DNS responses).
    let tcp = TcpListener::bind(listen_addr).ok();
    if let Some(ref listener) = tcp {
        let _ = listener.set_nonblocking(true);
    }

    // Build ordered failover list starting with the chosen upstream.
    let mut urls: Vec<&'static str> = Vec::with_capacity(DnsUpstream::CONCRETE.len());
    if let Some(primary) = resolved_upstream.url() {
        urls.push(primary);
    }
    for u in DnsUpstream::CONCRETE {
        if let Some(url) = u.url() {
            if !urls.contains(&url) {
                urls.push(url);
            }
        }
    }

    let hostlist = if scope == DnsScope::Lists {
        load_hostlist_domains()
    } else {
        HashSet::new()
    };

    let stop_flag = Arc::new(AtomicBool::new(false));

    // Install OS-level DNS redirect before starting traffic handling (if this fails, abort cleanly).
    #[cfg(target_os = "linux")]
    let passthrough_dns = {
        let servers = discover_linux_upstream_dns();
        install_linux_redirect(backend_name, listen_addr.port(), router)?;
        servers
    };
    #[cfg(target_os = "windows")]
    let (saved_dns, passthrough_dns) = {
        let saved = install_windows_dns()?;
        let servers: Vec<IpAddr> = saved
            .iter()
            .flat_map(|(_, list)| list.iter())
            .filter_map(|s| s.parse::<IpAddr>().ok())
            .filter(|ip| !ip.is_loopback())
            .collect();
        (saved, servers)
    };
    #[cfg(not(any(target_os = "linux", target_os = "windows")))]
    let passthrough_dns: Vec<IpAddr> = Vec::new();

    let ctx = Arc::new(ProxyCtx {
        urls,
        scope,
        hostlist,
        passthrough_dns,
        cache: Mutex::new(HashMap::new()),
        agent: ureq::AgentBuilder::new()
            .timeout(DOH_TIMEOUT)
            .max_idle_connections(8)
            .build(),
    });

    // UDP worker loop
    let udp_stop = Arc::clone(&stop_flag);
    let udp_ctx = Arc::clone(&ctx);
    let udp_thread = thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while !udp_stop.load(Ordering::Relaxed) {
            let Ok((len, peer)) = udp.recv_from(&mut buf) else {
                continue;
            };
            if len < 12 {
                continue;
            }
            let packet = buf[..len].to_vec();
            let Ok(reply_sock) = udp.try_clone() else {
                continue;
            };
            let ctx = Arc::clone(&udp_ctx);
            thread::spawn(move || {
                if let Some(resp) = route_dns_packet(&packet, &ctx) {
                    let _ = reply_sock.send_to(&resp, peer);
                }
            });
        }
    });

    // TCP worker loop (RFC 1035 2-byte length prefix)
    let tcp_thread = tcp.map(|listener| {
        let tcp_stop = Arc::clone(&stop_flag);
        let tcp_ctx = Arc::clone(&ctx);
        thread::spawn(move || {
            while !tcp_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let ctx = Arc::clone(&tcp_ctx);
                        thread::spawn(move || handle_tcp_dns(stream, &ctx));
                    }
                    Err(_) => thread::sleep(Duration::from_millis(40)),
                }
            }
        })
    });

    if let Ok(mut guard) = PROXY.lock() {
        *guard = Some(ActiveProxy {
            stop_flag,
            udp_thread: Some(udp_thread),
            tcp_thread,
            #[cfg(target_os = "linux")]
            backend: backend_name.to_string(),
            #[cfg(target_os = "windows")]
            saved_dns,
        });
    }

    Ok(StartedProxy {
        listen_addr,
        upstream: resolved_upstream,
        scope,
    })
}

/// Stop the running ZapretDoH proxy and remove any firewall/DNS redirection.
pub fn stop() {
    let active = PROXY.lock().ok().and_then(|mut g| g.take());
    let Some(mut proxy) = active else {
        // Still perform best-effort cleanup of stale Linux redirect rules if any exist.
        #[cfg(target_os = "linux")]
        clear_linux_redirect_all();
        return;
    };

    proxy.stop_flag.store(true, Ordering::SeqCst);

    #[cfg(target_os = "linux")]
    clear_linux_redirect(&proxy.backend);
    #[cfg(target_os = "windows")]
    restore_windows_dns(&proxy.saved_dns);

    if let Some(h) = proxy.udp_thread.take() {
        let _ = h.join();
    }
    if let Some(h) = proxy.tcp_thread.take() {
        let _ = h.join();
    }
}

fn handle_tcp_dns(mut stream: TcpStream, ctx: &ProxyCtx) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(DOH_TIMEOUT));
    let _ = stream.set_write_timeout(Some(DOH_TIMEOUT));

    let mut len_buf = [0u8; 2];
    if stream.read_exact(&mut len_buf).is_err() {
        return;
    }
    let msg_len = u16::from_be_bytes(len_buf) as usize;
    if !(12..=4096).contains(&msg_len) {
        return;
    }
    let mut query = vec![0u8; msg_len];
    if stream.read_exact(&mut query).is_err() {
        return;
    }
    if let Some(resp) = route_dns_packet(&query, ctx) {
        if resp.len() <= u16::MAX as usize {
            let resp_len = (resp.len() as u16).to_be_bytes();
            let _ = stream.write_all(&resp_len);
            let _ = stream.write_all(&resp);
        }
    }
}

/// Decide whether `query` goes over encrypted DoH or passes through untouched
/// to the system's original upstream DNS (Split-DNS).
fn route_dns_packet(query: &[u8], ctx: &ProxyCtx) -> Option<Vec<u8>> {
    let use_doh = match ctx.scope {
        DnsScope::All => true,
        DnsScope::Lists => {
            if ctx.hostlist.is_empty() {
                true
            } else {
                extract_question_name(query).is_some_and(|name| is_domain_in_set(&name, &ctx.hostlist))
            }
        }
    };

    if !use_doh {
        if let Some(resp) = forward_passthrough_udp(query, &ctx.passthrough_dns) {
            return Some(resp);
        }
    }

    forward_dns_packet(query, &ctx.urls, &ctx.cache, &ctx.agent)
}

/// Forward a non-hostlist DNS packet directly to the system's original upstream
/// DNS server(s), setting `SO_MARK = 0x40000000` on Linux so our NAT redirect
/// rule ignores it and cannot loop.
fn forward_passthrough_udp(query: &[u8], upstreams: &[IpAddr]) -> Option<Vec<u8>> {
    for ip in upstreams.iter().take(2) {
        let bind_addr = match ip {
            IpAddr::V4(_) => "0.0.0.0:0",
            IpAddr::V6(_) => "[::]:0",
        };
        let Ok(sock) = UdpSocket::bind(bind_addr) else {
            continue;
        };
        #[cfg(target_os = "linux")]
        {
            use nix::sys::socket::{setsockopt, sockopt};
            if setsockopt(&sock, sockopt::Mark, &ZAPRET_FWMARK).is_err() {
                continue;
            }
        }
        let _ = sock.set_read_timeout(Some(PASSTHROUGH_TIMEOUT));
        let _ = sock.set_write_timeout(Some(PASSTHROUGH_TIMEOUT));
        if sock.send_to(query, SocketAddr::new(*ip, 53)).is_err() {
            continue;
        }
        let mut buf = [0u8; 4096];
        if let Ok((n, _)) = sock.recv_from(&mut buf) {
            if n >= 12 {
                return Some(buf[..n].to_vec());
            }
        }
    }
    None
}

/// Load active zapret hostlist domains (`list-general.txt`, `list-general-user.txt`,
/// `list-google.txt`) for Split-DNS matching.
fn load_hostlist_domains() -> HashSet<String> {
    let dir = crate::paths::lists_dir();
    let mut set = HashSet::new();
    for file in ["list-general.txt", "list-general-user.txt", "list-google.txt"] {
        if let Ok(content) = fs::read_to_string(dir.join(file)) {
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

pub(crate) fn is_domain_in_set(domain: &str, hostlist: &HashSet<String>) -> bool {
    let lower = domain.trim().trim_end_matches('.').to_ascii_lowercase();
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

/// Extract the lowercase dotted hostname (e.g. `"youtube.com"`) from a DNS query.
pub(crate) fn extract_question_name(packet: &[u8]) -> Option<String> {
    if packet.len() < 17 {
        return None;
    }
    let qdcount = u16::from_be_bytes([packet[4], packet[5]]);
    if qdcount == 0 {
        return None;
    }
    let mut offset = 12;
    let mut labels = Vec::new();
    while offset < packet.len() {
        let len = packet[offset] as usize;
        offset += 1;
        if len == 0 {
            break;
        }
        if (len & 0xc0) != 0 || offset + len > packet.len() {
            return None;
        }
        let label = std::str::from_utf8(&packet[offset..offset + len]).ok()?;
        labels.push(label.to_ascii_lowercase());
        offset += len;
    }
    (!labels.is_empty()).then(|| labels.join("."))
}

/// Read the real non-loopback upstream DNS servers on Linux (checking
/// `systemd-resolved`'s real upstream list first, then `/etc/resolv.conf`).
#[cfg(target_os = "linux")]
fn discover_linux_upstream_dns() -> Vec<IpAddr> {
    let mut out = Vec::new();
    for path in ["/run/systemd/resolve/resolv.conf", "/etc/resolv.conf"] {
        let Ok(content) = fs::read_to_string(path) else {
            continue;
        };
        for line in content.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("nameserver") {
                if let Some(token) = rest.split_whitespace().next() {
                    if let Ok(ip) = token.parse::<IpAddr>() {
                        if !ip.is_loopback() && !out.contains(&ip) {
                            out.push(ip);
                        }
                    }
                }
            }
        }
        if !out.is_empty() {
            break;
        }
    }
    out
}

/// Forward one raw RFC 1035 DNS packet over DoH with in-memory TTL caching and
/// automatic upstream failover.
fn forward_dns_packet(query: &[u8], urls: &[&'static str], cache: &DnsCache, agent: &ureq::Agent) -> Option<Vec<u8>> {
    if query.len() < 12 {
        return None;
    }
    let tx_id = [query[0], query[1]];
    let key = extract_question_key(query);

    if let Some(ref k) = key {
        if let Ok(guard) = cache.lock() {
            if let Some((cached, expires)) = guard.get(k) {
                if Instant::now() < *expires && cached.len() >= 12 {
                    let mut resp = cached.clone();
                    resp[0] = tx_id[0];
                    resp[1] = tx_id[1];
                    return Some(resp);
                }
            }
        }
    }

    for url in urls {
        let Ok(resp) = agent
            .post(url)
            .set("Content-Type", "application/dns-message")
            .set("Accept", "application/dns-message")
            .send_bytes(query)
        else {
            continue;
        };
        let mut wire = Vec::with_capacity(512);
        if resp.into_reader().take(4096).read_to_end(&mut wire).is_ok() && wire.len() >= 12 {
            wire[0] = tx_id[0];
            wire[1] = tx_id[1];
            if let Some(k) = key {
                if let Ok(mut guard) = cache.lock() {
                    if guard.len() >= CACHE_MAX_ENTRIES {
                        let now = Instant::now();
                        guard.retain(|_, (_, exp)| *exp > now);
                        if guard.len() >= CACHE_MAX_ENTRIES {
                            guard.clear();
                        }
                    }
                    guard.insert(k, (wire.clone(), Instant::now() + CACHE_TTL));
                }
            }
            return Some(wire);
        }
    }

    None
}

/// Extract `(qname_wire_lowercase, qtype)` from the first question of a DNS query.
pub(crate) fn extract_question_key(packet: &[u8]) -> Option<(Vec<u8>, u16)> {
    if packet.len() < 17 {
        return None;
    }
    let qdcount = u16::from_be_bytes([packet[4], packet[5]]);
    if qdcount != 1 {
        return None;
    }
    let mut offset = 12;
    let mut name = Vec::new();
    while offset < packet.len() {
        let len = packet[offset] as usize;
        offset += 1;
        if len == 0 {
            break;
        }
        if (len & 0xc0) != 0 || offset + len > packet.len() {
            return None;
        }
        name.push(len as u8);
        for &b in &packet[offset..offset + len] {
            name.push(b.to_ascii_lowercase());
        }
        offset += len;
    }
    if offset + 4 > packet.len() {
        return None;
    }
    let qtype = u16::from_be_bytes([packet[offset], packet[offset + 1]]);
    Some((name, qtype))
}

// ---------------------------------------------------------------------------
// OS-level port-53 redirection (Linux nftables/iptables, Windows adapter DNS)
// ---------------------------------------------------------------------------

#[cfg(target_os = "linux")]
fn install_linux_redirect(backend: &str, port: u16, router: bool) -> Result<(), String> {
    clear_linux_redirect_all();

    let use_nft = backend.eq_ignore_ascii_case("nftables")
        && Command::new("nft")
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());

    if use_nft {
        let mut script = format!(
            "add table ip {t}\n\
             add chain ip {t} output {{ type nat hook output priority -100; policy accept; }}\n\
             add rule ip {t} output meta mark != 0x40000000 ip daddr != 127.0.0.0/8 udp dport 53 redirect to :{port}\n\
             add rule ip {t} output meta mark != 0x40000000 ip daddr != 127.0.0.0/8 tcp dport 53 redirect to :{port}\n",
            t = NFT_DNS_TABLE,
            port = port
        );
        if router {
            script.push_str(&format!(
                "add chain ip {t} prerouting {{ type nat hook prerouting priority -100; policy accept; }}\n\
                 add rule ip {t} prerouting meta mark != 0x40000000 udp dport 53 redirect to :{port}\n\
                 add rule ip {t} prerouting meta mark != 0x40000000 tcp dport 53 redirect to :{port}\n",
                t = NFT_DNS_TABLE,
                port = port
            ));
        }

        let mut child = Command::new("nft")
            .args(["-f", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("nft failed: {}", e))?;
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(script.as_bytes());
        }
        let output = child.wait_with_output().map_err(|e| e.to_string())?;
        if !output.status.success() {
            let err = String::from_utf8_lossy(&output.stderr);
            return Err(format!("nft DNS redirect failed: {}", err.trim()));
        }
        Ok(())
    } else {
        let port_s = port.to_string();
        let _ = Command::new("iptables")
            .args(["-t", "nat", "-N", IPT_DNS_CHAIN])
            .stderr(Stdio::null())
            .status();
        for proto in ["udp", "tcp"] {
            let status = Command::new("iptables")
                .args([
                    "-t",
                    "nat",
                    "-A",
                    IPT_DNS_CHAIN,
                    "-m",
                    "mark",
                    "!",
                    "--mark",
                    "0x40000000/0x40000000",
                    "!",
                    "-d",
                    "127.0.0.0/8",
                    "-p",
                    proto,
                    "--dport",
                    "53",
                    "-j",
                    "REDIRECT",
                    "--to-ports",
                    &port_s,
                ])
                .stderr(Stdio::null())
                .status()
                .map_err(|e| format!("iptables DNS redirect failed: {}", e))?;
            if !status.success() {
                return Err(format!("iptables {} DNS redirect failed", proto));
            }
        }
        let link = Command::new("iptables")
            .args(["-t", "nat", "-I", "OUTPUT", "-j", IPT_DNS_CHAIN])
            .stderr(Stdio::null())
            .status()
            .map_err(|e| e.to_string())?;
        if !link.success() {
            return Err("iptables OUTPUT link for ZapretDoH failed".to_string());
        }
        if router {
            let _ = Command::new("iptables")
                .args(["-t", "nat", "-I", "PREROUTING", "-j", IPT_DNS_CHAIN])
                .stderr(Stdio::null())
                .status();
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn clear_linux_redirect(_backend: &str) {
    clear_linux_redirect_all();
}

#[cfg(target_os = "linux")]
fn clear_linux_redirect_all() {
    let _ = Command::new("nft")
        .args(["delete", "table", "ip", NFT_DNS_TABLE])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    for hook in ["OUTPUT", "PREROUTING"] {
        let _ = Command::new("iptables")
            .args(["-t", "nat", "-D", hook, "-j", IPT_DNS_CHAIN])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = Command::new("iptables")
        .args(["-t", "nat", "-F", IPT_DNS_CHAIN])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = Command::new("iptables")
        .args(["-t", "nat", "-X", IPT_DNS_CHAIN])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(target_os = "windows")]
fn install_windows_dns() -> Result<Vec<(String, Vec<String>)>, String> {
    // Capture active Up adapters and their current IPv4 DNS servers, then set 127.0.0.1.
    let ps_get = "Get-NetAdapter | Where-Object { $_.Status -eq 'Up' } | ForEach-Object { \
                  $dns = (Get-DnsClientServerAddress -InterfaceIndex $_.ifIndex -AddressFamily IPv4).ServerAddresses; \
                  \"$($_.ifIndex)|$($dns -join ',')\" }";
    let output = Command::new("powershell")
        .args(["-NoProfile", "-Command", ps_get])
        .output()
        .map_err(|e| format!("PowerShell DNS query failed: {}", e))?;

    let mut saved = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Some((idx, dns_list)) = line.trim().split_once('|') else {
            continue;
        };
        let idx = idx.trim().to_string();
        if idx.is_empty() {
            continue;
        }
        let prev: Vec<String> = dns_list
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let set_cmd = format!(
            "Set-DnsClientServerAddress -InterfaceIndex {} -ServerAddresses ('127.0.0.1')",
            idx
        );
        let _ = Command::new("powershell")
            .args(["-NoProfile", "-Command", &set_cmd])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        saved.push((idx, prev));
    }
    Ok(saved)
}

#[cfg(target_os = "windows")]
fn restore_windows_dns(saved: &[(String, Vec<String>)]) {
    for (idx, prev) in saved {
        let cmd = if prev.is_empty() {
            format!(
                "Set-DnsClientServerAddress -InterfaceIndex {} -ResetServerAddresses",
                idx
            )
        } else {
            let quoted: Vec<String> = prev.iter().map(|s| format!("'{}'", s)).collect();
            format!(
                "Set-DnsClientServerAddress -InterfaceIndex {} -ServerAddresses ({})",
                idx,
                quoted.join(",")
            )
        };
        let _ = Command::new("powershell")
            .args(["-NoProfile", "-Command", &cmd])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

// ---------------------------------------------------------------------------
// Minimal RFC 1035 helpers for upstream benchmarking (keeps layer L1 standalone)
// ---------------------------------------------------------------------------

fn build_a_query(domain: &str) -> Option<Vec<u8>> {
    let trimmed = domain.trim().trim_end_matches('.');
    if trimmed.is_empty() || trimmed.len() > 253 {
        return None;
    }
    let mut packet = Vec::with_capacity(32 + trimmed.len());
    packet.extend_from_slice(&[0xab, 0xcd, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);
    for label in trimmed.split('.') {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        packet.push(label.len() as u8);
        packet.extend_from_slice(label.as_bytes());
    }
    packet.push(0);
    packet.extend_from_slice(&1u16.to_be_bytes()); // TYPE A
    packet.extend_from_slice(&1u16.to_be_bytes()); // CLASS IN
    Some(packet)
}

fn parse_ips_from_wire(buf: &[u8]) -> Option<Vec<IpAddr>> {
    if buf.len() < 12 || (buf[3] & 0x0f) != 0 {
        return None;
    }
    let qd = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let an = u16::from_be_bytes([buf[6], buf[7]]) as usize;
    let mut off = 12;
    for _ in 0..qd {
        off = skip_name(buf, off)?;
        if off + 4 > buf.len() {
            return None;
        }
        off += 4;
    }
    let mut ips = Vec::new();
    for _ in 0..an {
        off = skip_name(buf, off)?;
        if off + 10 > buf.len() {
            return None;
        }
        let rtype = u16::from_be_bytes([buf[off], buf[off + 1]]);
        let rclass = u16::from_be_bytes([buf[off + 2], buf[off + 3]]);
        let rdlen = u16::from_be_bytes([buf[off + 8], buf[off + 9]]) as usize;
        off += 10;
        if off + rdlen > buf.len() {
            return None;
        }
        if rclass == 1 {
            if rtype == 1 && rdlen == 4 {
                ips.push(IpAddr::V4(Ipv4Addr::new(
                    buf[off],
                    buf[off + 1],
                    buf[off + 2],
                    buf[off + 3],
                )));
            } else if rtype == 28 && rdlen == 16 {
                let mut o = [0u8; 16];
                o.copy_from_slice(&buf[off..off + 16]);
                ips.push(IpAddr::V6(Ipv6Addr::from(o)));
            }
        }
        off += rdlen;
    }
    Some(ips)
}

fn skip_name(buf: &[u8], mut off: usize) -> Option<usize> {
    let mut steps = 0;
    loop {
        if off >= buf.len() || steps > 64 {
            return None;
        }
        let len = buf[off];
        if len == 0 {
            return Some(off + 1);
        }
        if (len & 0xc0) == 0xc0 {
            return (off + 1 < buf.len()).then_some(off + 2);
        }
        off += 1 + (len as usize);
        steps += 1;
    }
}

fn is_private_or_sinkhole(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_unspecified()
                || v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || (v4.octets()[0] == 100 && (64..=127).contains(&v4.octets()[1]))
        }
        IpAddr::V6(v6) => v6.is_unspecified() || v6.is_loopback(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upstream_keyword_round_trip() {
        for u in DnsUpstream::ALL {
            assert_eq!(DnsUpstream::from_keyword(u.keyword()), Some(u));
        }
        assert_eq!(DnsUpstream::from_keyword("1.1.1.1"), Some(DnsUpstream::Cloudflare));
        assert_eq!(DnsUpstream::from_keyword("9.9.9.9"), Some(DnsUpstream::Quad9));
    }

    #[test]
    fn extracts_question_key_case_insensitively() {
        let q1 = build_a_query("YouTube.COM").unwrap();
        let q2 = build_a_query("youtube.com").unwrap();
        assert_eq!(extract_question_key(&q1), extract_question_key(&q2));
        assert_eq!(extract_question_name(&q1).as_deref(), Some("youtube.com"));
    }

    #[test]
    fn split_dns_matches_hostlist_and_ignores_local_domains() {
        let mut list = HashSet::new();
        list.insert("youtube.com".to_string());
        list.insert("googlevideo.com".to_string());
        assert!(is_domain_in_set("youtube.com", &list));
        assert!(is_domain_in_set("rr3.sn-foo.googlevideo.com", &list));
        assert!(!is_domain_in_set("gitlab.corp.local", &list));
        assert!(!is_domain_in_set("gosuslugi.ru", &list));
    }

    #[test]
    fn dns_scope_round_trip() {
        for s in DnsScope::ALL {
            assert_eq!(DnsScope::from_keyword(s.keyword()), Some(s));
        }
        assert_eq!(DnsScope::default(), DnsScope::Lists);
    }
}
