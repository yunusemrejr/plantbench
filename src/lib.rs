//! Shared foundation of the plantbench tools.
//!
//! * [`table`]  reads plant CSV exports (time series, event logs, tag lists).
//! * [`num`]    safe wrappers over the C and C++ numerics kernels.
//! * [`report`] builds self-contained HTML reports with inline SVG charts.
//! * [`launch`] gives every tool the same double-click and drag-a-file behaviour.
//!
//! The `plantbench` command in this package is built from the same modules; see
//! `docs/command.md`.

pub mod launch;
pub mod num;
pub mod output;
pub mod report;
pub mod table;

/// Credit line shown by every tool (`--version`, report footer).
pub const CREDIT: &str = "Yunus Emre Vurgun & Fable 5.2";
