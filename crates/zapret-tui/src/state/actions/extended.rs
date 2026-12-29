//! The Extended submenu: the settings that are real but not part of the
//! everyday run.

use crate::state::screens::{
    ActiveScreen, DnsProxyMenuState, ExtendedMenuState, FakesMenuState, TtlMenuState, YoutubeWsMenuState,
};
use crate::state::AppState;

pub fn activate(app: &mut AppState) {
    match app.extended_menu {
        ExtendedMenuState::Ttl => {
            app.open(ActiveScreen::TtlSubmenu);
            app.ttl_menu = TtlMenuState::DontTouch;
        }
        ExtendedMenuState::Fakes => {
            app.fakes_state = zapret_wrapper::fakes::load_fakes_state();
            app.open(ActiveScreen::FakesSubmenu);
            app.fakes_menu = FakesMenuState::DiscordUdp;
        }
        ExtendedMenuState::YoutubeWs => {
            // Read back on every open: the repository's own menu writes the same
            // file, and whatever it wrote while we were elsewhere is what this
            // screen has to show.
            app.youtube_ws = zapret_wrapper::strategy::youtube_ws::current();
            app.youtube_ws_menu = YoutubeWsMenuState::for_mode(app.youtube_ws);
            app.open(ActiveScreen::YoutubeWsSubmenu);
        }
        ExtendedMenuState::DnsProxy => {
            let (enabled, upstream, scope) = zapret_wrapper::dns_proxy::configured();
            app.dns_proxy = enabled;
            app.dns_upstream = upstream;
            app.dns_scope = scope;
            app.dns_proxy_menu = DnsProxyMenuState::Toggle;
            app.open(ActiveScreen::DnsProxySubmenu);
        }
        #[cfg(target_os = "linux")]
        ExtendedMenuState::Router => {
            app.router_mode = !app.router_mode;
            if let Err(e) = zapret_wrapper::config::save_router(app.router_mode) {
                app.show_error(e);
            }
        }
        ExtendedMenuState::Back => {
            app.back();
        }
    }
}
