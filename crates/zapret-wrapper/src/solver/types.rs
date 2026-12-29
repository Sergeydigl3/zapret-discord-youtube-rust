//! Core data types for the Solver (Решатель) feature.
//!
//! The taxonomy here matches `BlockTypes.md`, `SolveTypes.md`, and
//! `SolverProfiles.md` in this directory.

use std::net::IpAddr;

use crate::autotune::LogLevel;
use crate::dns_proxy::DnsUpstream;
use crate::strategy::youtube_ws::YoutubeWsMode;

/// High-level blocking group (see `BlockTypes.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlockGroup {
    None,
    Dns,
    Network,
    Dpi,
    Local,
}

impl BlockGroup {
    pub fn code(self) -> &'static str {
        match self {
            Self::None => "OK",
            Self::Dns => "A",
            Self::Network => "B",
            Self::Dpi => "C",
            Self::Local => "D",
        }
    }
}

/// Specific blocking symptom / subgroup (see `BlockTypes.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlockSymptom {
    /// Target is reachable without bypass.
    NotBlocked,
    /// A1: System DNS returned sinkhole, private, or hijacked IP vs DoH.
    DnsPoisoning,
    /// A2: System DNS returned NXDOMAIN / empty while DoH succeeded.
    DnsNxdomain,
    /// A3: System DNS timed out / failed while DoH succeeded.
    DnsHijackTimeout,
    /// A4: IPv6 fails while IPv4 works.
    Ipv6Trap,
    /// B1: TCP SYN timed out on every DoH IP (IP/ASN blackhole — zapret cannot bypass).
    IpBlackhole,
    /// B2: TCP SYN immediately refused / reset on target port.
    TcpPortBlock,
    /// B3: TCP works, but UDP / QUIC / Voice STUN packets are dropped.
    UdpQuicDrop,
    /// C1: TCP handshake succeeded, then RST / alert right after ClientHello.
    SniReset,
    /// C2: TCP handshake succeeded, then silent drop / timeout after ClientHello.
    SniDrop,
    /// C3: HTTP/80 blocked or redirected to ISP blockpage.
    HttpHostBlock,
    /// C4: TLS MITM / invalid certificate (ISP blockpage over HTTPS).
    TlsMitm,
    /// C5: TLS handshake passed, but body read stalled/reset around 16 KB.
    StreamFreeze16k,
    /// C6: One TLS version (1.2 or 1.3) works while the other is blocked.
    TlsVersionSkew,
    /// D1: Domain is missing from active hostlist files (`lists/`).
    DomainNotInLists,
    /// D2: Strategy fakes failed with auto TTL or default fake payload.
    BadTtlOrFake,
    /// D3: Client-side codec/asset missing (e.g. Discord OpenH264 on Linux).
    ClientCodecMissing,
    /// Unclassified transport error.
    UnknownError,
}

impl BlockSymptom {
    pub fn group(self) -> BlockGroup {
        match self {
            Self::NotBlocked | Self::UnknownError => BlockGroup::None,
            Self::DnsPoisoning | Self::DnsNxdomain | Self::DnsHijackTimeout | Self::Ipv6Trap => BlockGroup::Dns,
            Self::IpBlackhole | Self::TcpPortBlock | Self::UdpQuicDrop => BlockGroup::Network,
            Self::SniReset
            | Self::SniDrop
            | Self::HttpHostBlock
            | Self::TlsMitm
            | Self::StreamFreeze16k
            | Self::TlsVersionSkew => BlockGroup::Dpi,
            Self::DomainNotInLists | Self::BadTtlOrFake | Self::ClientCodecMissing => BlockGroup::Local,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::NotBlocked => "OK",
            Self::DnsPoisoning => "A1",
            Self::DnsNxdomain => "A2",
            Self::DnsHijackTimeout => "A3",
            Self::Ipv6Trap => "A4",
            Self::IpBlackhole => "B1",
            Self::TcpPortBlock => "B2",
            Self::UdpQuicDrop => "B3",
            Self::SniReset => "C1",
            Self::SniDrop => "C2",
            Self::HttpHostBlock => "C3",
            Self::TlsMitm => "C4",
            Self::StreamFreeze16k => "C5",
            Self::TlsVersionSkew => "C6",
            Self::DomainNotInLists => "D1",
            Self::BadTtlOrFake => "D2",
            Self::ClientCodecMissing => "D3",
            Self::UnknownError => "?",
        }
    }

    pub fn label(self) -> String {
        let key = match self {
            Self::NotBlocked => "solver_sym_ok",
            Self::DnsPoisoning => "solver_sym_a1",
            Self::DnsNxdomain => "solver_sym_a2",
            Self::DnsHijackTimeout => "solver_sym_a3",
            Self::Ipv6Trap => "solver_sym_a4",
            Self::IpBlackhole => "solver_sym_b1",
            Self::TcpPortBlock => "solver_sym_b2",
            Self::UdpQuicDrop => "solver_sym_b3",
            Self::SniReset => "solver_sym_c1",
            Self::SniDrop => "solver_sym_c2",
            Self::HttpHostBlock => "solver_sym_c3",
            Self::TlsMitm => "solver_sym_c4",
            Self::StreamFreeze16k => "solver_sym_c5",
            Self::TlsVersionSkew => "solver_sym_c6",
            Self::DomainNotInLists => "solver_sym_d1",
            Self::BadTtlOrFake => "solver_sym_d2",
            Self::ClientCodecMissing => "solver_sym_d3",
            Self::UnknownError => "solver_sym_unknown",
        };
        rust_i18n::t!(key).into_owned()
    }

    /// True when zapret DPI desync tactics can realistically help with this symptom.
    pub fn is_dpi_solvable(self) -> bool {
        matches!(
            self,
            Self::SniReset
                | Self::SniDrop
                | Self::HttpHostBlock
                | Self::TlsMitm
                | Self::StreamFreeze16k
                | Self::TlsVersionSkew
                | Self::UdpQuicDrop
                | Self::DomainNotInLists
                | Self::BadTtlOrFake
                | Self::UnknownError
        )
    }

    /// True when DNS bypass (DoH/DoT) is needed alongside or instead of DPI bypass.
    pub fn is_dns_issue(self) -> bool {
        matches!(self, Self::DnsPoisoning | Self::DnsNxdomain | Self::DnsHijackTimeout)
    }
}

/// Solver profile presets (see `SolverProfiles.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SolverPresetKind {
    YouTube,
    Discord,
    Games,
    Social,
    Custom,
}

impl SolverPresetKind {
    pub const ALL: [Self; 5] = [Self::YouTube, Self::Discord, Self::Games, Self::Social, Self::Custom];

    pub fn keyword(self) -> &'static str {
        match self {
            Self::YouTube => "youtube",
            Self::Discord => "discord",
            Self::Games => "games",
            Self::Social => "social",
            Self::Custom => "custom",
        }
    }

    pub fn from_keyword(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "youtube" | "yt" => Some(Self::YouTube),
            "discord" | "dc" => Some(Self::Discord),
            "games" | "game" | "voice" => Some(Self::Games),
            "social" | "web" => Some(Self::Social),
            "custom" => Some(Self::Custom),
            _ => None,
        }
    }

    pub fn display_name(self) -> String {
        let key = match self {
            Self::YouTube => "solver_preset_youtube",
            Self::Discord => "solver_preset_discord",
            Self::Games => "solver_preset_games",
            Self::Social => "solver_preset_social",
            Self::Custom => "solver_preset_custom",
        };
        rust_i18n::t!(key).into_owned()
    }
}

/// What kind of target check a profile asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetRole {
    /// Standard web/API HTTPS endpoint.
    Web,
    /// Media/CDN endpoint that must also be checked for 16KB stream freeze.
    MediaStream,
    /// Voice/UDP/STUN reachability check (Discord voice, WebRTC, games).
    VoiceUdp,
}

/// One target inside a solver profile.
#[derive(Debug, Clone)]
pub struct SolverTarget {
    pub domain: String,
    pub role: TargetRole,
    pub check_http: bool,
    pub check_quic: bool,
    /// Optional UDP port for Voice/STUN probes.
    pub udp_port: Option<u16>,
}

impl SolverTarget {
    pub fn web(domain: impl Into<String>) -> Self {
        Self {
            domain: domain.into(),
            role: TargetRole::Web,
            check_http: false,
            check_quic: false,
            udp_port: None,
        }
    }

    pub fn media(domain: impl Into<String>) -> Self {
        Self {
            domain: domain.into(),
            role: TargetRole::MediaStream,
            check_http: false,
            check_quic: true,
            udp_port: None,
        }
    }

    pub fn voice_udp(domain: impl Into<String>, port: u16) -> Self {
        Self {
            domain: domain.into(),
            role: TargetRole::VoiceUdp,
            check_http: false,
            check_quic: false,
            udp_port: Some(port),
        }
    }

    pub fn with_http(mut self) -> Self {
        self.check_http = true;
        self
    }

    pub fn with_quic(mut self) -> Self {
        self.check_quic = true;
        self
    }
}

/// Configuration for a single Solver run.
#[derive(Debug, Clone)]
pub struct SolverConfig {
    pub preset: SolverPresetKind,
    /// Custom domains supplied by the user (used for `Custom` or appended to a preset).
    pub custom_domains: Vec<String>,
    /// If true, stop after baseline diagnosis without testing zapret strategies.
    pub diagnose_only: bool,
    /// Maximum number of strategies to test before moving to TTL/fine-tuning.
    pub max_strategies: usize,
    /// Whether to run TTL sweep (3..=20) on the best strategy if auto-TTL fails.
    pub try_ttl_tuning: bool,
    /// Whether to try swapping UDP fake payloads for Discord/Games voice blocks.
    pub try_fake_tuning: bool,
}

impl Default for SolverConfig {
    fn default() -> Self {
        Self {
            preset: SolverPresetKind::YouTube,
            custom_domains: Vec::new(),
            diagnose_only: false,
            max_strategies: 16,
            try_ttl_tuning: true,
            try_fake_tuning: true,
        }
    }
}

/// Detailed diagnostic finding for one target domain/endpoint.
#[derive(Debug, Clone)]
pub struct DomainDiagnosis {
    pub domain: String,
    pub role: TargetRole,
    pub primary_symptom: BlockSymptom,
    pub secondary_symptoms: Vec<BlockSymptom>,
    pub system_ips: Vec<IpAddr>,
    pub doh_ips: Vec<IpAddr>,
    /// True when probing directly against DoH IPs (bypassing system DNS) fixed the target without zapret.
    pub fixed_by_doh_alone: bool,
    /// True when the domain was missing from the active hostlists (`lists/`).
    pub missing_from_lists: bool,
    /// Human-readable diagnostic note (latency, error detail, redirect URL, etc.).
    pub detail: String,
}

impl DomainDiagnosis {
    pub fn is_blocked(&self) -> bool {
        self.primary_symptom != BlockSymptom::NotBlocked
    }

    pub fn has_symptom(&self, symptom: BlockSymptom) -> bool {
        self.primary_symptom == symptom || self.secondary_symptoms.contains(&symptom)
    }

    /// Cleanest IPs to probe during strategy testing: prefer DoH IPs when DNS is broken.
    pub fn effective_ips(&self) -> Vec<IpAddr> {
        if (self.primary_symptom.is_dns_issue() || self.has_symptom(BlockSymptom::DnsPoisoning))
            && !self.doh_ips.is_empty()
        {
            return self.doh_ips.clone();
        }
        if !self.system_ips.is_empty() {
            self.system_ips.clone()
        } else {
            self.doh_ips.clone()
        }
    }
}

/// One concrete tactic tested by the runner.
#[derive(Debug, Clone)]
pub struct TacticAttempt {
    pub name: String,
    pub passed: usize,
    pub total: usize,
    pub detail: String,
}

/// An automatic fix that `zapret-rust` can apply directly to configuration/files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutoFix {
    SetStrategy(String),
    EnableDnsProxy(DnsUpstream),
    SetTtl(Option<u8>),
    SetGamefilter {
        tcp: Option<bool>,
        udp: Option<bool>,
    },
    SetYoutubeWs(YoutubeWsMode),
    SetDiscordFake(String),
    SetGamefilterFake(String),
    AddUserDomains(Vec<String>),
    #[cfg(target_os = "linux")]
    FixDiscordOpenh264,
}

impl AutoFix {
    pub fn describe(&self) -> String {
        match self {
            Self::SetStrategy(s) => rust_i18n::t!("solver_fix_strategy").replace("{}", s),
            Self::EnableDnsProxy(u) => rust_i18n::t!("solver_fix_dns_proxy").replace("{}", u.display_name()),
            Self::SetTtl(Some(ttl)) => rust_i18n::t!("solver_fix_ttl").replace("{}", &ttl.to_string()),
            Self::SetTtl(None) => rust_i18n::t!("solver_fix_ttl_auto").into_owned(),
            Self::SetGamefilter { tcp, udp } => {
                let mut parts = Vec::new();
                if let Some(on) = tcp {
                    parts.push(format!("TCP={}", if *on { "ON" } else { "OFF" }));
                }
                if let Some(on) = udp {
                    parts.push(format!("UDP={}", if *on { "ON" } else { "OFF" }));
                }
                rust_i18n::t!("solver_fix_gamefilter").replace("{}", &parts.join(", "))
            }
            Self::SetYoutubeWs(mode) => rust_i18n::t!("solver_fix_youtube_ws").replace("{}", mode.name()),
            Self::SetDiscordFake(file) => rust_i18n::t!("solver_fix_discord_fake").replace("{}", file),
            Self::SetGamefilterFake(file) => rust_i18n::t!("solver_fix_game_fake").replace("{}", file),
            Self::AddUserDomains(domains) => {
                rust_i18n::t!("solver_fix_user_domains").replace("{}", &domains.join(", "))
            }
            #[cfg(target_os = "linux")]
            Self::FixDiscordOpenh264 => rust_i18n::t!("solver_fix_openh264").into_owned(),
        }
    }
}

/// A manual recommendation (for issues outside zapret's safe config scope).
#[derive(Debug, Clone)]
pub struct ManualAdvice {
    pub title: String,
    pub steps: Vec<String>,
}

/// Overall outcome of a Solver run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SolverVerdict {
    /// Everything was already working without bypass.
    AlreadyWorking,
    /// Found a verified solution that unblocks all testable targets.
    Solved,
    /// Unblocked some targets, while others have IP bans or remaining issues.
    PartiallySolved,
    /// Diagnosis only completed, or no automatic bypass worked (e.g. IP blackhole / DNS-only).
    ManualActionRequired,
    /// Could not find a working tactic.
    Unsolved,
    /// Cancelled by the user before completion.
    Cancelled,
}

impl SolverVerdict {
    pub fn label(self) -> String {
        let key = match self {
            Self::AlreadyWorking => "solver_verdict_working",
            Self::Solved => "solver_verdict_solved",
            Self::PartiallySolved => "solver_verdict_partial",
            Self::ManualActionRequired => "solver_verdict_manual",
            Self::Unsolved => "solver_verdict_unsolved",
            Self::Cancelled => "solver_verdict_cancelled",
        };
        rust_i18n::t!(key).into_owned()
    }
}

/// Full report returned by `run_solver`.
#[derive(Debug, Clone)]
pub struct SolverReport {
    pub preset_name: String,
    pub verdict: SolverVerdict,
    pub diagnoses: Vec<DomainDiagnosis>,
    pub attempts: Vec<TacticAttempt>,
    pub auto_fixes: Vec<AutoFix>,
    pub manual_advice: Vec<ManualAdvice>,
    /// Domains that were successfully verified after the best tactic.
    pub verified_passed: usize,
    pub verified_total: usize,
    pub elapsed_secs: u64,
    pub summary: String,
}

/// Progress event stream emitted while the solver runs (mirrors `SweepEvent`).
#[derive(Debug, Clone)]
pub enum SolverEvent {
    Phase(String),
    Step { done: usize, total: usize },
    Log { level: LogLevel, text: String },
}
