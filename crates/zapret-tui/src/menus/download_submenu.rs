use crate::menus::{Menu, Row};
use crate::state::screens::{DownloadSubmenuState, VersionTarget};
use crate::state::AppState;
use zapret_gen::Generation;

/// The downloader's generation and version picker.
///
/// The generation is a value on a row, not a submenu: there are exactly two, so
/// both are shown at once and the one in use is marked. The three versions are
/// not a cycleable value on a row either: the tag has to be named, and a
/// `Recommended → Latest → Recommended` loop cannot carry a tag. So all three sit
/// on their row at once and the one in use is the one marked, which is why this
/// menu has values made of several parts rather than one string.
pub fn render(app: &AppState, is_zapret: bool) -> Menu {
    let menu_state = if is_zapret {
        app.download_zapret_menu
    } else {
        app.download_strategies_menu
    };
    let gen = if is_zapret { app.nfqws_gen } else { app.strat_gen };
    let target = if is_zapret {
        &app.nfqws_target
    } else {
        &app.strat_target
    };

    // The recommended version is whatever this generation pins; only a v1
    // strategy pin is a full commit hash, and a row shows its short form.
    let rec_ver = if is_zapret {
        gen.runtime_rec_ver().to_string()
    } else if gen == Generation::V1 {
        gen.strategies_rec_ver()[..7].to_string()
    } else {
        gen.strategies_rec_ver().to_string()
    };

    let gen_value = Generation::ALL
        .iter()
        .map(|candidate| {
            let label = candidate.as_str();
            if *candidate == gen {
                format!("[● {label}]")
            } else {
                format!("[{label}]")
            }
        })
        .collect::<Vec<String>>()
        .join(" ");

    let tag_label = match target {
        VersionTarget::Tag(t) => rust_i18n::t!("val_tag_fmt").replace("{}", t),
        _ => rust_i18n::t!("val_tag").into_owned(),
    };

    let options = [
        (
            matches!(target, VersionTarget::Recommended),
            format!("{} ({})", rust_i18n::t!("val_rec"), rec_ver),
        ),
        (
            matches!(target, VersionTarget::Latest),
            rust_i18n::t!("val_latest").into_owned(),
        ),
        (matches!(target, VersionTarget::Tag(_)), tag_label),
    ];

    let version_value = options
        .iter()
        .map(|(current, label)| {
            if *current {
                format!("[● {label}]")
            } else {
                format!("[{label}]")
            }
        })
        .collect::<Vec<String>>()
        .join(" ");

    let mut rows = vec![Row::value(rust_i18n::t!("menu_subdl_gen").to_string(), gen_value)];
    rows.push(Row::value(
        if is_zapret {
            rust_i18n::t!("menu_subdl_title_zapret").to_string()
        } else {
            rust_i18n::t!("menu_subdl_title_strat").to_string()
        },
        version_value,
    ));
    rows.push(Row::new(rust_i18n::t!("menu_subdl_tag")));
    rows.push(Row::new(rust_i18n::t!("menu_subdl_start")));
    rows.push(Row::new(rust_i18n::t!("menu_subdl_back")));

    let index = match menu_state {
        DownloadSubmenuState::Generation => 0,
        DownloadSubmenuState::Version => 1,
        DownloadSubmenuState::SelectTag => 2,
        DownloadSubmenuState::Start => 3,
        DownloadSubmenuState::Back => 4,
    };

    let title = if is_zapret {
        rust_i18n::t!("tui_title_download_zapret")
    } else {
        rust_i18n::t!("tui_title_download_strat")
    };

    Menu::new(title, rows).at(index)
}
