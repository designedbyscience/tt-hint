//! Phase 6: adversarial parity tests against Tier 4 fonts (Verdana,
//! Georgia, Tahoma) from the system font library. These fonts have
//! aggressive, complex hinting programs designed for Microsoft's
//! rasterizer and stress every opcode path.
//!
//! The tests verify the VM doesn't crash/panic on these fonts and report
//! parity metrics against FreeType.

#[path = "oracle/mod.rs"]
mod oracle;

use std::path::{Path, PathBuf};
use oracle::{diff, FreeTypeOracle};
use tt_hint::f26dot6::F26Dot6;
use tt_hint::glyph::{self, FontTables};
use tt_hint::vm::{Bytecodes, GlyphZone, Program, Vm, VmConfig, VmError};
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

fn tier4_font(name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(format!("/System/Library/Fonts/Supplemental/{}", name));
    if path.exists() {
        Some(path)
    } else {
        None
    }
}

struct FontCtx {
    bytes: Vec<u8>,
    vm: Vm,
    bytecodes: Bytecodes,
    ppem: u16,
    fpgm_ok: bool,
    prep_ok: bool,
}

fn load_adversarial_font(path: &Path, ppem: u16) -> FontCtx {
    let bytes = std::fs::read(path).expect("read font");
    let raw = ttf_parser::RawFace::parse(&bytes, 0).expect("parse");
    let maxp = raw.table(ttf_parser::Tag::from_bytes(b"maxp")).unwrap();
    let head = raw.table(ttf_parser::Tag::from_bytes(b"head")).unwrap();
    let read_u16_be = |d: &[u8], off: usize| u16::from_be_bytes([d[off], d[off + 1]]);
    let upem = read_u16_be(head, 18);

    let cvt_bytes = raw.table(ttf_parser::Tag::from_bytes(b"cvt ")).unwrap_or(&[]);
    let scale_factor = ft_divfix_i64(ppem as i64 * 64, upem as i64);
    let cvt: Vec<F26Dot6> = cvt_bytes
        .chunks_exact(2)
        .map(|w| {
            let fu = i16::from_be_bytes([w[0], w[1]]) as i64;
            F26Dot6::from_raw(ft_mulfix_i64(fu, scale_factor) as i32)
        })
        .collect();

    let fpgm = raw.table(ttf_parser::Tag::from_bytes(b"fpgm")).unwrap_or(&[]).to_vec();
    let prep = raw.table(ttf_parser::Tag::from_bytes(b"prep")).unwrap_or(&[]).to_vec();

    let mut vm = Vm::new(VmConfig {
        max_stack_depth: read_u16_be(maxp, 24) as usize,
        max_storage: read_u16_be(maxp, 18) as usize,
        max_twilight_points: read_u16_be(maxp, 16) as usize,
        max_function_defs: read_u16_be(maxp, 20) as usize,
        cvt,
        max_call_depth: 128,
    });
    vm.ppem = ppem;
    vm.point_size = ppem;
    vm.upem = upem;

    let bytecodes = Bytecodes::empty().with_fpgm(fpgm).with_prep(prep);

    let fpgm_ok = vm.run_program(&bytecodes, Program::Fpgm).is_ok();
    let prep_result = vm.run_program(&bytecodes, Program::Prep);
    let prep_ok = prep_result.is_ok();
    if let Err(ref e) = prep_result {
        eprintln!("  PREP error: {}", e);
    }
    vm.snapshot_gs_after_prep();

    FontCtx { bytes, vm, bytecodes, ppem, fpgm_ok, prep_ok }
}

fn render_glyph_adversarial(ctx: &mut FontCtx, glyph_id: u16) -> Option<GlyphBitmap> {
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
    ctx.vm.reset_for_glyph();
    ctx.vm.glyph_zone = GlyphZone {
        points: glyph_data.points,
        contour_ends: glyph_data.contour_ends,
    };

    if !glyph_data.instructions.is_empty() && !ctx.vm.should_skip_glyph_instructions() {
        let bc = ctx.bytecodes.clone().with_glyph(glyph_data.instructions);
        let _ = ctx.vm.run_program(&bc, Program::Glyph);
    }

    let bmp = tt_hint::raster::render(
        &ctx.vm.glyph_zone.points,
        &ctx.vm.glyph_zone.contour_ends,
    );
    if bmp.width == 0 || bmp.height == 0 { return None; }
    Some(bmp)
}

fn resolve_gid(bytes: &[u8], ch: char) -> u16 {
    ttf_parser::Face::parse(bytes, 0)
        .ok()
        .and_then(|f| f.glyph_index(ch))
        .map(|g| g.0)
        .unwrap_or(0)
}

fn sweep_font(name: &str, path: &Path) {
    let ft = match FreeTypeOracle::discover() {
        Ok(f) => f,
        Err(_) => {
            eprintln!("  skipping comparison (ft-render not built)");
            return;
        }
    };

    for &ppem in &[12u16, 24] {
        let mut ctx = load_adversarial_font(path, ppem);
        eprintln!(
            "  {} @{}ppem: FPGM={}, PREP={}, {} functions",
            name, ppem,
            if ctx.fpgm_ok { "OK" } else { "FAIL" },
            if ctx.prep_ok { "OK" } else { "FAIL" },
            ctx.vm.functions.len()
        );

        let test_chars = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
        let mut tested = 0u32;
        let mut dim_match = 0u32;
        let mut total_px = 0u64;
        let mut total_err = 0u64;

        for ch in test_chars.chars() {
            let gid = resolve_gid(&ctx.bytes, ch);
            if gid == 0 { continue; }

            // Fresh VM per glyph to avoid state contamination.
            let mut gctx = load_adversarial_font(path, ppem);
            let tt_bmp = match render_glyph_adversarial(&mut gctx, gid) {
                Some(b) => b,
                None => continue,
            };
            let ft_bmp = match ft.render(path, gid, ppem) {
                Ok(b) => b,
                Err(_) => continue,
            };

            tested += 1;
            if tt_bmp.width == ft_bmp.width && tt_bmp.height == ft_bmp.height {
                dim_match += 1;
                let d = diff(&tt_bmp, &ft_bmp);
                let px = (tt_bmp.width * tt_bmp.height) as u64;
                total_px += px;
                total_err += d.pixel_error_count as u64;
            } else {
                let px = (tt_bmp.width.max(ft_bmp.width) * tt_bmp.height.max(ft_bmp.height)) as u64;
                total_px += px;
                total_err += px;
            }
        }

        let rate = if total_px > 0 {
            total_err as f64 / total_px as f64 * 100.0
        } else {
            0.0
        };
        eprintln!(
            "    {} tested, {} dim-match, {:.1}% pixel error",
            tested, dim_match, rate
        );
    }
}

// ---------------------------------------------------------------------------
// Tests: one per adversarial font
// ---------------------------------------------------------------------------

#[test]
fn verdana_does_not_crash() {
    let Some(path) = tier4_font("Verdana.ttf") else {
        eprintln!("skipping: Verdana.ttf not available");
        return;
    };
    eprintln!("--- Verdana ---");
    // Must not panic on FPGM + PREP.
    let ctx = load_adversarial_font(&path, 24);
    assert!(ctx.fpgm_ok, "Verdana FPGM must succeed");
    // PREP may fail on unimplemented opcodes — that's OK for Phase 6.
    sweep_font("Verdana", &path);
}

#[test]
fn georgia_does_not_crash() {
    let Some(path) = tier4_font("Georgia.ttf") else {
        eprintln!("skipping: Georgia.ttf not available");
        return;
    };
    eprintln!("--- Georgia ---");
    let ctx = load_adversarial_font(&path, 24);
    assert!(ctx.fpgm_ok, "Georgia FPGM must succeed");
    sweep_font("Georgia", &path);
}

#[test]
fn tahoma_does_not_crash() {
    let Some(path) = tier4_font("Tahoma.ttf") else {
        eprintln!("skipping: Tahoma.ttf not available");
        return;
    };
    eprintln!("--- Tahoma ---");
    let ctx = load_adversarial_font(&path, 24);
    assert!(ctx.fpgm_ok, "Tahoma FPGM must succeed");
    sweep_font("Tahoma", &path);
}
