use std::io::{self, ErrorKind, Read};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use super::probe::{discover_quic, probe_tls12, probe_tls13, test_http, test_quic, HttpProbe};
use super::types::{status_char, AutotuneConfig, CheckStatus, DomainCheckResult, DomainProtocolCheck};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(4);

/// Connect to a domain, trying every address DNS returned.
fn try_tcp_connect_domain(domain: &str, port: u16) -> Result<TcpStream, io::Error> {
    let addrs = (domain, port).to_socket_addrs()?;
    let mut last_err = io::Error::other("no addresses");
    for addr in addrs {
        match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(stream) => return Ok(stream),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

/// Result to report when a per-domain check thread died before producing one.
///
/// Lives next to [`check_domain`] because this is the module that produces
/// `DomainCheckResult`; the orchestrator only has to ask for it.
pub fn domain_check_error() -> DomainCheckResult {
    DomainCheckResult {
        domain: String::new(),
        alive: CheckStatus::Error,
        http: CheckStatus::Error,
        tls12: CheckStatus::Error,
        tls13: CheckStatus::Error,
        quic: CheckStatus::Error,
        baseline_pass: false,
        detail: "check thread panicked".to_string(),
    }
}

pub fn check_domain_alive(domain: &str) -> CheckStatus {
    let mut stream = match try_tcp_connect_domain(domain, 443) {
        Ok(stream) => stream,
        Err(e) => {
            return match e.kind() {
                ErrorKind::ConnectionReset | ErrorKind::TimedOut => CheckStatus::Fail,
                ErrorKind::AddrNotAvailable => CheckStatus::Error,
                _ => CheckStatus::Skip,
            };
        }
    };

    let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
    let mut buf = [0u8; 1];
    match stream.read(&mut buf) {
        Err(e) if e.kind() == ErrorKind::ConnectionReset => CheckStatus::Fail,
        _ => CheckStatus::Pass,
    }
}

/// Measure protocols before and during each strategy. QUIC endpoints come from
/// HTTPS response headers, including when TLS is not selected for scoring.
/// TCP reachability remains a separate diagnostic and never gates these probes.
pub(crate) fn check_protocols(config: &AutotuneConfig, domain: &str) -> DomainProtocolCheck {
    std::thread::scope(|scope| {
        let http = config
            .check_http
            .then(|| scope.spawn(|| test_http(domain, config.num_requests)));
        let spawn_tls = |enabled: bool, probe: fn(&str, usize) -> HttpProbe| {
            enabled.then(|| {
                scope.spawn(move || {
                    if super::cancel::is_cancelled() {
                        return HttpProbe::failed(CheckStatus::Error);
                    }
                    probe(domain, config.num_requests)
                })
            })
        };
        let tls12 = spawn_tls(config.check_tls12, probe_tls12);
        let tls13 = spawn_tls(config.check_tls13, probe_tls13);
        let join_tls = |handle: Option<std::thread::ScopedJoinHandle<'_, HttpProbe>>| {
            handle.map_or_else(
                || HttpProbe::failed(CheckStatus::Skip),
                |handle| handle.join().unwrap_or_else(|_| HttpProbe::failed(CheckStatus::Error)),
            )
        };
        let tls12 = join_tls(tls12);
        let tls13 = join_tls(tls13);
        let quic = if config.check_quic {
            check_advertised_quic(config, domain, &tls12, &tls13)
        } else {
            CheckStatus::Skip
        };
        DomainProtocolCheck {
            domain: domain.to_string(),
            http: http.map_or(CheckStatus::Skip, |handle| handle.join().unwrap_or(CheckStatus::Error)),
            tls12: tls12.status,
            tls13: tls13.status,
            quic,
        }
    })
}

fn check_advertised_quic(config: &AutotuneConfig, domain: &str, tls12: &HttpProbe, tls13: &HttpProbe) -> CheckStatus {
    if super::cancel::is_cancelled() || config.num_requests == 0 {
        return CheckStatus::Error;
    }
    let discovery = (tls12.quic_endpoints.is_none() && tls13.quic_endpoints.is_none()).then(|| discover_quic(domain));
    let advertisements: Vec<_> = [Some(tls12), Some(tls13), discovery.as_ref()]
        .into_iter()
        .flatten()
        .filter_map(|probe| probe.quic_endpoints.as_ref())
        .collect();
    if advertisements.is_empty() {
        return if super::cancel::is_cancelled() {
            CheckStatus::Error
        } else {
            CheckStatus::Unknown
        };
    }
    let mut endpoints = Vec::new();
    for endpoint in advertisements.into_iter().flatten() {
        if !endpoints.contains(endpoint) {
            endpoints.push(endpoint.clone());
        }
    }
    if endpoints.is_empty()
        && [Some(tls12), Some(tls13), discovery.as_ref()]
            .into_iter()
            .flatten()
            .any(|probe| probe.quic_advertised)
    {
        return CheckStatus::Unknown;
    }
    test_quic(domain, &endpoints, config.num_requests)
}

pub fn check_domain(config: &AutotuneConfig, domain: &str) -> DomainCheckResult {
    let (alive, protocols) = std::thread::scope(|scope| {
        let alive = scope.spawn(|| {
            if super::cancel::is_cancelled() {
                return CheckStatus::Error;
            }
            check_domain_alive(domain)
        });
        let protocols = check_protocols(config, domain);
        (alive.join().unwrap_or(CheckStatus::Error), protocols)
    });
    let baseline_pass = protocols.passes();

    let detail = format!(
        "HTTP:{} TLS1.2:{} TLS1.3:{} QUIC:{}",
        status_char(&protocols.http),
        status_char(&protocols.tls12),
        status_char(&protocols.tls13),
        status_char(&protocols.quic)
    );

    DomainCheckResult {
        domain: domain.to_string(),
        alive,
        http: protocols.http,
        tls12: protocols.tls12,
        tls13: protocols.tls13,
        quic: protocols.quic,
        baseline_pass,
        detail,
    }
}
