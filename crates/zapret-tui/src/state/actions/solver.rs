//! Actions for the Solver menu and Solver report screen.

use zapret_wrapper::run::queue_in_use;
use zapret_wrapper::solver::{self, SolverPresetKind};

use crate::state::screens::{ActiveScreen, SolverMenuState};
use crate::state::AppState;

pub fn activate(app: &mut AppState) {
    match app.active_screen {
        ActiveScreen::SolverSubmenu => match app.solver_menu {
            SolverMenuState::Preset => cycle_preset(app, true),
            SolverMenuState::CustomDomains => {
                app.solver_domains_editing = true;
            }
            SolverMenuState::Mode => {
                app.solver_config.diagnose_only = !app.solver_config.diagnose_only;
            }
            SolverMenuState::TtlTuning => {
                app.solver_config.try_ttl_tuning = !app.solver_config.try_ttl_tuning;
            }
            SolverMenuState::FakeTuning => {
                app.solver_config.try_fake_tuning = !app.solver_config.try_fake_tuning;
            }
            SolverMenuState::Results => {
                if app.solver_report.is_some() {
                    app.solver_report_scroll = 0;
                    app.open(ActiveScreen::SolverResultsSubmenu);
                } else {
                    app.status_message = Some(rust_i18n::t!("menu_autotune_no_results").into_owned());
                }
            }
            SolverMenuState::DumpReport => dump_report(app),
            SolverMenuState::Run => start_solver_run(app),
            SolverMenuState::Back => {
                app.back();
            }
        },
        ActiveScreen::SolverResultsSubmenu => {
            apply_report_fixes(app);
        }
        _ => unreachable!("solver screens only"),
    }
}

pub fn cycle(app: &mut AppState, forward: bool) {
    match app.active_screen {
        ActiveScreen::SolverSubmenu => match app.solver_menu {
            SolverMenuState::Preset => cycle_preset(app, forward),
            SolverMenuState::CustomDomains => {
                if forward {
                    app.solver_domains_editing = true;
                }
            }
            SolverMenuState::Mode => {
                app.solver_config.diagnose_only = !app.solver_config.diagnose_only;
            }
            SolverMenuState::TtlTuning => {
                app.solver_config.try_ttl_tuning = !app.solver_config.try_ttl_tuning;
            }
            SolverMenuState::FakeTuning => {
                app.solver_config.try_fake_tuning = !app.solver_config.try_fake_tuning;
            }
            _ => {
                if forward {
                    activate(app);
                }
            }
        },
        ActiveScreen::SolverResultsSubmenu if forward => {
            apply_report_fixes(app);
        }
        ActiveScreen::SolverResultsSubmenu => {}
        _ => {}
    }
}

fn cycle_preset(app: &mut AppState, forward: bool) {
    let all = SolverPresetKind::ALL;
    let pos = all.iter().position(|p| *p == app.solver_config.preset).unwrap_or(0);
    let next = AppState::cycle_index(pos, all.len(), forward);
    app.solver_config.preset = all[next];
}

fn start_solver_run(app: &mut AppState) {
    let parsed = solver::parse_custom_domains(&app.solver_custom_domains_input);
    if app.solver_config.preset == SolverPresetKind::Custom && parsed.is_empty() {
        app.show_error(rust_i18n::t!("solver_err_no_domains").into_owned());
        return;
    }
    if !app.solver_config.diagnose_only {
        if !app.check_dependencies() {
            return;
        }
        if queue_in_use() {
            app.status_message = Some(rust_i18n::t!("autotune_err_nfqws_running").into_owned());
            return;
        }
    }
    app.solver_config.custom_domains = parsed;
    app.should_run_solver = true;
}

/// Apply all verified automatic fixes from the current Solver report and sync
/// TUI state with the newly saved configuration.
pub fn apply_report_fixes(app: &mut AppState) {
    let Some(fixes) = app.solver_report.as_ref().map(|r| r.auto_fixes.clone()) else {
        app.back();
        return;
    };
    if fixes.is_empty() {
        app.status_message = Some(rust_i18n::t!("solver_nothing_to_apply").into_owned());
        return;
    }
    match solver::apply_fixes(&fixes) {
        Ok(applied) => {
            app.reload_from_config();
            app.status_message = Some(format!("{} ({})", rust_i18n::t!("solver_applied_ok"), applied.len()));
        }
        Err(err) => {
            app.show_error(err);
        }
    }
}

/// Export the current (or last saved) Solver report to a plain-text file and
/// copy it to the system clipboard when available.
pub fn dump_report(app: &mut AppState) {
    let dump = app
        .solver_report
        .as_ref()
        .map(solver::format_report_dump)
        .or_else(solver::load_report_file);

    let Some(dump) = dump else {
        app.status_message = Some(rust_i18n::t!("menu_autotune_no_results").into_owned());
        return;
    };

    let copied = solver::try_copy_to_clipboard(&dump);
    match solver::export_dump_text(&dump, None) {
        Ok(path) => {
            let key = if copied {
                "solver_dump_saved_clip"
            } else {
                "solver_dump_saved"
            };
            app.status_message = Some(rust_i18n::t!(key).replace("{}", &path.display().to_string()));
        }
        Err(err) => {
            if copied {
                app.status_message = Some(rust_i18n::t!("solver_dump_clip_only").into_owned());
            } else {
                app.show_error(err);
            }
        }
    }
}
