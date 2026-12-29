//! Restoring Discord's H.264 decoder on Linux.
//!
//! Symptom: the stream has audio but no picture, and the Discord log shows
//! `OpenH264 download failed ... Response status was 403` followed by
//! `Failed to initialize decoder`. Discord downloads
//! `libopenh264-<ver>-linux64.8.so` from `ciscobinary.openh264.org`, whose
//! CloudFront edge answers `403` for some regions. This module drops the pinned,
//! checksum-verified library into the asset cache of every Discord profile on the
//! machine, so Discord never needs that download and no zapret/nfqws changes.
//!
//! Your own profile needs no privileges. Someone else's does, because their files
//! are not yours to write: the library is then installed by root and handed back
//! to the owner of that profile, so the app can still replace it on its own update.
//!
//! The safety model is the pin: a fixed version, the SHA-256 of the uncompressed
//! `.so`, and a Wayback snapshot of the original file used only when the CDN
//! itself is blocked. A snapshot is trusted only because it has to match the same
//! hash as the primary source.

#![cfg(target_os = "linux")]

use std::fs;
use std::io;
use std::io::Read;
use std::path::Path;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use std::os::unix::fs::{MetadataExt, PermissionsExt};

use bzip2::read::BzDecoder;
use nix::unistd::{chown, Gid, Uid};
use sha2::{Digest, Sha256};

/// The decoder build a pinned Discord release expects, named exactly as
/// Discord wants it inside `discord_asset_cache/openh264`.
const PIN_FILE: &str = "libopenh264-2.7.0-linux64.8.so";
/// SHA-256 of the uncompressed `.so`, not of the `.bz2`.
const PIN_SHA256: &str = "1522f873a482923c5ec018a4415e1866898197528828c50f90fd300c94620df3";
const PRIMARY_URL: &str = "https://ciscobinary.openh264.org/libopenh264-2.7.0-linux64.8.so.bz2";
/// Snapshot of the original file for the case where the CDN is the thing that
/// is blocked; `id_` serves the archived resource's raw bytes.
const FALLBACK_URL: &str =
    "https://web.archive.org/web/20261103174600id_/https://ciscobinary.openh264.org/libopenh264-2.7.0-linux64.8.so.bz2";
/// Where each kind of install keeps Discord's data, relative to a home directory:
/// the snap revision, the Flatpak sandbox under its app id, and the usual
/// `~/.config`.
const DATA_DIRS: &[&str] = &[
    "snap/discord/current/.config/discord",
    ".var/app/com.discordapp.Discord/config/discord",
    ".config/discord",
];
/// Where the app keeps the decoders it downloads, inside its data directory.
const CACHE_DIR: &str = "discord_asset_cache/openh264";
/// The Flatpak app id, which is what `flatpak kill` and `flatpak run` take.
const FLATPAK_ID: &str = "com.discordapp.Discord";

/// Check without modifying anything whether any Discord profile on this machine
/// is missing the verified pinned `libopenh264` decoder.
pub fn needs_openh264_fix() -> bool {
    let own = std::env::var_os("HOME").map(PathBuf::from);
    let mut homes: Vec<PathBuf> = match fs::read_dir("/home") {
        Ok(entries) => entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect(),
        Err(_) => Vec::new(),
    };
    if let Some(home) = &own {
        if !homes.contains(home) {
            homes.push(home.clone());
        }
    }
    let xdg = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from);

    for home in &homes {
        let mut dirs: Vec<PathBuf> = DATA_DIRS.iter().map(|dir| home.join(dir)).collect();
        if own.as_deref() == Some(home.as_path()) {
            dirs.extend(xdg.as_ref().map(|config| config.join("discord")));
        }
        for data in dirs {
            if !data.is_dir() {
                continue;
            }
            let target = data.join(CACHE_DIR).join(PIN_FILE);
            if !fs::read(&target).is_ok_and(|bytes| sha256_hex(&bytes) == PIN_SHA256) {
                return true;
            }
        }
    }
    false
}

/// Install the pinned decoder into every Discord profile on the machine.
///
/// Every home under `/home`, plus this user's own, is walked, and every entry of
/// [`DATA_DIRS`] that is actually there is repaired: a profile is found, never
/// made, because a directory the app did not ask for is not something to leave in
/// someone's home. `restart` relaunches this user's Discord afterwards; other
/// users' sessions are never closed, since the commands below address the app by
/// user.
pub fn fix_openh264(restart: bool) -> Result<(), String> {
    let own = std::env::var_os("HOME").map(PathBuf::from);
    let mut homes: Vec<PathBuf> = match fs::read_dir("/home") {
        Ok(entries) => entries
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect(),
        // A machine without /home, or a listing this run may not read, still has
        // the caller's own home to offer.
        Err(_) => Vec::new(),
    };
    // HOME is usually one of those directories already, and repairing the same
    // profile twice would only print the same line twice.
    if let Some(home) = &own {
        if !homes.contains(home) {
            homes.push(home.clone());
        }
    }
    // XDG_CONFIG_HOME describes this process's environment, so it can only say
    // where this user's own profile is.
    let xdg = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from);

    let mut open: Vec<PathBuf> = Vec::new();
    let mut found = 0;
    for home in &homes {
        let mut dirs: Vec<PathBuf> = DATA_DIRS.iter().map(|dir| home.join(dir)).collect();
        if own.as_deref() == Some(home.as_path()) {
            dirs.extend(xdg.as_ref().map(|config| config.join("discord")));
        }
        for data in dirs {
            if !data.is_dir() {
                continue;
            }
            found += 1;
            let target = data.join(CACHE_DIR).join(PIN_FILE);
            if fs::read(&target).is_ok_and(|bytes| sha256_hex(&bytes) == PIN_SHA256) {
                println!(
                    "{}",
                    rust_i18n::t!("fix_oh264_present").replace("{path}", &target.display().to_string())
                );
            } else {
                open.push(data);
            }
        }
    }

    if found == 0 {
        return Err(rust_i18n::t!("err_oh264_no_profile").to_string());
    }

    let mut patched = 0;
    if !open.is_empty() {
        // One download for every profile that needs one: the same pinned bytes go
        // to all of them.
        let library = verified_library()?;
        for data in &open {
            let target = data.join(CACHE_DIR).join(PIN_FILE);
            match install(data, &target, &library) {
                Ok(()) => {
                    patched += 1;
                    println!(
                        "{}",
                        rust_i18n::t!("fix_oh264_installed").replace("{path}", &target.display().to_string())
                    );
                }
                // A profile this run cannot write does not undo the others: the
                // reason is printed and the walk goes on to the next home.
                Err(err) => println!(
                    "{}",
                    rust_i18n::t!("fix_oh264_skip")
                        .replace("{path}", &target.display().to_string())
                        .replace("{err}", &err)
                ),
            }
        }
        if found > 1 {
            println!(
                "{}",
                rust_i18n::t!("fix_oh264_summary")
                    .replace("{patched}", &patched.to_string())
                    .replace("{total}", &found.to_string())
            );
        }
        if patched == 0 {
            return Err(rust_i18n::t!("err_oh264_write_all").to_string());
        }
    }

    // The app picks the new library up on its next start.
    if restart {
        restart_discord();
    } else {
        println!("{}", rust_i18n::t!("fix_oh264_relaunch"));
    }
    Ok(())
}

/// Write the verified library into one profile: atomically, executable, and
/// owned by the user the profile belongs to. The app replaces a decoder by
/// writing into the cache directory, so both the file and a directory this run
/// made have to answer to that user.
fn install(profile: &Path, target: &Path, library: &[u8]) -> Result<(), String> {
    let dir = profile.join(CACHE_DIR);
    let write_err = |e: io::Error| format!("{}{}", rust_i18n::t!("err_oh264_write"), e);
    // Whether this run is the one that made the cache directory. One the app made
    // itself stays exactly as the app made it.
    let made_here = !dir.exists();
    let owner = profile.metadata().map_err(write_err)?;

    fs::create_dir_all(&dir).map_err(write_err)?;

    let temp = target.with_extension("tmp");
    fs::write(&temp, library).map_err(write_err)?;

    // The app dlopen's the file, so it has to be executable; the pin above is
    // what says it is the right file.
    let mut perms = fs::metadata(&temp)
        .map(|metadata| metadata.permissions())
        .map_err(write_err)?;
    perms.set_mode(0o755);
    fs::set_permissions(&temp, perms).map_err(write_err)?;

    let uid = Some(Uid::from_raw(owner.uid()));
    let gid = Some(Gid::from_raw(owner.gid()));
    chown(&temp, uid, gid).map_err(|e| write_err(e.into()))?;
    if made_here {
        let _ = chown(&dir, uid, gid);
    }

    fs::rename(temp, target).map_err(write_err)?;
    Ok(())
}

/// Fetch the pinned library once and verify it before anything is written.
fn verified_library() -> Result<Vec<u8>, String> {
    println!("{}", rust_i18n::t!("fix_oh264_primary").replace("{url}", PRIMARY_URL));
    let compressed = match download(PRIMARY_URL) {
        Some(bytes) => bytes,
        None => {
            println!("{}", rust_i18n::t!("fix_oh264_cdn"));
            download(FALLBACK_URL).ok_or_else(|| rust_i18n::t!("err_oh264_download").to_string())?
        }
    };

    let mut decoder = BzDecoder::new(&compressed[..]);
    let mut library = Vec::new();
    decoder
        .read_to_end(&mut library)
        .map_err(|_| rust_i18n::t!("err_oh264_bz2").to_string())?;

    let got = sha256_hex(&library);
    if got != PIN_SHA256 {
        return Err(rust_i18n::t!("err_oh264_hash")
            .replace("{got}", &got)
            .replace("{expected}", PIN_SHA256));
    }
    println!("{}", rust_i18n::t!("fix_oh264_hash_ok").replace("{hash}", PIN_SHA256));
    Ok(library)
}

/// Read a whole URL, retrying once so a single dropped connection does not
/// force the Wayback trip. This is the `curl -fL --retry 2` of the script: a
/// non-2xx answer such as the CDN's `403` is an error and does not count as a
/// body.
fn download(url: &str) -> Option<Vec<u8>> {
    let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(180)).build();
    for _ in 0..2 {
        let Ok(response) = agent.get(url).call() else {
            continue;
        };
        let mut reader = response.into_reader();
        let mut bytes = Vec::new();
        if reader.read_to_end(&mut bytes).is_ok() && !bytes.is_empty() {
            return Some(bytes);
        }
    }
    None
}

/// Relaunch this user's Discord, whichever kind of install it is, which is the
/// script's `--restart`. The commands of a kind that is not installed simply
/// fail, and killing is limited to this user: run as root, no other session is
/// stopped. Nothing is waited on: the new Discord outlives this process.
fn restart_discord() {
    println!("{}", rust_i18n::t!("fix_oh264_restarting"));
    let user = Uid::effective().as_raw().to_string();

    let _ = Command::new("flatpak")
        .args(["kill", FLATPAK_ID])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = Command::new("pkill")
        .args(["-u", &user, "-f", "/snap/discord/.*/usr/share/discord/Discord"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let _ = Command::new("pkill")
        .args(["-u", &user, "-x", "discord"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();

    // The old processes have to let go of the library before the new ones start.
    std::thread::sleep(Duration::from_secs(3));
    let _ = Command::new("flatpak")
        .args(["run", FLATPAK_ID])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    for bin in ["/snap/bin/discord", "discord"] {
        let _ = Command::new(bin)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }

    println!("{}", rust_i18n::t!("fix_oh264_restarted"));
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}
