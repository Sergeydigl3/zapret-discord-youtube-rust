//! Decision tree that turns baseline diagnoses into an ordered tactic plan and
//! manual recommendations. See `SolveTypes.md`.

use std::collections::HashSet;

use super::presets::SolverProfile;
use super::types::{BlockSymptom, DomainDiagnosis, ManualAdvice, SolverConfig, SolverPresetKind, TargetRole};

/// Concrete plan generated from baseline symptoms.
#[derive(Debug, Clone)]
pub struct SolvePlan {
    /// Indices into `profile.targets` / `diagnoses` that zapret tactics can improve.
    pub solvable_indices: Vec<usize>,
    /// Domains affected by DNS poisoning/hijacking/NXDOMAIN (A1-A3) for ZapretDoH auto-solving.
    pub dns_affected_domains: Vec<String>,
    /// Domains missing from hostlists (D1) that should be temporarily added during tests.
    pub missing_user_domains: Vec<String>,
    /// Ordered list of strategy filenames to try (diverse classes first).
    pub candidate_strategies: Vec<String>,
    /// Whether to sweep `YoutubeWsMode` (C5 / `googlevideo.com`).
    pub try_youtube_ws: bool,
    /// Whether to try `gamefilter_udp` + Discord UDP fake payloads.
    pub try_discord_voice: bool,
    /// Whether to try `gamefilter_tcp` / `gamefilter_udp` + game fake payloads.
    pub try_gamefilter_tcp: bool,
    pub try_gamefilter_udp: bool,
    /// Whether to check/suggest Linux Discord OpenH264 codec repair (D3).
    pub needs_openh264_fix: bool,
    /// Advice for issues that cannot (or should not) be changed automatically.
    pub manual_advice: Vec<ManualAdvice>,
}

/// Analyze baseline diagnoses and produce a [`SolvePlan`].
pub fn build_plan(
    profile: &SolverProfile,
    diagnoses: &[DomainDiagnosis],
    all_strategies: &[String],
    config: &SolverConfig,
) -> SolvePlan {
    let mut solvable_indices = Vec::new();
    let mut missing_user_domains = Vec::new();
    let mut dns_domains = Vec::new();
    let mut ipv6_domains = Vec::new();
    let mut ip_ban_domains = Vec::new();
    let mut quic_only_domains = Vec::new();
    let mut has_16k_freeze = false;
    let mut has_voice_udp_issue = false;
    let mut has_port_block = false;

    for (idx, d) in diagnoses.iter().enumerate() {
        if d.primary_symptom.is_dns_issue()
            || d.has_symptom(BlockSymptom::DnsPoisoning)
            || d.has_symptom(BlockSymptom::DnsNxdomain)
            || d.has_symptom(BlockSymptom::DnsHijackTimeout)
        {
            dns_domains.push(d.domain.clone());
        }
        if d.primary_symptom == BlockSymptom::Ipv6Trap {
            ipv6_domains.push(d.domain.clone());
        }
        if d.primary_symptom == BlockSymptom::IpBlackhole {
            ip_ban_domains.push(d.domain.clone());
        }
        if d.primary_symptom == BlockSymptom::TcpPortBlock {
            has_port_block = true;
        }
        if d.primary_symptom == BlockSymptom::StreamFreeze16k || d.has_symptom(BlockSymptom::StreamFreeze16k) {
            has_16k_freeze = true;
        }
        if d.role == TargetRole::VoiceUdp && d.is_blocked() {
            has_voice_udp_issue = true;
        }
        if d.primary_symptom == BlockSymptom::UdpQuicDrop && d.role != TargetRole::VoiceUdp {
            quic_only_domains.push(d.domain.clone());
        }

        // Only try zapret strategies on targets that are actually blocked AND not
        // already fixed purely by DoH or blocked at the IP routing layer (B1).
        if d.is_blocked() && !d.fixed_by_doh_alone && d.primary_symptom.is_dpi_solvable() {
            solvable_indices.push(idx);
            if d.missing_from_lists {
                missing_user_domains.push(d.domain.clone());
            }
        }
    }

    let candidate_strategies = select_diverse_strategies(profile.kind, all_strategies, config.max_strategies);

    let try_youtube_ws = profile.try_youtube_ws
        && (has_16k_freeze
            || diagnoses
                .iter()
                .any(|d| d.domain.contains("googlevideo") && d.is_blocked()));

    let try_discord_voice = profile.try_discord_voice
        && (has_voice_udp_issue
            || diagnoses
                .iter()
                .any(|d| d.domain.contains("discord.media") && d.is_blocked()));

    let try_gamefilter_udp = profile.try_gamefilter_udp && (has_voice_udp_issue || !solvable_indices.is_empty());
    let try_gamefilter_tcp = profile.try_gamefilter_tcp && (has_port_block || !solvable_indices.is_empty());

    #[cfg(target_os = "linux")]
    let needs_openh264_fix = profile.kind == SolverPresetKind::Discord && crate::discord::needs_openh264_fix();
    #[cfg(not(target_os = "linux"))]
    let needs_openh264_fix = false;

    let mut manual_advice = Vec::new();
    // Only emit manual DNS instructions upfront when in diagnose-only mode;
    // in full solve mode, the DNS Auto-Solver benchmarks DoH servers and emits
    // AutoFix::EnableDnsProxy (falling back to manual advice only if every DoH fails).
    if !dns_domains.is_empty() && config.diagnose_only {
        manual_advice.push(build_dns_advice(&dns_domains));
    }
    if !ipv6_domains.is_empty() {
        manual_advice.push(build_ipv6_advice(&ipv6_domains));
    }
    if !ip_ban_domains.is_empty() {
        manual_advice.push(build_ip_blackhole_advice(&ip_ban_domains));
    }
    if !quic_only_domains.is_empty() {
        manual_advice.push(build_quic_advice(&quic_only_domains));
    }

    SolvePlan {
        solvable_indices,
        dns_affected_domains: dns_domains,
        missing_user_domains,
        candidate_strategies,
        try_youtube_ws,
        try_discord_voice,
        try_gamefilter_tcp,
        try_gamefilter_udp,
        needs_openh264_fix,
        manual_advice,
    }
}

/// Rank and diversify strategies so the first few attempts cover distinct DPI
/// families (general ALT, fake/tls, multisplit, simple/disorder, service-specific)
/// instead of burning time on near-duplicates.
pub fn select_diverse_strategies(preset: SolverPresetKind, all_strategies: &[String], limit: usize) -> Vec<String> {
    if all_strategies.is_empty() || limit == 0 {
        return Vec::new();
    }

    let mut picked: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    // 1. Prioritize service-named strategies if present for this preset.
    let profile_keywords: &[&str] = match preset {
        SolverPresetKind::YouTube => &["general", "alt", "fake", "multisplit", "youtube"],
        SolverPresetKind::Discord => &["general", "alt", "discord", "fake", "multisplit"],
        SolverPresetKind::Games => &["general", "alt", "fake", "simple"],
        SolverPresetKind::Social | SolverPresetKind::Custom => &["general", "alt", "fake", "multisplit", "disorder"],
    };

    // Pick 1 representative per strategy class first (breadth-first across classes).
    let class_patterns: &[&str] = &[
        "fake",
        "multisplit",
        "multidisorder",
        "disorder",
        "simple",
        "alt",
        "general",
    ];

    for kw in profile_keywords {
        if picked.len() >= limit {
            break;
        }
        if let Some(found) = all_strategies
            .iter()
            .find(|s| s.to_ascii_lowercase().contains(kw) && !seen.contains(*s))
        {
            if seen.insert(found.clone()) {
                picked.push(found.clone());
            }
        }
    }

    for pat in class_patterns {
        if picked.len() >= limit {
            break;
        }
        if let Some(found) = all_strategies
            .iter()
            .find(|s| s.to_ascii_lowercase().contains(pat) && !seen.contains(*s))
        {
            if seen.insert(found.clone()) {
                picked.push(found.clone());
            }
        }
    }

    // 2. Fill remaining slots with `general*` strategies first, then any others.
    for s in all_strategies {
        if picked.len() >= limit {
            break;
        }
        if s.to_ascii_lowercase().starts_with("general") && seen.insert(s.clone()) {
            picked.push(s.clone());
        }
    }
    for s in all_strategies {
        if picked.len() >= limit {
            break;
        }
        if seen.insert(s.clone()) {
            picked.push(s.clone());
        }
    }

    picked
}

pub(crate) fn build_dns_advice(domains: &[String]) -> ManualAdvice {
    let mut steps = vec![
        rust_i18n::t!("solver_advice_dns_affected").replace("{}", &domains.join(", ")),
        rust_i18n::t!("solver_advice_dns_browser").into_owned(),
    ];
    #[cfg(target_os = "linux")]
    steps.push(rust_i18n::t!("solver_advice_dns_linux").into_owned());
    #[cfg(target_os = "windows")]
    steps.push(rust_i18n::t!("solver_advice_dns_windows").into_owned());

    ManualAdvice {
        title: rust_i18n::t!("solver_advice_dns_title").into_owned(),
        steps,
    }
}

fn build_ipv6_advice(domains: &[String]) -> ManualAdvice {
    ManualAdvice {
        title: rust_i18n::t!("solver_advice_ipv6_title").into_owned(),
        steps: vec![
            rust_i18n::t!("solver_advice_ipv6_affected").replace("{}", &domains.join(", ")),
            rust_i18n::t!("solver_advice_ipv6_step").into_owned(),
        ],
    }
}

fn build_ip_blackhole_advice(domains: &[String]) -> ManualAdvice {
    ManualAdvice {
        title: rust_i18n::t!("solver_advice_ipban_title").into_owned(),
        steps: vec![
            rust_i18n::t!("solver_advice_ipban_affected").replace("{}", &domains.join(", ")),
            rust_i18n::t!("solver_advice_ipban_step").into_owned(),
        ],
    }
}

fn build_quic_advice(domains: &[String]) -> ManualAdvice {
    ManualAdvice {
        title: rust_i18n::t!("solver_advice_quic_title").into_owned(),
        steps: vec![
            rust_i18n::t!("solver_advice_quic_affected").replace("{}", &domains.join(", ")),
            rust_i18n::t!("solver_advice_quic_step").into_owned(),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solver::presets::build_profile;

    #[test]
    fn skips_ip_blackhole_and_doh_only_from_dpi_solvables() {
        let profile = build_profile(SolverPresetKind::Social, &[]);
        let diagnoses = vec![
            DomainDiagnosis {
                domain: "t.me".into(),
                role: TargetRole::Web,
                primary_symptom: BlockSymptom::IpBlackhole,
                secondary_symptoms: vec![],
                system_ips: vec![],
                doh_ips: vec![],
                fixed_by_doh_alone: false,
                missing_from_lists: false,
                detail: String::new(),
            },
            DomainDiagnosis {
                domain: "telegram.org".into(),
                role: TargetRole::Web,
                primary_symptom: BlockSymptom::DnsPoisoning,
                secondary_symptoms: vec![BlockSymptom::DnsPoisoning],
                system_ips: vec![],
                doh_ips: vec![],
                fixed_by_doh_alone: true,
                missing_from_lists: false,
                detail: String::new(),
            },
            DomainDiagnosis {
                domain: "x.com".into(),
                role: TargetRole::Web,
                primary_symptom: BlockSymptom::SniReset,
                secondary_symptoms: vec![],
                system_ips: vec![],
                doh_ips: vec![],
                fixed_by_doh_alone: false,
                missing_from_lists: true,
                detail: String::new(),
            },
        ];

        let strategies = vec![
            "general (ALT).bat".into(),
            "general (FAKE TLS AUTO).bat".into(),
            "general (SIMPLE FAKE).bat".into(),
        ];
        let plan = build_plan(&profile, &diagnoses, &strategies, &SolverConfig::default());
        assert_eq!(plan.solvable_indices, vec![2]);
        assert_eq!(plan.dns_affected_domains, vec!["telegram.org".to_string()]);
        assert_eq!(plan.missing_user_domains, vec!["x.com".to_string()]);
        assert_eq!(plan.manual_advice.len(), 1); // IP blackhole (DNS is auto-solved via ZapretDoH)
    }

    #[test]
    fn diversifies_strategies_across_classes() {
        let strategies: Vec<String> = vec![
            "general.bat",
            "general (ALT).bat",
            "general (ALT2).bat",
            "general (FAKE TLS AUTO).bat",
            "general (SIMPLE FAKE).bat",
            "general (MULTISPLIT).bat",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        let picked = select_diverse_strategies(SolverPresetKind::YouTube, &strategies, 4);
        assert_eq!(picked.len(), 4);
        assert!(picked.iter().any(|s| s.contains("FAKE")));
        assert!(picked.iter().any(|s| s.contains("MULTISPLIT")));
    }
}
