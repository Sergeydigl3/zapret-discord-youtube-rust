//! Solver execution engine: runs baseline diagnostics, executes targeted
//! tactics with full state rollback, saves a human-readable report, and applies
//! verified fixes on request.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use zapret_core::firewall::{FirewallBackend, QuietGuard};

use crate::autotune::cancel::{is_cancelled, reset_cancel, trigger_cancel};
use crate::autotune::storage::{restore_ipset, save_ipset, set_ipset_any};
use crate::autotune::LogLevel;
use crate::dns_proxy::{self, DnsUpstream};
use crate::fakes::{self, FakeTarget};
use crate::strategy::youtube_ws::{self, YoutubeWsMode};

use super::net_probe;
use super::planner::{self, SolvePlan};
use super::presets::{self, SolverProfile};
use super::types::{
    AutoFix, BlockSymptom, DomainDiagnosis, SolverConfig, SolverEvent, SolverReport, SolverVerdict, TacticAttempt,
    TargetRole,
};

pub const SOLVER_REPORT_FILE: &str = "solver_report.txt";

/// Priority TTL hop order: covers the most common ISP/TSPU hop distances first.
const PRIORITY_TTLS: &[u8] = &[5, 6, 4, 7, 8, 3, 9, 10, 12, 15];

/// Maximum number of UDP fake payloads to trial per target.
const MAX_FAKE_TRIALS: usize = 5;

struct SolverGuard<'a> {
    backend: &'a dyn FirewallBackend,
    saved_ipset: Option<String>,
    saved_ttl: Option<u8>,
    saved_youtube_ws: YoutubeWsMode,
    saved_user_list: Option<String>,
    saved_discord_fake: Option<Vec<u8>>,
    saved_game_fake: Option<Vec<u8>>,
}

impl<'a> SolverGuard<'a> {
    fn new(backend: &'a dyn FirewallBackend) -> Self {
        let user_list_path = crate::paths::repo_lists_dir().join("list-general-user.txt");
        let bin_dir = crate::paths::bin_assets_dir();
        Self {
            backend,
            saved_ipset: save_ipset(),
            saved_ttl: crate::config::load_ttl(),
            saved_youtube_ws: youtube_ws::current(),
            saved_user_list: fs::read_to_string(&user_list_path).ok(),
            saved_discord_fake: fs::read(bin_dir.join(FakeTarget::DiscordUdp.active_filename())).ok(),
            saved_game_fake: fs::read(bin_dir.join(FakeTarget::GameUdp.active_filename())).ok(),
        }
    }
}

impl Drop for SolverGuard<'_> {
    fn drop(&mut self) {
        crate::run::stop_quiet(self.backend);
        if let Some(ref ipset) = self.saved_ipset {
            restore_ipset(ipset);
        }
        let _ = crate::config::save_ttl(self.saved_ttl);
        let _ = youtube_ws::save(self.saved_youtube_ws);
        if let Some(ref content) = self.saved_user_list {
            let path = crate::paths::repo_lists_dir().join("list-general-user.txt");
            let _ = fs::write(path, content);
        }
        let bin_dir = crate::paths::bin_assets_dir();
        if let Some(ref bytes) = self.saved_discord_fake {
            let _ = fs::write(bin_dir.join(FakeTarget::DiscordUdp.active_filename()), bytes);
        }
        if let Some(ref bytes) = self.saved_game_fake {
            let _ = fs::write(bin_dir.join(FakeTarget::GameUdp.active_filename()), bytes);
        }
        reset_cancel();
    }
}

struct Emit<'a> {
    cb: &'a mut dyn FnMut(SolverEvent) -> bool,
    total: usize,
    done: usize,
    cancelled: bool,
}

impl<'a> Emit<'a> {
    fn new(cb: &'a mut dyn FnMut(SolverEvent) -> bool, total: usize) -> Self {
        Self {
            cb,
            total,
            done: 0,
            cancelled: false,
        }
    }

    fn set_total(&mut self, total: usize) {
        self.total = total;
        let _ = (self.cb)(SolverEvent::Step {
            done: self.done,
            total: self.total,
        });
    }

    fn phase(&mut self, text: impl Into<String>) {
        if !self.cancelled && !(self.cb)(SolverEvent::Phase(text.into())) {
            self.cancelled = true;
            trigger_cancel();
        }
    }

    fn log(&mut self, level: LogLevel, text: impl Into<String>) {
        if !self.cancelled
            && !(self.cb)(SolverEvent::Log {
                level,
                text: text.into(),
            })
        {
            self.cancelled = true;
            trigger_cancel();
        }
    }

    fn tick(&mut self) -> bool {
        self.done += 1;
        if self.cancelled {
            return false;
        }
        if !(self.cb)(SolverEvent::Step {
            done: self.done,
            total: self.total.max(self.done),
        }) {
            self.cancelled = true;
            trigger_cancel();
            return false;
        }
        true
    }
}

#[derive(Debug, Clone)]
struct BestSolution {
    strategy: String,
    ttl: Option<u8>,
    gamefilter_tcp: bool,
    gamefilter_udp: bool,
    youtube_ws: Option<YoutubeWsMode>,
    discord_fake: Option<String>,
    game_fake: Option<String>,
    passed: usize,
}

/// Run the full Solver workflow (diagnose -> plan -> test tactics -> report).
pub fn run_solver(
    config: &SolverConfig,
    on_event: &mut dyn FnMut(SolverEvent) -> bool,
    backend: &dyn FirewallBackend,
    #[cfg(target_os = "linux")] interface: &str,
) -> SolverReport {
    reset_cancel();
    let started = Instant::now();
    let _quiet = QuietGuard::new();

    let profile = presets::build_profile(config.preset, &config.custom_domains);
    if profile.targets.is_empty() {
        return SolverReport {
            preset_name: profile.name,
            verdict: SolverVerdict::ManualActionRequired,
            diagnoses: Vec::new(),
            attempts: Vec::new(),
            auto_fixes: Vec::new(),
            manual_advice: Vec::new(),
            verified_passed: 0,
            verified_total: 0,
            elapsed_secs: 0,
            summary: rust_i18n::t!("solver_err_no_domains").into_owned(),
        };
    }

    let _guard = SolverGuard::new(backend);
    let mut emit = Emit::new(on_event, profile.targets.len() + 2);

    // ------------------------------------------------------------------
    // Phase 1: Baseline Diagnosis (without zapret)
    // ------------------------------------------------------------------
    emit.phase(rust_i18n::t!("solver_phase_diagnose").replace("{}", &profile.name));
    let hostlist = presets::load_active_hostlist_domains();

    let diagnoses: Vec<DomainDiagnosis> = std::thread::scope(|scope| {
        let handles: Vec<_> = profile
            .targets
            .iter()
            .map(|target| {
                let in_lists = presets::is_covered_by_hostlist(&target.domain, &hostlist);
                scope.spawn(move || net_probe::diagnose_target(target, in_lists))
            })
            .collect();

        let mut results = Vec::with_capacity(handles.len());
        for handle in handles {
            if let Ok(diag) = handle.join() {
                let level = if !diag.is_blocked() {
                    LogLevel::Good
                } else if diag.primary_symptom == BlockSymptom::IpBlackhole {
                    LogLevel::Bad
                } else {
                    LogLevel::Info
                };
                emit.log(
                    level,
                    format!(
                        "[{}] {} — {} ({})",
                        diag.primary_symptom.code(),
                        diag.domain,
                        diag.primary_symptom.label(),
                        diag.detail
                    ),
                );
                results.push(diag);
            }
            if !emit.tick() {
                break;
            }
        }
        results
    });

    if emit.cancelled || is_cancelled() {
        return cancelled_report(&profile, diagnoses, Vec::new(), started);
    }

    let all_strategies = crate::strategy::get_strategies();
    let mut plan = planner::build_plan(&profile, &diagnoses, &all_strategies, config);

    // Check if everything already passed without zapret.
    let blocked_count = diagnoses.iter().filter(|d| d.is_blocked()).count();
    if blocked_count == 0 && !plan.needs_openh264_fix {
        let summary = rust_i18n::t!("solver_summary_working").into_owned();
        emit.log(LogLevel::Good, &summary);
        let report = SolverReport {
            preset_name: profile.name,
            verdict: SolverVerdict::AlreadyWorking,
            diagnoses,
            attempts: Vec::new(),
            auto_fixes: Vec::new(),
            manual_advice: plan.manual_advice,
            verified_passed: profile.targets.len(),
            verified_total: profile.targets.len(),
            elapsed_secs: started.elapsed().as_secs(),
            summary,
        };
        let _ = save_report_file(&report);
        return report;
    }

    let mut attempts: Vec<TacticAttempt> = Vec::new();
    let mut best_dns_upstream: Option<DnsUpstream> = None;

    // ------------------------------------------------------------------
    // Phase 1.5: DNS Auto-Solver (benchmark DoH upstreams for ZapretDoH)
    // ------------------------------------------------------------------
    if !config.diagnose_only && !plan.dns_affected_domains.is_empty() {
        emit.phase(rust_i18n::t!("solver_phase_dns"));
        let probe_domain = &plan.dns_affected_domains[0];
        let bench = dns_proxy::benchmark_upstreams(probe_domain);
        for item in &bench {
            let level = if item.ok { LogLevel::Good } else { LogLevel::Bad };
            emit.log(
                level,
                format!(
                    "DoH {}: {} ({})",
                    item.upstream.display_name(),
                    if item.ok { "OK" } else { "FAIL" },
                    item.detail
                ),
            );
            attempts.push(TacticAttempt {
                name: format!("ZapretDoH: {}", item.upstream.display_name()),
                passed: usize::from(item.ok),
                total: 1,
                detail: format!("{} • {}", probe_domain, item.detail),
            });
        }
        if let Some(winner) = bench.iter().find(|b| b.ok) {
            best_dns_upstream = Some(winner.upstream);
            emit.log(
                LogLevel::Good,
                rust_i18n::t!("solver_log_dns_winner")
                    .replace("{name}", winner.upstream.display_name())
                    .replace("{ms}", &winner.latency_ms.to_string()),
            );
        } else {
            // Every DoH provider failed — fall back to manual DNS advice.
            plan.manual_advice
                .push(planner::build_dns_advice(&plan.dns_affected_domains));
        }
        if !emit.tick() {
            return cancelled_report(&profile, diagnoses, attempts, started);
        }
    }

    // Diagnose-only mode or nothing DPI-solvable (e.g. pure DNS-only fix, IP blackhole, or no strategies).
    if config.diagnose_only || plan.solvable_indices.is_empty() || plan.candidate_strategies.is_empty() {
        let mut auto_fixes = Vec::new();
        if let Some(upstream) = best_dns_upstream {
            auto_fixes.push(AutoFix::EnableDnsProxy(upstream));
        }
        #[cfg(target_os = "linux")]
        if plan.needs_openh264_fix {
            auto_fixes.push(AutoFix::FixDiscordOpenh264);
        }

        let doh_fixed_count = if best_dns_upstream.is_some() {
            diagnoses.iter().filter(|d| d.fixed_by_doh_alone).count()
        } else {
            0
        };
        let verified_passed = profile.targets.len().saturating_sub(blocked_count) + doh_fixed_count;

        let (verdict, summary) = if config.diagnose_only {
            (
                SolverVerdict::ManualActionRequired,
                rust_i18n::t!("solver_summary_diagnose_only").into_owned(),
            )
        } else if !auto_fixes.is_empty() && verified_passed == profile.targets.len() {
            (
                SolverVerdict::Solved,
                rust_i18n::t!("solver_summary_solved")
                    .replace("{passed}", &verified_passed.to_string())
                    .replace("{total}", &profile.targets.len().to_string()),
            )
        } else if !auto_fixes.is_empty() && doh_fixed_count > 0 {
            (
                SolverVerdict::PartiallySolved,
                rust_i18n::t!("solver_summary_partial")
                    .replace("{passed}", &verified_passed.to_string())
                    .replace("{total}", &profile.targets.len().to_string()),
            )
        } else if plan.solvable_indices.is_empty() {
            (
                SolverVerdict::ManualActionRequired,
                rust_i18n::t!("solver_summary_manual_only").into_owned(),
            )
        } else {
            (
                SolverVerdict::ManualActionRequired,
                rust_i18n::t!("solver_summary_no_strategies").into_owned(),
            )
        };
        emit.log(LogLevel::Info, &summary);
        let report = SolverReport {
            preset_name: profile.name,
            verdict,
            diagnoses,
            attempts,
            auto_fixes,
            manual_advice: plan.manual_advice,
            verified_passed,
            verified_total: profile.targets.len(),
            elapsed_secs: started.elapsed().as_secs(),
            summary,
        };
        let _ = save_report_file(&report);
        return report;
    }

    // ------------------------------------------------------------------
    // Phase 2: Strategy Class Search
    // ------------------------------------------------------------------
    let estimated_steps = emit.done
        + plan.candidate_strategies.len()
        + usize::from(plan.try_youtube_ws) * 3
        + usize::from(plan.try_discord_voice) * 3
        + usize::from(config.try_ttl_tuning) * 4;
    emit.set_total(estimated_steps);

    // Temporarily open ipset=any and append missing D1 user domains so strategy tests are accurate.
    set_ipset_any();
    let _ = crate::config::save_ttl(None);
    if !plan.missing_user_domains.is_empty() {
        append_temp_user_domains(&plan.missing_user_domains);
        emit.log(
            LogLevel::Info,
            rust_i18n::t!("solver_log_temp_domains").replace("{}", &plan.missing_user_domains.join(", ")),
        );
    }

    let solvable_total = plan.solvable_indices.len();
    let mut best: Option<BestSolution> = None;

    emit.phase(rust_i18n::t!("solver_phase_strategies"));

    for strat_file in &plan.candidate_strategies {
        if emit.cancelled || is_cancelled() {
            return cancelled_report(&profile, diagnoses, attempts, started);
        }
        let strat_label = strat_file.trim_end_matches(".bat").to_string();
        let gf_tcp = plan.try_gamefilter_tcp;
        let gf_udp = plan.try_gamefilter_udp;

        #[cfg(target_os = "linux")]
        let passed = test_combination(
            &profile,
            &diagnoses,
            &plan.solvable_indices,
            strat_file,
            gf_tcp,
            gf_udp,
            None,
            backend,
            interface,
        );
        #[cfg(not(target_os = "linux"))]
        let passed = test_combination(
            &profile,
            &diagnoses,
            &plan.solvable_indices,
            strat_file,
            gf_tcp,
            gf_udp,
            None,
            backend,
        );

        let (passed, failed_domains) = match passed {
            Ok(res) => res,
            Err(err) => {
                emit.log(LogLevel::Bad, format!("{}: {}", strat_label, err));
                attempts.push(TacticAttempt {
                    name: strat_label,
                    passed: 0,
                    total: solvable_total,
                    detail: err,
                });
                if !emit.tick() {
                    return cancelled_report(&profile, diagnoses, attempts, started);
                }
                continue;
            }
        };

        let level = if passed == solvable_total {
            LogLevel::Good
        } else if passed > 0 {
            LogLevel::Info
        } else {
            LogLevel::Bad
        };
        let detail = format_attempt_detail(&failed_domains, Some((gf_tcp, gf_udp)));
        emit.log(
            level,
            format!("{} → {}/{} ({})", strat_label, passed, solvable_total, detail),
        );
        attempts.push(TacticAttempt {
            name: strat_label,
            passed,
            total: solvable_total,
            detail,
        });

        if best.as_ref().is_none_or(|b| passed > b.passed) {
            best = Some(BestSolution {
                strategy: strat_file.clone(),
                ttl: None,
                gamefilter_tcp: gf_tcp,
                gamefilter_udp: gf_udp,
                youtube_ws: None,
                discord_fake: None,
                game_fake: None,
                passed,
            });
        }

        if !emit.tick() {
            return cancelled_report(&profile, diagnoses, attempts, started);
        }

        // Full pass on all solvable targets: no need to test remaining strategies!
        if passed == solvable_total {
            break;
        }
    }

    // ------------------------------------------------------------------
    // Phase 3A: YouTube WS Mode Tuning (16KB freeze / googlevideo.com)
    // ------------------------------------------------------------------
    if plan.try_youtube_ws && best.as_ref().is_some_and(|b| b.passed < solvable_total) {
        if let Some(current_best) = best.clone() {
            emit.phase(rust_i18n::t!("solver_phase_youtube_ws"));
            for mode in YoutubeWsMode::ALL {
                if emit.cancelled || is_cancelled() {
                    return cancelled_report(&profile, diagnoses, attempts, started);
                }
                if youtube_ws::save(mode).is_err() {
                    continue;
                }
                #[cfg(target_os = "linux")]
                let res = test_combination(
                    &profile,
                    &diagnoses,
                    &plan.solvable_indices,
                    &current_best.strategy,
                    current_best.gamefilter_tcp,
                    current_best.gamefilter_udp,
                    current_best.ttl,
                    backend,
                    interface,
                );
                #[cfg(not(target_os = "linux"))]
                let res = test_combination(
                    &profile,
                    &diagnoses,
                    &plan.solvable_indices,
                    &current_best.strategy,
                    current_best.gamefilter_tcp,
                    current_best.gamefilter_udp,
                    current_best.ttl,
                    backend,
                );
                if let Ok((passed, failed_domains)) = res {
                    let label = format!("YouTube WS: {}", mode.name());
                    let detail = format_attempt_detail(&failed_domains, None);
                    emit.log(
                        if passed > current_best.passed {
                            LogLevel::Good
                        } else {
                            LogLevel::Info
                        },
                        format!("{} → {}/{} ({})", label, passed, solvable_total, detail),
                    );
                    attempts.push(TacticAttempt {
                        name: label,
                        passed,
                        total: solvable_total,
                        detail,
                    });
                    if best.as_ref().is_none_or(|b| passed > b.passed) {
                        let mut updated = current_best.clone();
                        updated.youtube_ws = Some(mode);
                        updated.passed = passed;
                        best = Some(updated);
                    }
                    if passed == solvable_total {
                        break;
                    }
                }
                if !emit.tick() {
                    return cancelled_report(&profile, diagnoses, attempts, started);
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // Phase 3B: Discord Voice / Games UDP Fake Tuning
    // ------------------------------------------------------------------
    if config.try_fake_tuning
        && (plan.try_discord_voice || plan.try_gamefilter_udp)
        && best.as_ref().is_some_and(|b| b.passed < solvable_total)
    {
        if let Some(current_best) = best.clone() {
            let fakes_state = fakes::load_fakes_state();
            let target = if plan.try_discord_voice {
                FakeTarget::DiscordUdp
            } else {
                FakeTarget::GameUdp
            };
            if !fakes_state.available.is_empty() {
                emit.phase(rust_i18n::t!("solver_phase_fakes"));
                for fake in fakes_state.available.iter().take(MAX_FAKE_TRIALS) {
                    if emit.cancelled || is_cancelled() {
                        return cancelled_report(&profile, diagnoses, attempts, started);
                    }
                    if fakes::apply_active_fake(&fakes_state, &target, fake).is_err() {
                        continue;
                    }
                    #[cfg(target_os = "linux")]
                    let res = test_combination(
                        &profile,
                        &diagnoses,
                        &plan.solvable_indices,
                        &current_best.strategy,
                        current_best.gamefilter_tcp,
                        true, // ensure UDP gamefilter is ON for voice/game fake testing
                        current_best.ttl,
                        backend,
                        interface,
                    );
                    #[cfg(not(target_os = "linux"))]
                    let res = test_combination(
                        &profile,
                        &diagnoses,
                        &plan.solvable_indices,
                        &current_best.strategy,
                        current_best.gamefilter_tcp,
                        true,
                        current_best.ttl,
                        backend,
                    );
                    if let Ok((passed, failed_domains)) = res {
                        let label = format!("UDP Fake: {}", fake.display_name);
                        let detail = format_attempt_detail(&failed_domains, None);
                        emit.log(
                            if passed > current_best.passed {
                                LogLevel::Good
                            } else {
                                LogLevel::Info
                            },
                            format!("{} → {}/{} ({})", label, passed, solvable_total, detail),
                        );
                        attempts.push(TacticAttempt {
                            name: label,
                            passed,
                            total: solvable_total,
                            detail,
                        });
                        if best.as_ref().is_none_or(|b| passed > b.passed) {
                            let mut updated = current_best.clone();
                            updated.gamefilter_udp = true;
                            match target {
                                FakeTarget::DiscordUdp => updated.discord_fake = Some(fake.filename.clone()),
                                FakeTarget::GameUdp => updated.game_fake = Some(fake.filename.clone()),
                            }
                            updated.passed = passed;
                            best = Some(updated);
                        }
                        if passed == solvable_total {
                            break;
                        }
                    }
                    if !emit.tick() {
                        return cancelled_report(&profile, diagnoses, attempts, started);
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // Phase 4: Smart TTL Tuning (if auto-TTL didn't reach 100%)
    // ------------------------------------------------------------------
    if config.try_ttl_tuning && best.as_ref().is_some_and(|b| b.passed < solvable_total) {
        if let Some(current_best) = best.clone() {
            emit.phase(rust_i18n::t!("solver_phase_ttl"));
            for &ttl in PRIORITY_TTLS {
                if emit.cancelled || is_cancelled() {
                    return cancelled_report(&profile, diagnoses, attempts, started);
                }
                #[cfg(target_os = "linux")]
                let res = test_combination(
                    &profile,
                    &diagnoses,
                    &plan.solvable_indices,
                    &current_best.strategy,
                    current_best.gamefilter_tcp,
                    current_best.gamefilter_udp,
                    Some(ttl),
                    backend,
                    interface,
                );
                #[cfg(not(target_os = "linux"))]
                let res = test_combination(
                    &profile,
                    &diagnoses,
                    &plan.solvable_indices,
                    &current_best.strategy,
                    current_best.gamefilter_tcp,
                    current_best.gamefilter_udp,
                    Some(ttl),
                    backend,
                );
                if let Ok((passed, failed_domains)) = res {
                    let label = format!("TTL={}", ttl);
                    let detail = format_attempt_detail(&failed_domains, None);
                    emit.log(
                        if passed > current_best.passed {
                            LogLevel::Good
                        } else {
                            LogLevel::Info
                        },
                        format!("{} → {}/{} ({})", label, passed, solvable_total, detail),
                    );
                    attempts.push(TacticAttempt {
                        name: label,
                        passed,
                        total: solvable_total,
                        detail,
                    });
                    if best.as_ref().is_none_or(|b| passed > b.passed) {
                        let mut updated = current_best.clone();
                        updated.ttl = Some(ttl);
                        updated.passed = passed;
                        best = Some(updated);
                    }
                    if passed == solvable_total {
                        break;
                    }
                }
                if !emit.tick() {
                    return cancelled_report(&profile, diagnoses, attempts, started);
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // Phase 5: Assemble Verdict & Report
    // ------------------------------------------------------------------
    let report = finalize_report(&profile, diagnoses, attempts, plan, best, best_dns_upstream, started);
    let _ = save_report_file(&report);
    report
}

#[allow(clippy::too_many_arguments)]
fn test_combination(
    profile: &SolverProfile,
    diagnoses: &[DomainDiagnosis],
    solvable_indices: &[usize],
    strategy_file: &str,
    gamefilter_tcp: bool,
    gamefilter_udp: bool,
    ttl_override: Option<u8>,
    backend: &dyn FirewallBackend,
    #[cfg(target_os = "linux")] interface: &str,
) -> Result<(usize, Vec<String>), String> {
    let mut req = crate::plan::RunRequest::new(strategy_file, gamefilter_tcp, gamefilter_udp);
    #[cfg(target_os = "linux")]
    {
        req = req.with_interface(interface);
    }
    if let Some(ttl) = ttl_override {
        req = req.with_ttl(ttl);
    }

    let capture = crate::paths::nfqws_output_log();
    crate::run::run_quiet(&req, backend, &capture)?;

    if !wait_for_daemon(Duration::from_secs(3)) {
        let said = crate::run::read_launch_output(&capture);
        crate::run::stop_quiet(backend);
        return Err(if said.is_empty() {
            "daemon failed to start".to_string()
        } else {
            said
        });
    }

    // Probe all solvable targets concurrently while this strategy is active.
    let (passed, failed) = std::thread::scope(|scope| {
        let handles: Vec<_> = solvable_indices
            .iter()
            .map(|&idx| {
                let target = &profile.targets[idx];
                let diag = &diagnoses[idx];
                let domain = target.domain.clone();
                (
                    domain,
                    scope.spawn(move || net_probe::verify_target_under_tactic(target, diag)),
                )
            })
            .collect();
        let mut ok_count = 0usize;
        let mut failed_domains = Vec::new();
        for (domain, handle) in handles {
            if handle.join().unwrap_or(false) {
                ok_count += 1;
            } else {
                failed_domains.push(domain);
            }
        }
        (ok_count, failed_domains)
    });

    crate::run::stop_quiet(backend);
    Ok((passed, failed))
}

fn format_attempt_detail(failed_domains: &[String], gamefilter: Option<(bool, bool)>) -> String {
    let mut parts = Vec::new();
    if failed_domains.is_empty() {
        parts.push("all OK".to_string());
    } else {
        parts.push(format!("fail: {}", failed_domains.join(", ")));
    }
    if let Some((tcp, udp)) = gamefilter {
        if tcp || udp {
            parts.push(format!("gf_tcp={} gf_udp={}", tcp, udp));
        }
    }
    parts.join(" • ")
}

fn wait_for_daemon(timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if is_cancelled() {
            return false;
        }
        if zapret_core::daemon::is_running() {
            std::thread::sleep(Duration::from_millis(120));
            return !is_cancelled();
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    false
}

fn append_temp_user_domains(domains: &[String]) {
    crate::lists::ensure_user_lists();
    let path = crate::paths::repo_lists_dir().join("list-general-user.txt");
    let mut existing = fs::read_to_string(&path).unwrap_or_default();
    if !existing.is_empty() && !existing.ends_with('\n') {
        existing.push('\n');
    }
    for domain in domains {
        if !existing.lines().any(|l| l.trim().eq_ignore_ascii_case(domain)) {
            existing.push_str(domain);
            existing.push('\n');
        }
    }
    let _ = fs::write(path, existing);
}

fn finalize_report(
    profile: &SolverProfile,
    diagnoses: Vec<DomainDiagnosis>,
    attempts: Vec<TacticAttempt>,
    plan: SolvePlan,
    best: Option<BestSolution>,
    best_dns_upstream: Option<DnsUpstream>,
    started: Instant,
) -> SolverReport {
    let already_ok = diagnoses.iter().filter(|d| !d.is_blocked()).count();
    let doh_fixed_alone = if best_dns_upstream.is_some() {
        diagnoses.iter().filter(|d| d.fixed_by_doh_alone).count()
    } else {
        0
    };
    let solvable_total = plan.solvable_indices.len();
    let best_passed = best.as_ref().map_or(0, |b| b.passed);
    let verified_passed = already_ok + doh_fixed_alone + best_passed;
    let verified_total = diagnoses.len();

    let mut auto_fixes = Vec::new();
    if let Some(upstream) = best_dns_upstream {
        auto_fixes.push(AutoFix::EnableDnsProxy(upstream));
    }
    if let Some(ref sol) = best {
        if sol.passed > 0 {
            auto_fixes.push(AutoFix::SetStrategy(sol.strategy.clone()));
            if let Some(ttl) = sol.ttl {
                auto_fixes.push(AutoFix::SetTtl(Some(ttl)));
            }
            if sol.gamefilter_tcp || sol.gamefilter_udp {
                auto_fixes.push(AutoFix::SetGamefilter {
                    tcp: sol.gamefilter_tcp.then_some(true),
                    udp: sol.gamefilter_udp.then_some(true),
                });
            }
            if let Some(mode) = sol.youtube_ws {
                auto_fixes.push(AutoFix::SetYoutubeWs(mode));
            }
            if let Some(ref fake) = sol.discord_fake {
                auto_fixes.push(AutoFix::SetDiscordFake(fake.clone()));
            }
            if let Some(ref fake) = sol.game_fake {
                auto_fixes.push(AutoFix::SetGamefilterFake(fake.clone()));
            }
            if !plan.missing_user_domains.is_empty() {
                auto_fixes.push(AutoFix::AddUserDomains(plan.missing_user_domains.clone()));
            }
        }
    }
    #[cfg(target_os = "linux")]
    if plan.needs_openh264_fix {
        auto_fixes.push(AutoFix::FixDiscordOpenh264);
    }

    let has_unsolvable_manual = !plan.manual_advice.is_empty() && verified_passed < verified_total;
    let verdict = if best_passed == solvable_total && solvable_total > 0 && !has_unsolvable_manual {
        SolverVerdict::Solved
    } else if best_passed > 0 {
        SolverVerdict::PartiallySolved
    } else if !plan.manual_advice.is_empty() || !auto_fixes.is_empty() {
        SolverVerdict::ManualActionRequired
    } else {
        SolverVerdict::Unsolved
    };

    let summary = match verdict {
        SolverVerdict::Solved => rust_i18n::t!("solver_summary_solved")
            .replace("{passed}", &verified_passed.to_string())
            .replace("{total}", &verified_total.to_string()),
        SolverVerdict::PartiallySolved => rust_i18n::t!("solver_summary_partial")
            .replace("{passed}", &verified_passed.to_string())
            .replace("{total}", &verified_total.to_string()),
        SolverVerdict::ManualActionRequired => rust_i18n::t!("solver_summary_manual_only").into_owned(),
        SolverVerdict::Unsolved => rust_i18n::t!("solver_summary_unsolved").into_owned(),
        _ => String::new(),
    };

    // If Discord voice was among targets and still failed, append an explicit voice advice block.
    let mut manual_advice = plan.manual_advice;
    let voice_still_blocked = diagnoses
        .iter()
        .any(|d| d.role == TargetRole::VoiceUdp && d.is_blocked())
        && best_passed < solvable_total;
    if voice_still_blocked {
        manual_advice.push(super::types::ManualAdvice {
            title: rust_i18n::t!("solver_advice_voice_title").into_owned(),
            steps: vec![
                rust_i18n::t!("solver_advice_voice_step1").into_owned(),
                rust_i18n::t!("solver_advice_voice_step2").into_owned(),
            ],
        });
    }

    SolverReport {
        preset_name: profile.name.clone(),
        verdict,
        diagnoses,
        attempts,
        auto_fixes,
        manual_advice,
        verified_passed,
        verified_total,
        elapsed_secs: started.elapsed().as_secs(),
        summary,
    }
}

fn cancelled_report(
    profile: &SolverProfile,
    diagnoses: Vec<DomainDiagnosis>,
    attempts: Vec<TacticAttempt>,
    started: Instant,
) -> SolverReport {
    SolverReport {
        preset_name: profile.name.clone(),
        verdict: SolverVerdict::Cancelled,
        verified_total: diagnoses.len(),
        verified_passed: diagnoses.iter().filter(|d| !d.is_blocked()).count(),
        diagnoses,
        attempts,
        auto_fixes: Vec::new(),
        manual_advice: Vec::new(),
        elapsed_secs: started.elapsed().as_secs(),
        summary: rust_i18n::t!("solver_summary_cancelled").into_owned(),
    }
}

/// Apply all [`AutoFix`] items to persistent configuration and strategy files.
/// Returns a list of human-readable descriptions of what was applied.
pub fn apply_fixes(fixes: &[AutoFix]) -> Result<Vec<String>, String> {
    if fixes.is_empty() {
        return Ok(Vec::new());
    }
    let _ = crate::config::ensure_default_config();
    let cfg_path = crate::paths::config_path();
    let mut cfg = crate::config::load_config(&cfg_path.to_string_lossy()).unwrap_or_default();
    let mut cfg_dirty = false;
    let mut applied = Vec::new();

    for fix in fixes {
        match fix {
            AutoFix::SetStrategy(strat) => {
                cfg.strategy = strat.clone();
                cfg_dirty = true;
                applied.push(fix.describe());
            }
            AutoFix::EnableDnsProxy(upstream) => {
                cfg.dns_proxy = true;
                cfg.dns_upstream = upstream.keyword().to_string();
                if cfg.dns_scope.is_empty() {
                    cfg.dns_scope = dns_proxy::DnsScope::Lists.keyword().to_string();
                }
                cfg_dirty = true;
                applied.push(fix.describe());
            }
            AutoFix::SetTtl(ttl) => {
                cfg.dpi_desync_ttl = *ttl;
                cfg_dirty = true;
                applied.push(fix.describe());
            }
            AutoFix::SetGamefilter { tcp, udp } => {
                if let Some(on) = tcp {
                    cfg.gamefilter_tcp = *on;
                }
                if let Some(on) = udp {
                    cfg.gamefilter_udp = *on;
                }
                cfg_dirty = true;
                applied.push(fix.describe());
            }
            AutoFix::SetYoutubeWs(mode) => {
                youtube_ws::save(*mode)?;
                applied.push(fix.describe());
            }
            AutoFix::SetDiscordFake(filename) => {
                let state = fakes::load_fakes_state();
                if let Some(file) = state.available.iter().find(|f| f.filename == *filename) {
                    fakes::apply_active_fake(&state, &FakeTarget::DiscordUdp, file)?;
                    cfg.active_discord_fake = filename.clone();
                    cfg_dirty = true;
                    applied.push(fix.describe());
                }
            }
            AutoFix::SetGamefilterFake(filename) => {
                let state = fakes::load_fakes_state();
                if let Some(file) = state.available.iter().find(|f| f.filename == *filename) {
                    fakes::apply_active_fake(&state, &FakeTarget::GameUdp, file)?;
                    cfg.active_gamefilter_fake = filename.clone();
                    cfg_dirty = true;
                    applied.push(fix.describe());
                }
            }
            AutoFix::AddUserDomains(domains) => {
                append_temp_user_domains(domains);
                applied.push(fix.describe());
            }
            #[cfg(target_os = "linux")]
            AutoFix::FixDiscordOpenh264 => {
                crate::discord::fix_openh264(false)?;
                applied.push(fix.describe());
            }
        }
    }

    if cfg_dirty {
        crate::config::save_config(&cfg)?;
    }

    Ok(applied)
}

/// Format a complete, shareable plain-text dump of the Solver report (safe to
/// paste into GitHub issues, Discord, or Telegram).
pub fn format_report_dump(report: &SolverReport) -> String {
    let mut out = String::with_capacity(2048);

    out.push_str(&format!("=== zapret-rust Solver Dump [{}] ===\n", report.preset_name));
    out.push_str(&format!(
        "Verdict: {} ({}/{} • {}s)\n",
        report.verdict.label(),
        report.verified_passed,
        report.verified_total,
        report.elapsed_secs
    ));
    out.push_str(&format!("Summary: {}\n", report.summary));
    out.push_str(&format!(
        "Platform: {} / {}\n",
        std::env::consts::OS,
        std::env::consts::ARCH
    ));

    // Config snapshot (without leaking host-specific paths or usernames)
    if let Ok(cfg) = crate::config::load_config(&crate::paths::config_path().to_string_lossy()) {
        let ttl = cfg
            .dpi_desync_ttl
            .map(|v| v.to_string())
            .unwrap_or_else(|| "auto".to_string());
        out.push_str(&format!(
            "Config: strategy={} | ttl={} | gf_tcp={} | gf_udp={} | yt_ws={} | dns_proxy={}({}/{}) | ipset={}\n",
            if cfg.strategy.is_empty() {
                "<none>"
            } else {
                &cfg.strategy
            },
            ttl,
            cfg.gamefilter_tcp,
            cfg.gamefilter_udp,
            youtube_ws::current().name(),
            cfg.dns_proxy,
            cfg.dns_upstream,
            cfg.dns_scope,
            crate::lists::determine_current_mode().keyword(),
        ));
    }

    out.push_str("\n--- Baseline Diagnosis ---\n");
    for d in &report.diagnoses {
        let sec = if d.secondary_symptoms.is_empty() {
            String::new()
        } else {
            let codes: Vec<&str> = d.secondary_symptoms.iter().map(|s| s.code()).collect();
            format!(" [also: {}]", codes.join(","))
        };
        out.push_str(&format!(
            "  [{}] {} — {}{}\n",
            d.primary_symptom.code(),
            d.domain,
            d.primary_symptom.label(),
            sec
        ));
        if !d.detail.is_empty() {
            out.push_str(&format!("       detail: {}\n", d.detail));
        }
        if !d.system_ips.is_empty() || !d.doh_ips.is_empty() {
            out.push_str(&format!(
                "       sys_ips={:?} doh_ips={:?} doh_only={} missing_list={}\n",
                d.system_ips, d.doh_ips, d.fixed_by_doh_alone, d.missing_from_lists
            ));
        }
    }

    if !report.attempts.is_empty() {
        out.push_str("\n--- Tactics Tested ---\n");
        for a in &report.attempts {
            out.push_str(&format!("  {}/{}  {}  ({})\n", a.passed, a.total, a.name, a.detail));
        }
    }

    if !report.auto_fixes.is_empty() {
        out.push_str("\n--- Verified Auto-Fixes ---\n");
        for fix in &report.auto_fixes {
            out.push_str(&format!("  * {}\n", fix.describe()));
        }
    }

    if !report.manual_advice.is_empty() {
        out.push_str("\n--- Manual Recommendations ---\n");
        for adv in &report.manual_advice {
            out.push_str(&format!("  [{}]\n", adv.title));
            for step in &adv.steps {
                out.push_str(&format!("    - {}\n", step));
            }
        }
    }

    out
}

/// Write the latest Solver dump to `<cache>/solver_report.txt`.
pub fn save_report_file(report: &SolverReport) -> Result<String, String> {
    let path = crate::paths::cache_dir().join(SOLVER_REPORT_FILE);
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let dump = format_report_dump(report);
    fs::write(&path, dump).map_err(|e| format!("{}: {}", path.display(), e))?;
    Ok(path.display().to_string())
}

/// Export a shareable dump text to `custom_path`, or to `./solver-dump.txt`
/// (falling back to `<cache>/solver_report.txt` if the working directory is not writable).
pub fn export_dump_text(dump: &str, custom_path: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(path) = custom_path {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            let _ = fs::create_dir_all(parent);
        }
        fs::write(path, dump).map_err(|e| format!("{}: {}", path.display(), e))?;
        return Ok(path.to_path_buf());
    }

    if let Ok(cwd) = std::env::current_dir() {
        let candidate = cwd.join("solver-dump.txt");
        if fs::write(&candidate, dump).is_ok() {
            return Ok(candidate);
        }
    }

    let fallback = crate::paths::cache_dir().join(SOLVER_REPORT_FILE);
    if let Some(parent) = fallback.parent() {
        let _ = fs::create_dir_all(parent);
    }
    fs::write(&fallback, dump).map_err(|e| format!("{}: {}", fallback.display(), e))?;
    Ok(fallback)
}

/// Best-effort copy of `text` to the OS clipboard without extra crate dependencies.
pub fn try_copy_to_clipboard(text: &str) -> bool {
    #[cfg(target_os = "linux")]
    let candidates: &[(&str, &[&str])] = &[
        ("wl-copy", &[]),
        ("xclip", &["-selection", "clipboard"]),
        ("xsel", &["--clipboard", "--input"]),
    ];
    #[cfg(target_os = "windows")]
    let candidates: &[(&str, &[&str])] = &[("clip", &[])];
    #[cfg(target_os = "macos")]
    let candidates: &[(&str, &[&str])] = &[("pbcopy", &[])];
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    let candidates: &[(&str, &[&str])] = &[];

    for (bin, args) in candidates {
        let Ok(mut child) = Command::new(bin)
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };
        if let Some(mut stdin) = child.stdin.take() {
            if stdin.write_all(text.as_bytes()).is_err() {
                let _ = child.kill();
                continue;
            }
        }
        if child.wait().is_ok_and(|s| s.success()) {
            return true;
        }
    }
    false
}

pub fn load_report_file() -> Option<String> {
    let path = crate::paths::cache_dir().join(SOLVER_REPORT_FILE);
    fs::read_to_string(path).ok()
}
