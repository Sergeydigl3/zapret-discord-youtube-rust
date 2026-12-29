//! The `--help` text.
//!
//! Option syntax comes from clap; locales contain only descriptions and headings.
//! Dynamic choices use the same tables as the runtime, and examples live in code.

use std::io::Write;

use clap::{Command, CommandFactory};

use super::Cli;

struct HelpRow {
    flags: String,
    description: String,
}

impl HelpRow {
    fn new(command: &Command, id: &str, description: String) -> Self {
        let arg = command
            .get_arguments()
            .find(|arg| arg.get_id() == id)
            .expect("help row must refer to a declared CLI argument");
        let mut flags = match arg.get_short() {
            Some(short) => format!("-{short}, "),
            None => "    ".to_string(),
        };
        flags.push_str("--");
        flags.push_str(arg.get_long().expect("help options must have a long name"));
        if arg.get_action().takes_values() {
            let name = arg
                .get_value_names()
                .and_then(|names| names.first())
                .map(|name| name.as_str())
                .expect("value-taking options must declare a value name");
            if arg.get_num_args().is_some_and(|range| range.min_values() == 0) {
                flags.push_str(&format!(" [{name}]"));
            } else {
                flags.push_str(&format!(" {name}"));
            }
        }
        Self { flags, description }
    }
}

/// Print the help, ignoring a closed pipe (`zapret-rust --help | head`).
pub fn show_help() {
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(render_help().as_bytes());
    let _ = stdout.flush();
}

/// Build the whole help text.
pub fn render_help() -> String {
    let mut command = Cli::command();
    command.build();
    let sections = help_sections(&command);
    let width = flag_column_width(&sections);

    let mut out = String::new();
    out.push_str(&rust_i18n::t!("cli_usage"));
    out.push_str(" zapret-rust [OPTIONS]");
    out.push('\n');
    out.push_str(&rust_i18n::t!("cli_desc"));
    out.push_str("\n\n");

    out.push_str(&rust_i18n::t!("cli_how_title"));
    out.push('\n');
    for key in ["cli_how_1", "cli_how_2", "cli_how_3"] {
        out.push_str("  ");
        out.push_str(&rust_i18n::t!(key).replace("{flags}", "--set-*"));
        out.push('\n');
    }

    for (title, rows) in &sections {
        push_section(&mut out, title, rows, width);
    }

    push_examples(&mut out);
    out
}

/// All option groups, in the order they are printed.
fn help_sections(command: &Command) -> Vec<(String, Vec<HelpRow>)> {
    vec![
        (rust_i18n::t!("cli_group_common").to_string(), common_rows(command)),
        (rust_i18n::t!("cli_group_run").to_string(), run_rows(command)),
        (rust_i18n::t!("cli_group_settings").to_string(), settings_rows(command)),
        (rust_i18n::t!("cli_group_downloads").to_string(), download_rows(command)),
        (rust_i18n::t!("cli_group_actions").to_string(), action_rows(command)),
        (rust_i18n::t!("cli_group_inspect").to_string(), inspect_rows(command)),
    ]
}

/// Rows of the "common" group: options that fit every other group.
fn common_rows(command: &Command) -> Vec<HelpRow> {
    vec![
        HelpRow::new(command, "cache_dir", rust_i18n::t!("cli_opt_d").to_string()),
        HelpRow::new(command, "help", rust_i18n::t!("cli_opt_h").to_string()),
    ]
}

/// Rows of the "run" group.
fn run_rows(command: &Command) -> Vec<HelpRow> {
    let mut rows = vec![
        HelpRow::new(command, "config", rust_i18n::t!("cli_opt_c").to_string()),
        HelpRow::new(command, "strategy", rust_i18n::t!("cli_opt_s").to_string()),
    ];
    #[cfg(target_os = "linux")]
    rows.push(HelpRow::new(
        command,
        "interface",
        rust_i18n::t!("cli_opt_i").to_string(),
    ));
    rows.extend([
        HelpRow::new(command, "gamefiltertcp", rust_i18n::t!("cli_opt_t").to_string()),
        HelpRow::new(command, "gamefilterudp", rust_i18n::t!("cli_opt_u").to_string()),
        HelpRow::new(
            command,
            "no_tui",
            rust_i18n::t!("cli_opt_no_tui").replace("{run_flag}", "--run"),
        ),
        HelpRow::new(command, "run", rust_i18n::t!("cli_opt_run").to_string()),
    ]);
    rows
}

/// `--set-backend` choices, taken from the compiled backend list.
#[cfg(target_os = "linux")]
fn backend_names() -> String {
    use zapret_core::firewall::LinuxBackend;

    LinuxBackend::variants()
        .iter()
        .map(|backend| backend.to_config())
        .collect::<Vec<_>>()
        .join(", ")
}

/// `--set-ipset-mode` choices, taken from the mode enum.
fn ipset_mode_names() -> String {
    zapret_wrapper::lists::IpsetMode::all()
        .iter()
        .map(|mode| mode.keyword())
        .collect::<Vec<_>>()
        .join(", ")
}

/// `--set-youtube-ws` choices, taken from the mode table the parser expands to.
fn youtube_ws_mode_names() -> String {
    zapret_wrapper::strategy::youtube_ws::YoutubeWsMode::valid_names().join(", ")
}

/// `--set-dns-upstream` choices, taken from `DnsUpstream::ALL`.
fn dns_upstream_names() -> String {
    zapret_wrapper::dns_proxy::DnsUpstream::valid_names().join(", ")
}

/// `--set-dns-scope` choices, taken from `DnsScope::ALL`.
fn dns_scope_names() -> String {
    zapret_wrapper::dns_proxy::DnsScope::valid_names().join(", ")
}

/// Autotune preset names, taken from the preset table.
fn preset_names() -> String {
    zapret_wrapper::domains::PRESETS
        .iter()
        .map(|preset| preset.name.to_lowercase())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Solver profile keywords, taken from the SolverPresetKind enum.
fn solver_profile_names() -> String {
    zapret_wrapper::solver::SolverPresetKind::ALL
        .iter()
        .map(|kind| kind.keyword())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Autotune protocol switches, taken from the protocol table.
fn protocol_names() -> String {
    zapret_wrapper::autotune::types::PROTOCOL_NAMES.join(", ")
}

/// Rows of the "settings" group.
fn settings_rows(command: &Command) -> Vec<HelpRow> {
    let mut rows = Vec::new();
    #[cfg(target_os = "linux")]
    rows.push(HelpRow::new(
        command,
        "set_interface",
        rust_i18n::t!("cli_opt_set_interface").to_string(),
    ));
    rows.push(HelpRow::new(
        command,
        "set_strategy",
        rust_i18n::t!("cli_opt_set_strategy").to_string(),
    ));
    rows.extend([
        HelpRow::new(
            command,
            "set_gamefilter_tcp",
            rust_i18n::t!("cli_opt_set_gf_tcp").to_string(),
        ),
        HelpRow::new(
            command,
            "set_gamefilter_udp",
            rust_i18n::t!("cli_opt_set_gf_udp").to_string(),
        ),
    ]);
    #[cfg(target_os = "linux")]
    rows.push(HelpRow::new(
        command,
        "set_backend",
        rust_i18n::t!("cli_opt_set_backend").replace("{backends}", &backend_names()),
    ));
    rows.push(HelpRow::new(
        command,
        "set_ipset_mode",
        rust_i18n::t!("cli_opt_set_ipset").replace("{modes}", &ipset_mode_names()),
    ));
    #[cfg(target_os = "linux")]
    rows.push(HelpRow::new(
        command,
        "set_router",
        rust_i18n::t!("cli_opt_set_router").to_string(),
    ));
    rows.push(HelpRow::new(
        command,
        "set_youtube_ws",
        rust_i18n::t!("cli_opt_set_youtube_ws").replace("{modes}", &youtube_ws_mode_names()),
    ));
    rows.push(HelpRow::new(
        command,
        "set_ttl",
        rust_i18n::t!("cli_opt_set_ttl")
            .replace("{min}", &zapret_wrapper::domains::ttl::TTL_MIN.to_string())
            .replace("{max}", &zapret_wrapper::domains::ttl::TTL_MAX.to_string()),
    ));
    rows.extend([
        HelpRow::new(
            command,
            "set_fake_discord",
            rust_i18n::t!("cli_opt_set_fake_discord").replace("{list_flag}", "--list-fakes"),
        ),
        HelpRow::new(
            command,
            "set_fake_gamefilter",
            rust_i18n::t!("cli_opt_set_fake_gamefilter").replace("{list_flag}", "--list-fakes"),
        ),
        HelpRow::new(
            command,
            "set_dns_proxy",
            rust_i18n::t!("cli_opt_set_dns_proxy").to_string(),
        ),
        HelpRow::new(
            command,
            "set_dns_upstream",
            rust_i18n::t!("cli_opt_set_dns_upstream").replace("{providers}", &dns_upstream_names()),
        ),
        HelpRow::new(
            command,
            "set_dns_scope",
            rust_i18n::t!("cli_opt_set_dns_scope").replace("{modes}", &dns_scope_names()),
        ),
    ]);
    rows
}

/// Rows of the "downloads" group.
fn download_rows(command: &Command) -> Vec<HelpRow> {
    vec![
        HelpRow::new(
            command,
            "download_zapret",
            rust_i18n::t!("cli_opt_dl_zapret").to_string(),
        ),
        HelpRow::new(
            command,
            "download_strategies",
            rust_i18n::t!("cli_opt_dl_strat").to_string(),
        ),
        HelpRow::new(
            command,
            "download_defaults",
            rust_i18n::t!("cli_opt_dl_defaults").to_string(),
        ),
        HelpRow::new(command, "generation", rust_i18n::t!("cli_opt_dl_gen").to_string()),
    ]
}

/// Rows of the "actions" group.
fn action_rows(command: &Command) -> Vec<HelpRow> {
    let mut rows: Vec<HelpRow> = Vec::new();
    rows.extend([
        HelpRow::new(command, "autotune", rust_i18n::t!("cli_opt_autotune").to_string()),
        HelpRow::new(
            command,
            "autotune_presets",
            rust_i18n::t!("cli_opt_autotune_presets").replace("{presets}", &preset_names()),
        ),
        HelpRow::new(
            command,
            "autotune_strategies",
            rust_i18n::t!("cli_opt_autotune_strategies").to_string(),
        ),
        HelpRow::new(
            command,
            "autotune_requests",
            rust_i18n::t!("cli_opt_autotune_requests").to_string(),
        ),
        HelpRow::new(
            command,
            "autotune_protocols",
            rust_i18n::t!("cli_opt_autotune_protocols").replace("{protocols}", &protocol_names()),
        ),
        HelpRow::new(
            command,
            "ttl_autopick",
            rust_i18n::t!("cli_opt_ttl_autopick").to_string(),
        ),
        HelpRow::new(
            command,
            "solve",
            rust_i18n::t!("cli_opt_solve").replace("{profiles}", &solver_profile_names()),
        ),
        HelpRow::new(
            command,
            "solve_domains",
            rust_i18n::t!("cli_opt_solve_domains").to_string(),
        ),
        HelpRow::new(
            command,
            "solve_diagnose",
            rust_i18n::t!("cli_opt_solve_diagnose").to_string(),
        ),
        HelpRow::new(command, "solve_apply", rust_i18n::t!("cli_opt_solve_apply").to_string()),
        HelpRow::new(
            command,
            "solve_output",
            rust_i18n::t!("cli_opt_solve_output").to_string(),
        ),
        HelpRow::new(
            command,
            "service_install",
            rust_i18n::t!("cli_opt_service_install").to_string(),
        ),
        HelpRow::new(
            command,
            "service_start",
            rust_i18n::t!("cli_opt_service_start").to_string(),
        ),
        HelpRow::new(
            command,
            "service_stop",
            rust_i18n::t!("cli_opt_service_stop").to_string(),
        ),
        HelpRow::new(
            command,
            "service_restart",
            rust_i18n::t!("cli_opt_service_restart").to_string(),
        ),
        HelpRow::new(
            command,
            "service_uninstall",
            rust_i18n::t!("cli_opt_service_uninstall").to_string(),
        ),
        HelpRow::new(
            command,
            "service_status",
            rust_i18n::t!("cli_opt_service_status").to_string(),
        ),
        HelpRow::new(
            command,
            "defender_add",
            rust_i18n::t!("cli_opt_defender_add").to_string(),
        ),
        HelpRow::new(
            command,
            "defender_remove",
            rust_i18n::t!("cli_opt_defender_remove").to_string(),
        ),
        HelpRow::new(
            command,
            "defender_status",
            rust_i18n::t!("cli_opt_defender_status").to_string(),
        ),
        HelpRow::new(command, "edit_list", rust_i18n::t!("cli_opt_edit_list").to_string()),
        HelpRow::new(
            command,
            "edit_domains",
            rust_i18n::t!("cli_opt_edit_domains").replace("{presets}", &preset_names()),
        ),
    ]);
    #[cfg(target_os = "linux")]
    rows.extend([
        HelpRow::new(
            command,
            "fix_discord_openh264",
            rust_i18n::t!("cli_opt_fix_discord_openh264").to_string(),
        ),
        HelpRow::new(
            command,
            "fix_discord_restart",
            rust_i18n::t!("cli_opt_fix_discord_restart").replace("{fix_flag}", "--fix-discord-openh264"),
        ),
    ]);
    rows
}

/// Rows of the "inspect" group.
fn inspect_rows(command: &Command) -> Vec<HelpRow> {
    let mut rows = Vec::new();
    #[cfg(target_os = "linux")]
    rows.push(HelpRow::new(
        command,
        "list_interfaces",
        rust_i18n::t!("cli_opt_list_ifaces").to_string(),
    ));
    rows.extend([
        HelpRow::new(
            command,
            "list_strategies",
            rust_i18n::t!("cli_opt_list_strategies").to_string(),
        ),
        HelpRow::new(command, "list_fakes", rust_i18n::t!("cli_opt_list_fakes").to_string()),
        HelpRow::new(command, "list_lists", rust_i18n::t!("cli_opt_list_lists").to_string()),
        HelpRow::new(
            command,
            "list_domains",
            rust_i18n::t!("cli_opt_list_domains").to_string(),
        ),
        HelpRow::new(
            command,
            "list_tags_zapret",
            rust_i18n::t!("cli_opt_list_tags_zapret").to_string(),
        ),
        HelpRow::new(
            command,
            "list_tags_strategies",
            rust_i18n::t!("cli_opt_list_tags_strategies").to_string(),
        ),
        HelpRow::new(command, "status", rust_i18n::t!("cli_opt_status").to_string()),
        HelpRow::new(command, "show_config", rust_i18n::t!("cli_opt_show_config").to_string()),
        HelpRow::new(
            command,
            "autotune_results",
            rust_i18n::t!("cli_opt_autotune_results").to_string(),
        ),
        HelpRow::new(
            command,
            "solver_report",
            rust_i18n::t!("cli_opt_solver_report").to_string(),
        ),
    ]);
    rows
}

/// The widest flags column across every section, so descriptions line up in
/// one column from the first group to the last.
fn flag_column_width(sections: &[(String, Vec<HelpRow>)]) -> usize {
    sections
        .iter()
        .flat_map(|(_, rows)| rows)
        .map(|row| row.flags.chars().count())
        .max()
        .unwrap_or(0)
}

fn push_section(out: &mut String, title: &str, rows: &[HelpRow], width: usize) {
    out.push('\n');
    out.push_str(title);
    out.push('\n');
    for row in rows {
        push_row(out, row, width);
    }
}

/// Print one structured row, padding the flags to the shared column width.
fn push_row(out: &mut String, row: &HelpRow, width: usize) {
    let flags = &row.flags;
    let description = &row.description;

    let column = 2 + width + 2;
    let padding = width.saturating_sub(flags.chars().count()) + 2;
    out.push_str("  ");
    out.push_str(flags);
    out.push_str(&" ".repeat(padding));

    let mut lines = description.split('\n');
    if let Some(first) = lines.next() {
        out.push_str(first);
    }
    out.push('\n');
    for line in lines {
        out.push_str(&" ".repeat(column));
        out.push_str(line);
        out.push('\n');
    }
}

fn push_examples(out: &mut String) {
    out.push('\n');
    out.push_str(&rust_i18n::t!("cli_group_examples"));
    out.push('\n');
    let examples = [
        ("cli_example_1_title", "zapret-rust"),
        ("cli_example_2_title", "zapret-rust --no-tui"),
        #[cfg(target_os = "linux")]
        (
            "cli_example_3_title",
            "zapret-rust --set-interface eth0 --set-strategy general.bat",
        ),
        #[cfg(not(target_os = "linux"))]
        ("cli_example_3_title", "zapret-rust --set-strategy general.bat"),
        ("cli_example_4_title", "zapret-rust --download-defaults"),
        (
            "cli_example_5_title",
            "zapret-rust --autotune --autotune-presets discord,youtube",
        ),
    ];
    for (title, command) in examples {
        out.push_str("  ");
        out.push_str(&rust_i18n::t!(title));
        out.push('\n');
        out.push_str("    ");
        out.push_str(command);
        out.push('\n');
    }
}
