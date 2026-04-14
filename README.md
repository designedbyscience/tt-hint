*My original goal was to make a TrueType hinter in Rust, via Claude. I missed that Google's Skrifa project had already done this, in Rust, which meant that a lot of the required logic and strucutre for such a tool already existed within Claude's training data, as well as a publicly available for Claude to reference. THat said, some of this is still unique. There's a rasterizer which is fairly performant, and that performance was interated on by Claude with minimal interference. There's a first class API for tracing the VM to compare against FreeType (GlyphTrace) which enabled better agent driven debugging. And it checked per OPCODE fidelity instead of pass/fail tests for larger sections.*



# tt-hint

A pure-Rust implementation of the TrueType bytecode hinting virtual machine and scan-conversion rasterizer, built for correctness against FreeType as the reference oracle.

## What is this?

TrueType fonts contain bytecode programs that adjust glyph outlines at specific sizes to produce crisp, well-hinted text on screen. These programs run on a stack-based virtual machine defined in the [OpenType specification](https://learn.microsoft.com/en-us/typography/opentype/spec/tt_instructions). tt-hint implements this VM and a scanline rasterizer that converts hinted outlines to grayscale bitmaps.

This is a **research crate** — the primary goal is production-parity fidelity against FreeType, not maximum performance. That said, [performance is competitive](#performance).

## Status

**Parity:** 93% dimension match across 78 font×ppem combinations (4508/4836 glyphs). Point-exact match ranges from 70–89% for well-hinted fonts. Max point delta under 1.5px for all tested fonts.

**Opcodes:** All TrueType bytecode opcodes needed to run real-world font programs are implemented, including the full point geometry set (MDAP, MIAP, MDRP, MIRP, IP, IUP, SHP, SHPIX, ALIGNRP, DELTAP/C, etc.).

**Hinting modes:** Emulates FreeType v40 (subpixel hinting minimal / backward compatibility mode), which is the default rendering path in FreeType >= 2.7 and the mode used by most Linux desktops and Android.

## Quick start

```rust
use tt_hint::vm::{Vm, VmConfig, Bytecodes, Program, GlyphZone};
use tt_hint::glyph::{load_glyph, FontTables};
use tt_hint::f26dot6::F26Dot6;

// 1. Create a VM from font metrics
let vm = Vm::new(VmConfig { /* from maxp table */ ..});

// 2. Run FPGM (once per font) and PREP (once per size)
vm.run_program(&bytecodes, Program::Fpgm)?;
vm.run_program(&bytecodes, Program::Prep)?;
vm.snapshot_gs_after_prep();

// 3. For each glyph: load, hint, rasterize
vm.reset_for_glyph();
vm.glyph_zone = GlyphZone { points, contour_ends };
vm.run_program(&bytecodes, Program::Glyph)?;
let bitmap = tt_hint::raster::render(&vm.glyph_zone.points, &vm.glyph_zone.contour_ends);
```

## Performance

Benchmarked at 24ppem on Apple Silicon (M-series), comparing per-glyph end-to-end time (hint + rasterize) against FreeType 2.14:

| Font / Glyph | tt-hint | FreeType | Ratio |
|--------------|---------|----------|-------|
| Liberation Sans 'A' | 3.0 µs | 1.0 µs | 2.9x |
| Liberation Sans 'g' | 5.0 µs | 2.0 µs | 2.5x |
| Lato Regular 'A' | 7.8 µs | 6.3 µs | 1.2x |
| Lato Regular 'g' | 15.2 µs | 13.5 µs | 1.1x |

For complex fonts like Lato, tt-hint is within **10–20%** of FreeType. The gap on simpler fonts is due to the rasterizer — the hinting VM itself is competitive.

The rasterizer was optimized through a profile-driven process documented in [`docs/perf-log.md`](docs/perf-log.md), achieving a **5x speedup** from the initial implementation.

Run benchmarks with:

```bash
cargo bench --bench hinting
```

## Testing against FreeType

tt-hint uses FreeType as an oracle via a small C helper that renders glyphs and outputs raw bitmaps and hinted point coordinates.

### Setup

```bash
# 1. Build the FreeType oracle tool (requires FreeType dev headers)
make -C tools/ft-render

# 2. Populate the font corpus
bash setup-corpus.sh

# 3. Run the full test suite
cargo test --release

# 4. Run the corpus sweep (requires ft-render + fonts)
cargo test --release full_corpus_sweep -- --nocapture
```

### Corpus structure

Fonts are not checked into the repository. The `setup-corpus.sh` script downloads open-licensed fonts and links system fonts:

- **Tier 1:** Liberation Sans/Serif/Mono (SIL OFL)
- **Tier 3:** Lato, Fira Sans/Mono, Arvo, Crimson Text, IBM Plex, Roboto, PT Sans/Serif, Source Code Pro, Ubuntu, and others (OFL / Apache 2.0)
- **Tier 4:** System fonts — Verdana, Georgia, Tahoma, Arial, etc. (macOS `/System/Library/Fonts/`)

## Architecture

```
src/
├── f26dot6.rs              # 26.6 fixed-point arithmetic type
├── glyph.rs                # Glyph loader (simple + composite)
├── lib.rs
├── raster/
│   ├── mod.rs              # Bounding box computation (FT_PIX_FLOOR/CEIL)
│   ├── outline.rs          # Bezier flattening → directed edges
│   └── scanline.rs         # Active edge table scanline rasterizer
├── trace/
│   ├── event.rs            # TraceEvent enum (opcode, point move, CVT, etc.)
│   ├── log.rs              # Append-only trace log with query iterators
│   └── mod.rs
└── vm/
    ├── bytecode.rs          # FPGM/PREP/glyph bytecode container
    ├── cvt.rs               # Control value table
    ├── error.rs             # Typed VM errors
    ├── function.rs          # Function definition table (FDEF/CALL)
    ├── graphics_state.rs    # Vectors, round state, zone pointers
    ├── interpreter.rs       # Fetch-decode-dispatch loop
    ├── mod.rs               # VM struct, program runner, GS snapshot
    ├── opcodes/             # One file per opcode category
    │   ├── arithmetic.rs    # ADD, SUB, MUL, DIV, ABS, etc.
    │   ├── control.rs       # IF/ELSE/EIF, CALL, LOOPCALL, JMPR
    │   ├── cvt.rs           # RCVT, WCVTP, WCVTF
    │   ├── delta.rs         # DELTAP1-3, DELTAC1-3
    │   ├── graphics.rs      # SVTCA, INSTCTRL, SCANCTRL, etc.
    │   ├── measure.rs       # MPPEM, MPS, GETINFO
    │   ├── point.rs         # MDAP, MIAP, MDRP, MIRP, IP, IUP, SHP, etc.
    │   ├── rounding.rs      # RTG, RTHG, SROUND, S45ROUND
    │   ├── stack.rs         # PUSH, POP, DUP, SWAP, ROLL, etc.
    │   └── storage.rs       # RS, WS
    ├── stack.rs             # F26Dot6 operand stack
    ├── storage.rs           # Indexed storage area
    ├── twilight.rs          # Twilight zone point storage
    └── zone.rs              # Point projection, movement, backward compat
```

### Trace system

The VM records structured trace events during execution — opcode-by-opcode stack snapshots, point movements with causal attribution, CVT reads/writes, and function calls. This makes divergence from FreeType diagnosable at the opcode level rather than the pixel level. Tracing is controlled by a runtime flag (`vm.trace_enabled`) and can be fully disabled for benchmarks.

### Key design decisions

- **F26Dot6 everywhere** — no floating point in the VM execution path. All coordinates use 26.6 fixed-point matching the TrueType spec.
- **Bytecode lives outside the VM** — the `Bytecodes` container is borrowed immutably during execution, letting the interpreter mutate VM state without fighting the borrow checker through CALL/LOOPCALL nesting.
- **FreeType wins on ambiguity** — when the OpenType spec is unclear, the implementation matches FreeType's behavior. All such decisions are logged in [`docs/divergence-log.md`](docs/divergence-log.md).

## Documentation

- [`CLAUDE.md`](CLAUDE.md) — Development playbook: phase gates, opcode status, divergence log format, agent working rules
- [`ARCHITECTURE.md`](ARCHITECTURE.md) — Non-obvious design decisions and their rationale
- [`OPCODES.md`](OPCODES.md) — Opcode implementation status table
- [`docs/divergence-log.md`](docs/divergence-log.md) — Running log of FreeType divergences and resolutions
- [`docs/perf-log.md`](docs/perf-log.md) — Profile-driven rasterizer optimization log

## License

MIT OR Apache-2.0
