//! The Discord H.264 repair, which the repair itself prints to.
//!
//! Linux-only, like the repair: it touches the files of the Discord desktop app
//! rather than zapret, so there is no firewall and no root involved.

use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::event::Event;
use ratatui::Terminal;
use std::io;
use std::sync::mpsc::Receiver;

use crate::screen::run_console;
use crate::state::AppState;

/// Repair the decoder with the terminal handed over, then say how it ended on
/// the menu the console text is gone from.
///
/// `restart` stays off: the repair would close a Discord the user has open, and
/// the menu should not do that without being asked to. The console already ends
/// with the way to apply the fix by hand.
pub fn fix_discord(
    app: &mut AppState,
    terminal: &mut Terminal<CrosstermBackend<io::Stdout>>,
    rx: &Receiver<Event>,
) -> Result<(), io::Error> {
    let res = run_console(
        terminal,
        rx,
        || zapret_wrapper::discord::fix_openh264(false),
        &rust_i18n::t!("msg_dl_key"),
        &rust_i18n::t!("msg_fix_fail"),
    )?;

    match res {
        Ok(()) => app.status_message = Some(rust_i18n::t!("msg_fix_ok").into_owned()),
        Err(e) => app.show_error(e),
    }
    Ok(())
}
