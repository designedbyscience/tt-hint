# tt-hint Architecture

The authoritative design lives in `CLAUDE.md` at the repository root,
particularly the "Crate Boundary", "The Trace System", and "Implementation
Phases" sections. This file accretes decisions that were made during
implementation and that are not obvious from reading the code — each entry
should answer "why isn't this obvious from the spec?".

## Decisions so far

### `TraceLog::point_mutations` returns `impl DoubleEndedIterator`

`CLAUDE.md` sketches the query helpers as returning `Vec<&…>`. The actual
implementation returns an iterator instead, with `DoubleEndedIterator` as
the bound (not plain `Iterator`) so `last_mutation_of` can use `.rev()`.
This avoids an allocation on every query at no call-site cost — callers can
always `.collect()` if they want a `Vec`.

### `GraphicsStateChange::field` is `Cow<'static, str>`

CLAUDE.md's sketch uses `&'static str`, which cannot round-trip through
`serde::Deserialize`. `Cow<'static, str>` lets VM call sites pass literal
strings without allocating while still deserializing into owned `String`s
for captured traces.

### `F26Dot6` is at the crate root, not under `vm/`

Phase-0 scoping: the type is used by `trace::event`, will be used by the
rasterizer in Phase 4, and by the VM in Phase 1+. Putting it under `vm/`
would force awkward `vm::f26dot6::F26Dot6` imports from `raster`. Top-level
`src/f26dot6.rs` keeps the dependency graph flat.

### Arithmetic saturates rather than wraps

Every `F26Dot6` operator saturates on overflow (`saturating_add`/`_sub`,
Mul/Div clamped via `saturate_i64_to_i32`). This matches FreeType's
`FT_MulDiv` behavior on pathological inputs and means the VM never wraps.
Wrapping would produce incoherent hinting that's nearly impossible to
diagnose through the trace system; saturation is at least observable.

### Rounding formulas mirror FreeType's `ttinterp.c`

`round_to_grid_i64` / `round_to_half_grid_i64` / `round_super_i64` are
translated line-by-line from FreeType's `Round_To_Grid`, `Round_To_Half_Grid`,
and `Round_Super`. The OpenType spec is underspecified on edge cases
(especially `Round_Super` with negative distances); FreeType is the oracle,
so we match it. Any future divergence here gets logged in
`docs/divergence-log.md`.

### Bytecode storage lives outside `Vm`

`Bytecodes` is a separate struct that owns the raw FPGM/PREP/glyph bytes
and is passed into `Vm::run_program` as an immutable borrow alongside
`&mut Vm`. This is load-bearing for the borrow checker: the interpreter
needs to hold a `&[u8]` into bytecode while mutating VM state, and CALL
needs to construct a child frame pointing at a different bytecode slice.
Putting bytecode inside `Vm` would force a clone on every CALL or a
brittle unsafe dance. The `(vm, bytecodes)` split makes the interpreter
flat, clonable-free, and debuggable.

### Phase 1 unimplemented opcodes return a typed error, not a panic

`VmError::UnimplementedOpcode { opcode, offset }` is the dispatcher's
default for anything not yet handled. This lets the Phase 1 "VM can
execute FPGM and PREP programs from real fonts without crashing" gate
hold: Liberation Sans PREP runs 1539 bytes before hitting the first
graphics-state setter (SVTCA[y], 0x00), at which point it stops with a
typed error. That's explicitly not a crash. Phase 2 will implement the
setters and push the stop point further in.

### JMPR offset is relative to the JMPR opcode position

Matches FreeType's `ttinterp.c` `Ins_JMPR` behavior (`step_ins = FALSE`
prevents post-dispatch auto-advance, so IP becomes `JMPR_offset + delta`).
Delta 0 is explicitly rejected by FreeType as an infinite loop; tt-hint
does not special-case delta 0 yet because the jump-out-of-range check
catches unbounded loops indirectly.

### Function bodies are byte-range views, not copies

`FunctionDef { program, start, end }` records the (program, start, end)
triple for a function. CALL reconstructs the callee's bytecode slice from
the `Bytecodes` container at call time. No cloning; the function table
remains cheap to insert into and cheap to look up. Phase 3's glyph
programs will add a `Program::Glyph` entry to the table for functions
defined inside glyph code, without any structural changes.

### `ft-render` binary format is `[w:u32][h:u32][w*h bytes]` little-endian

Top-down, tightly packed. The C harness normalizes FreeType's possibly-
negative `pitch` so Rust never sees the bottom-up layout. This decision is
load-bearing for the oracle roundtrip — changing the format means touching
both sides.
