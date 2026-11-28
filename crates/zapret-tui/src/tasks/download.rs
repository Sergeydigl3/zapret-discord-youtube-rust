//! The three download flows: zapret, strategies and both at once.

use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::event::Event;
use ratatui::Terminal;
use std::io;
use std::sync::mpsc::Receiver;
use zapret_wrapper::strategy;

use crate::screen::run_download;
use crate::state::{ActiveScreen, AppState, VersionTarget};

/// Resolve the version selector chosen in the submenu into the string
/// `install_dependencies` expects.
///
/// The symbolic `recommended` is understood by both downloaders, so the
/// generation-specific pinned tag is left to `zapret_fetch` rather than
/// hard-coded here.
pub fn nfqws_version(app: &AppState) -> String {
    match &app.nfqws_target {
        VersionTarget::Recommended => "recommended".to_string(),
        VersionTarget::Latest => "latest".to_string(),
        VersionTarget::Tag(t) => t.clone(),
    }
}

pub fn strategies_version(app: &AppState) -> String {
    match &app.strat_target {
        VersionTarget::Recommended => "recommended".to_string(),
        VersionTarget::Latest => "latest".to_string(),
        VersionTarget::Tag(t) => t.clone(),
    }
}

pub fn download_zapret(
    app: &mut AppState,
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    rx: &Receiver<Event>,
) -> Result<(), io::Error> {
    let nfqws_ver = nfqws_version(app);
    let gen = zapret_wrapper::fetch_generation(app.nfqws_gen);

    let res = run_download(terminal, rx, || {
        zapret_fetch::install_dependencies(&zapret_wrapper::install_targets(), gen, &nfqws_ver, "skip")
    })?;

    if let Err(e) = res {
        app.show_error(e.to_string());
        return Ok(());
    }

    app.status_message = Some(rust_i18n::t!("msg_dl_zapret_ok").into_owned());
    app.active_screen = ActiveScreen::DownloadZapretSubmenu;
    app.refresh_dep_status();
    Ok(())
}

pub fn download_strategies(
    app: &mut AppState,
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    rx: &Receiver<Event>,
) -> Result<(), io::Error> {
    let strat_ver = strategies_version(app);
    let gen = zapret_wrapper::fetch_generation(app.strat_gen);

    let res = run_download(terminal, rx, || {
        zapret_fetch::install_dependencies(&zapret_wrapper::install_targets(), gen, "skip", &strat_ver)
    })?;

    if let Err(e) = res {
        app.show_error(e.to_string());
        return Ok(());
    }

    app.status_message = Some(rust_i18n::t!("msg_dl_strat_ok").into_owned());
    app.strategies = strategy::get_strategies();
    app.active_screen = ActiveScreen::DownloadStrategiesSubmenu;
    app.refresh_dep_status();
    Ok(())
}

pub fn download_defaults(
    app: &mut AppState,
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    rx: &Receiver<Event>,
) -> Result<(), io::Error> {
    // Both halves of the recommended install are the same generation: whichever
    // one the machine is set up for, so a mixed cache keeps its existing line.
    let gen = zapret_wrapper::fetch_generation(zapret_wrapper::paths::auto_generation());

    let res = run_download(terminal, rx, || {
        zapret_fetch::install_dependencies(
            &zapret_wrapper::install_targets(),
            gen,
            "recommended",
            "recommended",
        )
    })?;

    if let Err(e) = res {
        app.show_error(e.to_string());
        return Ok(());
    }

    app.status_message = Some(rust_i18n::t!("msg_dl_all_ok").into_owned());
    app.strategies = strategy::get_strategies();
    app.active_screen = ActiveScreen::DownloadDepsSubmenu;
    app.refresh_dep_status();
    Ok(())
}
