//! The Solver (Решатель) configuration menu.

use zapret_wrapper::solver::SolverPresetKind;

use crate::menus::{Menu, Row};
use crate::state::AppState;
use crate::theme::Theme;

pub fn render(app: &AppState) -> Menu {
    let preset_val = format!("< {} >", app.solver_config.preset.display_name());

    let custom_val = if app.solver_domains_editing {
        let caret = if app.solver_custom_domains_input.len().is_multiple_of(2) {
            "_"
        } else {
            " "
        };
        format!("[ {}{caret} ]", app.solver_custom_domains_input)
    } else if app.solver_custom_domains_input.trim().is_empty() {
        rust_i18n::t!("menu_solver_domains_empty").into_owned()
    } else {
        format!("< {} >", app.solver_custom_domains_input.trim())
    };

    let mode_val = if app.solver_config.diagnose_only {
        format!("< {} >", rust_i18n::t!("menu_solver_mode_diagnose"))
    } else {
        format!("< {} >", rust_i18n::t!("menu_solver_mode_full"))
    };

    let has_report = app.solver_report.is_some();
    let has_any_report = has_report || zapret_wrapper::solver::load_report_file().is_some();
    let results_val = if has_report {
        rust_i18n::t!("menu_autotune_view").into_owned()
    } else {
        rust_i18n::t!("menu_autotune_no_results").into_owned()
    };
    let dump_val = if has_any_report {
        rust_i18n::t!("menu_solver_dump_ready").into_owned()
    } else {
        rust_i18n::t!("menu_autotune_no_results").into_owned()
    };

    let domains_style = if app.solver_domains_editing {
        Theme::accent()
    } else if app.solver_config.preset == SolverPresetKind::Custom && app.solver_custom_domains_input.trim().is_empty()
    {
        Theme::warn()
    } else {
        Theme::value()
    };

    let rows = vec![
        Row::value(rust_i18n::t!("menu_solver_preset"), preset_val),
        Row::value(rust_i18n::t!("menu_solver_domains"), custom_val).styled_value(domains_style),
        Row::value(rust_i18n::t!("menu_solver_mode"), mode_val),
        Row::checked(rust_i18n::t!("menu_solver_ttl"), app.solver_config.try_ttl_tuning),
        Row::checked(rust_i18n::t!("menu_solver_fakes"), app.solver_config.try_fake_tuning),
        Row::value(rust_i18n::t!("menu_solver_results"), results_val).styled_value(if has_report {
            Theme::value()
        } else {
            Theme::muted()
        }),
        Row::value(rust_i18n::t!("menu_solver_dump"), dump_val).styled_value(if has_any_report {
            Theme::value()
        } else {
            Theme::muted()
        }),
        Row::new(rust_i18n::t!("menu_solver_run")),
        Row::new(rust_i18n::t!("menu_autotune_back")),
    ];

    Menu::new(rust_i18n::t!("menu_solver_title"), rows).at(app.solver_menu.index())
}
