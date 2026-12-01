//! HTTP and TLS probes.
//!
//! The sweep asks the same question a browser does: "does this site answer?"
//! It does that with `ureq` over the same TLS stack the rest of the program
//! uses, rather than by spawning `curl`. That keeps the check inside Rust:
//! there is no external program to install, no output to parse, and
//! cancellation only has to wait for the current request instead of killing a
//! child process.
//!
//! TLS 1.2 and TLS 1.3 are tested separately, because a strategy may lift one
//! and not the other. Each version gets its own client configuration with only
//! that protocol version enabled.

use std::error::Error;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use ureq::rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use ureq::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use ureq::rustls::{
    version, ClientConfig, DigitallySignedStruct, Error as TlsError, RootCertStore, SignatureScheme,
    SupportedProtocolVersion,
};

use super::alt_svc::{advertised_quic_endpoints, QuicEndpoint};
use super::dns::resolve_domain;
use super::quic;
use super::types::CheckStatus;

const TIMEOUT: Duration = Duration::from_secs(4);

/// Certificate verification off: the probe asks whether the DPI lets the
/// connection through, not whether the site's certificate is valid. Some test
/// domains serve a wildcard certificate that does not match the bare hostname,
/// and a filtering page may present its own certificate; both still mean the
/// connection works.
#[derive(Debug)]
struct AcceptAnyCertificate;

impl ServerCertVerifier for AcceptAnyCertificate {
    fn verify_server_cert(
        &self,
        _end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &CertificateDer<'_>,
        _dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        ureq::rustls::crypto::ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

fn agent_with(versions: &[&'static SupportedProtocolVersion]) -> ureq::Agent {
    let mut tls = ClientConfig::builder_with_protocol_versions(versions)
        .with_root_certificates(RootCertStore::empty())
        .with_no_client_auth();
    tls.dangerous().set_certificate_verifier(Arc::new(AcceptAnyCertificate));

    ureq::AgentBuilder::new()
        .timeout(TIMEOUT)
        // A new connection for every request: a reused one would report the
        // first success again without asking the network anything.
        .max_idle_connections(0)
        .redirects(0)
        .tls_config(Arc::new(tls))
        .build()
}

fn plain_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout(TIMEOUT)
        .max_idle_connections(0)
        .redirects(0)
        .build()
}

/// HTTPS response metadata is also used to discover HTTP/3 endpoints. `None`
/// means no response was received; an empty list means no usable h3 advertisement.
pub(super) struct HttpProbe {
    pub status: CheckStatus,
    pub quic_endpoints: Option<Vec<QuicEndpoint>>,
    pub quic_advertised: bool,
}

impl HttpProbe {
    pub fn failed(status: CheckStatus) -> Self {
        Self {
            status,
            quic_endpoints: None,
            quic_advertised: false,
        }
    }
}

/// Keep typed TLS alerts instead of matching error messages. In particular,
/// handshake_failure can mean incompatible ciphers, so it is not evidence that
/// the TLS version itself is unsupported. io::Error wraps the rustls error in
/// get_ref(); its source() can skip that wrapped error.
fn transport_status(error: &(dyn Error + 'static)) -> CheckStatus {
    let mut current = Some(error);
    while let Some(error) = current {
        if matches!(
            error.downcast_ref::<TlsError>(),
            Some(TlsError::AlertReceived(ureq::rustls::AlertDescription::ProtocolVersion))
        ) {
            return CheckStatus::Unsupported;
        }
        current = if let Some(error) = error.downcast_ref::<std::io::Error>() {
            error.get_ref().map(|inner| inner as &(dyn Error + 'static))
        } else {
            error.source()
        };
    }
    CheckStatus::Unknown
}

/// Any HTTP status confirms a response, including redirects and errors. A
/// transport failure alone cannot distinguish filtering from server failure.
fn request(agent: &ureq::Agent, domain: &str, https: bool, num_requests: usize) -> HttpProbe {
    let mut result = HttpProbe::failed(CheckStatus::Error);
    let scheme = if https { "https" } else { "http" };
    let url = format!("{scheme}://{domain}/");
    for _ in 0..num_requests {
        if super::cancel::is_cancelled() {
            result.status = CheckStatus::Error;
            return result;
        }
        let response = match agent.get(&url).call() {
            Ok(response) | Err(ureq::Error::Status(_, response)) => response,
            Err(error) => {
                result.status = transport_status(&error);
                // A previous successful connection already proved this version
                // works on at least one endpoint; a later rejection is a failure
                // of this run, not grounds for excluding the protocol.
                if result.status == CheckStatus::Unsupported && result.quic_endpoints.is_some() {
                    result.status = CheckStatus::Fail;
                }
                return result;
            }
        };
        result.status = CheckStatus::Pass;
        if https {
            let endpoints = advertised_quic_endpoints(domain, &response.all("alt-svc"));
            result.quic_advertised |= !endpoints.is_empty();
            // Use the latest response: do not resurrect an endpoint withdrawn
            // by a subsequent clear or ma=0 advertisement.
            result.quic_endpoints = Some(endpoints);
        }
    }
    result
}

pub fn test_http(domain: &str, num_requests: usize) -> CheckStatus {
    request(&plain_agent(), domain, false, num_requests).status
}

pub(super) fn probe_tls12(domain: &str, num_requests: usize) -> HttpProbe {
    request(&agent_with(&[&version::TLS12]), domain, true, num_requests)
}

pub(super) fn probe_tls13(domain: &str, num_requests: usize) -> HttpProbe {
    request(&agent_with(&[&version::TLS13]), domain, true, num_requests)
}

pub(crate) fn test_tls13(domain: &str, num_requests: usize) -> bool {
    probe_tls13(domain, num_requests).status == CheckStatus::Pass
}

/// Discovery still works when neither TLS version is selected for scoring.
pub(super) fn discover_quic(domain: &str) -> HttpProbe {
    request(&agent_with(&[&version::TLS13, &version::TLS12]), domain, true, 1)
}

pub(super) fn test_quic(domain: &str, endpoints: &[QuicEndpoint], num_requests: usize) -> CheckStatus {
    if num_requests == 0 || super::cancel::is_cancelled() {
        return CheckStatus::Error;
    }
    if endpoints.is_empty() {
        return CheckStatus::NotAdvertised;
    }
    let mut unanswered = false;
    for endpoint in endpoints {
        let ips = resolve_domain(&endpoint.host);
        for ip in ips {
            if super::cancel::is_cancelled() {
                return CheckStatus::Error;
            }
            let addr = SocketAddr::new(ip, endpoint.port);
            // The alternative address changes the destination, not the origin
            // hostname carried in TLS SNI.
            match quic::probe_quic(addr, domain, num_requests, Duration::from_secs(2)) {
                quic::ProbeOutcome::Reply => return CheckStatus::Pass,
                quic::ProbeOutcome::NoReply => unanswered = true,
                quic::ProbeOutcome::Error => {}
            }
        }
    }
    if super::cancel::is_cancelled() {
        CheckStatus::Error
    } else if unanswered {
        CheckStatus::Fail
    } else {
        CheckStatus::Unknown
    }
}
