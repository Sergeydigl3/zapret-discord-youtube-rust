use std::fs;
use std::path::Path;

/// Directory that contains the strategies repo (bat/sh scripts + lists).
fn repo_dir() -> std::path::PathBuf {
    crate::paths::repo_dir()
}

/// Collect all available strategy file names from the strategies repository.
///
/// Bundled custom strategies are ensured to exist first, then files are looked
/// up in three locations:
/// - `<cache>/custom-strategies/*.bat` (user/bundled custom strategies)
/// - `<repo>/custom-strategies/*.bat`
/// - `<repo>/*.bat` (only filenames starting with `general` or `discord`)
///
/// The list is sorted and deduplicated. A fallback of `["discord.bat"]` is
/// returned when no files are found at all.
pub fn get_strategies() -> Vec<String> {
    let _ = crate::strategy::assets::ensure_custom_strategies();
    let repo = repo_dir();
    let mut strats = Vec::new();

    strats.extend(strategy_names(&crate::paths::custom_strategies_dir()));
    strats.extend(strategy_names(&repo.join("custom-strategies")));
    strats.extend(strategy_names(&repo).filter(|name| name.starts_with("general") || name.starts_with("discord")));

    strats.sort();
    strats.dedup();

    if strats.is_empty() {
        strats.push("discord.bat".to_string());
    }

    strats
}

fn strategy_names(dir: &Path) -> impl Iterator<Item = String> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.ends_with(".bat"))
}
