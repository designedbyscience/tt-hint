//! Shared test helpers for talking to the FreeType oracle binary
//! (`tools/ft-render/ft-render`) and comparing its output to tt-hint's.

pub mod diff;
pub mod point_diff;
pub mod runner;
pub mod trace_diff;

pub use diff::{diff, Rect, RasterDiff};
pub use point_diff::PointDiff;
pub use runner::{oracle_available, FreeTypeOracle, OracleError, OraclePoints};
