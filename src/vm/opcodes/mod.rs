//! Opcode implementations, grouped by spec category.
//!
//! Each submodule implements one group of opcodes per the OpenType spec and
//! emits `TraceEvent::OpcodeExecute` events. Submodules are filled in across
//! Phases 1–3; see `OPCODES.md` at the repo root for live status.

pub mod arithmetic;
pub mod control;
pub mod cvt;
pub mod delta;
pub mod graphics;
pub mod measure;
pub mod point;
pub mod rounding;
pub mod stack;
pub mod storage;
