//! toa-virtuoso: turn Virtuoso designs into TOA 0.2 drafts.
//!
//! rnl-virtuoso exports Virtuoso schematics as Spectre netlists with RNL 0.4 drawing records,
//! one file per cell. This crate reads such an export and writes, for every cell with ports,
//! an interface (`ifc`) with its symbol package and a circuit (`ckt`) with its netlist
//! ([`convert`]). It exports a Maestro (ADE Assembler) view as a testbench (`tbn`) for each test
//! and one test plan (`tpl`) ([`tbn`], [`tpl`]), and makes a frozen library (`lib`) of a library
//! ([`library`]). Sealing is left to the `toa` tool.
//!
//! The rules followed are those of the TOA 0.2 standard.

pub mod calc;
pub mod check;
pub mod config;
pub mod convert;
pub mod export;
pub mod library;
pub mod maestro;
pub mod names;
pub mod next;
pub mod report;
pub mod rnl;
pub mod spectre;
pub mod tbn;
pub mod tpl;
pub mod xml;
pub mod yaml;

/// The version of this tool.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
