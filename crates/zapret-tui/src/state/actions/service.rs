//! The service screen: install, start, stop, restart, uninstall.
//!
//! The rows on this screen depend on what was installed and whether it is
//! running, which is why the handler branches on both before it looks at the
//! cursor.

use zapret_wrapper::paths;
use zapret_wrapper::service;

use crate::state::screens::ActiveScreen;
use crate::state::AppState;

pub fn activate(app: &mut AppState) {
    let Some(mgr) = service::get_detected_manager() else {
        app.status_message = Some(rust_i18n::t!("msg_err_init").into_owned());
        return;
    };

    let result = match (app.service_installed, app.service_active, app.service_menu_index) {
        (false, _, 0) => {
            if !app.check_dependencies() {
                return;
            }
            std::env::current_exe().map_err(|e| e.to_string()).and_then(|exe_path| {
                let config_path = paths::config_path();
                let cache_dir = paths::cache_dir();
                mgr.install(&exe_path, &config_path, &cache_dir)
                    .and_then(|_| mgr.start())
            })
        }
        (true, true, 0) => mgr.stop(),
        (true, true, 1) => {
            if !app.check_dependencies() {
                return;
            }
            mgr.restart()
        }
        (true, false, 0) => mgr.start(),
        (true, true, 2) | (true, false, 1) => mgr.uninstall(),
        (false, _, 1) | (true, true, 3) | (true, false, 2) => {
            app.active_screen = ActiveScreen::Main;
            app.status_message = None;
            return;
        }
        _ => return,
    };

    app.refresh_service_status();
    match result {
        Ok(()) => {
            app.service_menu_index = 0;
            app.status_message = Some(rust_i18n::t!("msg_op_ok").into_owned());
        }
        Err(e) => app.show_error(e),
    }
}
