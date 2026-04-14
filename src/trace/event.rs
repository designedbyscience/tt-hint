//! `TraceEvent` and supporting enums/structs.
//!
//! The inlined field-struct types (`OpcodeExecute`, `PointMove`, etc.) let
//! filters on `TraceLog` borrow the payload directly without matching inside
//! the enum; each variant wraps a single struct.

use core::borrow::Borrow;
use std::borrow::Cow;

use crate::f26dot6::F26Dot6;

#[cfg(feature = "trace")]
use serde::{Deserialize, Serialize};

/// Which point-storage zone a point lives in.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "trace", derive(Serialize, Deserialize))]
pub enum Zone {
    /// Zone 0 — twilight, synthetic points used during hinting setup.
    Twilight,
    /// Zone 1 — the glyph outline itself.
    Glyph,
}

/// Coordinate axis affected by a mutation.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "trace", derive(Serialize, Deserialize))]
pub enum Axis {
    X,
    Y,
}

/// Which bytecode program a trace event belongs to.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "trace", derive(Serialize, Deserialize))]
pub enum Program {
    /// Font program (runs once at font load).
    Fpgm,
    /// CVT program (runs at each size change).
    Prep,
    /// Per-glyph program.
    Glyph,
}

/// Tag describing which opcode caused a `PointMove`. Extra fields such as
/// CVT index or reference-point index live on the `OpcodeExecute` record;
/// this enum only names the opcode so divergence hunts can filter quickly.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "trace", derive(Serialize, Deserialize))]
pub enum OpcodeCause {
    Mdap,
    Miap,
    Mdrp,
    Mirp,
    Ip,
    Iup,
    Shp,
    Shpix,
    Shc,
    Shz,
    AlignRp,
    AlignPts,
    Isect,
    Delta,
    /// Fallback for opcodes not otherwise enumerated (or synthetic moves).
    Other,
}

/// An opcode execution step. `stack_before`/`stack_after` store raw 26.6
/// values so consumers can render with `F26Dot6::from_raw(v).to_f64()`.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "trace", derive(Serialize, Deserialize))]
pub struct OpcodeExecute {
    pub offset: u32,
    pub opcode: u8,
    pub stack_before: Vec<i32>,
    pub stack_after: Vec<i32>,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "trace", derive(Serialize, Deserialize))]
pub struct CvtRead {
    pub index: u32,
    pub value: F26Dot6,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "trace", derive(Serialize, Deserialize))]
pub struct CvtWrite {
    pub index: u32,
    pub old_value: F26Dot6,
    pub new_value: F26Dot6,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "trace", derive(Serialize, Deserialize))]
pub struct PointMove {
    pub zone: Zone,
    pub point_index: u32,
    pub axis: Axis,
    pub old: F26Dot6,
    pub new: F26Dot6,
    pub cause: OpcodeCause,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "trace", derive(Serialize, Deserialize))]
pub struct GraphicsStateChange {
    /// Name of the graphics-state field that changed. Uses `Cow` so VM call
    /// sites can pass `"rp0"`-style literals without allocating, while
    /// still round-tripping cleanly through serde.
    pub field: Cow<'static, str>,
    pub description: String,
}

impl GraphicsStateChange {
    /// Convenience constructor for VM call sites that have a `&'static str`.
    pub fn new(field: &'static str, description: impl Into<String>) -> Self {
        Self {
            field: Cow::Borrowed(field),
            description: description.into(),
        }
    }

    /// Borrow the field name as `&str` for comparisons / logging.
    pub fn field(&self) -> &str {
        self.field.borrow()
    }
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "trace", derive(Serialize, Deserialize))]
pub struct ProgramStart {
    pub program: Program,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "trace", derive(Serialize, Deserialize))]
pub struct FunctionCall {
    pub function_id: u32,
}

#[derive(Clone, Debug)]
#[cfg_attr(feature = "trace", derive(Serialize, Deserialize))]
pub struct IfDecision {
    pub offset: u32,
    /// The value the IF instruction popped from the stack.
    pub condition: i32,
    /// true = condition was nonzero (true branch taken),
    /// false = condition was zero (false branch / skipped to ELSE or EIF).
    pub branch: bool,
}

/// A single entry in the execution trace.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "trace", derive(Serialize, Deserialize))]
pub enum TraceEvent {
    OpcodeExecute(OpcodeExecute),
    CvtRead(CvtRead),
    CvtWrite(CvtWrite),
    PointMove(PointMove),
    GraphicsStateChange(GraphicsStateChange),
    ProgramStart(ProgramStart),
    FunctionCall(FunctionCall),
    IfDecision(IfDecision),
}
