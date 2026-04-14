//! Performance benchmarks for tt-hint vs FreeType.
//!
//! Measures:
//! - FPGM+PREP setup cost (amortized per font+size)
//! - Per-glyph hinting (VM bytecode execution)
//! - Per-glyph rasterization (outline → bitmap)
//! - End-to-end per-glyph (hint + rasterize)
//! - FreeType comparison (via ft-bench CLI)

use criterion::{
    black_box, criterion_group, criterion_main, BatchSize, BenchmarkId, Criterion,
};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tt_hint::f26dot6::F26Dot6;
use tt_hint::glyph::{self, FontTables, GlyphData};
use tt_hint::vm::{Bytecodes, GlyphZone, Program, Vm, VmConfig};
use tt_hint::vm::zone::ZonePoint;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn ft_divfix(a: i64, b: i64) -> i64 {
    let mut s: i64 = 1;
    let (mut aa, mut bb) = (a, b);
    if aa < 0 { aa = -aa; s = -s; }
    if bb < 0 { bb = -bb; s = -s; }
    ((aa << 16) + (bb >> 1)) / bb * if s < 0 { -1 } else { 1 }
}

fn ft_mulfix(a: i64, b: i64) -> i64 {
    let mut s: i64 = 1;
    let (mut aa, mut bb) = (a, b);
    if aa < 0 { aa = -aa; s = -s; }
    if bb < 0 { bb = -bb; s = -s; }
    let c = (aa * bb + 0x8000) >> 16;
    if s < 0 { -c } else { c }
}

struct BenchSetup {
    base_vm: Vm,
    bc: Bytecodes,
    glyph: GlyphData,
}

fn load_font_and_glyph(font_path: &Path, ppem: u16, ch: char) -> Option<BenchSetup> {
    let bytes = std::fs::read(font_path).ok()?;
    let raw = ttf_parser::RawFace::parse(&bytes, 0).ok()?;
    let face = ttf_parser::Face::parse(&bytes, 0).ok()?;
    let r16 = |d: &[u8], o: usize| u16::from_be_bytes([d[o], d[o + 1]]);
    let maxp = raw.table(ttf_parser::Tag::from_bytes(b"maxp"))?;
    let head = raw.table(ttf_parser::Tag::from_bytes(b"head"))?;
    let upem = r16(head, 18);
    let cvt_bytes = raw.table(ttf_parser::Tag::from_bytes(b"cvt ")).unwrap_or(&[]);
    let sf = ft_divfix(ppem as i64 * 64, upem as i64);
    let cvt: Vec<F26Dot6> = cvt_bytes
        .chunks_exact(2)
        .map(|w| F26Dot6::from_raw(ft_mulfix(i16::from_be_bytes([w[0], w[1]]) as i64, sf) as i32))
        .collect();

    let mut vm = Vm::new(VmConfig {
        max_stack_depth: r16(maxp, 24) as usize,
        max_storage: r16(maxp, 18) as usize,
        max_twilight_points: r16(maxp, 16) as usize,
        max_function_defs: r16(maxp, 20) as usize,
        cvt,
        max_call_depth: 128,
    });
    vm.ppem = ppem;
    vm.point_size = ppem;
    vm.upem = upem;
    vm.trace_enabled = false;

    let bc = Bytecodes::empty()
        .with_fpgm(raw.table(ttf_parser::Tag::from_bytes(b"fpgm")).unwrap_or(&[]).to_vec())
        .with_prep(raw.table(ttf_parser::Tag::from_bytes(b"prep")).unwrap_or(&[]).to_vec());
    let _ = vm.run_program(&bc, Program::Fpgm);
    let _ = vm.run_program(&bc, Program::Prep);
    vm.snapshot_gs_after_prep();

    let gid = face.glyph_index(ch)?.0;
    let tables = FontTables {
        head: raw.table(ttf_parser::Tag::from_bytes(b"head"))?,
        maxp: raw.table(ttf_parser::Tag::from_bytes(b"maxp"))?,
        loca: raw.table(ttf_parser::Tag::from_bytes(b"loca"))?,
        glyf: raw.table(ttf_parser::Tag::from_bytes(b"glyf"))?,
        hmtx: raw.table(ttf_parser::Tag::from_bytes(b"hmtx"))?,
        hhea: raw.table(ttf_parser::Tag::from_bytes(b"hhea"))?,
        os2: raw.table(ttf_parser::Tag::from_bytes(b"OS/2")),
    };
    let gd = glyph::load_glyph(&tables, gid, ppem)?;

    Some(BenchSetup { base_vm: vm, bc, glyph: gd })
}

fn make_fpgm_prep_vm(font_path: &Path, ppem: u16) -> Option<(Vm, Bytecodes)> {
    let bytes = std::fs::read(font_path).ok()?;
    let raw = ttf_parser::RawFace::parse(&bytes, 0).ok()?;
    let r16 = |d: &[u8], o: usize| u16::from_be_bytes([d[o], d[o + 1]]);
    let maxp = raw.table(ttf_parser::Tag::from_bytes(b"maxp"))?;
    let head = raw.table(ttf_parser::Tag::from_bytes(b"head"))?;
    let upem = r16(head, 18);
    let cvt_bytes = raw.table(ttf_parser::Tag::from_bytes(b"cvt ")).unwrap_or(&[]);
    let sf = ft_divfix(ppem as i64 * 64, upem as i64);
    let cvt: Vec<F26Dot6> = cvt_bytes
        .chunks_exact(2)
        .map(|w| F26Dot6::from_raw(ft_mulfix(i16::from_be_bytes([w[0], w[1]]) as i64, sf) as i32))
        .collect();
    let mut vm = Vm::new(VmConfig {
        max_stack_depth: r16(maxp, 24) as usize,
        max_storage: r16(maxp, 18) as usize,
        max_twilight_points: r16(maxp, 16) as usize,
        max_function_defs: r16(maxp, 20) as usize,
        cvt,
        max_call_depth: 128,
    });
    vm.ppem = ppem;
    vm.point_size = ppem;
    vm.upem = upem;
    vm.trace_enabled = false;
    let bc = Bytecodes::empty()
        .with_fpgm(raw.table(ttf_parser::Tag::from_bytes(b"fpgm")).unwrap_or(&[]).to_vec())
        .with_prep(raw.table(ttf_parser::Tag::from_bytes(b"prep")).unwrap_or(&[]).to_vec());
    Some((vm, bc))
}

const FONTS: &[(&str, &str)] = &[
    ("Liberation", "tests/corpus/tier1/LiberationSans-Regular.ttf"),
    ("Lato", "tests/corpus/tier3/Lato-Regular.ttf"),
];

// ---------------------------------------------------------------------------
// Benchmark: FPGM + PREP
// ---------------------------------------------------------------------------

fn bench_fpgm_prep(c: &mut Criterion) {
    let mut group = c.benchmark_group("fpgm_prep");
    group.measurement_time(Duration::from_secs(5));
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));

    for &(name, rel_path) in FONTS {
        let path = manifest.join(rel_path);
        if !path.exists() { continue; }
        for &ppem in &[12u16, 24] {
            let (template_vm, bc) = match make_fpgm_prep_vm(&path, ppem) {
                Some(v) => v, None => continue,
            };
            group.bench_function(BenchmarkId::new(name, ppem), |b| {
                b.iter_batched(
                    || (template_vm.clone(), bc.clone()),
                    |(mut vm, bc)| {
                        let _ = vm.run_program(&bc, Program::Fpgm);
                        let _ = vm.run_program(&bc, Program::Prep);
                        vm.snapshot_gs_after_prep();
                        black_box(&vm);
                    },
                    BatchSize::SmallInput,
                );
            });
        }
    }
    group.finish();
}

// ---------------------------------------------------------------------------
// Benchmark: per-glyph hinting
// ---------------------------------------------------------------------------

fn bench_glyph_hint(c: &mut Criterion) {
    let mut group = c.benchmark_group("glyph_hint");
    group.measurement_time(Duration::from_secs(5));
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));

    for &(name, rel_path) in FONTS {
        let path = manifest.join(rel_path);
        for ch in ['A', 'g'] {
            let setup = match load_font_and_glyph(&path, 24, ch) {
                Some(s) => s, None => continue,
            };
            group.bench_function(BenchmarkId::new(format!("{name}/{ch}"), 24), |b| {
                b.iter_batched(
                    || {
                        let mut vm = setup.base_vm.clone();
                        vm.reset_for_glyph();
                        vm.glyph_zone = GlyphZone {
                            points: setup.glyph.points.clone(),
                            contour_ends: setup.glyph.contour_ends.clone(),
                        };
                        let gbc = setup.bc.clone().with_glyph(setup.glyph.instructions.clone());
                        (vm, gbc)
                    },
                    |(mut vm, gbc)| {
                        let _ = vm.run_program(&gbc, Program::Glyph);
                        black_box(&vm.glyph_zone);
                    },
                    BatchSize::SmallInput,
                );
            });
        }
    }
    group.finish();
}

// ---------------------------------------------------------------------------
// Benchmark: rasterization only
// ---------------------------------------------------------------------------

fn bench_rasterize(c: &mut Criterion) {
    let mut group = c.benchmark_group("rasterize");
    group.measurement_time(Duration::from_secs(5));
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));

    for &(name, rel_path) in FONTS {
        let path = manifest.join(rel_path);
        for ch in ['A', 'g'] {
            let setup = match load_font_and_glyph(&path, 24, ch) {
                Some(s) => s, None => continue,
            };
            // Pre-hint to get final points
            let mut vm = setup.base_vm.clone();
            vm.reset_for_glyph();
            vm.glyph_zone = GlyphZone {
                points: setup.glyph.points.clone(),
                contour_ends: setup.glyph.contour_ends.clone(),
            };
            if !setup.glyph.instructions.is_empty() {
                let gbc = setup.bc.clone().with_glyph(setup.glyph.instructions.clone());
                let _ = vm.run_program(&gbc, Program::Glyph);
            }
            let hinted_points = vm.glyph_zone.points.clone();
            let contour_ends = vm.glyph_zone.contour_ends.clone();

            group.bench_function(BenchmarkId::new(format!("{name}/{ch}"), 24), |b| {
                b.iter(|| {
                    black_box(tt_hint::raster::render(&hinted_points, &contour_ends));
                });
            });
        }
    }
    group.finish();
}

// ---------------------------------------------------------------------------
// Benchmark: end-to-end (hint + rasterize)
// ---------------------------------------------------------------------------

fn bench_end_to_end(c: &mut Criterion) {
    let mut group = c.benchmark_group("end_to_end");
    group.measurement_time(Duration::from_secs(5));
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));

    for &(name, rel_path) in FONTS {
        let path = manifest.join(rel_path);
        for ch in ['A', 'g'] {
            let setup = match load_font_and_glyph(&path, 24, ch) {
                Some(s) => s, None => continue,
            };
            group.bench_function(BenchmarkId::new(format!("{name}/{ch}"), 24), |b| {
                b.iter_batched(
                    || {
                        let mut vm = setup.base_vm.clone();
                        vm.reset_for_glyph();
                        vm.glyph_zone = GlyphZone {
                            points: setup.glyph.points.clone(),
                            contour_ends: setup.glyph.contour_ends.clone(),
                        };
                        let gbc = setup.bc.clone().with_glyph(setup.glyph.instructions.clone());
                        (vm, gbc)
                    },
                    |(mut vm, gbc)| {
                        if !gbc.program(Program::Glyph).is_empty() {
                            let _ = vm.run_program(&gbc, Program::Glyph);
                        }
                        let bmp = tt_hint::raster::render(
                            &vm.glyph_zone.points,
                            &vm.glyph_zone.contour_ends,
                        );
                        black_box(bmp);
                    },
                    BatchSize::SmallInput,
                );
            });
        }
    }
    group.finish();
}

// ---------------------------------------------------------------------------
// FreeType comparison via ft-bench (fair: no process-per-glyph overhead)
// ---------------------------------------------------------------------------

fn bench_freetype_summary(c: &mut Criterion) {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let ft_bench_bin = manifest.join("tools/ft-render/ft-bench");
    if !ft_bench_bin.exists() {
        eprintln!("skip freetype_summary: ft-bench not built (run `make -C tools/ft-render`)");
        return;
    }

    eprintln!("\n--- FreeType reference timings (via ft-bench, 10000 iterations) ---");

    for &(name, rel_path) in FONTS {
        let path = manifest.join(rel_path);
        if !path.exists() { continue; }
        let bytes = std::fs::read(&path).unwrap();
        let face = ttf_parser::Face::parse(&bytes, 0).unwrap();

        for ch in ['A', 'g'] {
            let gid = match face.glyph_index(ch) {
                Some(g) => g.0,
                None => continue,
            };
            let output = std::process::Command::new(&ft_bench_bin)
                .arg(&path)
                .arg(gid.to_string())
                .arg("24")
                .arg("10000")
                .output()
                .expect("ft-bench failed");
            let stderr = String::from_utf8_lossy(&output.stderr);
            eprint!("  {name}/{ch}: {}", stderr);
        }
    }
    eprintln!("---\n");

    // Placeholder benchmark so criterion doesn't complain about empty group
    let mut group = c.benchmark_group("freetype_reference");
    group.sample_size(10);
    group.bench_function("placeholder", |b| b.iter(|| black_box(42)));
    group.finish();
}

criterion_group!(
    benches,
    bench_fpgm_prep,
    bench_glyph_hint,
    bench_rasterize,
    bench_end_to_end,
    bench_freetype_summary,
);
criterion_main!(benches);
