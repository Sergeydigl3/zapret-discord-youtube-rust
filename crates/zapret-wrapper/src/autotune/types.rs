#[derive(Debug, Clone, PartialEq)]
pub enum CheckStatus {
    Pass,
    Fail,
    Skip,
    /// The peer explicitly rejected this TLS version with a protocol_version alert.
    Unsupported,
    /// HTTPS succeeded, but the server did not advertise a usable HTTP/3 endpoint.
    NotAdvertised,
    /// A network failure whose cause could not be established.
    Unknown,
    Error,
}

impl CheckStatus {
    /// These checks do not count against success, but cannot establish it alone.
    pub fn is_excluded(&self) -> bool {
        matches!(self, Self::Skip | Self::Unsupported | Self::NotAdvertised)
    }

    /// Combine checks without treating an empty or entirely excluded set as success.
    pub fn aggregate<'a>(statuses: impl IntoIterator<Item = &'a Self>) -> Self {
        statuses
            .into_iter()
            .max_by_key(|status| match status {
                Self::Error => 6,
                Self::Fail => 5,
                Self::Unknown => 4,
                Self::Pass => 3,
                Self::NotAdvertised => 2,
                Self::Unsupported => 1,
                Self::Skip => 0,
            })
            .cloned()
            .unwrap_or(Self::Skip)
    }
}

/// Protocol switches accepted by `--autotune-protocols`, in help order.
pub const PROTOCOL_NAMES: &[&str] = &["http", "tls12", "tls13", "quic"];

#[derive(Debug, Clone)]
pub struct AutotuneConfig {
    pub preset_indices: Vec<usize>,
    pub num_requests: usize,
    pub check_http: bool,
    pub check_tls12: bool,
    pub check_tls13: bool,
    pub check_quic: bool,
    pub strategy_indices: Vec<usize>,
}

impl Default for AutotuneConfig {
    fn default() -> Self {
        Self {
            preset_indices: vec![0],
            num_requests: 2,
            check_http: false,
            check_tls12: true,
            check_tls13: true,
            check_quic: true,
            strategy_indices: Vec::new(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct DomainCheckResult {
    pub domain: String,
    pub alive: CheckStatus,
    pub http: CheckStatus,
    pub tls12: CheckStatus,
    pub tls13: CheckStatus,
    pub quic: CheckStatus,
    /// Whether applicable selected protocols passed without a strategy, with at least one Pass.
    pub baseline_pass: bool,
    #[allow(dead_code)]
    pub detail: String,
}

#[derive(Debug, Clone)]
pub struct StrategyCheckResult {
    pub strategy_name: String,
    pub domains_pass: Vec<String>,
    pub domains_fail: Vec<String>,
    pub works: bool,
    pub protocols_working: Vec<String>,
    pub domain_checks: Vec<DomainProtocolCheck>,
}

#[derive(Debug, Clone)]
pub struct DomainProtocolCheck {
    pub domain: String,
    pub http: CheckStatus,
    pub tls12: CheckStatus,
    pub tls13: CheckStatus,
    pub quic: CheckStatus,
}

impl DomainProtocolCheck {
    /// Excluded protocols are neutral; success requires at least one Pass and no failed or unknown checks.
    pub fn passes(&self) -> bool {
        CheckStatus::aggregate([&self.http, &self.tls12, &self.tls13, &self.quic]) == CheckStatus::Pass
    }

    pub(crate) fn failed(config: &AutotuneConfig, domain: &str) -> Self {
        let status = |enabled| if enabled { CheckStatus::Error } else { CheckStatus::Skip };
        Self {
            domain: domain.to_string(),
            http: status(config.check_http),
            tls12: status(config.check_tls12),
            tls13: status(config.check_tls13),
            quic: status(config.check_quic),
        }
    }
}

impl StrategyCheckResult {
    pub fn total(&self) -> usize {
        self.domains_pass.len() + self.domains_fail.len()
    }
    pub fn score(&self) -> usize {
        self.domains_pass.len()
    }
    pub(crate) fn from_checks(name: &str, domain_checks: Vec<DomainProtocolCheck>) -> Self {
        let (passed, failed): (Vec<_>, Vec<_>) = domain_checks.iter().partition(|check| check.passes());
        let domains_pass: Vec<String> = passed.into_iter().map(|check| check.domain.clone()).collect();
        let domains_fail: Vec<String> = failed.into_iter().map(|check| check.domain.clone()).collect();
        let protocols_working = [
            (
                "HTTP",
                CheckStatus::aggregate(domain_checks.iter().map(|check| &check.http)),
            ),
            (
                "TLS12",
                CheckStatus::aggregate(domain_checks.iter().map(|check| &check.tls12)),
            ),
            (
                "TLS13",
                CheckStatus::aggregate(domain_checks.iter().map(|check| &check.tls13)),
            ),
            (
                "QUIC",
                CheckStatus::aggregate(domain_checks.iter().map(|check| &check.quic)),
            ),
        ]
        .into_iter()
        .filter(|(_, status)| *status == CheckStatus::Pass)
        .map(|(name, _)| name.to_string())
        .collect();
        Self {
            strategy_name: name.to_string(),
            works: !domains_pass.is_empty() && domains_fail.is_empty(),
            domains_pass,
            domains_fail,
            protocols_working,
            domain_checks,
        }
    }
    pub fn failed(name: &str, domains: &[String], config: &AutotuneConfig) -> Self {
        Self {
            strategy_name: name.to_string(),
            domains_pass: Vec::new(),
            domains_fail: domains.to_vec(),
            works: false,
            protocols_working: Vec::new(),
            domain_checks: domains
                .iter()
                .map(|domain| DomainProtocolCheck::failed(config, domain))
                .collect(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct PresetResult {
    pub preset_name: String,
    pub domain_checks: Vec<DomainCheckResult>,
    pub strategy_results: Vec<StrategyCheckResult>,
}

/// A protocol proven applicable anywhere in this sweep cannot be excluded by
/// another measurement of the same domain. Reconcile both earlier and later
/// results before ranking, without turning contradictory evidence into success.
pub(crate) fn reconcile_support(results: &mut [PresetResult]) {
    let mut support = std::collections::HashMap::<String, [bool; 3]>::new();
    for preset in results.iter() {
        let baseline = preset
            .domain_checks
            .iter()
            .map(|check| (&check.domain, &check.tls12, &check.tls13, &check.quic));
        let strategies = preset
            .strategy_results
            .iter()
            .flat_map(|strategy| &strategy.domain_checks)
            .map(|check| (&check.domain, &check.tls12, &check.tls13, &check.quic));
        for (domain, tls12, tls13, quic) in baseline.chain(strategies) {
            let observed = support.entry(domain.clone()).or_default();
            observed[0] |= *tls12 == CheckStatus::Pass;
            observed[1] |= *tls13 == CheckStatus::Pass;
            // A failed QUIC probe still establishes that a usable endpoint was advertised.
            observed[2] |= matches!(quic, CheckStatus::Pass | CheckStatus::Fail);
        }
    }

    let reconcile = |domain: &str, tls12: &mut CheckStatus, tls13: &mut CheckStatus, quic: &mut CheckStatus| {
        let Some(observed) = support.get(domain) else {
            return false;
        };
        let mut changed = false;
        for (status, applicable, excluded) in [
            (tls12, observed[0], CheckStatus::Unsupported),
            (tls13, observed[1], CheckStatus::Unsupported),
            (quic, observed[2], CheckStatus::NotAdvertised),
        ] {
            if applicable && *status == excluded {
                *status = CheckStatus::Unknown;
                changed = true;
            }
        }
        changed
    };

    for preset in results {
        for check in &mut preset.domain_checks {
            let changed = reconcile(&check.domain, &mut check.tls12, &mut check.tls13, &mut check.quic);
            check.baseline_pass =
                CheckStatus::aggregate([&check.http, &check.tls12, &check.tls13, &check.quic]) == CheckStatus::Pass;
            if changed {
                check.detail = format!(
                    "HTTP:{} TLS1.2:{} TLS1.3:{} QUIC:{}",
                    status_char(&check.http),
                    status_char(&check.tls12),
                    status_char(&check.tls13),
                    status_char(&check.quic)
                );
            }
        }
        for strategy in &mut preset.strategy_results {
            for check in &mut strategy.domain_checks {
                reconcile(&check.domain, &mut check.tls12, &mut check.tls13, &mut check.quic);
            }
            *strategy =
                StrategyCheckResult::from_checks(&strategy.strategy_name, std::mem::take(&mut strategy.domain_checks));
        }
    }
}

#[derive(Debug, Clone)]
pub struct AutotuneResults {
    pub preset_results: Vec<PresetResult>,
    pub common_strategies: Vec<String>, // strategies that work across ALL selected presets
    pub elapsed_secs: u64,
}

pub fn status_str_file(s: &CheckStatus) -> &'static str {
    match s {
        CheckStatus::Pass => "OK",
        CheckStatus::Fail => "FAIL",
        CheckStatus::Skip => "SKIP",
        CheckStatus::Unsupported => "UNSUPPORTED",
        CheckStatus::NotAdvertised => "NOT_ADVERTISED",
        CheckStatus::Unknown => "UNKNOWN",
        CheckStatus::Error => "ERROR",
    }
}

pub fn status_char(s: &CheckStatus) -> &'static str {
    match s {
        CheckStatus::Pass => "OK",
        CheckStatus::Fail => "FAIL",
        CheckStatus::Skip => "-",
        CheckStatus::Unsupported => "UNSUPPORTED",
        CheckStatus::NotAdvertised => "NOT_ADVERTISED",
        CheckStatus::Unknown => "UNKNOWN",
        CheckStatus::Error => "ERR",
    }
}
