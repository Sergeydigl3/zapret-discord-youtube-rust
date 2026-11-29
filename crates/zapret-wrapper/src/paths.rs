use std::env;
use std::path::{Path, PathBuf};

use zapret_gen::Generation;

/// Name of the downloaded strategy repository, present both as a cache entry
/// and next to the executable.
pub const REPO_DIR_NAME: &str = "zapret-discord-youtube-linux";

/// Name of the directory next to the executable where the whole cache lives.
pub const CACHE_DIR_NAME: &str = "zaprust_cache";

/// Root for everything the application writes and downloads.
///
/// `ZAPRET_CACHE_DIR` wins, then `<exe dir>/zaprust_cache`, then the current
/// directory.
pub fn cache_dir() -> PathBuf {
    if let Ok(val) = env::var("ZAPRET_CACHE_DIR") {
        return PathBuf::from(val);
    }

    env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .map(|exe_dir| exe_dir.join(CACHE_DIR_NAME))
        .unwrap_or_else(|| PathBuf::from(CACHE_DIR_NAME))
}

/// Directory holding the downloaded strategy `.bat` files and the lists.
///
/// `REPO_DIR` wins, then `<cache>/zapret-discord-youtube-linux`.
pub fn repo_dir() -> PathBuf {
    PathBuf::from(
        env::var("REPO_DIR").unwrap_or_else(|_| cache_dir().join(REPO_DIR_NAME).to_string_lossy().into_owned()),
    )
}

/// Directory holding the list files (`ipset-all.txt` and friends).
///
/// Resolved strictly relative to the executable, with the current directory as
/// a dev-mode fallback. It deliberately does **not** consult `ZAPRET_CACHE_DIR`,
/// so `--cache-dir` never reaches the lists.
///
/// FIXME(zapret): `--cache-dir` should reach the lists as well. This resolver
/// exists to keep the current behaviour byte-for-byte while the duplicated path
/// logic is being collapsed into one place. Fixing it means calling `repo_dir()`
/// here, and that is a behaviour change, so it belongs in its own `fix(paths)`
/// commit rather than in the restructuring.
pub fn exe_relative_lists_dir() -> PathBuf {
    let exe_dir = env::current_exe()
        .map(|p| p.parent().unwrap().to_path_buf())
        .unwrap_or_else(|_| env::current_dir().unwrap_or_default());

    let base_dir = exe_dir.join(REPO_DIR_NAME);
    let lists_dir = base_dir.join("lists");

    if lists_dir.exists() && lists_dir.is_dir() {
        return lists_dir;
    }
    if base_dir.exists() && base_dir.is_dir() {
        return base_dir;
    }

    // Fallback to the current directory for dev mode.
    let local_base = Path::new(REPO_DIR_NAME);
    let local_lists = local_base.join("lists");
    if local_lists.exists() && local_lists.is_dir() {
        local_lists
    } else {
        local_base.to_path_buf()
    }
}

const CONFIG_FILENAME: &str = "conf.env";

/// Path of the runtime configuration file.
pub fn config_path() -> PathBuf {
    cache_dir().join(CONFIG_FILENAME)
}

/// Directory with the user-supplied strategy `.bat` files.
///
/// It lives in the cache directory rather than inside the downloaded repository
/// so user strategies survive a repository re-download.
pub fn custom_strategies_dir() -> PathBuf {
    cache_dir().join("custom-strategies")
}

/// Directory the runtime binary of one generation is installed into.
///
/// One directory per generation, deliberately: both runtime archives carry
/// support files of the same name (`WinDivert.dll`, `WinDivert64.sys`) but not
/// the same version, so installing v2 must never overwrite what v1 loads.
pub fn bin_runtime_dir(gen: Generation) -> PathBuf {
    match gen {
        Generation::V1 => cache_dir().join("bin"),
        Generation::V2 => cache_dir().join("bin2"),
    }
}

/// Path of the runtime binary of one generation for the current platform.
pub fn binary_path(gen: Generation) -> PathBuf {
    bin_runtime_dir(gen).join(binary_name(gen))
}

/// Name of the runtime binary of one generation on this platform.
///
/// Owned by `zapret_gen::Generation`, which is also what the process world in
/// `zapret_core::process` kills and looks for: one spelling of each name in
/// the program.
pub fn binary_name(gen: Generation) -> &'static str {
    gen.daemon_image()
}

/// The generation to assume when nothing was picked: v2, the current line.
///
/// This only decides what the download menu offers by default; a v1 install is
/// picked from the downloader itself. Running a strategy picks its own
/// generation from the `.bat` file itself.
pub fn default_generation() -> Generation {
    Generation::V2
}

/// Directory with the `.bin` payload files referenced by the strategies.
///
/// Distinct from `bin_runtime_dir()` even though both are called `bin` on disk.
pub fn bin_assets_dir() -> PathBuf {
    repo_dir().join("bin")
}

/// Directory the nfqws daemon runs in.
pub fn repo_lists_dir() -> PathBuf {
    repo_dir().join("lists")
}

/// Directory with the v2 lua runtime (`blobs.lua`, `zapret-lib.lua`).
pub fn lua_dir() -> PathBuf {
    repo_dir().join("lua")
}

/// True when the lua runtime files a v2 strategy needs were downloaded with
/// the strategies. They ship inside the strategy repository, so a v2 `.bat`
/// without them is a v1-era download — the binary would die on startup
/// looking for them, and an early check explains that far better.
pub fn lua_runtime_present() -> bool {
    let lua = lua_dir();
    ["blobs.lua", "zapret-lib.lua", "zapret-antidpi.lua"]
        .iter()
        .all(|name| lua.join(name).exists())
}

/// Directory for log files.
pub fn logs_dir() -> PathBuf {
    cache_dir().join("logs")
}

/// Scratch file that captures the daemon output while it starts up.
pub fn nfqws_output_log() -> PathBuf {
    logs_dir().join("nfqws_output.tmp")
}

/// True when a runtime binary of either generation is present.
pub fn nfqws_installed() -> bool {
    Generation::ALL.iter().any(|gen| binary_path(*gen).exists())
}

/// True when at least one strategy `.bat` is available, either in the
/// repository root or in the custom-strategies directory.
pub fn strategies_installed() -> bool {
    let repo_dir = cache_dir().join(REPO_DIR_NAME);
    if !repo_dir.exists() {
        return false;
    }
    for dir in [&repo_dir, &repo_dir.join("custom-strategies")] {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        if entries
            .flatten()
            .filter_map(|entry| entry.file_name().into_string().ok())
            .any(|name| name.ends_with(".bat"))
        {
            return true;
        }
    }
    false
}
