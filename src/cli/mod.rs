//! Command-line surface of zapret-rust.
//!
//! The program is a TUI by default. Every menu action has a flag equivalent
//! here, so the same things can be configured and run from a script without a
//! terminal: run, downloads, interface/strategy/gamefilter/backend/ipset/TTL/
//! fakes/router, autotune, the service, Defender exclusions, the Discord
//! H.264 fix (Linux) and the list files.
//!
//! The flags themselves live in [`args`], grouped by the part of the program
//! they belong to. This module only answers the questions the rest of the
//! binary asks: which one action was requested, does it need root, and is this
//! a TUI run or not.

mod action;
mod args;
mod help;

pub use args::Cli;

pub use action::{Action, DefenderAction, ServiceAction};
pub use help::show_help;

impl Cli {
    /// True when at least one flag asks for something other than the TUI.
    pub fn has_non_tui_request(&self) -> bool {
        if self.run.no_tui || self.run.run || self.has_settings() {
            return true;
        }
        // An invalid combination is still a command-line request: let the
        // command layer report it instead of silently opening the TUI.
        match self.action() {
            Ok(action) => action.is_some(),
            Err(_) => true,
        }
    }

    /// True when a persistent setting is being changed.
    pub fn has_settings(&self) -> bool {
        self.settings.has_any()
    }

    /// The operation requested by the flags, or `None` for the normal TUI.
    ///
    /// `--no-tui` is a mode rather than an action: with an explicit action it
    /// just says "do not fall back to the TUI", and on its own it means `--run`.
    pub fn action(&self) -> Result<Option<Action>, String> {
        let mut actions: Vec<Action> = Vec::new();

        if self.run.run {
            actions.push(Action::Run);
        }
        if let Some(version) = &self.downloads.download_zapret {
            actions.push(Action::DownloadZapret(version.clone()));
        }
        if let Some(version) = &self.downloads.download_strategies {
            actions.push(Action::DownloadStrategies(version.clone()));
        }
        if self.downloads.download_defaults {
            actions.push(Action::DownloadDefaults);
        }
        #[cfg(target_os = "linux")]
        if self.inspect.list_interfaces {
            actions.push(Action::ListInterfaces);
        }
        if self.inspect.list_strategies {
            actions.push(Action::ListStrategies);
        }
        if self.inspect.list_fakes {
            actions.push(Action::ListFakes);
        }
        if self.inspect.list_lists {
            actions.push(Action::ListLists);
        }
        if self.inspect.list_domains {
            actions.push(Action::ListDomains);
        }
        if self.inspect.list_tags_zapret {
            actions.push(Action::ListTagsZapret);
        }
        if self.inspect.list_tags_strategies {
            actions.push(Action::ListTagsStrategies);
        }
        if self.inspect.show_config {
            actions.push(Action::ShowConfig);
        }
        if self.inspect.status {
            actions.push(Action::Status);
        }
        if self.inspect.autotune_results {
            actions.push(Action::ShowAutotuneResults);
        }
        if self.inspect.solver_report {
            actions.push(Action::ShowSolverReport);
        }
        if let Some(file) = &self.edit.edit_list {
            actions.push(Action::EditList(file.clone()));
        }
        if let Some(preset) = &self.edit.edit_domains {
            actions.push(Action::EditDomains(preset.clone()));
        }
        if self.autotune.autotune {
            actions.push(Action::Autotune);
        }
        if self.solver.is_requested() {
            actions.push(Action::Solve {
                diagnose_only: self.solver.solve_diagnose,
            });
        }
        if self.autotune.ttl_autopick {
            actions.push(Action::TtlAutopick);
        }
        if self.service.service_install {
            actions.push(Action::Service(ServiceAction::Install));
        }
        if self.service.service_start {
            actions.push(Action::Service(ServiceAction::Start));
        }
        if self.service.service_stop {
            actions.push(Action::Service(ServiceAction::Stop));
        }
        if self.service.service_restart {
            actions.push(Action::Service(ServiceAction::Restart));
        }
        if self.service.service_uninstall {
            actions.push(Action::Service(ServiceAction::Uninstall));
        }
        if self.service.service_status {
            actions.push(Action::Service(ServiceAction::Status));
        }
        if self.defender.defender_add {
            actions.push(Action::Defender(DefenderAction::Add));
        }
        if self.defender.defender_remove {
            actions.push(Action::Defender(DefenderAction::Remove));
        }
        if self.defender.defender_status {
            actions.push(Action::Defender(DefenderAction::Status));
        }
        #[cfg(target_os = "linux")]
        if self.fix.fix_discord_openh264 {
            actions.push(Action::FixDiscordOpenh264(self.fix.fix_discord_restart));
        }

        if actions.len() > 1 {
            let names: Vec<&str> = actions.iter().map(Action::label).collect();
            return Err(format!("{} {}", rust_i18n::t!("cli_err_conflict"), names.join(", ")));
        }

        if self.autotune.has_options() && !self.autotune.autotune {
            return Err(rust_i18n::t!("cli_err_autotune_opts").replace("{flag}", "--autotune"));
        }

        if self.solver.has_options() && !self.solver.is_requested() {
            return Err(rust_i18n::t!("cli_err_solver_opts").replace("{flag}", "--solve"));
        }

        #[cfg(target_os = "linux")]
        if self.fix.fix_discord_restart && !self.fix.fix_discord_openh264 {
            return Err(rust_i18n::t!("cli_err_fix_discord_restart")
                .replace("{flag}", "--fix-discord-restart")
                .replace("{fix_flag}", "--fix-discord-openh264"));
        }

        // Run parameters are only useful for a launch. Supplying one means the
        // user asked for that launch, not for the menu.
        #[cfg(target_os = "linux")]
        let has_run_options = self.run.config.is_some()
            || self.run.strategy.is_some()
            || self.run.interface.is_some()
            || self.run.gamefiltertcp
            || self.run.gamefilterudp;
        #[cfg(not(target_os = "linux"))]
        let has_run_options = self.run.config.is_some()
            || self.run.strategy.is_some()
            || self.run.gamefiltertcp
            || self.run.gamefilterudp;

        Ok(actions
            .pop()
            .or_else(|| (self.run.no_tui || has_run_options).then_some(Action::Run)))
    }

    /// Whether the selected operation needs to run as root.
    pub fn needs_admin(&self) -> bool {
        if self.help {
            return false;
        }
        // Report an invalid combination (or an autotune option without
        // `--autotune`) without asking for a password first.
        let Ok(action) = self.action() else {
            return false;
        };
        if self.has_settings() || self.run.no_tui || self.run.run {
            return true;
        }
        match action {
            Some(action) => action.needs_admin(),
            // No action means the interactive TUI, which needs root.
            None => true,
        }
    }
}

/// `on`/`off` and the usual spellings, for flags with an optional value.
pub(super) fn parse_toggle(value: &str) -> Result<bool, String> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" | "enable" | "enabled" => Ok(true),
        "0" | "false" | "no" | "off" | "disable" | "disabled" => Ok(false),
        other => Err(format!("expected on/off, got '{other}'")),
    }
}
