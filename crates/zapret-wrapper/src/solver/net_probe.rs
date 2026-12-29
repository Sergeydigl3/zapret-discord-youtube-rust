//! Deep diagnostic network probes for Solver.
//!
//! Unlike `autotune::probe`, which collapses failures to `CheckStatus::Unknown`
//! and accepts any TLS certificate, these probes separate:
//! - L3/L4 TCP SYN timeout (B1 IP blackhole) vs SYN reset (B2 port block)
//! - TLS certificate validation failures (C4 MITM / ISP blockpage)
//! - Active DPI RST after ClientHello (C1) vs passive silent drop (C2)
//! - TLS 1.2 vs TLS 1.3 skew (C6)
//! - HTTP Host blockpage redirects (C3)
//! - 16 KB stream freeze / throttling (C5)
//! - QUIC (UDP/443) and STUN/Voice UDP (B3)
//! - Probing directly against explicit IPs (e.g. from DoH) while keeping SNI/Host intact.

use std::error::Error;
use std::io::{self, ErrorKind, Read};
use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ureq::rustls::{self, version, ClientConfig, Error as TlsError, SupportedProtocolVersion};

use crate::autotune::cancel::is_cancelled;
use crate::autotune::quic::{self, ProbeOutcome};

use super::dns_probe;
use super::types::{BlockSymptom, DomainDiagnosis, SolverTarget, TargetRole};

const TCP_TIMEOUT: Duration = Duration::from_secs(3);
const HTTP_TIMEOUT: Duration = Duration::from_secs(4);
const STREAM_TIMEOUT: Duration = Duration::from_secs(5);
const STREAM_MIN_BYTES: usize = 32 * 1024; // >16 KB threshold to detect 16KB freeze
const STUN_TIMEOUT: Duration = Duration::from_secs(2);

/// Known substrings in HTTP `Location` headers used by ISP blockpages.
const BLOCKPAGE_MARKERS: &[&str] = &[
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TcpOutcome {
    Connected,
    TimedOut,
    Refused,
    OtherError,
}

/// Pure TCP SYN probe to a concrete `ip:port` without sending any L7 data.
pub fn probe_tcp_syn(ip: IpAddr, port: u16) -> TcpOutcome {
    let addr = SocketAddr::new(ip, port);
    match TcpStream::connect_timeout(&addr, TCP_TIMEOUT) {
        Ok(_) => TcpOutcome::Connected,
        Err(e) => match e.kind() {
            ErrorKind::TimedOut | ErrorKind::WouldBlock => TcpOutcome::TimedOut,
            ErrorKind::ConnectionRefused | ErrorKind::ConnectionReset => TcpOutcome::Refused,
            _ => TcpOutcome::OtherError,
        },
    }
}

/// Build an `ureq::Agent` that always connects to `override_ips` while keeping
/// the real URL hostname for TLS SNI and the HTTP `Host` header.
fn agent_for_ips(override_ips: Vec<IpAddr>, timeout: Duration) -> ureq::Agent {
    let resolver = move |netloc: &str| -> io::Result<Vec<SocketAddr>> {
        let port = netloc
            .rsplit_once(':')
            .and_then(|(_, p)| p.parse::<u16>().ok())
            .unwrap_or(443);
        if override_ips.is_empty() {
            return Err(io::Error::new(ErrorKind::NotFound, "no candidate IPs"));
        }
        Ok(override_ips.iter().map(|ip| SocketAddr::new(*ip, port)).collect())
    };

    ureq::AgentBuilder::new()
        .timeout(timeout)
        .max_idle_connections(0)
        .redirects(0)
        .resolver(resolver)
        .build()
}

/// Build a TLS-version-pinned agent (1.2 or 1.3) that connects to `override_ips`.
/// Used after the cert-verified probe to detect TLS version skew (C6).
fn agent_tls_version(
    override_ips: Vec<IpAddr>,
    versions: &[&'static SupportedProtocolVersion],
    timeout: Duration,
) -> ureq::Agent {
    let resolver = move |netloc: &str| -> io::Result<Vec<SocketAddr>> {
        let port = netloc
            .rsplit_once(':')
            .and_then(|(_, p)| p.parse::<u16>().ok())
            .unwrap_or(443);
        Ok(override_ips.iter().map(|ip| SocketAddr::new(*ip, port)).collect())
    };

    let mut tls = ClientConfig::builder_with_protocol_versions(versions)
        .with_root_certificates(rustls::RootCertStore::empty())
        .with_no_client_auth();
    tls.dangerous().set_certificate_verifier(Arc::new(AcceptAnyCert));

    ureq::AgentBuilder::new()
        .timeout(timeout)
        .max_idle_connections(0)
        .redirects(0)
        .tls_config(Arc::new(tls))
        .resolver(resolver)
        .build()
}

#[derive(Debug)]
struct AcceptAnyCert;

impl rustls::client::danger::ServerCertVerifier for AcceptAnyCert {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, TlsError> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, TlsError> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, TlsError> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// Classify a transport error received after TCP SYN already succeeded.
pub(crate) fn classify_tls_error(error: &(dyn Error + 'static)) -> (BlockSymptom, String) {
    let detail = error.to_string();
    let mut current = Some(error);
    while let Some(err) = current {
        if let Some(tls_err) = err.downcast_ref::<TlsError>() {
            match tls_err {
                TlsError::InvalidCertificate(_) => return (BlockSymptom::TlsMitm, detail),
                TlsError::AlertReceived(rustls::AlertDescription::ProtocolVersion) => {
                    return (BlockSymptom::TlsVersionSkew, detail);
                }
                TlsError::AlertReceived(_)
                | TlsError::InvalidMessage(_)
                | TlsError::InappropriateHandshakeMessage { .. } => {
                    return (BlockSymptom::SniReset, detail);
                }
                _ => {}
            }
        }
        if let Some(io_err) = err.downcast_ref::<io::Error>() {
            match io_err.kind() {
                ErrorKind::ConnectionReset | ErrorKind::BrokenPipe | ErrorKind::UnexpectedEof => {
                    return (BlockSymptom::SniReset, detail);
                }
                ErrorKind::TimedOut | ErrorKind::WouldBlock => {
                    return (BlockSymptom::SniDrop, detail);
                }
                _ => {}
            }
            current = io_err.get_ref().map(|inner| inner as &(dyn Error + 'static));
            continue;
        }
        current = err.source();
    }

    let lower = detail.to_ascii_lowercase();
    if lower.contains("certificate") || lower.contains("cert") {
        (BlockSymptom::TlsMitm, detail)
    } else if lower.contains("reset") || lower.contains("eof") || lower.contains("broken pipe") {
        (BlockSymptom::SniReset, detail)
    } else if lower.contains("timed out") || lower.contains("timeout") {
        (BlockSymptom::SniDrop, detail)
    } else {
        (BlockSymptom::UnknownError, detail)
    }
}

/// Probe HTTPS over explicit `ips` with full certificate validation and optional
/// >16 KB body read (to catch C5 `StreamFreeze16k`).
pub fn probe_https_over_ips(domain: &str, ips: &[IpAddr], check_stream_16k: bool) -> (BlockSymptom, String) {
    if ips.is_empty() {
        return (BlockSymptom::DnsNxdomain, "no IPs".to_string());
    }

    // 1. Check TCP SYN first on at least one candidate IP so we can separate L3/L4 bans from DPI.
    let mut connected_ips = Vec::new();
    let mut saw_refused = false;
    let mut saw_timeout = false;

    for ip in ips.iter().take(3) {
        if is_cancelled() {
            return (BlockSymptom::UnknownError, "cancelled".to_string());
        }
        match probe_tcp_syn(*ip, 443) {
            TcpOutcome::Connected => connected_ips.push(*ip),
            TcpOutcome::TimedOut => saw_timeout = true,
            TcpOutcome::Refused => saw_refused = true,
            TcpOutcome::OtherError => {}
        }
    }

    if connected_ips.is_empty() {
        return if saw_refused && !saw_timeout {
            (BlockSymptom::TcpPortBlock, "TCP SYN refused on :443".to_string())
        } else {
            (
                BlockSymptom::IpBlackhole,
                "TCP SYN timed out on all tested IPs".to_string(),
            )
        };
    }

    // 2. Cert-verified HTTPS request on connected IPs.
    let timeout = if check_stream_16k { STREAM_TIMEOUT } else { HTTP_TIMEOUT };
    let agent = agent_for_ips(connected_ips.clone(), timeout);
    let url = format!("https://{domain}/");
    let started = Instant::now();

    let resp = match agent.get(&url).call() {
        Ok(r) | Err(ureq::Error::Status(_, r)) => r,
        Err(e) => return classify_tls_error(&e),
    };

    // Detect ISP blockpage redirect even over HTTPS (rare, but happens on MITM/proxies).
    if let Some(location) = resp.header("location") {
        if is_blockpage_location(location) {
            return (
                BlockSymptom::HttpHostBlock,
                format!("redirect to blockpage: {}", location),
            );
        }
    }

    // 3. Optional 16KB stream freeze check: read up to STREAM_MIN_BYTES of response body.
    if check_stream_16k {
        let mut reader = resp.into_reader();
        let mut buf = [0u8; 4096];
        let mut total_read = 0usize;
        loop {
            if is_cancelled() || total_read >= STREAM_MIN_BYTES {
                break;
            }
            match reader.read(&mut buf) {
                Ok(0) => break, // Clean EOF (e.g. small 404/204 page on bare googlevideo.com)
                Ok(n) => total_read += n,
                Err(e) => {
                    return match e.kind() {
                        ErrorKind::TimedOut | ErrorKind::WouldBlock | ErrorKind::ConnectionReset => (
                            BlockSymptom::StreamFreeze16k,
                            format!("stalled/reset after {} bytes ({})", total_read, e),
                        ),
                        _ => (BlockSymptom::StreamFreeze16k, format!("body read failed: {}", e)),
                    };
                }
            }
        }
    }

    (
        BlockSymptom::NotBlocked,
        format!("OK ({} ms)", started.elapsed().as_millis()),
    )
}

/// Probe plain HTTP/80 to detect ISP blockpages / HTTP Host DPI (C3).
pub fn probe_http_over_ips(domain: &str, ips: &[IpAddr]) -> (BlockSymptom, String) {
    if ips.is_empty() {
        return (BlockSymptom::DnsNxdomain, "no IPs".to_string());
    }
    let agent = agent_for_ips(ips.to_vec(), HTTP_TIMEOUT);
    let url = format!("http://{domain}/");
    match agent.get(&url).call() {
        Ok(r) | Err(ureq::Error::Status(_, r)) => {
            if let Some(loc) = r.header("location") {
                if is_blockpage_location(loc) {
                    return (
                        BlockSymptom::HttpHostBlock,
                        format!("HTTP redirect to blockpage: {}", loc),
                    );
                }
            }
            (BlockSymptom::NotBlocked, format!("HTTP {}", r.status()))
        }
        Err(e) => {
            let (sym, detail) = classify_tls_error(&e);
            let mapped = match sym {
                BlockSymptom::SniReset | BlockSymptom::SniDrop => BlockSymptom::HttpHostBlock,
                other => other,
            };
            (mapped, detail)
        }
    }
}

/// Check if TLS 1.2 works while TLS 1.3 is blocked (or vice versa) — C6.
pub fn check_tls_version_skew(domain: &str, ips: &[IpAddr]) -> bool {
    if ips.is_empty() {
        return false;
    }
    let url = format!("https://{domain}/");
    let t12 = agent_tls_version(ips.to_vec(), &[&version::TLS12], HTTP_TIMEOUT)
        .get(&url)
        .call();
    let t13 = agent_tls_version(ips.to_vec(), &[&version::TLS13], HTTP_TIMEOUT)
        .get(&url)
        .call();

    let ok12 = matches!(t12, Ok(_) | Err(ureq::Error::Status(_, _)));
    let ok13 = matches!(t13, Ok(_) | Err(ureq::Error::Status(_, _)));
    ok12 != ok13
}

/// Probe QUIC (UDP/443) using the existing RFC 9000 QUIC Initial builder from `autotune::quic`.
pub fn probe_quic_over_ips(domain: &str, ips: &[IpAddr]) -> bool {
    for ip in ips.iter().take(2) {
        if is_cancelled() {
            return false;
        }
        let addr = SocketAddr::new(*ip, 443);
        if quic::probe_quic(addr, domain, 1, Duration::from_secs(2)) == ProbeOutcome::Reply {
            return true;
        }
    }
    false
}

/// Send an RFC 5389 STUN Binding Request (20 bytes) over UDP to verify that
/// voice/WebRTC/game UDP traffic is not silently dropped (B3).
pub fn probe_udp_stun(ips: &[IpAddr], port: u16) -> bool {
    // STUN Binding Request: type=0x0001, len=0x0000, magic=0x2112A442, txn_id=12 bytes
    const STUN_REQ: [u8; 20] = [
        0x00, 0x01, 0x00, 0x00, // Binding Request, length 0
        0x21, 0x12, 0xa4, 0x42, // Magic cookie
        0x5a, 0x41, 0x50, 0x52, // "ZAPR"
        0x45, 0x54, 0x53, 0x4f, // "ETSO"
        0x4c, 0x56, 0x45, 0x52, // "LVER"
    ];

    for ip in ips.iter().take(2) {
        if is_cancelled() {
            return false;
        }
        let bind_addr = match ip {
            IpAddr::V4(_) => "0.0.0.0:0",
            IpAddr::V6(_) => "[::]:0",
        };
        let Ok(sock) = UdpSocket::bind(bind_addr) else {
            continue;
        };
        let _ = sock.set_read_timeout(Some(STUN_TIMEOUT));
        let _ = sock.set_write_timeout(Some(STUN_TIMEOUT));
        let target = SocketAddr::new(*ip, port);
        if sock.send_to(&STUN_REQ, target).is_err() {
            continue;
        }
        let mut resp = [0u8; 256];
        if let Ok((n, _)) = sock.recv_from(&mut resp) {
            // Valid STUN Binding Response (0x0101) with matching magic cookie + txn_id
            if n >= 20 && resp[0] == 0x01 && resp[1] == 0x01 && resp[4..20] == STUN_REQ[4..20] {
                return true;
            }
        }
    }
    false
}

/// Full baseline diagnosis for one [`SolverTarget`] (run *without* zapret active).
pub fn diagnose_target(target: &SolverTarget, in_hostlists: bool) -> DomainDiagnosis {
    let dns = dns_probe::diagnose_dns(&target.domain);
    let mut secondary = Vec::new();
    let mut fixed_by_doh_alone = false;

    if let Some(dns_sym) = dns.symptom {
        secondary.push(dns_sym);
    }

    // Voice / UDP STUN target path (e.g. Discord voice / Games UDP).
    if target.role == TargetRole::VoiceUdp {
        let port = target.udp_port.unwrap_or(19302);
        let ips = if !dns.doh_ips.is_empty() {
            &dns.doh_ips
        } else {
            &dns.system_ips
        };
        let udp_ok = probe_udp_stun(ips, port);
        let (primary, detail) = if udp_ok {
            (BlockSymptom::NotBlocked, format!("UDP STUN :{} OK", port))
        } else if let Some(dns_sym) = dns.symptom {
            (dns_sym, format!("DNS issue + UDP STUN :{} failed", port))
        } else {
            (
                BlockSymptom::UdpQuicDrop,
                format!("UDP STUN :{} dropped (voice/game UDP blocked)", port),
            )
        };
        return DomainDiagnosis {
            domain: target.domain.clone(),
            role: target.role,
            primary_symptom: primary,
            secondary_symptoms: secondary,
            system_ips: dns.system_ips,
            doh_ips: dns.doh_ips,
            fixed_by_doh_alone: false,
            missing_from_lists: false,
            detail,
        };
    }

    let check_16k = target.role == TargetRole::MediaStream;

    // Probe using system IPs first (if any).
    let (sys_sym, sys_detail) = if !dns.system_ips.is_empty() {
        probe_https_over_ips(&target.domain, &dns.system_ips, check_16k)
    } else if let Some(dns_sym) = dns.symptom {
        (dns_sym, dns.detail.clone())
    } else {
        // Both system DNS and DoH returned no records (e.g. bare apex domain without A/AAAA).
        (
            BlockSymptom::UnknownError,
            "no A/AAAA records (system & DoH empty)".to_string(),
        )
    };

    // Check IPv6 trap (A4): system DNS gave IPv6 that failed, while IPv4 succeeds.
    if sys_sym != BlockSymptom::NotBlocked {
        let has_v6 = dns.system_ips.iter().any(|ip| ip.is_ipv6());
        let v4_ips: Vec<IpAddr> = dns
            .system_ips
            .iter()
            .chain(dns.doh_ips.iter())
            .copied()
            .filter(|ip| ip.is_ipv4() && !dns_probe::is_sinkhole_or_private(*ip))
            .collect();
        if has_v6 && !v4_ips.is_empty() {
            let (v4_sym, _) = probe_https_over_ips(&target.domain, &v4_ips, check_16k);
            if v4_sym == BlockSymptom::NotBlocked {
                return DomainDiagnosis {
                    domain: target.domain.clone(),
                    role: target.role,
                    primary_symptom: BlockSymptom::Ipv6Trap,
                    secondary_symptoms: secondary,
                    system_ips: dns.system_ips,
                    doh_ips: dns.doh_ips,
                    fixed_by_doh_alone: false,
                    missing_from_lists: !in_hostlists,
                    detail: "IPv6 failed while IPv4 succeeded".to_string(),
                };
            }
        }
    }

    // If DNS was poisoned/broken (or system IPs failed with MITM/blackhole) and we have DoH IPs,
    // probe directly over DoH IPs to separate DNS filtering from DPI!
    let (mut primary, mut detail) = (sys_sym, sys_detail);
    let should_try_doh = dns.symptom.is_some()
        || matches!(
            primary,
            BlockSymptom::TlsMitm | BlockSymptom::IpBlackhole | BlockSymptom::TcpPortBlock
        );

    if should_try_doh && !dns.doh_ips.is_empty() {
        let (doh_sym, doh_detail) = probe_https_over_ips(&target.domain, &dns.doh_ips, check_16k);
        if doh_sym == BlockSymptom::NotBlocked {
            // Bypassing system DNS alone fixed the domain!
            fixed_by_doh_alone = true;
            primary = dns.symptom.unwrap_or(BlockSymptom::DnsPoisoning);
            detail = format!("Fixed by DoH IP directly ({})", doh_detail);
        } else {
            // Even on clean DoH IPs it's still blocked — report the real underlying DPI/IP symptom,
            // keeping the DNS symptom in `secondary_symptoms` so both fixes are recommended.
            primary = doh_sym;
            detail = format!("DoH IP still blocked: {}", doh_detail);
        }
    }

    // Detect TLS version skew (C6) if we hit a DPI reset/drop.
    if matches!(primary, BlockSymptom::SniReset | BlockSymptom::SniDrop) {
        let ips = if !dns.doh_ips.is_empty() {
            &dns.doh_ips
        } else {
            &dns.system_ips
        };
        if check_tls_version_skew(&target.domain, ips) {
            secondary.push(BlockSymptom::TlsVersionSkew);
        }
    }

    // Optional HTTP/80 check for ISP blockpages (C3).
    if target.check_http && primary == BlockSymptom::NotBlocked {
        let ips = if !dns.system_ips.is_empty() {
            &dns.system_ips
        } else {
            &dns.doh_ips
        };
        let (http_sym, http_detail) = probe_http_over_ips(&target.domain, ips);
        if http_sym != BlockSymptom::NotBlocked {
            secondary.push(http_sym);
            detail = format!("HTTPS OK, HTTP issue: {}", http_detail);
        }
    }

    // Optional QUIC check (B3).
    if target.check_quic {
        let ips = if !dns.doh_ips.is_empty() {
            &dns.doh_ips
        } else {
            &dns.system_ips
        };
        if !ips.is_empty() && !probe_quic_over_ips(&target.domain, ips) {
            if primary == BlockSymptom::NotBlocked {
                primary = BlockSymptom::UdpQuicDrop;
                detail = "TCP/TLS OK, but QUIC (UDP/443) dropped".to_string();
            } else if !secondary.contains(&BlockSymptom::UdpQuicDrop) {
                secondary.push(BlockSymptom::UdpQuicDrop);
            }
        }
    }

    // Track D1 (`DomainNotInLists`) when the domain is blocked by DPI and missing from hostlists.
    let missing_from_lists = primary != BlockSymptom::NotBlocked && primary.is_dpi_solvable() && !in_hostlists;
    if missing_from_lists && !secondary.contains(&BlockSymptom::DomainNotInLists) {
        secondary.push(BlockSymptom::DomainNotInLists);
    }

    DomainDiagnosis {
        domain: target.domain.clone(),
        role: target.role,
        primary_symptom: primary,
        secondary_symptoms: secondary,
        system_ips: dns.system_ips,
        doh_ips: dns.doh_ips,
        fixed_by_doh_alone,
        missing_from_lists,
        detail,
    }
}

/// Fast verification probe used while a candidate zapret strategy/tactic is running.
pub fn verify_target_under_tactic(target: &SolverTarget, diag: &DomainDiagnosis) -> bool {
    let ips = diag.effective_ips();
    if ips.is_empty() {
        return false;
    }

    match target.role {
        TargetRole::VoiceUdp => probe_udp_stun(&ips, target.udp_port.unwrap_or(19302)),
        TargetRole::MediaStream => {
            let (sym, _) = probe_https_over_ips(&target.domain, &ips, true);
            sym == BlockSymptom::NotBlocked
        }
        TargetRole::Web => {
            let (sym, _) = probe_https_over_ips(&target.domain, &ips, false);
            sym == BlockSymptom::NotBlocked
        }
    }
}

pub(crate) fn is_blockpage_location(location: &str) -> bool {
    let lower = location.to_ascii_lowercase();
    BLOCKPAGE_MARKERS.iter().any(|m| lower.contains(m))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_isp_blockpage_redirects() {
        assert!(is_blockpage_location("http://warning.rt.ru/?id=123"));
        assert!(is_blockpage_location("https://isp.example/blockpage?url=foo"));
        assert!(!is_blockpage_location("https://www.youtube.com/"));
    }

    #[test]
    fn classifies_io_errors_into_dpi_symptoms() {
        let rst = io::Error::new(ErrorKind::ConnectionReset, "connection reset by peer");
        assert_eq!(classify_tls_error(&rst).0, BlockSymptom::SniReset);

        let timeout = io::Error::new(ErrorKind::TimedOut, "operation timed out");
        assert_eq!(classify_tls_error(&timeout).0, BlockSymptom::SniDrop);
    }
}
