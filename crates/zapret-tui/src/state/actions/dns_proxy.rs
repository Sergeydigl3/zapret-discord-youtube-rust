//! Actions for the ZapretDoH (DNS proxy) submenu.

use zapret_wrapper::dns_proxy::{DnsScope, DnsUpstream};

use crate::state::screens::DnsProxyMenuState;
use crate::state::AppState;

pub fn activate(app: &mut AppState) {
    match app.dns_proxy_menu {
        DnsProxyMenuState::Toggle => {
            app.dns_proxy = !app.dns_proxy;
            persist(app);
        }
        DnsProxyMenuState::Scope => cycle_scope(app, true),
        DnsProxyMenuState::Upstream => cycle_upstream(app, true),
        DnsProxyMenuState::Back => {
            app.back();
        }
    }
}

pub fn cycle(app: &mut AppState, forward: bool) {
    match app.dns_proxy_menu {
        DnsProxyMenuState::Toggle => {
            app.dns_proxy = !app.dns_proxy;
            persist(app);
        }
        DnsProxyMenuState::Scope => cycle_scope(app, forward),
        DnsProxyMenuState::Upstream => cycle_upstream(app, forward),
        DnsProxyMenuState::Back if forward => {
            app.back();
        }
        DnsProxyMenuState::Back => {}
    }
}

fn cycle_scope(app: &mut AppState, forward: bool) {
    let all = DnsScope::ALL;
    let pos = all.iter().position(|s| *s == app.dns_scope).unwrap_or(0);
    let next = AppState::cycle_index(pos, all.len(), forward);
    app.dns_scope = all[next];
    persist(app);
}

fn cycle_upstream(app: &mut AppState, forward: bool) {
    let all = DnsUpstream::ALL;
    let pos = all.iter().position(|u| *u == app.dns_upstream).unwrap_or(0);
    let next = AppState::cycle_index(pos, all.len(), forward);
    app.dns_upstream = all[next];
    persist(app);
}

fn persist(app: &mut AppState) {
    if let Err(e) =
        zapret_wrapper::config::save_dns_proxy(app.dns_proxy, app.dns_upstream.keyword(), app.dns_scope.keyword())
    {
        app.show_error(e);
    }
}
