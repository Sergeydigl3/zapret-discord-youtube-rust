//! DNS comparison probe: system resolver vs DNS-over-HTTPS (RFC 8484).
//!
//! Queries Cloudflare (`1.1.1.1`), Google (`8.8.8.8`), and Quad9 (`9.9.9.9`)
//! directly by IP over HTTPS using RFC 8484 `application/dns-message` wire
//! format, so DoH works even when the system DNS is completely broken or
//! hijacked.

use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};
use std::time::Duration;

use super::types::BlockSymptom;

const DOH_TIMEOUT: Duration = Duration::from_secs(3);

/// DoH endpoints addressed by literal IP so they never depend on system DNS.
const DOH_ENDPOINTS: &[&str] = &[
    "https://1.1.1.1/dns-query",
    "https://8.8.8.8/dns-query",
    "https://9.9.9.9/dns-query",
];

const QTYPE_A: u16 = 1;
const QTYPE_AAAA: u16 = 28;

/// Result of comparing system DNS against DoH for one domain.
#[derive(Debug, Clone)]
pub struct DnsComparison {
    pub system_ips: Vec<IpAddr>,
    pub doh_ips: Vec<IpAddr>,
    pub doh_reachable: bool,
    pub symptom: Option<BlockSymptom>,
    pub detail: String,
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
        if let Some(mut v4) = query_doh_record(&agent, endpoint, domain, QTYPE_A) {
            // Also fetch AAAA opportunistically; failure is non-fatal.
            if let Some(v6) = query_doh_record(&agent, endpoint, domain, QTYPE_AAAA) {
                v4.extend(v6);
            }
            return Some(dedup_ips(v4));
        }
    }
    None
}

/// Compare system DNS and DoH for `domain` and classify DNS-layer blocks (A1–A3).
pub fn diagnose_dns(domain: &str) -> DnsComparison {
    let sys_res = resolve_system(domain);
    let doh_res = resolve_doh(domain);

    let doh_reachable = doh_res.is_some();
    let doh_ips = doh_res.unwrap_or_default();

    let (system_ips, sys_err) = match sys_res {
        Ok(ips) => (ips, None),
        Err(e) => (Vec::new(), Some(e)),
    };

    // Case 1: System DNS returned sinkhole/private/bogus IPs while DoH returned public IPs.
    let sys_has_bogus = system_ips.iter().any(|ip| is_sinkhole_or_private(*ip));
    let doh_has_public = doh_ips.iter().any(|ip| !is_sinkhole_or_private(*ip));

    if sys_has_bogus && doh_has_public {
        return DnsComparison {
            detail: format!("system={:?} vs doh={:?}", system_ips, doh_ips),
            system_ips,
            doh_ips,
            doh_reachable,
            symptom: Some(BlockSymptom::DnsPoisoning),
        };
    }

    // Case 2: System DNS returned empty/NXDOMAIN/timeout while DoH returned valid IPs.
    if system_ips.is_empty() && doh_has_public {
        let is_timeout = sys_err.as_deref().is_some_and(|e| {
            let lower = e.to_ascii_lowercase();
            lower.contains("timed out") || lower.contains("timeout") || lower.contains("try again")
        });
        let symptom = if is_timeout {
            BlockSymptom::DnsHijackTimeout
        } else {
            BlockSymptom::DnsNxdomain
        };
        return DnsComparison {
            detail: format!(
                "system_err={} doh={:?}",
                sys_err.as_deref().unwrap_or("empty"),
                doh_ips
            ),
            system_ips,
            doh_ips,
            doh_reachable,
            symptom: Some(symptom),
        };
    }

    // Case 3: System DNS returned bogus IP even if DoH was unreachable.
    if sys_has_bogus {
        return DnsComparison {
            detail: format!("system returned sinkhole/private IP: {:?}", system_ips),
            system_ips,
            doh_ips,
            doh_reachable,
            symptom: Some(BlockSymptom::DnsPoisoning),
        };
    }

    DnsComparison {
        detail: format!("sys={} doh={}", system_ips.len(), doh_ips.len()),
        system_ips,
        doh_ips,
        doh_reachable,
        symptom: None,
    }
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
pub(crate) fn build_dns_query(domain: &str, qtype: u16) -> Option<Vec<u8>> {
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
pub(crate) fn parse_dns_response(buf: &[u8]) -> Option<Vec<IpAddr>> {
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
        // Craft a minimal valid response echoing the question and adding 1 A record (142.250.74.78)
        let mut resp = query.clone();
        resp[2] = 0x81; // QR=1, RD=1
        resp[3] = 0x80; // RA=1, RCODE=0
        resp[7] = 1; // ANCOUNT=1
        // Answer: pointer to offset 12 (0xc0, 0x0c), TYPE=A, CLASS=IN, TTL=60, RDLEN=4, IP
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
        assert!(!is_sinkhole_or_private(IpAddr::V4(Ipv4Addr::new(1, 1, 1, 1))));
        assert!(!is_sinkhole_or_private(IpAddr::V4(Ipv4Addr::new(142, 250, 74, 78))));
    }
}
