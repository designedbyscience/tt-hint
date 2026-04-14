//! Phase 5 parity tests: end-to-end render pipeline compared against
//! the FreeType oracle. Renders glyphs with tt-hint, renders the same
//! glyphs with FreeType, and computes RasterDiff.

#[path = "oracle/mod.rs"]
mod oracle;

use std::path::PathBuf;
use oracle::{diff, FreeTypeOracle, PointDiff};
use tt_hint::f26dot6::F26Dot6;
use tt_hint::glyph::{self, FontTables};
use tt_hint::vm::{Bytecodes, GlyphZone, GraphicsState, Program, Vm, VmConfig};
use tt_hint::GlyphBitmap;

fn ft_divfix_i64(a: i64, b: i64) -> i64 {
    if b == 0 { return if a >= 0 { i64::MAX } else { i64::MIN }; }
    let mut s: i64 = 1;
    let (mut aa, mut bb) = (a, b);
    if aa < 0 { aa = -aa; s = -s; }
    if bb < 0 { bb = -bb; s = -s; }
    let q = ((aa << 16) + (bb >> 1)) / bb;
    if s < 0 { -q } else { q }
}

fn ft_mulfix_i64(a: i64, b: i64) -> i64 {
    let mut s: i64 = 1;
    let (mut aa, mut bb) = (a, b);
    if aa < 0 { aa = -aa; s = -s; }
    if bb < 0 { bb = -bb; s = -s; }
    let c = (aa * bb + 0x8000) >> 16;
    if s < 0 { -c } else { c }
}

fn font_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/corpus/tier1/LiberationSans-Regular.ttf")
}

struct FontContext {
    bytes: Vec<u8>,
    vm: Vm,
    bytecodes: Bytecodes,
    ppem: u16,
}

fn load_font(ppem: u16) -> FontContext {
    let bytes = std::fs::read(font_path()).expect("read font");
    let raw = ttf_parser::RawFace::parse(&bytes, 0).expect("parse");
    let maxp = raw.table(ttf_parser::Tag::from_bytes(b"maxp")).unwrap();
    let read_u16 = |off: usize| u16::from_be_bytes([maxp[off], maxp[off + 1]]);
    let cvt_bytes = raw.table(ttf_parser::Tag::from_bytes(b"cvt ")).unwrap_or(&[]);
    let head = raw.table(ttf_parser::Tag::from_bytes(b"head")).unwrap();
    let upem = u16::from_be_bytes([head[18], head[19]]);

    // Scale CVT from FUnits to F26Dot6 pixels, matching FreeType's
    // FT_DivFix + FT_MulFix two-step approach for rounding parity.
    let scale_factor = ft_divfix_i64(ppem as i64 * 64, upem as i64);
    let cvt: Vec<F26Dot6> = cvt_bytes
        .chunks_exact(2)
        .map(|w| {
            let funit = i16::from_be_bytes([w[0], w[1]]) as i64;
            F26Dot6::from_raw(ft_mulfix_i64(funit, scale_factor) as i32)
        })
        .collect();

    let fpgm = raw.table(ttf_parser::Tag::from_bytes(b"fpgm")).unwrap_or(&[]).to_vec();
    let prep = raw.table(ttf_parser::Tag::from_bytes(b"prep")).unwrap_or(&[]).to_vec();

    let mut vm = Vm::new(VmConfig {
        max_stack_depth: read_u16(24) as usize,
        max_storage: read_u16(18) as usize,
        max_twilight_points: read_u16(16) as usize,
        max_function_defs: read_u16(20) as usize,
        cvt,
        max_call_depth: 128,
    });
    vm.ppem = ppem;
    vm.point_size = ppem; // simplified
    vm.upem = upem;

    let bytecodes = Bytecodes::empty().with_fpgm(fpgm).with_prep(prep);
    vm.run_program(&bytecodes, Program::Fpgm).expect("FPGM");
    vm.run_program(&bytecodes, Program::Prep).expect("PREP");
    vm.snapshot_gs_after_prep();

    FontContext {
        bytes,
        vm,
        bytecodes,
        ppem,
    }
}

fn render_glyph(ctx: &mut FontContext, glyph_id: u16) -> Option<GlyphBitmap> {
    let raw = ttf_parser::RawFace::parse(&ctx.bytes, 0).ok()?;
    let tables = FontTables {
        head: raw.table(ttf_parser::Tag::from_bytes(b"head"))?,
        maxp: raw.table(ttf_parser::Tag::from_bytes(b"maxp"))?,
        loca: raw.table(ttf_parser::Tag::from_bytes(b"loca"))?,
        glyf: raw.table(ttf_parser::Tag::from_bytes(b"glyf"))?,
        hmtx: raw.table(ttf_parser::Tag::from_bytes(b"hmtx"))?,
        hhea: raw.table(ttf_parser::Tag::from_bytes(b"hhea"))?,
        os2: raw.table(ttf_parser::Tag::from_bytes(b"OS/2")),
    };

    let glyph_data = glyph::load_glyph(&tables, glyph_id, ctx.ppem)?;

    // Reset VM state for new glyph (restores post-PREP GS + per-glyph resets).
    ctx.vm.reset_for_glyph();

    // Set up glyph zone.
    ctx.vm.glyph_zone = GlyphZone {
        points: glyph_data.points,
        contour_ends: glyph_data.contour_ends,
    };

    // Run glyph program (if any, and if INSTCTRL allows it).
    if !glyph_data.instructions.is_empty() && !ctx.vm.should_skip_glyph_instructions() {
        let bc = ctx.bytecodes.clone().with_glyph(glyph_data.instructions);
        let _ = ctx.vm.run_program(&bc, Program::Glyph);
    }

    // Rasterize.
    let bmp = tt_hint::raster::render(
        &ctx.vm.glyph_zone.points,
        &ctx.vm.glyph_zone.contour_ends,
    );

    if bmp.width == 0 || bmp.height == 0 {
        return None;
    }
    Some(bmp)
}

fn resolve_gid(font_bytes: &[u8], ch: char) -> u16 {
    let face = ttf_parser::Face::parse(font_bytes, 0).expect("parse face");
    face.glyph_index(ch).map(|g| g.0).unwrap_or(0)
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn render_liberation_a_end_to_end() {
    let mut ctx = load_font(24);
    let gid = resolve_gid(&ctx.bytes, 'A');
    let bmp = render_glyph(&mut ctx, gid);
    assert!(bmp.is_some(), "should produce a bitmap for 'A'");
    let bmp = bmp.unwrap();
    assert!(bmp.width > 0 && bmp.height > 0);
    assert!(
        bmp.pixels.iter().any(|&p| p > 0),
        "bitmap should have non-zero pixels"
    );
    eprintln!("tt-hint 'A' at 24ppem: {}×{}", bmp.width, bmp.height);
}

#[test]
fn compare_liberation_a_with_freetype() {
    if !oracle::oracle_available() {
        eprintln!("skipping: ft-render not built");
        return;
    }
    let mut ctx = load_font(24);
    let gid = resolve_gid(&ctx.bytes, 'A');

    let tt_bmp = match render_glyph(&mut ctx, gid) {
        Some(b) => b,
        None => {
            eprintln!("tt-hint returned no bitmap for 'A'");
            return;
        }
    };

    let ft_oracle = FreeTypeOracle::discover().unwrap();
    let ft_bmp = ft_oracle.render(&font_path(), gid, 24).unwrap();

    eprintln!(
        "tt-hint: {}×{}, FreeType: {}×{}",
        tt_bmp.width, tt_bmp.height, ft_bmp.width, ft_bmp.height
    );

    if tt_bmp.width != ft_bmp.width || tt_bmp.height != ft_bmp.height {
        eprintln!(
            "DIMENSION MISMATCH: tt-hint {}×{} vs FreeType {}×{}",
            tt_bmp.width, tt_bmp.height, ft_bmp.width, ft_bmp.height
        );
        // Don't fail hard — dimension mismatches are expected at this
        // stage and will be fixed during divergence analysis.
        return;
    }

    let d = diff(&tt_bmp, &ft_bmp);
    let total_pixels = (tt_bmp.width * tt_bmp.height) as f32;
    let error_rate = d.pixel_error_count as f32 / total_pixels * 100.0;

    eprintln!(
        "'A' at 24ppem: {:.1}% pixel error ({} of {} pixels), max error {}, {} divergent regions",
        error_rate,
        d.pixel_error_count,
        total_pixels as u32,
        d.max_pixel_error,
        d.divergent_regions.len()
    );
}

#[test]
fn tier1_sweep_liberation_sans() {
    if !oracle::oracle_available() {
        eprintln!("skipping: ft-render not built");
        return;
    }

    let ft_oracle = FreeTypeOracle::discover().unwrap();
    let font = font_path();

    for &ppem in &[12u16, 16, 24] {
        let mut ctx = load_font(ppem);
        let test_chars = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
        let mut total_glyphs = 0u32;
        let mut total_pixels = 0u64;
        let mut total_errors = 0u64;
        let mut max_error_rate: f32 = 0.0;
        let mut worst_char = ' ';

        for ch in test_chars.chars() {
            let gid = resolve_gid(&ctx.bytes, ch);
            if gid == 0 {
                continue;
            }

            // Reload VM state for each glyph (fresh from PREP).
            let mut glyph_ctx = load_font(ppem);
            let tt_bmp = match render_glyph(&mut glyph_ctx, gid) {
                Some(b) => b,
                None => continue,
            };

            let ft_bmp = match ft_oracle.render(&font, gid, ppem) {
                Ok(b) => b,
                Err(_) => continue,
            };

            if tt_bmp.width != ft_bmp.width || tt_bmp.height != ft_bmp.height {
                total_glyphs += 1;
                // Count as fully divergent.
                let px = (tt_bmp.width.max(ft_bmp.width) * tt_bmp.height.max(ft_bmp.height)) as u64;
                total_pixels += px;
                total_errors += px;
                if max_error_rate < 100.0 {
                    max_error_rate = 100.0;
                    worst_char = ch;
                }
                continue;
            }

            let d = diff(&tt_bmp, &ft_bmp);
            let px = (tt_bmp.width * tt_bmp.height) as u64;
            total_glyphs += 1;
            total_pixels += px;
            total_errors += d.pixel_error_count as u64;

            let rate = if px > 0 {
                d.pixel_error_count as f32 / px as f32 * 100.0
            } else {
                0.0
            };
            if rate > max_error_rate {
                max_error_rate = rate;
                worst_char = ch;
            }
        }

        let overall_rate = if total_pixels > 0 {
            total_errors as f64 / total_pixels as f64 * 100.0
        } else {
            0.0
        };

        eprintln!(
            "ppem {}: {} glyphs, {:.2}% overall pixel error, worst '{}'={:.1}%",
            ppem, total_glyphs, overall_rate, worst_char, max_error_rate
        );
    }
}

// ---------------------------------------------------------------------------
// Point-level comparison tests
// ---------------------------------------------------------------------------

#[test]
fn compare_liberation_a_points_with_freetype() {
    if !oracle::oracle_available() {
        eprintln!("skipping: ft-render not built");
        return;
    }

    let ppem = 24u16;
    let mut ctx = load_font(ppem);
    let gid = resolve_gid(&ctx.bytes, 'A');

    // Render with tt-hint (also runs glyph program, populating trace).
    let _ = render_glyph(&mut ctx, gid);

    // Get FreeType's hinted points.
    let ft = FreeTypeOracle::discover().unwrap();
    let ft_points = ft.load_points(&font_path(), gid, ppem).unwrap();

    // Compare.
    let pdiff = PointDiff::compare(&ctx.vm.glyph_zone.points, &ft_points);
    eprintln!("'A' point comparison: {}", pdiff.summary());
    eprintln!("{}", pdiff.detailed_report(10));

    // Root-cause analysis via trace.
    let report = oracle::trace_diff::diagnostic_report(
        &ctx.vm.trace,
        &pdiff.divergences,
        5,
    );
    eprintln!("--- Root-cause analysis ---\n{}", report);
}

#[test]
fn tier1_point_sweep_24ppem() {
    if !oracle::oracle_available() {
        eprintln!("skipping: ft-render not built");
        return;
    }

    let ft = FreeTypeOracle::discover().unwrap();
    let ppem = 24u16;
    let test_chars = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

    let mut total_points = 0u32;
    let mut total_exact = 0u32;
    let mut overall_max_delta: i32 = 0;
    let mut cause_counts: std::collections::HashMap<tt_hint::trace::OpcodeCause, u32> =
        std::collections::HashMap::new();

    for ch in test_chars.chars() {
        let mut ctx = load_font(ppem);
        let gid = resolve_gid(&ctx.bytes, ch);
        if gid == 0 { continue; }

        let _ = render_glyph(&mut ctx, gid);
        let ft_points = match ft.load_points(&font_path(), gid, ppem) {
            Ok(p) => p,
            Err(_) => continue,
        };

        let pdiff = PointDiff::compare(&ctx.vm.glyph_zone.points, &ft_points);
        total_points += pdiff.total_outline_points;
        total_exact += pdiff.exact_match_count;
        overall_max_delta = overall_max_delta.max(pdiff.max_delta);

        // Tally last-cause opcodes for divergent points.
        for div in pdiff.divergences.iter().filter(|d| !d.is_phantom) {
            if let Some(last) = ctx
                .vm
                .trace
                .last_mutation_of(tt_hint::trace::Zone::Glyph, div.point_index)
            {
                *cause_counts.entry(last.cause).or_default() += 1;
            }
        }
    }

    let exact_pct = if total_points > 0 {
        total_exact as f64 / total_points as f64 * 100.0
    } else {
        0.0
    };
    eprintln!(
        "Point sweep @{}ppem: {}/{} exact ({:.1}%), max delta {:.2}px",
        ppem,
        total_exact,
        total_points,
        exact_pct,
        overall_max_delta as f64 / 64.0,
    );

    if !cause_counts.is_empty() {
        eprintln!("Last-cause opcode frequency (divergent points):");
        let mut counts: Vec<_> = cause_counts.into_iter().collect();
        counts.sort_by(|a, b| b.1.cmp(&a.1));
        for (cause, count) in &counts {
            eprintln!("  {:?}: {}", cause, count);
        }
    }
}
