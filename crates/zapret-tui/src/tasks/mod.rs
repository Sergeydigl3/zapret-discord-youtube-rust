//! Long-running jobs that take the console away from the menu.
//!
//! These are the ones a sweep is *not*: a download, the text editor, the
//! Discord repair. They print on the console for a while and give it back,
//! which is the opposite of what the sweeps do — see [`crate::jobs`].

pub mod download;
pub mod edit;
#[cfg(target_os = "linux")]
pub mod fix;
