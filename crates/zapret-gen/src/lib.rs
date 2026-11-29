//! The generation table.
//!
//! Two zapret generations ship as incompatible products: v1 is `winws.exe` /
//! `nfqws`, v2 is `winws2.exe` / `nfqws2`, with different download endpoints,
//! archive shapes and command-line dialects. Nothing may guess which is which
//! at a call site, so every fact that differs between them lives here and
//! nowhere else: a caller asks the generation a question and does not inspect
//! it. `if gen == V2` outside the dispatch points this crate exists for is the
//! duplication this replaces — see rule 7 of `docs/architecture.md`.
//!
//! This crate is a leaf with no dependencies. The two halves of the
//! `LaunchPlan` seam — the download side of `zapret-fetch` and the strategy
//! side of `zapret-wrapper` — must share the generation names without either
//! knowing about the other, and the only way to do that is a crate both can
//! sit on. A leaf stays honest: it talks to no OS, downloads nothing, parses
//! nothing, prints nothing.

/// Which zapret generation a binary, a download or a command line belongs to.
///
/// `V1` is the default because v1 was installed on every machine this program
/// remembers: a caller that has no opinion about generations should keep doing
/// what it has always done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Generation {
    #[default]
    V1,
    V2,
}

impl Generation {
    /// Both generations, in the order they were released.
    ///
    /// Sweeps that must cover every daemon on the machine — looking for a
    /// running one, killing leftovers, reporting install state — iterate this
    /// instead of naming the generations one by one.
    pub const ALL: [Self; 2] = [Self::V1, Self::V2];

    /// The generation that follows this one, cycling.
    ///
    /// Only for toggling a user choice with a key press; it carries no
    /// ordering meaning beyond that.
    pub fn next(self) -> Self {
        match self {
            Self::V1 => Self::V2,
            Self::V2 => Self::V1,
        }
    }

    /// The name this generation is called by at the command line.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::V1 => "v1",
            Self::V2 => "v2",
        }
    }

    /// Inverse of [`Self::as_str`], additionally accepting the daemon image
    /// names the strategy files themselves spell (`winws2.exe`, `nfqws`).
    ///
    /// Tolerates case and surrounding space; returns `None` for anything else
    /// so the caller decides what an unrecognized generation means.
    pub fn parse(value: &str) -> Option<Self> {
        let value = value.trim().to_ascii_lowercase();
        let name = value.strip_suffix(".exe").unwrap_or(&value);
        match name {
            "v1" | "winws" | "nfqws" => Some(Self::V1),
            "v2" | "winws2" | "nfqws2" => Some(Self::V2),
            _ => None,
        }
    }

    /// Image name of the daemon of this generation on the running platform.
    ///
    /// The spelling the OS uses: `.exe` on Windows, bare on Linux. Owned here
    /// because both the process world that kills and looks for these images
    /// and the download side that installs them must say the same name.
    pub fn daemon_image(self) -> &'static str {
        match (cfg!(target_os = "windows"), self) {
            (true, Self::V1) => "winws.exe",
            (true, Self::V2) => "winws2.exe",
            (false, Self::V1) => "nfqws",
            (false, Self::V2) => "nfqws2",
        }
    }

    /// The GitHub repository this generation's runtime releases come from.
    pub fn runtime_repo(self) -> &'static str {
        match self {
            Self::V1 => "bol-van/zapret",
            Self::V2 => "bol-van/zapret2",
        }
    }

    /// The runtime version `recommended` resolves to for this generation.
    ///
    /// A pinned known-good tag, not "latest": an upgrade is a decision, and
    /// the download keeps that decision symbolic so it is resolved against
    /// *this* generation's repository rather than against whichever generation
    /// the caller happened to remember.
    pub fn runtime_rec_ver(self) -> &'static str {
        match self {
            Self::V1 => "v72.13",
            Self::V2 => "v1.0.8",
        }
    }

    /// The strategies-repository version `recommended` resolves to for this
    /// generation.
    ///
    /// v1 pins a commit of the mainline repository; v2 names the `2.0.0-rc`
    /// release whose asset carries the `lua/` runtime and the `.bin` payloads
    /// a v2 strategy depends on.
    pub fn strategies_rec_ver(self) -> &'static str {
        match self {
            Self::V1 => "9503dc045133000af8075e066f09bb469008e530",
            Self::V2 => "2.0.0-rc",
        }
    }

    /// File name of this generation's runtime archive for a tag.
    ///
    /// Both generations ship the runtime as a tar.gz release asset; only the
    /// name prefix differs. [`Self::release_url`] builds the download from
    /// this, and [`Self::archive_root`] names the directory it unpacks into.
    pub fn archive_file(self, tag: &str) -> String {
        format!("{}-{tag}.tar.gz", self.archive_prefix())
    }

    /// Top-level directory the runtime archive unpacks to, for a tag.
    ///
    /// The tar unpacker leaves that root on disk, so the caller joins the
    /// platform directory below it.
    pub fn archive_root(self, tag: &str) -> String {
        format!("{}-{tag}", self.archive_prefix())
    }

    /// Download URL of this generation's runtime archive for a tag.
    pub fn release_url(self, tag: &str) -> String {
        format!(
            "https://github.com/{}/releases/download/{tag}/{}",
            self.runtime_repo(),
            self.archive_file(tag),
        )
    }

    /// Whether a strategy of this generation is unlaunchable without the
    /// `lua/` runtime the strategy repository ships.
    ///
    /// v2 desync behaviour is lua, and the daemon loads those files on
    /// startup; a v2 `.bat` downloaded from a v1-era strategy snapshot dies
    /// on a lua error nobody can read through the capture log. Checking the
    /// flag here beats letting the daemon fail obscurely.
    pub fn lua_required(self) -> bool {
        match self {
            Self::V1 => false,
            Self::V2 => true,
        }
    }

    /// The name prefix both generations use in their archive file names, and
    /// the private reason `archive_file` and `archive_root` never disagree.
    fn archive_prefix(self) -> &'static str {
        match self {
            Self::V1 => "zapret",
            Self::V2 => "zapret2",
        }
    }
}
