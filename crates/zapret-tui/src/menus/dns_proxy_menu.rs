//! The ZapretDoH (built-in DNS-over-HTTPS proxy) submenu.

use crate::menus::{toggles, Menu, Row};
use crate::state::AppState;

pub fn current_label(app: &AppState) -> String {
    if app.dns_proxy {
        format!("ON ({}, {})", app.dns_scope.keyword(), app.dns_upstream.keyword())
    } else {
        rust_i18n::t!("val_off").into_owned()
    }
}

pub fn render(app: &AppState) -> Menu {
    let mut rows = toggles(vec![(
        rust_i18n::t!("menu_dns_proxy_toggle").into_owned(),
        app.dns_proxy,
    )]);
    rows.push(Row::value(
        rust_i18n::t!("menu_dns_proxy_scope"),
        format!("< {} >", app.dns_scope.display_name()),
    ));
    rows.push(Row::value(
        rust_i18n::t!("menu_dns_proxy_upstream"),
        format!("< {} >", app.dns_upstream.display_name()),
    ));
    rows.push(Row::new(rust_i18n::t!("menu_extended_back")));

    Menu::new(rust_i18n::t!("menu_dns_proxy_title"), rows).at(app.dns_proxy_menu.index())
}
