use std::time::Duration;

use super::cancel::{is_cancelled, reset_cancel, trigger_cancel};
use super::progress::{LogLevel, Reporter, SweepEvent};
use crate::domains::{get_domains_for_preset, PRESETS};
use zapret_core::firewall::FirewallBackend;

use super::checks_domain::{check_domain, check_protocols, domain_check_error};
use super::storage::{restore_ipset, save_ipset, save_results_file, set_ipset_any};
use super::types::{
    reconcile_support, AutotuneConfig, AutotuneResults, DomainProtocolCheck, PresetResult, StrategyCheckResult,
};

/// The strategies the sweep will test, as (display name, file name).
///
/// The file name is what goes into the run request; `strategy::resolve` decides
/// where it actually lives, exactly as it does for the ordinary run. Resolving
/// here as well used to be a second, subtly different copy of that rule, which
/// is why the sweep skipped `<cache>/custom-strategies`.
fn load_strategies(indices: &[usize], all_strategies: &[String]) -> Vec<(String, String)> {
    indices
        .iter()
        .filter_map(|&idx| all_strategies.get(idx))
        .filter(|name| crate::strategy::resolve(name).exists())
        .map(|name| (name.trim_end_matches(".bat").to_string(), name.clone()))
        .collect()
}

fn count_protocol_steps(config: &AutotuneConfig) -> usize {
    config.check_http as usize + config.check_tls12 as usize + config.check_tls13 as usize + config.check_quic as usize
}

/// Wait until the daemon the sweep just started is up.
///
/// The child handle is the answer: the sweep launched it, and nothing else can
/// be mistaken for it.
fn wait_for_nfqws(timeout: Duration) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    let mut running = false;
    while std::time::Instant::now() < deadline {
        if is_cancelled() {
            return false;
        }
        if zapret_core::daemon::is_running() {
            running = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if running && !is_cancelled() {
        // Let nfqws bind its nfqueue/WinDivert handle before probing.
        std::thread::sleep(Duration::from_millis(100));
    }
    running && !is_cancelled()
}

struct TtlGuard {
    original_ttl: Option<u8>,
}

/// Probes are also used by the TTL sweep after autotune returns.
struct CancelGuard;

impl Drop for CancelGuard {
    fn drop(&mut self) {
        reset_cancel();
    }
}

impl Drop for TtlGuard {
    fn drop(&mut self) {
        let _ = crate::config::save_ttl(self.original_ttl);
    }
}

/// Keeps the firewall backends quiet for the length of the sweep.
///
/// The caller repaints the whole screen on every step, so a notice the backends
/// print between two frames lands on the last frame and is not erased until
/// some later step happens to come along.
type QuietGuard = zapret_core::firewall::QuietGuard;

/// Sweep strategy x domain x protocol and report every step through `on_event`.
///
/// The callback returns `false` to abort; whatever it has collected so far
/// comes back as a partial result, with the sweep's own cleanup (daemon, ipset,
/// TTL) already done.
pub fn run_all(
    config: &AutotuneConfig,
    on_event: &mut dyn FnMut(SweepEvent) -> bool,
    backend: &dyn FirewallBackend,
    #[cfg(target_os = "linux")] interface: &str,
) -> AutotuneResults {
    reset_cancel();
    let _cancel_guard = CancelGuard;
    let start_instant = std::time::Instant::now();
    // The sweep paints its own progress, so nothing underneath it may print.
    let _quiet_guard = QuietGuard::new();
    // Temporarily set TTL to auto (None) during autotune, restoring original TTL on exit
    let original_ttl = crate::config::load_ttl();
    let _ttl_guard = TtlGuard { original_ttl };
    let _ = crate::config::save_ttl(None);

    // Everything a cancelled sweep still owes the caller: the checks that
    // finished, the presets that finished, and how long it took.
    let partial = |mut preset_results: Vec<PresetResult>| {
        reconcile_support(&mut preset_results);
        AutotuneResults {
            preset_results,
            common_strategies: Vec::new(),
            elapsed_secs: start_instant.elapsed().as_secs(),
        }
    };

    let all_strategies = crate::strategy::get_strategies();
    let loaded = load_strategies(&config.strategy_indices, &all_strategies);
    let strat_count = loaded.len();

    let proto_steps = count_protocol_steps(config);

    // Calculate total steps upfront: per-preset baseline domain checks plus
    // strategy tests.
    let mut total = 0;
    for &preset_idx in config.preset_indices.iter() {
        let domain_count = get_domains_for_preset(preset_idx).len();
        let baseline_steps = domain_count * (1 + proto_steps);
        let strat_steps = if strat_count > 0 {
            strat_count * (1 + domain_count)
        } else {
            0
        };
        total += baseline_steps + strat_steps;
    }

    let mut report = Reporter::new(on_event, total);
    let mut done = 0;

    let mut preset_results: Vec<PresetResult> = Vec::new();

    // Save ipset once for all presets
    let saved_ipset = save_ipset();
    set_ipset_any();
    report.log(LogLevel::Info, rust_i18n::t!("autotune_ipset_any"));

    for &preset_idx in config.preset_indices.iter() {
        let domains = get_domains_for_preset(preset_idx);
        let preset_name = if preset_idx < PRESETS.len() {
            PRESETS[preset_idx].name.to_string()
        } else {
            "Custom".to_string()
        };

        report.phase(rust_i18n::t!("autotune_phase_baseline").replace("{}", &preset_name));

        // === Per-domain protocol checks (without any strategy) ===
        let domain_checks = std::thread::scope(|scope| {
            let handles: Vec<_> = domains
                .iter()
                .map(|domain| (domain, scope.spawn(move || check_domain(config, domain))))
                .collect();
            let mut checks = Vec::with_capacity(domains.len());
            let mut cancelled = false;
            for (domain, handle) in handles {
                checks.push(handle.join().unwrap_or_else(|_| {
                    let mut result = domain_check_error();
                    let protocols = DomainProtocolCheck::failed(config, domain);
                    result.domain = domain.clone();
                    result.http = protocols.http;
                    result.tls12 = protocols.tls12;
                    result.tls13 = protocols.tls13;
                    result.quic = protocols.quic;
                    result
                }));
                done += 1 + proto_steps;
                if !cancelled && !report.step(done) {
                    trigger_cancel();
                    cancelled = true;
                }
            }
            (!cancelled).then_some(checks)
        });
        let Some(domain_checks) = domain_checks else {
            report.log(LogLevel::Bad, rust_i18n::t!("autotune_cancelled"));
            if let Some(ref saved) = saved_ipset {
                restore_ipset(saved);
            }
            return partial(preset_results);
        };

        // The baseline is diagnostic only; every domain is measured again
        // under every strategy, even when it already passed without one.
        let baseline_failures = domain_checks.iter().filter(|check| !check.baseline_pass).count();

        report.log(
            if baseline_failures == 0 {
                LogLevel::Good
            } else {
                LogLevel::Info
            },
            rust_i18n::t!("autotune_log_preset")
                .replace("{name}", &preset_name)
                .replace("{blocked}", &baseline_failures.to_string())
                .replace("{total}", &domains.len().to_string()),
        );

        // === Strategy testing with real nfqws ===
        let mut strategy_results: Vec<StrategyCheckResult> = Vec::new();

        for (strat_name, strat_file) in &loaded {
            report.phase(rust_i18n::t!("autotune_testing").replace("{}", strat_name));

            let started = {
                let req = crate::plan::RunRequest::new(strat_file, false, false);
                #[cfg(target_os = "linux")]
                let req = req.with_interface(interface);
                crate::run::run_quiet(&req, backend, &crate::paths::nfqws_output_log())
            };
            done += 1;
            if !report.step(done) {
                report.log(LogLevel::Bad, rust_i18n::t!("autotune_cancelled"));
                crate::run::stop_quiet(backend);
                if let Some(ref saved) = saved_ipset {
                    restore_ipset(saved);
                }
                return partial(preset_results);
            }

            if let Err(e) = started {
                report.log(
                    LogLevel::Bad,
                    format!(
                        "{}: {}",
                        strat_name,
                        rust_i18n::t!("autotune_log_start_failed").replace("{}", &e)
                    ),
                );
                strategy_results.push(StrategyCheckResult::failed(strat_name, &domains, config));
                for _ in 0..domains.len() {
                    done += 1;
                    if !report.step(done) {
                        report.log(LogLevel::Bad, rust_i18n::t!("autotune_cancelled"));
                        if let Some(ref saved) = saved_ipset {
                            restore_ipset(saved);
                        }
                        return partial(preset_results);
                    }
                }
                continue;
            }

            let nfqws_alive = wait_for_nfqws(Duration::from_secs(3));

            if !nfqws_alive {
                report.log(
                    LogLevel::Bad,
                    format!("{}: {}", strat_name, rust_i18n::t!("autotune_log_nfqws_early")),
                );
                strategy_results.push(StrategyCheckResult::failed(strat_name, &domains, config));
                crate::run::stop_quiet(backend);
                for _ in 0..domains.len() {
                    done += 1;
                    if !report.step(done) {
                        report.log(LogLevel::Bad, rust_i18n::t!("autotune_cancelled"));
                        if let Some(ref saved) = saved_ipset {
                            restore_ipset(saved);
                        }
                        return partial(preset_results);
                    }
                }
                continue;
            }

            let dc_results = std::thread::scope(|scope| {
                let handles: Vec<_> = domains
                    .iter()
                    .map(|domain| (domain, scope.spawn(move || check_protocols(config, domain))))
                    .collect();
                let mut checks = Vec::with_capacity(domains.len());
                let mut cancelled = false;
                for (domain, handle) in handles {
                    checks.push(
                        handle
                            .join()
                            .unwrap_or_else(|_| DomainProtocolCheck::failed(config, domain)),
                    );
                    done += 1;
                    if !cancelled && !report.step(done) {
                        trigger_cancel();
                        cancelled = true;
                    }
                }
                (!cancelled).then_some(checks)
            });
            let Some(dc_results) = dc_results else {
                report.log(LogLevel::Bad, rust_i18n::t!("autotune_cancelled"));
                crate::run::stop_quiet(backend);
                if let Some(ref saved) = saved_ipset {
                    restore_ipset(saved);
                }
                return partial(preset_results);
            };

            crate::run::stop_quiet(backend);

            let result = StrategyCheckResult::from_checks(strat_name, dc_results);
            // One line per strategy is the heartbeat of a sweep that can run
            // for ten minutes, and it is the only place the per-strategy
            // verdict shows up before the report opens. The name is left out
            // because the phase line right above it already said which
            // strategy this is.
            let over = if result.protocols_working.is_empty() {
                rust_i18n::t!("atv_none").to_string()
            } else {
                result.protocols_working.join(" ")
            };
            let summary = rust_i18n::t!("autotune_log_strategy")
                .replace("{score}", &result.score().to_string())
                .replace("{total}", &result.total().to_string())
                .replace("{}", &over);
            report.log(if result.works { LogLevel::Good } else { LogLevel::Bad }, summary);

            strategy_results.push(result);
        }

        preset_results.push(PresetResult {
            preset_name,
            domain_checks,
            strategy_results,
        });
    }

    // A later successful probe can disprove an earlier "unsupported" result.
    // Reconcile all observations before ranking, regardless of strategy order.
    reconcile_support(&mut preset_results);
    let all_working_strategy_names: Vec<std::collections::HashSet<String>> = preset_results
        .iter()
        .map(|preset| {
            preset
                .strategy_results
                .iter()
                .filter(|result| result.works)
                .map(|result| result.strategy_name.clone())
                .collect()
        })
        .collect();

    // Find common strategies (work across ALL presets)
    let common_strategies = if config.preset_indices.len() > 1 && !all_working_strategy_names.is_empty() {
        let mut common: std::collections::HashSet<String> = all_working_strategy_names[0].clone();
        for wm in &all_working_strategy_names[1..] {
            common.retain(|name| wm.contains(name));
        }
        let mut v: Vec<String> = common.into_iter().collect();
        v.sort();
        v
    } else {
        // Single preset: all working strategies are "common"
        preset_results
            .first()
            .map(|pr| {
                let mut names: Vec<String> = pr
                    .strategy_results
                    .iter()
                    .filter(|s| s.works)
                    .map(|s| s.strategy_name.clone())
                    .collect();
                names.sort();
                names
            })
            .unwrap_or_default()
    };

    // Restore original ipset
    if let Some(ref saved) = saved_ipset {
        restore_ipset(saved);
        report.log(LogLevel::Good, rust_i18n::t!("autotune_ipset_restored"));
    }

    let results = AutotuneResults {
        preset_results,
        common_strategies,
        elapsed_secs: start_instant.elapsed().as_secs(),
    };

    match save_results_file(&results) {
        Ok(path) => report.log(
            LogLevel::Info,
            rust_i18n::t!("autotune_saving_results").replace("{}", &path),
        ),
        Err(e) => report.log(LogLevel::Bad, e),
    }
    results
}
