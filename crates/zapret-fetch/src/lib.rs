//! Downloading and installing the zapret runtime binary and the strategy
//! repository.
//!
//! The crate knows nothing about where the application keeps its files and
//! nothing about what a strategy is: the caller hands over an
//! [`InstallTargets`] and gets files on disk. Everything that lands here is
//! reached later through `zapret_wrapper::paths`.
//!
//! Two generations of zapret are supported and they are *not* interchangeable:
//! v1 (`winws` / `nfqws`) ships as a tarball from `bol-van/zapret`, v2
//! (`winws2` / `nfqws2`) ships as a zip from `bol-van/zapret2`. The generation
//! is a parameter of every download, never inferred here, because the caller
//! owns the choice.
//!
//! The zone is split by concern: `platform_matrix` maps the running OS and
//! architecture onto a release directory, `github` talks to the GitHub API, and
//! `archive` unpacks what was downloaded. This module keeps the two top-level
//! operations and the version constants the interface refers to.
//!
//! Progress is written straight to stdout with `println!`, which is what the
//! downloader screen in the TUI relies on: it hands the terminal over and lets
//! the user read the transfer log. Converting that into an event stream is a
//! separate refactor and deliberately out of scope here.

rust_i18n::i18n!("../../locales", fallback = "en");

mod archive;
mod github;
mod platform_matrix;

use std::fs;
use std::path::{Path, PathBuf};

use platform_matrix::detect_platform_dir;

pub use github::fetch_repo_tags;

/// The generation of the runtime a download is for.
///
/// Owned by this crate, which must not depend on `zapret-core`; the wrapper
/// translates between this and `zapret_core::process::ZapretGen`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Generation {
    V1,
    V2,
}

impl Generation {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::V1 => "v1",
            Self::V2 => "v2",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "v1" | "winws" | "nfqws" => Some(Self::V1),
            "v2" | "winws2" | "nfqws2" => Some(Self::V2),
            _ => None,
        }
    }
}

pub const ZAPRET_REPO: &str = "bol-van/zapret";
pub const ZAPRET2_REPO: &str = "bol-van/zapret2";
pub const ZAPRET_REC_VER: &str = "v72.13";
pub const ZAPRET2_REC_VER: &str = "v1.0.8";
pub const STRAT_REPO: &str = "Flowseal/zapret-discord-youtube";
pub const STRAT_REC_VER: &str = "9503dc045133000af8075e066f09bb469008e530";
pub const STRAT2_REC_VER: &str = "2.0.0-rc";

const STRAT_REPO_ZIP: &str = "https://github.com/Flowseal/zapret-discord-youtube/archive/refs/heads/main.zip";

/// Where an install writes to.
///
/// The directories are passed in rather than derived, because this crate has no
/// opinion about caching: `zapret_wrapper::paths` owns that decision and is the
/// only thing that should make it. The runtime binary directory is one per
/// generation, because the two generations carry support files of the same name
/// at different versions.
#[derive(Clone, Debug)]
pub struct InstallTargets {
    /// Root for the temporary download artefacts.
    pub cache_dir: PathBuf,
    /// Where `nfqws` / `winws.exe` and, on Windows, the WinDivert files go.
    pub runtime_bin_dir: PathBuf,
    /// Where `nfqws2` / `winws2.exe` and its WinDivert files go.
    pub runtime_bin_dir2: PathBuf,
    /// Root of the unpacked strategy repository.
    pub strategies_dir: PathBuf,
}

impl InstallTargets {
    fn runtime_dir(&self, gen: Generation) -> &Path {
        match gen {
            Generation::V1 => &self.runtime_bin_dir,
            Generation::V2 => &self.runtime_bin_dir2,
        }
    }
}

/// Grant `CAP_NET_ADMIN` to a freshly installed `nfqws` so it can use nfqueue
/// without full root.
///
/// Reports "the command ran and said no" separately from "there is no `setcap`
/// on this machine", and stays quiet about the second case.
fn try_set_cap(bin_path: &Path) -> Option<bool> {
    #[cfg(target_os = "linux")]
    {
        std::process::Command::new("setcap")
            .args(["cap_net_admin+ep", &bin_path.to_string_lossy()])
            .output()
            .ok()
            .map(|o| o.status.success())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = bin_path;
        None
    }
}

pub fn download_nfqws(targets: &InstallTargets, gen: Generation, version: &str) -> Result<(), String> {
    if version == "skip" {
        return Ok(());
    }

    println!("{}", rust_i18n::t!("msg_chk_nfqws"));

    let (repo, rec_ver) = match gen {
        Generation::V1 => (ZAPRET_REPO, ZAPRET_REC_VER),
        Generation::V2 => (ZAPRET2_REPO, ZAPRET2_REC_VER),
    };
    // `recommended` is a selector, not a tag: it names the pinned version this
    // generation ships with. `resolve_tag` only special-cases `latest`, so the
    // selector is folded to its tag here.
    let version = if version == "recommended" { rec_ver } else { version };
    let bin_dir = targets.runtime_dir(gen);
    let _ = fs::create_dir_all(bin_dir);

    let platform = detect_platform_dir()?;
    println!("{}{}", rust_i18n::t!("msg_det_plat"), platform);

    let tag = github::resolve_tag(repo, version, rec_ver)?;
    println!("{}{}", rust_i18n::t!("msg_using_tag"), tag);

    // The two generations ship differently: v1 as a tar.gz whose `zapret-<tag>`
    // root is left on disk, v2 as a zip whose `zapret2-<tag>` root the unpacker
    // strips. What they carry below `binaries/<platform>` is otherwise the same.
    let (archive, url, tar_gz) = match gen {
        Generation::V1 => (
            format!("zapret-{tag}.tar.gz"),
            format!("https://github.com/{repo}/releases/download/{tag}/zapret-{tag}.tar.gz"),
            true,
        ),
        Generation::V2 => (
            format!("zapret2-{tag}.zip"),
            format!("https://github.com/{repo}/releases/download/{tag}/zapret2-{tag}.zip"),
            false,
        ),
    };

    // Use local temp directory inside cache_dir to avoid Windows Defender blocks
    let tmp_dir = targets.cache_dir.join(".tmp_zapret_download");
    let _ = fs::remove_dir_all(&tmp_dir);
    let _ = fs::create_dir_all(&tmp_dir);
    let tmp_archive = tmp_dir.join(&archive);

    println!("{}{}", rust_i18n::t!("msg_dl_arc"), url);
    let mut response = ureq::get(&url)
        .call()
        .map_err(|e| format!("{}{}", rust_i18n::t!("err_dl_arc"), e))?
        .into_reader();
    let mut file = fs::File::create(&tmp_archive).map_err(|e| format!("{}{}", rust_i18n::t!("err_create_file"), e))?;
    std::io::copy(&mut response, &mut file).map_err(|e| format!("{}{}", rust_i18n::t!("err_write_arc"), e))?;

    println!("{}", rust_i18n::t!("msg_ext_arc"));
    if tar_gz {
        archive::unpack_tar_gz(&tmp_archive, &tmp_dir)?;
    } else {
        archive::unpack_zip(&tmp_archive, &tmp_dir)?;
    }

    // v1 keeps its `zapret-<tag>` root; v2's root is already stripped by the zip
    // unpacker, so its `binaries` sit directly under the temp directory.
    let binaries_dir = match gen {
        Generation::V1 => tmp_dir.join(format!("zapret-{tag}")),
        Generation::V2 => tmp_dir.to_path_buf(),
    }
    .join("binaries")
    .join(platform);

    install_runtime(&binaries_dir, bin_dir, gen)?;

    let _ = fs::remove_dir_all(&tmp_dir);
    Ok(())
}

fn install_runtime(source_dir: &Path, bin_dir: &Path, gen: Generation) -> Result<(), String> {
    if !source_dir.exists() {
        return Err(format!("Could not find binaries path {:?}", source_dir));
    }

    if cfg!(target_os = "windows") {
        // Windows needs the daemon and every supporting DLL and driver: on v1
        // the WinDivert files, on v2 those plus `cygwin1.dll`. They all live in
        // one platform directory, so copy the whole thing.
        for entry in fs::read_dir(source_dir)
            .map_err(|e| format!("{}{}", rust_i18n::t!("err_read_bin"), e))?
            .flatten()
        {
            let file_name = entry.file_name();
            fs::copy(entry.path(), bin_dir.join(&file_name))
                .map_err(|e| format!("{}{:?}: {}", rust_i18n::t!("err_copy_file"), file_name, e))?;
        }
        println!("{}", rust_i18n::t!("msg_inst_win_ok"));
        return Ok(());
    }

    let bin_name = match gen {
        Generation::V1 => "nfqws",
        Generation::V2 => "nfqws2",
    };
    let bin_file = source_dir.join(bin_name);
    if !bin_file.exists() {
        return Err(format!("Could not find {} in {:?}", bin_name, source_dir));
    }

    let dest = bin_dir.join(bin_name);
    let _ = fs::remove_file(&dest);
    fs::copy(&bin_file, &dest).map_err(|e| format!("{}{}", rust_i18n::t!("err_copy_bin"), e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(mut perms) = fs::metadata(&dest).map(|m| m.permissions()) {
            perms.set_mode(0o755);
            let _ = fs::set_permissions(&dest, perms);
        }
    }
    println!("{}{}", rust_i18n::t!("msg_inst_nux_ok"), bin_name);

    // Set CAP_NET_ADMIN so the daemon can use nfqueue without full root.
    if try_set_cap(&dest) == Some(true) {
        println!("{}", rust_i18n::t!("msg_setcap_ok"));
    }
    Ok(())
}

pub fn download_strategies(targets: &InstallTargets, gen: Generation, version: &str) -> Result<(), String> {
    if version == "skip" {
        return Ok(());
    }

    let target_dir = &targets.strategies_dir;

    let url = match gen {
        Generation::V1 => match version {
            "latest" => STRAT_REPO_ZIP.to_string(),
            "recommended" => format!("https://github.com/{STRAT_REPO}/archive/{STRAT_REC_VER}.zip"),
            version => format!("https://github.com/{STRAT_REPO}/archive/{version}.zip"),
        },
        // The v2 strategies ship as a release asset, not as a source archive:
        // only the tagged release carries the `lua/` runtime and the `*.bin`
        // payloads a v2 strategy depends on.
        Generation::V2 => {
            let tag = match version {
                "recommended" => STRAT2_REC_VER.to_string(),
                "latest" => github::resolve_tag(STRAT_REPO, "latest", STRAT2_REC_VER)?,
                version => version.to_string(),
            };
            format!("https://github.com/{STRAT_REPO}/releases/download/{tag}/zapret-discord-youtube-{tag}.zip")
        }
    };

    println!("{}", rust_i18n::t!("msg_dl_strat"));
    let req = ureq::get(&url)
        .call()
        .map_err(|e| format!("{}{}", rust_i18n::t!("err_dl_strat_zip"), e))?;
    let mut body = req.into_reader();

    let tmp_zip = targets.cache_dir.join(".tmp_strategies.zip");
    let mut file = fs::File::create(&tmp_zip).map_err(|e| format!("{}{}", rust_i18n::t!("err_create_tmp_zip"), e))?;
    std::io::copy(&mut body, &mut file).map_err(|e| format!("{}{}", rust_i18n::t!("err_write_zip"), e))?;

    println!("{}", rust_i18n::t!("msg_ext_strat"));
    archive::unpack_zip(&tmp_zip, target_dir)?;

    let _ = fs::remove_file(tmp_zip);
    println!("{}", rust_i18n::t!("msg_strat_ok"));
    Ok(())
}

pub fn install_dependencies(
    targets: &InstallTargets,
    gen: Generation,
    nfqws_ver: &str,
    strat_ver: &str,
) -> Result<(), String> {
    println!("=======================================================");
    println!("{}", rust_i18n::t!("msg_inst_deps"));
    println!("=======================================================");

    let mut errors = Vec::new();
    if let Err(e) = download_nfqws(targets, gen, nfqws_ver) {
        errors.push(format!("nfqws error: {}", e));
    }
    if let Err(e) = download_strategies(targets, gen, strat_ver) {
        errors.push(format!("strategies error: {}", e));
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("; "))
    }
}
