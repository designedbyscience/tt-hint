//! TrueType bytecode virtual machine.
//!
//! Phase 1 deliverable: a working fetch/decode/dispatch interpreter with
//! stack, storage, CVT, graphics state, twilight zone, PUSH/flow-control/
//! FDEF/RS-WS/RCVT-WCVT opcodes, and structured error handling. Later
//! phases fill in arithmetic (Phase 2), point manipulation (Phase 3), and
//! deltas (Phase 3).

pub mod bytecode;
pub mod cvt;
pub mod error;
pub mod function;
pub mod graphics_state;
pub mod interpreter;
pub mod opcodes;
pub mod zone;
pub mod stack;
pub mod storage;
pub mod twilight;

pub use bytecode::Bytecodes;
pub use cvt::Cvt;
pub use error::VmError;
pub use function::{FunctionDef, FunctionTable};
pub use graphics_state::{GraphicsState, UnitVector, ZonePointer};
pub use stack::Stack;
pub use storage::Storage;
pub use twilight::{Twilight, TwilightPoint};
pub use zone::{GlyphZone, ZonePoint};

pub use crate::trace::Program;

use crate::f26dot6::F26Dot6;
use crate::trace::TraceLog;
use zone::BackwardCompat;

/// Per-font VM configuration, derived from `maxp` and `cvt ` tables.
#[derive(Clone, Debug)]
pub struct VmConfig {
    /// `maxp.maxStackElements` — operand stack capacity.
    pub max_stack_depth: usize,
    /// `maxp.maxStorage` — storage area slot count.
    pub max_storage: usize,
    /// `maxp.maxTwilightPoints` — size of Zone 0.
    pub max_twilight_points: usize,
    /// `maxp.maxFunctionDefs` — reserved for Phase-2+ diagnostics; the
    /// function table itself is a `HashMap` and does not enforce this.
    pub max_function_defs: usize,
    /// Initial CVT entries, already scaled from FUnits to pixels. Phase 1
    /// does not load fonts directly; callers supply this pre-scaled.
    pub cvt: Vec<F26Dot6>,
    /// Maximum allowed call-stack depth (CALL + LOOPCALL nesting).
    /// FreeType caps this at 128 by default; we match.
    pub max_call_depth: u32,
}

impl Default for VmConfig {
    fn default() -> Self {
        Self {
            max_stack_depth: 256,
            max_storage: 0,
            max_twilight_points: 0,
            max_function_defs: 64,
            cvt: Vec::new(),
            max_call_depth: 128,
        }
    }
}

/// The TrueType bytecode virtual machine.
///
/// Owns all mutable execution state — stack, storage, CVT, graphics state,
/// twilight zone, function table, and the trace log. Bytecode lives
/// outside the `Vm` in a [`Bytecodes`] container so the interpreter can
/// hold an immutable bytecode borrow while mutating `Vm` fields freely.
#[derive(Clone)]
pub struct Vm {
    pub stack: Stack,
    pub storage: Storage,
    pub cvt: Cvt,
    pub graphics_state: GraphicsState,
    pub twilight: Twilight,
    pub functions: FunctionTable,
    pub trace: TraceLog,
    /// When true, opcode-level trace events (stack snapshots, point moves,
    /// CVT reads/writes) are recorded. Set to false for production/benchmark
    /// use — the per-opcode stack clones are the dominant overhead.
    pub trace_enabled: bool,
    /// Current ppem (pixels per em) for MPPEM and CVT scaling. Phase 1
    /// sets this at construction and never changes it.
    pub ppem: u16,
    /// Point size for MPS. Same lifetime as `ppem`.
    pub point_size: u16,
    /// Maximum allowed call depth (CALL + LOOPCALL nesting).
    pub max_call_depth: u32,
    /// Current nesting depth — incremented on entry to a CALL/LOOPCALL
    /// frame, decremented on exit.
    pub call_depth: u32,
    /// Glyph zone (Zone 1): loaded per-glyph before the glyph program runs.
    pub glyph_zone: GlyphZone,
    /// Units-per-em from the `head` table. Needed for WCVTF FUnit→pixel
    /// scaling: `pixel = funit * ppem * 64 / upem`.
    pub upem: u16,
    /// Backward compatibility state for subpixel hinting. Tracks IUP
    /// progress (0x4 = initial, 0x5 = after IUP[x], 0x6 = after IUP[y],
    /// 0x7 = after both). Active when INSTCTRL bit 2 is not set (default).
    pub backward_compat_state: u8,
    /// Snapshot of graphics state after PREP runs. Per-glyph execution
    /// starts from this state (with some fields reset to defaults).
    pub gs_after_prep: Option<GraphicsState>,
}

impl Vm {
    pub fn new(config: VmConfig) -> Self {
        Self {
            stack: Stack::new(config.max_stack_depth),
            storage: Storage::new(config.max_storage),
            cvt: Cvt::new(config.cvt),
            graphics_state: GraphicsState::default(),
            twilight: Twilight::new(config.max_twilight_points),
            functions: FunctionTable::new(),
            trace: TraceLog::new(),
            trace_enabled: true,
            ppem: 0,
            point_size: 0,
            max_call_depth: config.max_call_depth,
            call_depth: 0,
            glyph_zone: GlyphZone::new(),
            upem: 0,
            // FreeType sets backward_compatibility AFTER PREP based on
            // (GS.instruct_control & 4) ^ 4. With instruct_control=0
            // (default), backward_compat = 4 (enabled). Fonts that call
            // INSTCTRL(3, 4) disable it (state=0, "native ClearType waiver").
            // We initialize to 0 here; snapshot_gs_after_prep computes the
            // correct value from the post-PREP instruct_control.
            backward_compat_state: 0,
            gs_after_prep: None,
        }
    }

    /// Snapshot the current graphics state as the post-PREP baseline.
    /// Call this after `run_program(PREP)` so `reset_for_glyph()` can
    /// restore the right state before each glyph program.
    pub fn snapshot_gs_after_prep(&mut self) {
        // FreeType's TT_Save_Context only saves SPECIFIC GS fields from PREP.
        // Crucially, projection/freedom/dual vectors are NOT saved — the glyph
        // program starts with DEFAULT vectors (X axis), not PREP's final vectors.
        // We replicate this by starting from defaults and copying only the
        // fields that TT_Save_Context preserves.
        let mut saved = GraphicsState::default();
        saved.minimum_distance = self.graphics_state.minimum_distance;
        saved.control_value_cut_in = self.graphics_state.control_value_cut_in;
        saved.single_width_cut_in = self.graphics_state.single_width_cut_in;
        saved.single_width_value = self.graphics_state.single_width_value;
        saved.delta_base = self.graphics_state.delta_base;
        saved.delta_shift = self.graphics_state.delta_shift;
        saved.auto_flip = self.graphics_state.auto_flip;
        saved.instruct_control = self.graphics_state.instruct_control;
        saved.scan_control = self.graphics_state.scan_control;
        saved.scan_type = self.graphics_state.scan_type;
        self.gs_after_prep = Some(saved);
        // FreeType: backward_compatibility = (GS.instruct_control & 4) ^ 4
        self.backward_compat_state =
            ((self.graphics_state.instruct_control & 4) ^ 4) as u8;
    }

    /// Reset VM state for a new glyph program. Restores the post-PREP
    /// graphics state and resets per-glyph fields, matching FreeType's
    /// `tt_loader_init` behavior.
    pub fn reset_for_glyph(&mut self) {
        // INSTCTRL bit 2 (value 0x04): use default GS instead of PREP state.
        let use_default = self.graphics_state.instruct_control & 0x04 != 0;
        if use_default {
            self.graphics_state = GraphicsState::default();
        } else if let Some(gs) = &self.gs_after_prep {
            self.graphics_state = gs.clone();
        } else {
            self.graphics_state = GraphicsState::default();
        }
        // Per-glyph resets (FreeType does these regardless of PREP state).
        self.graphics_state.rp0 = 0;
        self.graphics_state.rp1 = 0;
        self.graphics_state.rp2 = 0;
        self.graphics_state.loop_counter = 1;
        self.graphics_state.zp0 = ZonePointer::Glyph;
        self.graphics_state.zp1 = ZonePointer::Glyph;
        self.graphics_state.zp2 = ZonePointer::Glyph;
        // Reset backward compat state for the new glyph. FreeType resets
        // backward_compatibility to 0 in tt_loader_init, then PREP may
        // have set it via INSTCTRL(3, value). The current backward_compat_state
        // holds whatever PREP set (or 0 if PREP never called INSTCTRL(3,...)).
        // We DON'T reset it here — it persists from the post-PREP state.
        // Only IUP tracking bits (0x1, 0x2) are reset.
        self.backward_compat_state &= !0x3; // clear IUP tracking, keep the base state
        // Clear the stack for the new glyph.
        self.stack.clear();
    }

    /// Check whether glyph instructions should be skipped per INSTCTRL.
    /// INSTCTRL bit 1 (value 0x02): inhibit glyph program execution.
    pub fn should_skip_glyph_instructions(&self) -> bool {
        self.graphics_state.instruct_control & 0x02 != 0
    }

    /// Get the current backward compatibility mode for glyph-zone moves.
    pub fn backward_compat(&self) -> BackwardCompat {
        if self.graphics_state.instruct_control & 0x04 != 0 {
            BackwardCompat::Off
        } else {
            BackwardCompat::On {
                state: self.backward_compat_state,
            }
        }
    }

    /// Push a trace event, if tracing is enabled. No-op when `trace_enabled`
    /// is false, avoiding allocation overhead in production/benchmark use.
    #[inline]
    pub fn trace_push(&mut self, event: crate::trace::TraceEvent) {
        if self.trace_enabled {
            self.trace.push(event);
        }
    }

    /// Access a point from the specified zone (immutable).
    pub fn zone_point(&self, zp: ZonePointer, index: usize) -> Option<&ZonePoint> {
        match zp {
            ZonePointer::Twilight => self.twilight.points().get(index),
            ZonePointer::Glyph => self.glyph_zone.points.get(index),
        }
    }

    /// Access a point from the specified zone (mutable).
    pub fn zone_point_mut(&mut self, zp: ZonePointer, index: usize) -> Option<&mut ZonePoint> {
        match zp {
            ZonePointer::Twilight => self.twilight.points_mut().get_mut(index),
            ZonePointer::Glyph => self.glyph_zone.points.get_mut(index),
        }
    }

    /// Number of points in the specified zone.
    pub fn zone_len(&self, zp: ZonePointer) -> usize {
        match zp {
            ZonePointer::Twilight => self.twilight.capacity(),
            ZonePointer::Glyph => self.glyph_zone.num_points(),
        }
    }

    /// Run the specified program end-to-end.
    ///
    /// `bytecodes` must contain the table corresponding to `program`; an
    /// empty table is treated as a successful no-op.
    pub fn run_program(
        &mut self,
        bytecodes: &Bytecodes,
        program: Program,
    ) -> Result<(), VmError> {
        let bytecode = bytecodes.program(program);
        let end = bytecode.len();
        if end == 0 {
            return Ok(());
        }
        // Emit ProgramStart trace event.
        self.trace_push(crate::trace::TraceEvent::ProgramStart(
            crate::trace::ProgramStart { program },
        ));
        // FreeType: "the CVT program always runs without [backward compatibility]"
        let saved_compat = self.backward_compat_state;
        if program != Program::Glyph {
            self.backward_compat_state = 0;
        }
        let result = interpreter::run_frame(self, bytecodes, program, 0, end);
        if program != Program::Glyph {
            self.backward_compat_state = saved_compat;
        }
        result
    }
}
