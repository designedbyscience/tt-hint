//! tt-hint: TrueType hinting VM + scan-conversion rasterizer.
//!
//! See `CLAUDE.md` in the repository root for project goals, crate boundary,
//! implementation phases, and agent working rules. See `ARCHITECTURE.md` for
//! accumulated design decisions.
//!
//! Phase 0 deliverables live in `f26dot6` and `trace`. Everything under
//! `vm`, `raster`, and `vm::opcodes` is a stub awaiting later phases.

pub mod f26dot6;
pub mod glyph;
pub mod raster;
pub mod trace;
pub mod vm;

pub use f26dot6::{F26Dot6, RoundState};

/// Rendered grayscale glyph bitmap.
///
/// Row-major, top-down (row 0 is the topmost visible row). One byte per
/// pixel; 0 = background, 255 = fully inked. This layout matches the binary
/// format emitted by `tools/ft-render/ft-render.c` so the oracle harness can
/// deserialize directly into this struct.
///
/// The public rasterizer implementation lands in Phase 4; for now this is a
/// plain data container used by the FreeType oracle in tests.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GlyphBitmap {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}
