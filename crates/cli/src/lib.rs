//! `xivsim-cli`: headless runner of xivsim (docs/design/05-cli.md).

// Comparison and command functions carry many small parameters on purpose (tolerances, line numbers, ids), and
// `Option::map_or(true, ..)` keeps the code readable on the older toolchains the workspace still builds with.
#![allow(clippy::too_many_arguments, clippy::unnecessary_map_or)]

pub mod app;
pub mod check;
pub mod diff;
pub mod host;
pub mod info;
pub mod journalcmd;
pub mod netcmd;
pub mod netsim;
pub mod oracle;
pub mod par;
pub mod replaylooks;
pub mod run;
pub mod skinindex;
pub mod testrun;
