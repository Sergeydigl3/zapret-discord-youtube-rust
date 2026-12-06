//! The YouTube WS submenu: the four modes, in upstream's order.
//!
//! The rows carry upstream's mode names, untranslated. The state file, the
//! `--set-youtube-ws` flag and the repository's own `service.bat` all spell a
//! mode that way; a label that called `ws-fake` "fake mode" would give one
//! setting two names, and the second one would appear nowhere else.

use crate::menus::{Menu, Row};
use crate::state::AppState;
use zapret_wrapper::strategy::youtube_ws::YoutubeWsMode;

pub fn render(app: &AppState) -> Menu {
    let mut rows = YoutubeWsMode::ALL
        .iter()
        .map(|mode| {
            let mut row = Row::new(mode.name());
            if *mode == app.youtube_ws {
                row = row.mark();
            }
            row
        })
        .collect::<Vec<_>>();
    rows.push(Row::new(rust_i18n::t!("menu_youtube_ws_back")));

    Menu::new(rust_i18n::t!("menu_youtube_ws_title"), rows).at(app.youtube_ws_menu.index())
}
