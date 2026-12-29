//! The Solver (Решатель) feature: diagnose *why* a service or domain is blocked
//! and test targeted tactics (DNS/DoH isolation, hostlist coverage, strategy
//! classes, YouTube WS modes, Discord Voice UDP/STUN + fakes, and TTL tuning)
//! to produce an actionable fix.
//!
//! Reference documents live right alongside this code:
//! - `BlockTypes.md` — taxonomy of blocking groups and symptoms (A/B/C/D)
//! - `SolveTypes.md` — decision matrix mapping symptoms to tactics and fixes
//! - `SolverProfiles.md` — built-in profiles (YouTube, Discord, Games, Social, Custom)

pub mod dns_probe;
pub mod net_probe;
pub mod planner;
pub mod presets;
pub mod runner;
pub mod types;

pub use presets::{build_profile, parse_custom_domains, SolverProfile};
pub use runner::{
    apply_fixes, export_dump_text, format_report_dump, load_report_file, run_solver, save_report_file,
    try_copy_to_clipboard, SOLVER_REPORT_FILE,
};
pub use types::{
    AutoFix, BlockGroup, BlockSymptom, DomainDiagnosis, ManualAdvice, SolverConfig, SolverEvent, SolverPresetKind,
    SolverReport, SolverTarget, SolverVerdict, TacticAttempt, TargetRole,
};
