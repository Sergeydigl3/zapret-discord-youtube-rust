//! HTTP/3 endpoints advertised by a response's Alt-Svc fields (RFC 7838).
//!
//! This is discovery, not a support verdict: an absent or unusable advertisement
//! says nothing about whether the origin supports HTTP/3 through another route.

use std::net::{IpAddr, Ipv6Addr};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct QuicEndpoint {
    /// A DNS name or IP literal, without IPv6 brackets.
    pub host: String,
    pub port: u16,
}

/// Extract usable `h3` alternatives in server preference order, without duplicates.
/// `origin` is the original hostname or IP literal, not a URL. No advertisements
/// are cached here; `ma=0` and `clear` are respected within this response.
pub(super) fn advertised_quic_endpoints(origin: &str, headers: &[&str]) -> Vec<QuicEndpoint> {
    let mut endpoints = Vec::new();
    for header in headers {
        let Some(alternatives) = split_quoted(header, b',') else {
            continue;
        };
        for alternative in alternatives {
            let alternative = trim_ows(alternative);
            // RFC 7838 requires clear to invalidate even alternatives advertised
            // in the same (invalid) response alongside it.
            if alternative == "clear" {
                return Vec::new();
            }
            let Some(endpoint) = parse_alternative(origin, alternative) else {
                continue;
            };
            if !endpoints.contains(&endpoint) {
                endpoints.push(endpoint);
            }
        }
    }
    endpoints
}

fn parse_alternative(origin: &str, alternative: &str) -> Option<QuicEndpoint> {
    let parts = split_quoted(alternative, b';')?;
    let (protocol, authority) = trim_ows(parts.first()?).split_once('=')?;
    if protocol != "h3" {
        return None;
    }
    let authority = unquote(authority)?;
    let mut max_age_seen = false;
    for parameter in &parts[1..] {
        let (name, value) = trim_ows(parameter).split_once('=')?;
        if !is_token(name) {
            return None;
        }
        let value = if value.starts_with('"') {
            unquote(value)?
        } else if is_token(value) {
            value.to_string()
        } else {
            return None;
        };
        if name.eq_ignore_ascii_case("ma") {
            if max_age_seen || value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            // Only freshness at receipt matters; avoid integer overflow for a
            // large but syntactically valid positive max-age.
            if value.bytes().all(|byte| byte == b'0') {
                return None;
            }
            max_age_seen = true;
        }
    }

    let (host, port) = authority.rsplit_once(':')?;
    if port.is_empty() || !port.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let port: u16 = port.parse().ok()?;
    if port == 0 || (host.contains(':') && !host.starts_with('[')) {
        return None;
    }
    let host = normalize_host(if host.is_empty() { origin } else { host })?;
    Some(QuicEndpoint { host, port })
}

fn normalize_host(host: &str) -> Option<String> {
    if let Some(literal) = host.strip_prefix('[').and_then(|host| host.strip_suffix(']')) {
        return literal.parse::<Ipv6Addr>().ok().map(|ip| ip.to_string());
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Some(ip.to_string());
    }
    let name = host.strip_suffix('.').unwrap_or(host);
    if name.is_empty() || name.len() > 253 {
        return None;
    }
    for label in name.split('.') {
        if label.is_empty()
            || label.len() > 63
            || !label.as_bytes().first()?.is_ascii_alphanumeric()
            || !label.as_bytes().last()?.is_ascii_alphanumeric()
            || !label.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return None;
        }
    }
    Some(host.to_ascii_lowercase())
}

fn trim_ows(value: &str) -> &str {
    value.trim_matches([' ', '\t'])
}

/// Split only outside quoted strings; reject malformed quoting and control bytes.
fn split_quoted(value: &str, delimiter: u8) -> Option<Vec<&str>> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut quoted = false;
    let mut escaped = false;
    for (index, byte) in value.bytes().enumerate() {
        if (byte < b' ' && byte != b'\t') || byte == 0x7f {
            return None;
        }
        if escaped {
            escaped = false;
        } else if quoted && byte == b'\\' {
            escaped = true;
        } else if byte == b'"' {
            quoted = !quoted;
        } else if !quoted && byte == delimiter {
            parts.push(&value[start..index]);
            start = index + 1;
        }
    }
    if quoted || escaped {
        return None;
    }
    parts.push(&value[start..]);
    Some(parts)
}

fn unquote(value: &str) -> Option<String> {
    let mut chars = value.strip_prefix('"')?.chars();
    let mut unquoted = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return chars.as_str().is_empty().then_some(unquoted),
            '\\' => unquoted.push(chars.next()?),
            _ => unquoted.push(ch),
        }
    }
    None
}

fn is_token(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(
                    byte,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                )
        })
}
