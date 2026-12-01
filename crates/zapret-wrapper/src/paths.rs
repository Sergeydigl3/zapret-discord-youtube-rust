use std::env;
#[cfg(target_os = "windows")]
use std::path::Path;
use std::path::PathBuf;

use zapret_gen::Generation;

/// Name of the downloaded strategy repository, present both as a cache entry
/// and next to the executable.
pub const REPO_DIR_NAME: &str = "zapret-discord-youtube-linux";

/// Name of the cache directory that sits next to the executable on Windows.
pub const CACHE_DIR_NAME: &str = "zaprust_cache";

/// Cache root used by default on every non-Windows target.
pub const UNIX_CACHE_DIR: &str = "/var/cache/zapret";

/// Root for everything the application writes and downloads.
///
/// `ZAPRET_CACHE_DIR` wins, then `/var/cache/zapret` on unix and
/// `<exe dir>/zaprust_cache` on Windows.
///
/// Unix puts the cache in a system location on purpose: `nfqws` reopens its
/// hostlists *after* it drops privileges, and a uid change resets the
/// process's capabilities — including `CAP_DAC_OVERRIDE`, which is the only
/// thing that lets uid 0 ignore file permissions. A home directory is commonly
/// `700`, so a cache under `~/...` becomes unreachable once the daemon has
/// dropped, no matter what uid it drops to.
pub fn cache_dir() -> PathBuf {
    if let Ok(val) = env::var("ZAPRET_CACHE_DIR") {
        return PathBuf::from(val);
    }
    default_cache_dir()
}

#[cfg(not(target_os = "windows"))]
fn default_cache_dir() -> PathBuf {
    PathBuf::from(UNIX_CACHE_DIR)
}

#[cfg(target_os = "windows")]
fn default_cache_dir() -> PathBuf {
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
/// This is one resolver with the daemon's own working `lists` directory, so the
/// list editor and the ipset modes can never drift away from the files the
/// daemon actually loads — and `--cache-dir` reaches all of them equally. The
/// old exe-relative resolution made a system-wide cache unreachable from the
/// editor the moment the cache moved out of the executable's directory.
pub fn lists_dir() -> PathBuf {
    repo_lists_dir()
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
