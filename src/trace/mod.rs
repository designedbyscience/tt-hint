//! VM execution trace — the observability layer that makes FreeType
//! divergences diagnosable at the opcode and point-mutation level, not
//! just the pixel level.
//!
//! This module is compiled unconditionally so tests can exercise it without
//! toggling features. `serialize_json` and the serde derives on trace types
//! are gated on the `trace` cargo feature so production builds pay no cost.
//!
//! See `CLAUDE.md` § "The Trace System" for the design rationale.

pub mod event;
pub mod log;

pub use event::{
    Axis, CvtRead, CvtWrite, FunctionCall, GraphicsStateChange, IfDecision,
    OpcodeCause, OpcodeExecute, PointMove, Program, ProgramStart, TraceEvent,
    Zone,
};
pub use log::TraceLog;
