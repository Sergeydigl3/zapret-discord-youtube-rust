//! Talking to the GitHub API.
//!
//! Two things need the network: listing the tags of a repository so the UI can
//! offer them, and turning the `latest` selector into a concrete release tag
//! before a download URL can be built.

pub fn fetch_repo_tags(repo: &str) -> Result<Vec<String>, String> {
    let url = format!("https://api.github.com/repos/{}/tags", repo);
    let req = ureq::get(&url)
        .set("User-Agent", "zapret-rust-tui")
        .call()
        .map_err(|e| format!("{}{}: {}", rust_i18n::t!("err_fetch_tags"), repo, e))?;

    let json_str = req
        .into_string()
        .map_err(|e| format!("{}{}", rust_i18n::t!("err_read_tags"), e))?;
    let tags_json: serde_json::Value =
        serde_json::from_str(&json_str).map_err(|e| format!("{}{}", rust_i18n::t!("err_parse_tags"), e))?;
    let Some(tags) = tags_json.as_array() else {
        return Ok(Vec::new());
    };

    Ok(tags
        .iter()
        .filter_map(|item| item.get("name").and_then(|name| name.as_str()))
        .map(str::to_owned)
        .collect())
}

/// Resolve a version selector to a concrete release tag.
/// `latest` queries the GitHub releases API for `repo` and falls back to
/// `fallback`.
pub(crate) fn resolve_tag(repo: &str, version: &str, fallback: &str) -> Result<String, String> {
    if version != "latest" {
        return Ok(version.to_string());
    }

    println!("{}", rust_i18n::t!("msg_fetch_rel"));
    let latest_url = format!("https://api.github.com/repos/{}/releases/latest", repo);
    let req = ureq::get(&latest_url)
        .set("User-Agent", "zapret-rust")
        .call()
        .map_err(|e| format!("{}{}", rust_i18n::t!("err_fetch_rel"), e))?;

    let json_str = req.into_string().unwrap_or_else(|_| "{}".to_string());
    let parsed: serde_json::Value = serde_json::from_str(&json_str).unwrap_or_default();
    Ok(parsed
        .get("tag_name")
        .and_then(|t| t.as_str())
        .unwrap_or(fallback)
        .to_string())
}
