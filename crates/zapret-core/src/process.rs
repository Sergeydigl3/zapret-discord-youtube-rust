//! Everything that talks to a process by name.
//!
//! Two of the things that have to be true before the daemon can start: it needs
//! `CAP_NET_ADMIN`, and no daemon from a previous run may still be holding the
//! queue. Both are asked for here as operations (`set_cap`, `kill_stale_zapret`)
//! rather than as platform commands, so no caller spells `pkill` or `taskkill`.
//!
//! The platform differences are resolved with `cfg!` inside the functions: each
//! operation has exactly one definition, and the `taskkill` / `pgrep` branch is
//! dead code on the other platform instead of a second implementation of the
//! same function behind a `#[cfg]` attribute.

use std::path::Path;
use std::process::{Command, Stdio};

/// Which zapret generation a daemon binary belongs to.
///
/// The two generations ship as completely different binaries — v1 as
/// `winws.exe`/`nfqws`, v2 as `winws2.exe`/`nfqws2` — with incompatible
/// command lines. Nothing here ever guesses: a caller is told which
/// generation it is talking about, and the strategy file being run is what
/// decides the generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ZapretGen {
    #[default]
    V1,
    V2,
}

impl ZapretGen {
    /// The name this generation is called by in configuration and at the
    /// command line.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::V1 => "v1",
            Self::V2 => "v2",
        }
    }

    /// Inverse of [`Self::as_str`], tolerating case and surrounding space.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "v1" => Some(Self::V1),
            "v2" => Some(Self::V2),
            _ => None,
        }
    }
}

/// Image name of the zapret daemon of one generation on this platform.
pub fn daemon_image(gen: ZapretGen) -> &'static str {
    match (cfg!(target_os = "windows"), gen) {
        (true, ZapretGen::V1) => "winws.exe",
        (true, ZapretGen::V2) => "winws2.exe",
        (false, ZapretGen::V1) => "nfqws",
        (false, ZapretGen::V2) => "nfqws2",
    }
}

/// Every daemon image this program knows how to stop and look for.
///
/// A machine that has had both generations installed can have stale
/// processes of either one holding the queue; cleaning up only the
/// generation we happen to be about to start would leave the other behind.
pub fn all_daemon_images() -> [ZapretGen; 2] {
    [ZapretGen::V1, ZapretGen::V2]
}

/// Full image name for a process, as the platform spells it.
///
/// The caller passes a bare name (`curl`); Windows needs the extension.
fn image_name(image: &str) -> String {
    if cfg!(target_os = "windows") && !image.to_ascii_lowercase().ends_with(".exe") {
        format!("{image}.exe")
    } else {
        image.to_string()
    }
}

/// True when at least one process with this image name is running.
pub fn is_process_running(image: &str) -> bool {
    let image = image_name(image);
    if cfg!(target_os = "windows") {
        let filter = format!("IMAGENAME eq {image}");
        Command::new("tasklist")
            .args(["/FI", filter.as_str(), "/NH"])
            .output()
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .to_lowercase()
                    .contains(&image.to_lowercase())
            })
            .unwrap_or(false)
    } else {
        Command::new("pgrep")
            .arg("-x")
            .arg(&image)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }
}

/// True when a zapret daemon is already running.
///
/// Either generation counts: the nfqueue is shared between them, so a live
/// v2 daemon blocks a v1 run just as well as the other way around.
pub fn is_daemon_running() -> bool {
    all_daemon_images()
        .iter()
        .any(|gen| is_process_running(daemon_image(*gen)))
}

/// Force-kill every process with this image name, including its children.
///
/// Best-effort: a name that matches nothing is not an error, it just means
/// there was nothing to clean up.
pub fn kill_process(image: &str) -> bool {
    let image = image_name(image);
    let mut cmd = if cfg!(target_os = "windows") {
        let mut c = Command::new("taskkill");
        c.args(["/F", "/T", "/IM", image.as_str()]);
        c
    } else {
        let mut c = Command::new("pkill");
        c.args(["-9", image.as_str()]);
        c
    };
    cmd.stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Kill zapret daemons this program did not start.
///
/// The daemon this program started is stopped through its handle in
/// [`crate::daemon`]. What is left for the name-based sweep are the processes
/// that have no handle anywhere: a daemon left over from an earlier run, one
/// started by hand, one belonging to a managed service.
pub fn kill_stale_zapret() {
    for gen in all_daemon_images() {
        let _ = kill_process(daemon_image(gen));
    }
}

/// Grant `CAP_NET_ADMIN` to the daemon binary so it can use nfqueue.
///
/// Returns `true` when the capability is set, and on non-Linux platforms, where
/// the capability does not exist and nothing has to be done.
pub fn set_cap(bin_path: &Path) -> bool {
    try_set_cap(bin_path).unwrap_or(true)
}

/// Grant `CAP_NET_ADMIN`, reporting "the command ran and said no" separately
/// from "there is no `setcap` on this machine".
pub fn try_set_cap(bin_path: &Path) -> Option<bool> {
    if !cfg!(target_os = "linux") {
        return None;
    }
    Command::new("setcap")
        .args(["cap_net_admin+ep", &bin_path.to_string_lossy()])
        .output()
        .ok()
        .map(|o| o.status.success())
}
