//! The YouTube WS mode list.

use zapret_wrapper::strategy::youtube_ws;

use crate::state::AppState;

/// Enter or Space: make this row's mode the one the strategies expand to.
///
/// Saved to the file upstream reads rather than to our own config, so the
/// repository's `service.bat` sees the same choice the next time it is run:
/// one setting, one home, and it is not this program's.
pub fn activate(app: &mut AppState) {
    match app.youtube_ws_menu.mode() {
        Some(mode) => {
            if let Err(e) = youtube_ws::save(mode) {
                app.show_error(e);
                return;
            }
            app.youtube_ws = mode;
            app.status_message = Some(rust_i18n::t!("youtube_ws_set").replace("{}", mode.name()));
        }
        // The way back is the row with no mode on it.
        None => {
            app.back();
        }
    }
}
