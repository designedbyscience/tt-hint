# tt-hint: TrueType Hinting VM + Rasterizer

A pure Rust implementation of the TrueType bytecode hinting virtual machine and
scan-conversion rasterizer, built for correctness against FreeType as the
reference oracle.

This is a research crate. The primary goal is production-parity hinting
fidelity, not maximum performance. Correctness and interpretability of
implementation decisions are first-class concerns.

---

## Project Goals

1. Implement the TrueType hinting bytecode VM per the OpenType specification
2. Implement a scan-conversion rasterizer that produces final glyph bitmaps
3. Match FreeType's output on real-world fonts at production quality
4. Maintain a structured execution trace system that makes divergence from
   FreeType diagnosable at the opcode level, not just the pixel level

Non-goals:
- Maximum rendering performance
- Font parsing (delegated to `read-fonts`)
- Subpixel / ClearType rendering (grayscale only for now)

---

## Crate Boundary

**Inputs:**
- A parsed glyph via `read-fonts` (`skrifa` crate) — outline points, contours,
  bytecode programs
- Rendering parameters: ppem (pixels per em), point size, DPI

**Owns:**
- TrueType bytecode VM (FPGM, PREP, glyph program execution)
- All VM state: stack, storage area, CVT, graphics state, twilight zone
- Scan-conversion rasterizer (outline → bitmap)
- Execution trace system
- FreeType oracle CLI harness (for testing only, not part of the public API)

**Outputs (public API):**
- `GlyphBitmap` — rendered grayscale bitmap
- `GlyphTrace` — full VM execution trace (optional, gated on feature flag)

---

## Dependencies

```toml
[dependencies]
skrifa = "0.x"          # read-fonts / font parsing (Google fontations)
ttf-parser = "0.x"      # backup font access if needed

[dev-dependencies]
# FreeType oracle harness uses CLI tools, no Rust FFI needed
```

The `skrifa` crate from Google's fontations project provides:
- `read-fonts`: low-level font table access
- Access to glyph outlines, CVT tables, FPGM/PREP/glyph bytecode programs

---

## Repository Structure

```
tt-hint/
├── CLAUDE.md                  # this file
├── ARCHITECTURE.md            # component design decisions
├── OPCODES.md                 # opcode implementation status + notes
├── src/
│   ├── lib.rs
│   ├── vm/
│   │   ├── mod.rs             # VM entry point
│   │   ├── interpreter.rs     # main execution loop
│   │   ├── stack.rs           # F26Dot6 stack
│   │   ├── graphics_state.rs  # freedom/projection vectors, round state, etc.
│   │   ├── storage.rs         # storage area
│   │   ├── cvt.rs             # control value table
│   │   ├── twilight.rs        # twilight zone point storage
│   │   └── opcodes/
│   │       ├── mod.rs
│   │       ├── stack.rs       # PUSH, POP, DUP, etc.
│   │       ├── arithmetic.rs  # ADD, SUB, MUL, DIV, ABS, etc.
│   │       ├── rounding.rs    # ROUND, NROUND, RTG, RTHG, etc.
│   │       ├── control.rs     # IF, ELSE, EIF, JMPR, LOOPCALL, etc.
│   │       ├── storage.rs     # RS, WS
│   │       ├── cvt.rs         # RCVT, WCVT, WCVTP
│   │       ├── graphics.rs    # SVTCA, SPVTCA, SFVTCA, etc.
│   │       ├── point.rs       # MDAP, MIAP, MDRP, MIRP, IP, etc.
│   │       ├── delta.rs       # DELTAP1-3, DELTAC1-3
│   │       └── measure.rs     # MD, MPS, MPPEM
│   ├── raster/
│   │   ├── mod.rs
│   │   ├── outline.rs         # hinted point → outline segments
│   │   └── scanline.rs        # scan conversion → bitmap
│   └── trace/
│       ├── mod.rs
│       ├── event.rs           # TraceEvent enum
│       └── log.rs             # TraceLog, serialization
├── tests/
│   ├── oracle/
│   │   ├── mod.rs             # FreeType CLI harness
│   │   ├── runner.rs          # spawn ft-render, collect raster
│   │   └── diff.rs            # pixel diff, trace diff utilities
│   ├── corpus/
│   │   ├── README.md          # how to populate corpus fonts
│   │   └── .gitkeep
│   ├── conformance/           # spec-level opcode tests (no FreeType needed)
│   └── integration/           # full render tests against FreeType oracle
├── tools/
│   └── ft-render/             # small C program: freetype → raw bitmap output
│       ├── ft-render.c
│       └── Makefile
└── docs/
    ├── divergence-log.md      # running log of FreeType divergences + resolutions
    └── font-corpus.md         # notes on adversarial fonts and what they stress
```

---

## The Trace System

This is the most important architectural decision in the project. Build it first.

The trace system is what makes the difference between an agent that can
diagnose divergence causally and one that searches blindly.

### TraceEvent

```rust
pub enum TraceEvent {
    OpcodeExecute {
        offset: u32,           // bytecode offset
        opcode: u8,
        stack_before: Vec<i32>,
        stack_after: Vec<i32>,
    },
    CvtRead {
        index: u32,
        value: F26Dot6,
    },
    CvtWrite {
        index: u32,
        old_value: F26Dot6,
        new_value: F26Dot6,
    },
    PointMove {
        zone: Zone,            // Glyph or Twilight
        point_index: u32,
        axis: Axis,            // X or Y
        old: F26Dot6,
        new: F26Dot6,
        cause: OpcodeCause,    // which opcode caused this
    },
    GraphicsStateChange {
        field: &'static str,
        description: String,
    },
    ProgramStart {
        program: Program,      // Fpgm, Prep, or Glyph
    },
    FunctionCall {
        function_id: u32,
    },
}
```

### TraceLog

```rust
pub struct TraceLog {
    events: Vec<TraceEvent>,
}

impl TraceLog {
    pub fn serialize_json(&self) -> String { ... }
    pub fn point_mutations(&self) -> Vec<&PointMove> { ... }
    pub fn cvt_writes(&self) -> Vec<&CvtWrite> { ... }
    // Filter to last mutation of a given point
    pub fn last_mutation_of(&self, zone: Zone, index: u32) -> Option<&PointMove> { ... }
}
```

Traces are gated behind a `trace` feature flag so production use has zero
overhead. In test builds, tracing is always on.

---

## The FreeType Oracle

### ft-render tool

A small C program in `tools/ft-render/` that:
- Accepts: font path, glyph index, ppem
- Renders using FreeType with hinting enabled (FT_LOAD_NO_BITMAP,
  FT_RENDER_MODE_NORMAL)
- Outputs a simple binary format: width (u32), height (u32), then raw u8 pixels

```c
// tools/ft-render/ft-render.c
// Usage: ./ft-render <font.ttf> <glyph_index> <ppem>
// Output: binary to stdout
```

Build once, path configured via environment variable `FT_RENDER_BIN` or
default to `tools/ft-render/ft-render`.

### Oracle Harness (Rust)

```rust
pub struct FreeTypeOracle {
    binary_path: PathBuf,
}

impl FreeTypeOracle {
    pub fn render(&self, font: &Path, glyph: u16, ppem: u16) -> GlyphBitmap { ... }
}
```

The harness spawns the process, captures stdout, deserializes the bitmap. No
FFI, no build complexity.

### Diff Utilities

```rust
pub struct RasterDiff {
    pub pixel_error_count: u32,
    pub max_pixel_error: u8,
    pub mean_pixel_error: f32,
    pub divergent_regions: Vec<Rect>,  // bounding boxes of diff clusters
}

pub struct TraceDiff {
    // Given a raster divergence, find the point mutations responsible
    pub fn point_causing_divergence(
        trace: &TraceLog,
        diff: &RasterDiff,
        hinted_points: &[Point],
    ) -> Vec<PointMutation> { ... }
}
```

---

## Implementation Phases

Work through these phases strictly in order. Do not advance to the next phase
until the current phase passes all its tests.

---

### Phase 0: Infrastructure

**Goal:** Build the foundation everything else rests on. No VM yet.

Tasks:
1. Set up crate structure with all modules stubbed (compile but do nothing)
2. Implement `F26Dot6` fixed-point type with full arithmetic, rounding modes
3. Implement `TraceLog` and `TraceEvent` — serialize to JSON
4. Build `ft-render.c` and verify it produces correct output on a known font
5. Build `FreeTypeOracle` Rust harness
6. Build `RasterDiff` utility
7. Write a test that renders 'A' from a known font with FreeType and asserts
   the bitmap is non-empty (smoke test of the oracle pipeline)

**Done when:** The oracle pipeline works end-to-end and the trace system
serializes correctly.

---

### Phase 1: VM Skeleton

**Goal:** A working bytecode interpreter that can execute programs without
crashing, even if opcode behavior is wrong.

Tasks:
1. Implement the VM execution loop (fetch → decode → dispatch)
2. Implement the stack (`F26Dot6` values, overflow handling)
3. Implement storage area (indexed read/write)
4. Implement CVT (read/write with F26Dot6)
5. Implement `GraphicsState` struct with all fields and defaults per spec
6. Implement twilight zone point storage
7. Implement PUSH opcodes (PUSHB, PUSHW, NPUSHB, NPUSHW) — these are needed
   to run any real program
8. Implement flow control (IF/ELSE/EIF, JMPR, JROT, JROF)
9. Implement FDEF/ENDF, CALL, LOOPCALL (function definition and calling)
10. Implement RS/WS (storage read/write)
11. Wire trace events into every opcode

Conformance tests: verify stack behavior, CVT read/write, storage, control
flow all behave per spec using manually constructed bytecode sequences.

**Done when:** VM can execute FPGM and PREP programs from real fonts without
crashing. No point mutation yet.

---

### Phase 2: Arithmetic and Graphics State Opcodes

**Goal:** All opcodes that don't touch point geometry.

Opcode groups in this phase:
- Arithmetic: ADD, SUB, MUL, DIV, ABS, NEG, FLOOR, CEILING, MAX, MIN
- Boolean: AND, OR, NOT, LT, LTEQ, GT, GTEQ, EQ, NEQ
- Rounding state: RTG, RTHG, RTDG, RDTG, RUTG, ROFF, SROUND, S45ROUND
- Round function: ROUND, NROUND
- Graphics state setters: SVTCA, SPVTCA, SFVTCA, SDPVTCA, SRP0/1/2, SZP0/1/2,
  SZPS, SLOOP, SMD, INSTCTRL, SCANCTRL, SCANTYPE, SCVTCI, SSWCI, SSW,
  FLIPON, FLIPOFF
- Measurement: MPPEM, MPS

Conformance tests: each opcode individually against spec-defined inputs and
outputs.

**Done when:** All arithmetic and graphics state opcodes pass conformance tests.

---

### Phase 3: Point Geometry Opcodes

**Goal:** Opcodes that move glyph points. This is the core of hinting.

This phase is the hardest. Implement in this order:

1. **MDAP** (Move Direct Absolute Point) — simplest point mover
2. **MIAP** (Move Indirect Absolute Point) — introduces CVT interaction
3. **MDRP** (Move Direct Relative Point) — relative to reference point
4. **MIRP** (Move Indirect Relative Point) — relative + CVT, most complex
5. **IP** (Interpolate Point)
6. **IUP** (Interpolate Untouched Points) — X and Y variants
7. **SHP/SHPIX/SHC/SHZ** (shift operations)
8. **ALIGNRP/ALIGNPTS** (alignment)
9. **ISECT** (move point to intersection)
10. **FLIPPT/FLIPRGON/FLIPRGOFF** (on-curve flag manipulation)
11. **DELTA opcodes** (DELTAP1-3, DELTAC1-3) — pixel-specific overrides

For each opcode:
- Implement per spec
- Write conformance test with manually constructed outline + bytecode
- Verify trace events fire correctly

**Done when:** All point opcodes pass conformance tests. Do not validate against
FreeType yet — that comes next.

---

### Phase 4: Rasterizer

**Goal:** Convert hinted points to a grayscale bitmap.

Tasks:
1. Convert hinted outline points + contour structure to a list of line segments
   and conic/cubic bezier curves
2. Implement scan-line fill algorithm (non-zero winding rule per TrueType spec)
3. Anti-aliasing: 4x4 supersampling to produce grayscale output
4. Output `GlyphBitmap`

Rasterization conformance: render simple hand-constructed outlines (triangle,
rectangle) and verify pixel output matches geometric expectation.

**Done when:** Can render a hinted glyph outline to a bitmap. Quality doesn't
need to match FreeType yet.

---

### Phase 5: Spec Conformance vs. FreeType

**Goal:** Run against real fonts and measure divergence. Fix divergence
systematically using the trace system.

**Process for each divergence found:**

1. Run FreeType oracle → reference raster
2. Run tt-hint → candidate raster + trace
3. Compute `RasterDiff` — identify divergent pixel regions
4. Use `TraceDiff` to identify which point mutation caused the divergence
5. Find the opcode in the trace that produced that mutation
6. Compare behavior against spec and FreeType source (`ttinterp.c`)
7. Identify whether this is:
   a. A spec implementation bug in tt-hint
   b. A spec ambiguity resolved differently by FreeType
   c. FreeType special-case behavior not in the spec
8. Fix the implementation
9. Log the decision in `docs/divergence-log.md`
10. Verify fix doesn't regress other passing fonts

**Font corpus progression:**

Start simple, advance to adversarial:

- Tier 1: Liberation Sans/Serif (open source, well-behaved hinting)
- Tier 2: DejaVu Sans (complex but documented)
- Tier 3: Google Fonts collection (thousands of fonts, automated diffing)
- Tier 4: Adversarial — Verdana, Georgia, Tahoma, ClearType collection
  (Calibri, Cambria, Consolas, Constantia, Corbel, Candara)

Automate Tier 3: script that runs the full Google Fonts corpus, reports
percentage of glyphs within acceptable pixel error threshold, tracks
regression over time.

**Done when:** Tier 1-2 fonts produce rasters within 2% pixel error of
FreeType. Tier 3 corpus 95%+ glyphs within threshold.

---

### Phase 6: Adversarial Parity

**Goal:** Pass Tier 4 fonts. This phase has no fixed completion criteria —
each font is a new debugging exercise.

Expected issues at this phase:
- MIRP edge cases under non-standard round states
- DELTA instructions overriding expected behavior at specific ppem values
- INSTCTRL flags affecting VM behavior in subtle ways
- Composite glyph hinting (component offsets + per-component programs)

Use the trace system and divergence log throughout. Every fix must be logged.

---

## Divergence Log Format

`docs/divergence-log.md` entries follow this format:

```markdown
## YYYY-MM-DD: <brief description>

**Font:** Verdana Regular
**Glyph:** 'n' (index 71)
**ppem:** 12
**Opcode:** MIRP (0xE0)
**Bytecode offset:** 0x3A

**Observed:** Point 7 y-coordinate: 47.0 (tt-hint) vs 47.5 (FreeType)
**Root cause:** MIRP minimum distance enforcement uses ceiling vs round
  when CVT cut-in is not met. Spec is ambiguous; FreeType uses floor.
**Fix:** Changed minimum distance rounding in mirp() to match FreeType
  behavior when cut-in threshold is not met.
**Category:** Spec ambiguity — FreeType interpretation adopted
**Spec reference:** OpenType spec §TrueType instructions, MIRP
**FreeType source:** ttinterp.c:3847
```

Categories:
- `Spec bug` — tt-hint was wrong, spec is clear
- `Spec ambiguity` — spec unclear, FreeType interpretation adopted
- `FreeType extension` — FreeType behavior not in spec, adopted for parity
- `Won't fix` — divergence acceptable, documented reason

---

## OPCODES.md Format

Track opcode implementation status:

```markdown
| Opcode | Name    | Status      | Conformance Test | FreeType Parity |
|--------|---------|-------------|------------------|-----------------|
| 0x00   | SVTCA[y]| ✅ Complete | ✅ Pass          | ✅ Pass         |
| 0x4B   | MPPEM   | ✅ Complete | ✅ Pass          | ✅ Pass         |
| 0xE0   | MIRP    | ✅ Complete | ✅ Pass          | ⚠️ Tier 3 95%  |
| 0x5D   | DELTAP1 | 🚧 In progress | —             | —               |
| 0x71   | DELTAC2 | ❌ Not started | —             | —               |
```

---

## F26Dot6 Implementation Notes

All point coordinates and CVT values use 26.6 fixed-point (26 integer bits,
6 fractional bits = 1/64 pixel precision). This is the TrueType standard.

```rust
#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct F26Dot6(i32);

impl F26Dot6 {
    pub fn from_pixels(px: i32) -> Self { Self(px << 6) }
    pub fn to_pixels(self) -> i32 { self.0 >> 6 }
    pub fn to_f64(self) -> f64 { self.0 as f64 / 64.0 }
    pub fn round(self) -> Self { ... }  // per current round state
    pub fn floor(self) -> Self { ... }
    pub fn ceil(self) -> Self { ... }
}
```

Do not use `f32` or `f64` for point coordinates anywhere in the VM. Rounding
behavior must match TrueType's fixed-point arithmetic exactly.

---

## Key Spec References

- OpenType Specification, TrueType instructions chapter:
  https://docs.microsoft.com/en-us/typography/opentype/spec/tt_instructions
- Apple TrueType Reference Manual:
  https://developer.apple.com/fonts/TrueType-Reference-Manual/
- FreeType TrueType interpreter source (primary reference for ambiguities):
  `src/truetype/ttinterp.c` in the FreeType source tree
- skrifa hinting implementation (Rust reference):
  https://github.com/googlefonts/fontations/tree/main/skrifa/src/outline/glyf/hint

When spec and FreeType disagree, FreeType wins. Document it in divergence-log.md.

---

## Agent Working Rules

1. **Always implement trace events first** when adding a new opcode. The event
   fires even if the opcode implementation is wrong. This ensures the debug
   pipeline works before correctness is achieved.

2. **Never skip phases.** Phase gates exist because later phases depend on
   earlier ones being correct. A passing phase means all tests pass, not most.

3. **One opcode at a time in Phase 3.** Do not batch-implement point opcodes.
   Each one gets a conformance test before moving to the next.

4. **Divergence log before fix.** When FreeType parity diverges, write the
   log entry describing the divergence before writing the fix. This forces
   causal understanding before code change.

5. **F26Dot6 is mandatory.** Never introduce floating point into the VM
   execution path. If you're tempted to use f64 to "simplify" something,
   that's a signal the fixed-point arithmetic needs a helper method instead.

6. **Regression test on every fix.** After any Phase 5/6 fix, re-run the
   full corpus up to the current tier before declaring the fix complete.


---

## Rasterizer Performance

This section governs all performance optimization work on the rasterizer.
The hinting VM is out of scope — it is already competitive with FreeType.
Do not touch VM code during performance work.

---

### Current Baseline

Criterion benchmarks live in `benches/hinting.rs`. The relevant benchmark
group for this work is `rasterize` — scanline rasterization only, operating
on pre-hinted points. The `end_to_end` and `freetype_comparison` groups are
used for final validation only.

Established baseline (do not regress below these rasterize numbers):

| Glyph           | Our rasterize | FreeType total | Notes                    |
|-----------------|---------------|----------------|--------------------------|
| Liberation 'A'  | 4.5 µs        | 1.0 µs (total) | Simple glyph, 2 contours |
| Liberation 'g'  | 15.1 µs       | 1.9 µs (total) | Complex, inner contour   |
| Lato 'A'        | 5.0 µs        | 6.3 µs (total) | Already competitive      |
| Lato 'g'        | 15.4 µs       | 14.0 µs (total)| Already competitive      |

Key observation: rasterization cost scales sharply with contour complexity
('g' is ~3x slower than 'A' despite identical contour counts in the VM).
This pattern points to the scanline fill inner loop or bezier subdivision,
not fixed setup cost.

The FreeType comparison tool is `tools/ft-render/ft-bench.c` — a C program
using `mach_absolute_time` for tight-loop timing without process-spawn
overhead. Use `freetype_comparison` benchmark group for final before/after
comparison only, not for iteration.

---

### Correctness Invariant

**This is non-negotiable and must be checked before recording any timing.**

Before considering any optimization attempt complete:

```bash
cargo test --test integration  # full FreeType oracle diff suite
```

If this fails, the change must be reverted immediately. Do not attempt to
fix a correctness regression and a performance change simultaneously. Revert,
understand the regression, then re-approach.

Pixel error threshold: same as Phase 5 — no increase in mean pixel error
vs FreeType oracle across the tier1+tier2 corpus.

---

### Profiling First

No optimization work begins without a flamegraph showing where time is spent.

```bash
# Install if needed
cargo install flamegraph

# Profile the rasterize benchmark group specifically
cargo flamegraph --bench hinting -- --bench "rasterize"
# Output: flamegraph.svg in project root
```

The flamegraph must be examined and a written hypothesis formed before any
code is changed. The hypothesis goes in `docs/perf-log.md` (see format below)
before the change is made.

---

### Optimization Process

Strict order — do not skip steps:

1. **Profile** — generate flamegraph, identify the hottest call site
2. **Hypothesize** — write one sentence explaining why that site is slow
3. **Log** — create a perf-log.md entry with hypothesis and baseline timing
4. **Change** — make one targeted change to the rasterizer
5. **Correctness gate** — run integration tests, must pass before timing
6. **Benchmark** — run `cargo bench --bench hinting rasterize` (3+ runs)
7. **Record** — update perf-log.md entry with result
8. **Decide** — keep if improvement is consistent across 3 runs; revert if not
9. **Repeat** — profile again before next change

**One change at a time.** Do not batch multiple hypotheses into one diff.
If a change has no measurable effect, revert it — do not leave dead weight.

---

### Scope Constraint

Only the following files may be modified during performance work:

- `src/raster/scanline.rs` — primary target
- `src/raster/outline.rs` — bezier flattening, only if flamegraph points here
- `src/raster/mod.rs` — if data structure layout changes are needed

**Do not touch:**
- Anything under `src/vm/`
- `src/trace/`
- `benches/hinting.rs` — benchmark structure is fixed; only add new
  measurement cases, never change existing ones (that would invalidate
  baseline comparison)

---

### Known Hypotheses to Investigate

These are ordered by likelihood given the benchmark data. Work through them
in order — do not skip ahead based on intuition.

**H1: Scanline span inner loop has allocation overhead**
The 'A' vs 'g' scaling pattern suggests work proportional to active edges
per scanline. If the span buffer or edge list is heap-allocated per glyph
or per scanline, replacing with stack allocation or a pre-allocated pool
would eliminate allocator pressure in the hot loop. Profile will confirm
or deny. Check: does rasterize time scale with glyph bounding box area or
with number of contours?

**H2: Bezier subdivision produces too many line segments**
Adaptive subdivision that's too aggressive (tolerance too tight) generates
excess segments, inflating edge list size. The fix is tuning the flatness
threshold — the correctness gate will catch if it's tuned too loose.
Check: how many segments does a 'g' decompose into vs an 'A'?

**H3: Edge table data structure has poor cache behavior**
A sorted edge table that uses Vec<Vec<Edge>> (bucket per scanline) causes
many small allocations with poor spatial locality. A flat sorted array with
binary search for active edges would be more cache-friendly. This is a
larger refactor — only pursue if H1 and H2 yield less than 2x improvement.

**H4: Anti-aliasing supersampling is naive**
If the AA pass does N²  sub-pixel samples with no early termination, glyphs
with large uniform interior regions are doing unnecessary work. Coverage
accumulation with early-exit for fully-covered spans is a standard
optimization. Only pursue after H1-H3 are investigated.

---

### perf-log.md Entry Format

`docs/perf-log.md` must be updated for every attempted optimization,
including failed ones.

```markdown
## YYYY-MM-DD: <brief description>

**Hypothesis:** <one sentence explaining the expected root cause>
**Flamegraph hotspot:** <function name and % of samples>
**Files changed:** <list>

**Baseline:**
| Benchmark       | Before  |
|-----------------|---------|
| Liberation 'A'  | 4.5 µs  |
| Liberation 'g'  | 15.1 µs |
| Lato 'g'        | 15.4 µs |

**Result:**
| Benchmark       | Before  | After   | Delta   |
|-----------------|---------|---------|---------|
| Liberation 'A'  | 4.5 µs  | X.X µs  | -XX%    |
| Liberation 'g'  | 15.1 µs | X.X µs  | -XX%    |
| Lato 'g'        | 15.4 µs | X.X µs  | -XX%    |

**Correctness:** PASS / FAIL (if FAIL, describe regression and revert)
**Decision:** Kept / Reverted
**Notes:** <anything unexpected observed>
```

---

### Target

The goal is not to match FreeType's rasterizer speed — that is a
battle-hardened C implementation. A reasonable target given the research
nature of this crate:

- Liberation 'g': under 5 µs (from 15.1 µs — 3x improvement)
- Liberation 'A': under 2 µs (from 4.5 µs — 2x improvement)
- Lato 'g': maintain current ~15 µs (already within 1.1x of FreeType)

Declare success when Liberation 'g' crosses the 5 µs threshold with
correctness maintained. Do not pursue micro-optimizations beyond that point
— this is a research crate, not a production renderer.