//! Downloading and installing the zapret runtime binary and the strategy
//! repository.
//!
//! The crate knows nothing about where the application keeps its files and
//! nothing about what a strategy is: the caller hands over an
//! [`InstallTargets`] and gets files on disk. Everything that lands here is
//! reached later through `zapret_wrapper::paths`.
//!
//! Two generations of zapret are supported and they are *not* interchangeable:
//! v1 (`winws` / `nfqws`) is released from `bol-van/zapret`, v2 (`winws2` /
//! `nfqws2`) from `bol-van/zapret2`. Both ship the runtime as a tar.gz release
//! asset, so the archive format is not a difference: the *name* is. The
//! generation is a parameter of every download, never inferred here, because
//! the caller owns the choice; every fact that differs per generation comes
//! from `zapret_gen::Generation`, which this crate re-exports.
//!
//! The zone is split by concern: `platform_matrix` maps the running OS and
//! architecture onto a release directory, `github` talks to the GitHub API, and
//! `archive` unpacks what was downloaded. This module keeps the two top-level
//! operations and the one repository constant the interface refers to.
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
pub use zapret_gen::Generation;

/// The strategies repository is one tree shared by both generations: a v2
/// download is a *tagged release* of the same repo, while v1 uses a commit or
/// the tip of `main` as a source archive. The generation decides the endpoint
/// shape and the recommended pin; it does not change the repo.
pub const STRAT_REPO: &str = "Flowseal/zapret-discord-youtube";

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

    let rec_ver = gen.runtime_rec_ver();
    // `recommended` is a selector, not a tag: it names the pinned version this
    // generation ships with. `resolve_tag` only special-cases `latest`, so the
    // selector is folded to its tag here.
    let version = if version == "recommended" { rec_ver } else { version };
    let bin_dir = targets.runtime_dir(gen);
    let _ = fs::create_dir_all(bin_dir);

    let platform = detect_platform_dir()?;
    println!("{}{}", rust_i18n::t!("msg_det_plat"), platform);

    let tag = github::resolve_tag(gen.runtime_repo(), version, rec_ver)?;
    println!("{}{}", rust_i18n::t!("msg_using_tag"), tag);

    // Both generations ship the runtime as a tar.gz release asset carrying a
    // `zapret-<tag>` / `zapret2-<tag>` root; what is below `binaries/<platform>`
    // is otherwise the same.
    let archive = gen.archive_file(&tag);
    let url = gen.release_url(&tag);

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
    archive::unpack_tar_gz(&tmp_archive, &tmp_dir)?;

    let binaries_dir = tmp_dir.join(gen.archive_root(&tag)).join("binaries").join(platform);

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

    // `daemon_image` carries the Windows extension; the Linux archive holds the
    // bare name. Stripping the suffix is a spelling, not a platform decision.
    let bin_name = gen.daemon_image().strip_suffix(".exe").unwrap_or(gen.daemon_image());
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

/// Where to fetch the strategies for one generation.
///
/// This is the only place the two generations still diverge on `gen` directly,
/// because the difference is not a datum about a generation but about the
/// endpoint: v1 is served as a plain source archive of `main` or of a pinned
/// commit, v2 as a *release asset* — only the tagged release carries the
/// `lua/` runtime and the `*.bin` payloads a v2 strategy depends on.
fn strategies_url(gen: Generation, version: &str) -> Result<String, String> {
    match gen {
        Generation::V1 => {
            let source_archive = |what: &str| format!("https://github.com/{STRAT_REPO}/archive/{what}.zip");
            Ok(match version {
                "latest" => STRAT_REPO_ZIP.to_string(),
                "recommended" => source_archive(gen.strategies_rec_ver()),
                version => source_archive(version),
            })
        }
        // v2 is one archive per release, named after its tag; every selector
        // therefore has to become a tag first.
        Generation::V2 => {
            let tag = match version {
                "recommended" => gen.strategies_rec_ver().to_string(),
                "latest" => github::resolve_tag(STRAT_REPO, "latest", gen.strategies_rec_ver())?,
                version => version.to_string(),
            };
            Ok(format!(
                "https://github.com/{STRAT_REPO}/releases/download/{tag}/zapret-discord-youtube-{tag}.zip"
            ))
        }
    }
}

pub fn download_strategies(targets: &InstallTargets, gen: Generation, version: &str) -> Result<(), String> {
    if version == "skip" {
        return Ok(());
    }

    let target_dir = &targets.strategies_dir;

    let url = strategies_url(gen, version)?;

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
