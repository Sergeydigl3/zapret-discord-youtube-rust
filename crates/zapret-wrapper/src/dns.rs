//! DNS tampering detection: system resolver vs DNS-over-HTTPS (RFC 8484).
//!
//! Queries Cloudflare (`1.1.1.1`), Google (`8.8.8.8`), and Quad9 (`9.9.9.9`)
//! directly by literal IP over HTTPS using RFC 8484 `application/dns-message`
//! wire format, so DoH works even when the system DNS is broken or hijacked.
//!
//! GeoDNS safety: returning different *public* IPs from system DNS and DoH is
//! completely normal on CDN-backed sites (Google, Cloudflare, etc.) and is
//! **never** treated as tampering on its own. Tampering is only reported when:
//! 1. System DNS returns a sinkhole / private / loopback / CGNAT IP.
//! 2. System DNS returns NXDOMAIN / empty / timeout while DoH returns public IPs.
//! 3. System DNS returns a public IP disjoint from DoH **and** a cert-verified
//!    TLS probe (or HTTP blockpage check) proves the IP serves an untrusted /
//!    foreign certificate or an ISP blockpage redirect.

use std::collections::HashSet;
use std::error::Error;
use std::io::{self, ErrorKind, Read};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Duration;

use ureq::rustls::{CertificateError, Error as TlsError};

const DOH_TIMEOUT: Duration = Duration::from_secs(3);
const DOH_PICK_TIMEOUT: Duration = Duration::from_secs(2);
const TLS_VERIFY_TIMEOUT: Duration = Duration::from_secs(2);

/// DoH endpoints addressed by literal IP so they never depend on system DNS.
pub const DOH_ENDPOINTS: &[&str] = &[
    "https://1.1.1.1/dns-query",
    "https://8.8.8.8/dns-query",
    "https://9.9.9.9/dns-query",
];

/// Known substrings in HTTP `Location` headers used by ISP blockpages.
pub const BLOCKPAGE_MARKERS: &[&str] = &[
    "warning.rt.ru",
    "blockpage",
    "blocked",
    "zapret-info",
    "rkn.gov.ru",
    "eais.rkn.gov.ru",
    "fz139",
    "lawfilter",
    "net-police",
    "megafon.ru/block",
    "mts.ru/block",
    "beeline.ru/block",
];

const QTYPE_A: u16 = 1;
const QTYPE_AAAA: u16 = 28;

/// Category of detected DNS tampering or blocking for a domain.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DnsTampering {
    /// System DNS returned a sinkhole, loopback, private, or CGNAT address.
    SinkholeIp,
    /// System DNS returned NXDOMAIN or empty while DoH returned valid public IPs.
    Nxdomain,
    /// System DNS timed out while DoH returned valid public IPs.
    Timeout,
    /// System DNS returned a disjoint public IP that served an untrusted/foreign
    /// TLS certificate or redirected to an ISP blockpage.
    SpoofedPublicIp,
}

impl DnsTampering {
    /// Short localized label describing the tampering kind.
    pub fn label(self) -> String {
        match self {
            Self::SinkholeIp => rust_i18n::t!("dns_tamper_sinkhole").into_owned(),
            Self::Nxdomain => rust_i18n::t!("dns_tamper_nxdomain").into_owned(),
            Self::Timeout => rust_i18n::t!("dns_tamper_timeout").into_owned(),
            Self::SpoofedPublicIp => rust_i18n::t!("dns_tamper_spoofed").into_owned(),
        }
    }
}

/// Result of comparing system DNS against DoH for one domain.
#[derive(Debug, Clone)]
pub struct DnsComparison {
    pub domain: String,
    pub system_ips: Vec<IpAddr>,
    pub doh_ips: Vec<IpAddr>,
    pub doh_reachable: bool,
    pub tampering: Option<DnsTampering>,
    pub detail: String,
}

/// Summary of checking a batch of domains for DNS tampering before autotune.
#[derive(Debug, Clone, Default)]
pub struct DnsCheckReport {
    pub total_checked: usize,
    pub doh_reachable: bool,
    pub tampered: Vec<DnsComparison>,
}

impl DnsCheckReport {
    pub fn has_tampering(&self) -> bool {
        !self.tampered.is_empty()
    }
}

/// Resolve a domain via the operating system's resolver.
pub fn resolve_system(domain: &str) -> Result<Vec<IpAddr>, String> {
    let addrs = (domain, 443)
        .to_socket_addrs()
        .map_err(|e| e.to_string())?
        .map(|a| a.ip())
        .collect::<Vec<_>>();
    Ok(dedup_ips(addrs))
}

/// Resolve A and AAAA records via DoH, trying fallback providers if the first fails.
pub fn resolve_doh(domain: &str) -> Option<Vec<IpAddr>> {
    let agent = ureq::AgentBuilder::new()
        .timeout(DOH_TIMEOUT)
        .max_idle_connections(0)
        .build();

    for endpoint in DOH_ENDPOINTS {
        if let Some(ips) = resolve_doh_at(&agent, endpoint, domain) {
            return Some(ips);
        }
    }
    None
}

/// Resolve A and AAAA records via a single DoH endpoint.
pub fn resolve_doh_at(agent: &ureq::Agent, endpoint: &str, domain: &str) -> Option<Vec<IpAddr>> {
    let mut v4 = query_doh_record(agent, endpoint, domain, QTYPE_A)?;
    // Fetch AAAA opportunistically; failure is non-fatal.
    if let Some(v6) = query_doh_record(agent, endpoint, domain, QTYPE_AAAA) {
        v4.extend(v6);
    }
    Some(dedup_ips(v4))
}

/// Race all configured DoH endpoints with a lightweight query and return the
/// first reachable one. Avoids paying a timeout per domain if one DoH provider
/// is blocked on the user's ISP.
pub fn pick_doh_endpoint() -> Option<&'static str> {
    let (tx, rx) = mpsc::channel();
    for &endpoint in DOH_ENDPOINTS {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let agent = ureq::AgentBuilder::new()
                .timeout(DOH_PICK_TIMEOUT)
                .max_idle_connections(0)
                .build();
            let ok = query_doh_record(&agent, endpoint, "example.com", QTYPE_A).is_some();
            let _ = tx.send(ok.then_some(endpoint));
        });
    }
    drop(tx);

    rx.into_iter().flatten().next()
}

/// Compare system DNS and DoH for `domain` and classify DNS tampering.
pub fn diagnose_dns(domain: &str) -> DnsComparison {
    let doh_res = resolve_doh(domain);
    diagnose_dns_with_doh(domain, doh_res)
}

/// Check a batch of domains concurrently for DNS tampering, invoking
/// `on_progress(done, total, &comparison)` as each domain finishes.
pub fn check_domains<F>(
    domains: &[String],
    is_cancelled: &(dyn Fn() -> bool + Sync),
    mut on_progress: F,
) -> DnsCheckReport
where
    F: FnMut(usize, usize, &DnsComparison),
{
    let mut unique = Vec::new();
    let mut seen = HashSet::new();
    for d in domains {
        let trimmed = d.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_ascii_lowercase()) {
            unique.push(trimmed.to_string());
        }
    }

    let total = unique.len();
    if total == 0 || is_cancelled() {
        return DnsCheckReport::default();
    }

    let endpoint = pick_doh_endpoint();
    let doh_reachable = endpoint.is_some();
    if is_cancelled() {
        return DnsCheckReport {
            total_checked: 0,
            doh_reachable,
            tampered: Vec::new(),
        };
    }

    let next_idx = AtomicUsize::new(0);
    let workers = total.min(12);
    let (tx, rx) = mpsc::channel::<(usize, DnsComparison)>();

    let mut ordered: Vec<Option<DnsComparison>> = vec![None; total];
    let mut done = 0usize;

    std::thread::scope(|scope| {
        for _ in 0..workers {
            let tx = tx.clone();
            let unique = &unique;
            let next_idx = &next_idx;
            scope.spawn(move || {
                let agent = ureq::AgentBuilder::new()
                    .timeout(DOH_TIMEOUT)
                    .max_idle_connections(0)
                    .build();
                loop {
                    if is_cancelled() {
                        break;
                    }
                    let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                    if idx >= unique.len() {
                        break;
                    }
                    let domain = &unique[idx];
                    let doh_res = endpoint.and_then(|ep| resolve_doh_at(&agent, ep, domain));
                    if is_cancelled() {
                        break;
                    }
                    let cmp = diagnose_dns_with_doh(domain, doh_res);
                    let _ = tx.send((idx, cmp));
                }
            });
        }
        drop(tx);

        for (idx, cmp) in rx {
            done += 1;
            on_progress(done, total, &cmp);
            ordered[idx] = Some(cmp);
        }
    });

    let mut tampered = Vec::new();
    let mut checked = 0usize;
    for cmp in ordered.into_iter().flatten() {
        checked += 1;
        if cmp.tampering.is_some() {
            tampered.push(cmp);
        }
    }

    DnsCheckReport {
        total_checked: checked,
        doh_reachable,
        tampered,
    }
}

fn diagnose_dns_with_doh(domain: &str, doh_res: Option<Vec<IpAddr>>) -> DnsComparison {
    let sys_res = resolve_system(domain);
    classify_dns(domain, sys_res, doh_res, verify_disjoint_public_ips)
}

fn classify_dns(
    domain: &str,
    sys_res: Result<Vec<IpAddr>, String>,
    doh_res: Option<Vec<IpAddr>>,
    verify_public: impl FnOnce(&str, &[IpAddr], &[IpAddr]) -> PublicIpVerdict,
) -> DnsComparison {
    let doh_reachable = doh_res.is_some();
    let doh_ips = doh_res.unwrap_or_default();

    let (system_ips, sys_err) = match sys_res {
        Ok(ips) => (ips, None),
        Err(e) => (Vec::new(), Some(e)),
    };

    let sys_has_bogus = system_ips.iter().any(|ip| is_sinkhole_or_private(*ip));
    let doh_has_public = doh_ips.iter().any(|ip| !is_sinkhole_or_private(*ip));

    // Case 1: System DNS returned sinkhole/private/bogus IP while DoH returned public IPs.
    if sys_has_bogus && doh_has_public {
        return DnsComparison {
            domain: domain.to_string(),
            detail: format!("system={} vs DoH={}", format_ips(&system_ips), format_ips(&doh_ips)),
            system_ips,
            doh_ips,
            doh_reachable,
            tampering: Some(DnsTampering::SinkholeIp),
        };
    }

    // Case 2: System DNS returned empty/NXDOMAIN/timeout while DoH returned valid public IPs.
    if system_ips.is_empty() && doh_has_public {
        let is_timeout = sys_err.as_deref().is_some_and(|e| {
            let lower = e.to_ascii_lowercase();
            lower.contains("timed out") || lower.contains("timeout") || lower.contains("try again")
        });
        let tampering = if is_timeout {
            DnsTampering::Timeout
        } else {
            DnsTampering::Nxdomain
        };
        return DnsComparison {
            domain: domain.to_string(),
            detail: format!(
                "system={} vs DoH={}",
                sys_err.as_deref().unwrap_or("empty"),
                format_ips(&doh_ips)
            ),
            system_ips,
            doh_ips,
            doh_reachable,
            tampering: Some(tampering),
        };
    }

    // Case 3: System DNS returned bogus IP even if DoH was unreachable.
    if sys_has_bogus {
        return DnsComparison {
            domain: domain.to_string(),
            detail: format!("system={}", format_ips(&system_ips)),
            system_ips,
            doh_ips,
            doh_reachable,
            tampering: Some(DnsTampering::SinkholeIp),
        };
    }

    // Case 4: Both returned public IPs, but completely disjoint.
    // Do NOT flag GeoDNS! Only flag if a cert-verified TLS probe (or blockpage
    // redirect check) proves the system IP serves an untrusted/foreign cert or
    // ISP blockpage.
    let overlap = system_ips.iter().any(|ip| doh_ips.contains(ip));
    if !system_ips.is_empty() && doh_has_public && !overlap {
        if let PublicIpVerdict::Spoofed(reason) = verify_public(domain, &system_ips, &doh_ips) {
            return DnsComparison {
                domain: domain.to_string(),
                detail: format!("{} (system={})", reason, format_ips(&system_ips)),
                system_ips,
                doh_ips,
                doh_reachable,
                tampering: Some(DnsTampering::SpoofedPublicIp),
            };
        }
    }

    DnsComparison {
        domain: domain.to_string(),
        detail: format!("sys={} doh={}", system_ips.len(), doh_ips.len()),
        system_ips,
        doh_ips,
        doh_reachable,
        tampering: None,
    }
}

enum PublicIpVerdict {
    Benign,
    Spoofed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CertCheckError {
    NotValidForName,
    ClockSensitive,
    Untrusted,
}

fn agent_for_ips(ips: &[IpAddr]) -> ureq::Agent {
    let ips: Vec<IpAddr> = ips.iter().take(2).copied().collect();
    let resolver = move |netloc: &str| -> io::Result<Vec<SocketAddr>> {
        let port = netloc
            .rsplit_once(':')
            .and_then(|(_, p)| p.parse::<u16>().ok())
            .unwrap_or(443);
        if ips.is_empty() {
            return Err(io::Error::new(ErrorKind::NotFound, "no candidate IPs"));
        }
        Ok(ips.iter().map(|ip| SocketAddr::new(*ip, port)).collect())
    };
    ureq::AgentBuilder::new()
        .timeout(TLS_VERIFY_TIMEOUT)
        .max_idle_connections(0)
        .redirects(0)
        .resolver(resolver)
        .build()
}

fn extract_cert_error(error: &(dyn Error + 'static)) -> Option<CertCheckError> {
    let mut current = Some(error);
    while let Some(err) = current {
        if let Some(TlsError::InvalidCertificate(cert_err)) = err.downcast_ref::<TlsError>() {
            return Some(match cert_err {
                CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
                    CertCheckError::NotValidForName
                }
                CertificateError::Expired
                | CertificateError::ExpiredContext { .. }
                | CertificateError::NotValidYet
                | CertificateError::NotValidYetContext { .. } => CertCheckError::ClockSensitive,
                _ => CertCheckError::Untrusted,
            });
        }
        current = if let Some(io_err) = err.downcast_ref::<io::Error>() {
            io_err.get_ref().map(|inner| inner as &(dyn Error + 'static))
        } else {
            err.source()
        };
    }
    None
}

fn is_connection_refused(error: &(dyn Error + 'static)) -> bool {
    let mut current = Some(error);
    while let Some(err) = current {
        if let Some(io_err) = err.downcast_ref::<io::Error>() {
            if io_err.kind() == ErrorKind::ConnectionRefused {
                return true;
            }
            current = io_err.get_ref().map(|inner| inner as &(dyn Error + 'static));
            continue;
        }
        current = err.source();
    }
    false
}

/// Verify whether a disjoint public IP returned by system DNS is a legitimate
/// GeoDNS edge or a spoofed ISP stub/blockpage.
fn verify_disjoint_public_ips(domain: &str, system_ips: &[IpAddr], doh_ips: &[IpAddr]) -> PublicIpVerdict {
    let sys_agent = agent_for_ips(system_ips);
    let url = format!("https://{domain}/");

    match sys_agent.get(&url).call() {
        Ok(resp) | Err(ureq::Error::Status(_, resp)) => {
            if let Some(loc) = resp.header("location") {
                if is_blockpage_location(loc) {
                    return PublicIpVerdict::Spoofed(format!("blockpage redirect: {loc}"));
                }
            }
            PublicIpVerdict::Benign
        }
        Err(err) => {
            if let Some(cert_err) = extract_cert_error(&err) {
                match cert_err {
                    CertCheckError::Untrusted => {
                        return PublicIpVerdict::Spoofed("untrusted TLS certificate".to_string());
                    }
                    CertCheckError::NotValidForName => {
                        // Bare apex domains like `googlevideo.com` / `ytimg.com`
                        // legitimately serve a trusted wildcard `*.domain`.
                        let www_url = format!("https://www.{domain}/");
                        match sys_agent.get(&www_url).call() {
                            Ok(resp) | Err(ureq::Error::Status(_, resp)) => {
                                if let Some(loc) = resp.header("location") {
                                    if is_blockpage_location(loc) {
                                        return PublicIpVerdict::Spoofed(format!("blockpage redirect: {loc}"));
                                    }
                                }
                                return PublicIpVerdict::Benign;
                            }
                            Err(_) => {}
                        }

                        // Confirm the real DoH origin does not return the exact same
                        // hostname mismatch (e.g. a CNAME alias with a parent cert).
                        let doh_agent = agent_for_ips(doh_ips);
                        if let Err(doh_err) = doh_agent.get(&url).call() {
                            if extract_cert_error(&doh_err) == Some(CertCheckError::NotValidForName) {
                                return PublicIpVerdict::Benign;
                            }
                        }
                        return PublicIpVerdict::Spoofed("TLS certificate mismatch".to_string());
                    }
                    CertCheckError::ClockSensitive => {
                        // Avoid flagging a misconfigured local clock as DNS tampering
                        // if the real DoH IP fails with the same time error.
                        let doh_agent = agent_for_ips(doh_ips);
                        if let Err(doh_err) = doh_agent.get(&url).call() {
                            if extract_cert_error(&doh_err) == Some(CertCheckError::ClockSensitive) {
                                return PublicIpVerdict::Benign;
                            }
                        }
                        return PublicIpVerdict::Spoofed("invalid/expired TLS certificate".to_string());
                    }
                }
            }

            // If :443 was actively refused on the disjoint IP, check port 80
            // for an HTTP-only ISP blockpage redirect.
            if is_connection_refused(&err) {
                let http_url = format!("http://{domain}/");
                if let Ok(resp) | Err(ureq::Error::Status(_, resp)) = sys_agent.get(&http_url).call() {
                    if let Some(loc) = resp.header("location") {
                        if is_blockpage_location(loc) {
                            return PublicIpVerdict::Spoofed(format!("HTTP blockpage redirect: {loc}"));
                        }
                    }
                }
            }

            // TCP timeout, DPI RST, silent drop, etc. are normal DPI symptoms on
            // a GeoDNS IP — never treat them as DNS tampering.
            PublicIpVerdict::Benign
        }
    }
}

/// True if an HTTP `Location` header points to a known ISP blockpage.
pub fn is_blockpage_location(location: &str) -> bool {
    let lower = location.to_ascii_lowercase();
    BLOCKPAGE_MARKERS.iter().any(|marker| lower.contains(marker))
}

/// True for loopback, unspecified, private, link-local, or CGNAT addresses
/// commonly returned by ISP DNS sinkholes.
pub fn is_sinkhole_or_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_unspecified()
                || v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || is_cgnat(v4)
        }
        IpAddr::V6(v6) => {
            v6.is_unspecified()
                || v6.is_loopback()
                || (v6.segments()[0] & 0xfe00) == 0xfc00 // fc00::/7 unique local
                || (v6.segments()[0] & 0xffc0) == 0xfe80 // fe80::/10 link-local
        }
    }
}

fn is_cgnat(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();
    octets[0] == 100 && (64..=127).contains(&octets[1])
}

fn dedup_ips(ips: Vec<IpAddr>) -> Vec<IpAddr> {
    let mut out = Vec::with_capacity(ips.len());
    for ip in ips {
        if !out.contains(&ip) {
            out.push(ip);
        }
    }
    out
}

fn format_ips(ips: &[IpAddr]) -> String {
    let mut shown: Vec<String> = ips.iter().take(2).map(|ip| ip.to_string()).collect();
    if ips.len() > 2 {
        shown.push(format!("+{}", ips.len() - 2));
    }
    shown.join(",")
}

fn query_doh_record(agent: &ureq::Agent, endpoint: &str, domain: &str, qtype: u16) -> Option<Vec<IpAddr>> {
    let query = build_dns_query(domain, qtype)?;
    let resp = agent
        .post(endpoint)
        .set("Content-Type", "application/dns-message")
        .set("Accept", "application/dns-message")
        .send_bytes(&query)
        .ok()?;
    let mut buf = Vec::with_capacity(512);
    resp.into_reader().take(4096).read_to_end(&mut buf).ok()?;
    parse_dns_response(&buf)
}

/// Build a minimal RFC 1035 standard DNS query (RD=1, 1 question).
pub fn build_dns_query(domain: &str, qtype: u16) -> Option<Vec<u8>> {
    let trimmed = domain.trim().trim_end_matches('.');
    if trimmed.is_empty() || trimmed.len() > 253 {
        return None;
    }

    let mut packet = Vec::with_capacity(32 + trimmed.len());
    // Header: ID=0x1234, Flags=0x0100 (RD=1), QDCOUNT=1, AN/NS/AR=0
    packet.extend_from_slice(&[0x12, 0x34, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00]);

    for label in trimmed.split('.') {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        packet.push(label.len() as u8);
        packet.extend_from_slice(label.as_bytes());
    }
    packet.push(0); // Root label
    packet.extend_from_slice(&qtype.to_be_bytes());
    packet.extend_from_slice(&1u16.to_be_bytes()); // QCLASS = IN
    Some(packet)
}

/// Parse A (type 1) and AAAA (type 28) answers from an RFC 1035 DNS wire response.
pub fn parse_dns_response(buf: &[u8]) -> Option<Vec<IpAddr>> {
    if buf.len() < 12 {
        return None;
    }
    let rcode = buf[3] & 0x0f;
    // RCODE 0 = NOERROR; NXDOMAIN (3) yields an empty valid answer list.
    if rcode != 0 && rcode != 3 {
        return None;
    }

    let qdcount = u16::from_be_bytes([buf[4], buf[5]]) as usize;
    let ancount = u16::from_be_bytes([buf[6], buf[7]]) as usize;

    let mut offset = 12;
    for _ in 0..qdcount {
        offset = skip_dns_name(buf, offset)?;
        if offset + 4 > buf.len() {
            return None;
        }
        offset += 4; // QTYPE + QCLASS
    }

    let mut ips = Vec::new();
    for _ in 0..ancount {
        offset = skip_dns_name(buf, offset)?;
        if offset + 10 > buf.len() {
            return None;
        }
        let rtype = u16::from_be_bytes([buf[offset], buf[offset + 1]]);
        let rclass = u16::from_be_bytes([buf[offset + 2], buf[offset + 3]]);
        let rdlength = u16::from_be_bytes([buf[offset + 8], buf[offset + 9]]) as usize;
        offset += 10;
        if offset + rdlength > buf.len() {
            return None;
        }
        if rclass == 1 {
            if rtype == QTYPE_A && rdlength == 4 {
                let ip = Ipv4Addr::new(buf[offset], buf[offset + 1], buf[offset + 2], buf[offset + 3]);
                ips.push(IpAddr::V4(ip));
            } else if rtype == QTYPE_AAAA && rdlength == 16 {
                let mut octets = [0u8; 16];
                octets.copy_from_slice(&buf[offset..offset + 16]);
                ips.push(IpAddr::V6(Ipv6Addr::from(octets)));
            }
        }
        offset += rdlength;
    }
    Some(ips)
}

fn skip_dns_name(buf: &[u8], mut offset: usize) -> Option<usize> {
    let mut jumps = 0;
    loop {
        if offset >= buf.len() || jumps > 64 {
            return None;
        }
        let len = buf[offset];
        if len == 0 {
            return Some(offset + 1);
        }
        if (len & 0xc0) == 0xc0 {
            // Compression pointer occupies 2 bytes and terminates the name.
            if offset + 1 >= buf.len() {
                return None;
            }
            return Some(offset + 2);
        }
        offset += 1 + (len as usize);
        jumps += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_and_parses_dns_a_record() {
        let query = build_dns_query("youtube.com", QTYPE_A).unwrap();
        assert_eq!(&query[0..2], &[0x12, 0x34]);
        let mut resp = query.clone();
        resp[2] = 0x81; // QR=1, RD=1
        resp[3] = 0x80; // RA=1, RCODE=0
        resp[7] = 1; // ANCOUNT=1
        resp.extend_from_slice(&[0xc0, 0x0c, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00, 0x3c, 0x00, 0x04]);
        resp.extend_from_slice(&[142, 250, 74, 78]);

        let ips = parse_dns_response(&resp).unwrap();
        assert_eq!(ips, vec![IpAddr::V4(Ipv4Addr::new(142, 250, 74, 78))]);
    }

    #[test]
    fn detects_sinkhole_and_private_ips() {
        assert!(is_sinkhole_or_private(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))));
        assert!(is_sinkhole_or_private(IpAddr::V4(Ipv4Addr::new(0, 0, 0, 0))));
        assert!(is_sinkhole_or_private(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1))));
        assert!(is_sinkhole_or_private(IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1))));
        assert!(is_sinkhole_or_private(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 1))));
        assert!(is_sinkhole_or_private(IpAddr::V6(Ipv6Addr::LOCALHOST)));
        assert!(is_sinkhole_or_private(IpAddr::V6(Ipv6Addr::UNSPECIFIED)));
        assert!(!is_sinkhole_or_private(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1))));
        assert!(!is_sinkhole_or_private(IpAddr::V4(Ipv4Addr::new(142, 250, 74, 78))));
    }

    #[test]
    fn detects_blockpage_locations() {
        assert!(is_blockpage_location("http://warning.rt.ru/?id=123"));
        assert!(is_blockpage_location("https://eais.rkn.gov.ru/block"));
        assert!(!is_blockpage_location("https://www.youtube.com/"));
        assert!(!is_blockpage_location("https://discord.com/login"));
    }

    #[test]
    fn geodns_different_public_ips_are_not_flagged_without_tls_proof() {
        let sys = vec![IpAddr::V4(Ipv4Addr::new(173, 194, 222, 100))];
        let doh = vec![IpAddr::V4(Ipv4Addr::new(142, 250, 74, 78))];
        let cmp = classify_dns("youtube.com", Ok(sys), Some(doh), |_, _, _| PublicIpVerdict::Benign);
        assert_eq!(cmp.tampering, None);
    }

    #[test]
    fn classifies_sinkhole_nxdomain_timeout_and_spoofed_public_ip() {
        let doh = vec![IpAddr::V4(Ipv4Addr::new(162, 159, 135, 232))];

        let sink = classify_dns(
            "discord.com",
            Ok(vec![IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1))]),
            Some(doh.clone()),
            |_, _, _| unreachable!(),
        );
        assert_eq!(sink.tampering, Some(DnsTampering::SinkholeIp));

        let nxd = classify_dns(
            "discord.com",
            Err("failed to lookup address information: Name or service not known".into()),
            Some(doh.clone()),
            |_, _, _| unreachable!(),
        );
        assert_eq!(nxd.tampering, Some(DnsTampering::Nxdomain));

        let timeout = classify_dns(
            "discord.com",
            Err("Temporary failure in name resolution; try again".into()),
            Some(doh.clone()),
            |_, _, _| unreachable!(),
        );
        assert_eq!(timeout.tampering, Some(DnsTampering::Timeout));

        let spoofed = classify_dns(
            "discord.com",
            Ok(vec![IpAddr::V4(Ipv4Addr::new(195, 82, 146, 214))]),
            Some(doh),
            |_, _, _| PublicIpVerdict::Spoofed("untrusted TLS certificate".into()),
        );
        assert_eq!(spoofed.tampering, Some(DnsTampering::SpoofedPublicIp));
    }
}
