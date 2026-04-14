//! Comprehensive corpus sweep: test every font in tier1/tier3/tier4/system
//! at 12 and 24 ppem, report parity stats.

#[path = "oracle/mod.rs"]
mod oracle;

use std::path::{Path, PathBuf};
use oracle::{diff, FreeTypeOracle, PointDiff};
use tt_hint::f26dot6::F26Dot6;
use tt_hint::glyph::{self, FontTables};
use tt_hint::vm::{Bytecodes, GlyphZone, Program, Vm, VmConfig};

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

struct FontResult {
    name: String,
    ppem: u16,
    fpgm_ok: bool,
    prep_ok: bool,
    tested: u32,
    dim_match: u32,
    pixel_error_pct: f64,
    point_exact: u32,
    point_total: u32,
    max_point_delta: f64,
}

fn sweep_font(path: &Path, name: &str, ppem: u16, ft: &FreeTypeOracle) -> Option<FontResult> {
    let bytes = std::fs::read(path).ok()?;
    let raw = ttf_parser::RawFace::parse(&bytes, 0).ok()?;
    let maxp = raw.table(ttf_parser::Tag::from_bytes(b"maxp"))?;
    let head = raw.table(ttf_parser::Tag::from_bytes(b"head"))?;
    let r16 = |d: &[u8], o: usize| u16::from_be_bytes([d[o], d[o + 1]]);
    let upem = r16(head, 18);
    let cvt_bytes = raw.table(ttf_parser::Tag::from_bytes(b"cvt ")).unwrap_or(&[]);
    let sf = ft_divfix(ppem as i64 * 64, upem as i64);
    let cvt: Vec<F26Dot6> = cvt_bytes.chunks_exact(2).map(|w| {
        F26Dot6::from_raw(ft_mulfix(i16::from_be_bytes([w[0], w[1]]) as i64, sf) as i32)
    }).collect();
    let fpgm = raw.table(ttf_parser::Tag::from_bytes(b"fpgm")).unwrap_or(&[]).to_vec();
    let prep = raw.table(ttf_parser::Tag::from_bytes(b"prep")).unwrap_or(&[]).to_vec();

    let mut vm = Vm::new(VmConfig {
        max_stack_depth: r16(maxp, 24) as usize,
        max_storage: r16(maxp, 18) as usize,
        max_twilight_points: r16(maxp, 16) as usize,
        max_function_defs: r16(maxp, 20) as usize,
        cvt, max_call_depth: 128,
    });
    vm.ppem = ppem; vm.point_size = ppem; vm.upem = upem;
    let bc = Bytecodes::empty().with_fpgm(fpgm).with_prep(prep);
    let fpgm_ok = vm.run_program(&bc, Program::Fpgm).is_ok();
    let prep_ok = vm.run_program(&bc, Program::Prep).is_ok();
    vm.snapshot_gs_after_prep();

    if !fpgm_ok { return Some(FontResult {
        name: name.into(), ppem, fpgm_ok, prep_ok, tested: 0, dim_match: 0,
        pixel_error_pct: 100.0, point_exact: 0, point_total: 0, max_point_delta: 0.0,
    }); }

    let chars = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
    let mut tested = 0u32;
    let mut dim_match = 0u32;
    let mut total_px = 0u64;
    let mut total_err = 0u64;
    let mut pt_exact = 0u32;
    let mut pt_total = 0u32;
    let mut max_delta: f64 = 0.0;

    let face = ttf_parser::Face::parse(&bytes, 0).ok()?;

    for ch in chars.chars() {
        let gid = face.glyph_index(ch).map(|g| g.0).unwrap_or(0);
        if gid == 0 { continue; }

        // Fresh VM per glyph
        let mut vm2 = Vm::new(VmConfig {
            max_stack_depth: r16(maxp, 24) as usize,
            max_storage: r16(maxp, 18) as usize,
            max_twilight_points: r16(maxp, 16) as usize,
            max_function_defs: r16(maxp, 20) as usize,
            cvt: cvt_bytes.chunks_exact(2).map(|w| {
                F26Dot6::from_raw(ft_mulfix(i16::from_be_bytes([w[0], w[1]]) as i64, sf) as i32)
            }).collect(),
            max_call_depth: 128,
        });
        vm2.ppem = ppem; vm2.point_size = ppem; vm2.upem = upem;
        let bc2 = Bytecodes::empty()
            .with_fpgm(raw.table(ttf_parser::Tag::from_bytes(b"fpgm")).unwrap_or(&[]).to_vec())
            .with_prep(raw.table(ttf_parser::Tag::from_bytes(b"prep")).unwrap_or(&[]).to_vec());
        let _ = vm2.run_program(&bc2, Program::Fpgm);
        let _ = vm2.run_program(&bc2, Program::Prep);
        vm2.snapshot_gs_after_prep();

        let raw2 = ttf_parser::RawFace::parse(&bytes, 0).ok()?;
        let tables = FontTables {
            head: raw2.table(ttf_parser::Tag::from_bytes(b"head"))?,
            maxp: raw2.table(ttf_parser::Tag::from_bytes(b"maxp"))?,
            loca: raw2.table(ttf_parser::Tag::from_bytes(b"loca"))?,
            glyf: raw2.table(ttf_parser::Tag::from_bytes(b"glyf"))?,
            hmtx: raw2.table(ttf_parser::Tag::from_bytes(b"hmtx"))?,
            hhea: raw2.table(ttf_parser::Tag::from_bytes(b"hhea"))?,
            os2: raw2.table(ttf_parser::Tag::from_bytes(b"OS/2")),
        };
        let gd = match glyph::load_glyph(&tables, gid, ppem) {
            Some(g) => g, None => continue,
        };
        vm2.reset_for_glyph();
        vm2.glyph_zone = GlyphZone { points: gd.points, contour_ends: gd.contour_ends };
        if !gd.instructions.is_empty() && !vm2.should_skip_glyph_instructions() {
            let gbc = bc2.clone().with_glyph(gd.instructions);
            let _ = vm2.run_program(&gbc, Program::Glyph);
        }

        let tt_bmp = tt_hint::raster::render(&vm2.glyph_zone.points, &vm2.glyph_zone.contour_ends);
        let ft_bmp = match ft.render(path, gid, ppem) { Ok(b) => b, Err(_) => continue };

        tested += 1;
        if tt_bmp.width == ft_bmp.width && tt_bmp.height == ft_bmp.height {
            dim_match += 1;
            let d = diff(&tt_bmp, &ft_bmp);
            total_px += (tt_bmp.width * tt_bmp.height) as u64;
            total_err += d.pixel_error_count as u64;
        } else {
            let px = (tt_bmp.width.max(ft_bmp.width) * tt_bmp.height.max(ft_bmp.height)) as u64;
            total_px += px;
            total_err += px;
        }

        // Point comparison
        if let Ok(ft_pts) = ft.load_points(path, gid, ppem) {
            let pdiff = PointDiff::compare(&vm2.glyph_zone.points, &ft_pts);
            pt_exact += pdiff.exact_match_count;
            pt_total += pdiff.total_outline_points;
            max_delta = max_delta.max(pdiff.max_delta as f64 / 64.0);
        }
    }

    let pct = if total_px > 0 { total_err as f64 / total_px as f64 * 100.0 } else { 0.0 };
    Some(FontResult {
        name: name.into(), ppem, fpgm_ok, prep_ok, tested, dim_match,
        pixel_error_pct: pct, point_exact: pt_exact, point_total: pt_total,
        max_point_delta: max_delta,
    })
}

#[test]
fn full_corpus_sweep() {
    let ft = match FreeTypeOracle::discover() {
        Ok(f) => f, Err(_) => { eprintln!("skip: ft-render not built"); return; }
    };

    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));

    // Collect all fonts
    let mut fonts: Vec<(String, PathBuf)> = Vec::new();

    // Tier 1
    for entry in std::fs::read_dir(manifest.join("tests/corpus/tier1")).into_iter().flatten() {
        if let Ok(e) = entry {
            let p = e.path();
            if p.extension().map_or(false, |e| e == "ttf") {
                fonts.push((format!("T1/{}", p.file_stem().unwrap().to_string_lossy()), p));
            }
        }
    }

    // Tier 3
    for entry in std::fs::read_dir(manifest.join("tests/corpus/tier3")).into_iter().flatten() {
        if let Ok(e) = entry {
            let p = e.path();
            if p.extension().map_or(false, |e| e == "ttf") {
                fonts.push((format!("T3/{}", p.file_stem().unwrap().to_string_lossy()), p));
            }
        }
    }

    // System fonts (tier 4)
    for name in ["Arial.ttf", "Comic Sans MS.ttf", "Courier New.ttf",
                  "Impact.ttf", "Trebuchet MS.ttf", "Times New Roman.ttf",
                  "Verdana.ttf", "Georgia.ttf", "Tahoma.ttf"] {
        let p = PathBuf::from(format!("/System/Library/Fonts/Supplemental/{}", name));
        if p.exists() {
            fonts.push((format!("SYS/{}", name.replace(".ttf", "")), p));
        }
    }

    fonts.sort_by(|a, b| a.0.cmp(&b.0));

    eprintln!("{:<35} {:>4} {:>5} {:>5} {:>7} {:>8} {:>6} {:>6}",
        "Font", "ppem", "FPGM", "PREP", "bitmap%", "pt_exact", "pt_tot", "maxΔ");
    eprintln!("{}", "-".repeat(90));

    let mut total_fonts = 0u32;
    let mut total_ok = 0u32;
    let mut total_dim_match = 0u32;
    let mut total_tested = 0u32;

    for (name, path) in &fonts {
        for &ppem in &[12u16, 24] {
            if let Some(r) = sweep_font(path, name, ppem, &ft) {
                total_fonts += 1;
                if r.fpgm_ok && r.prep_ok { total_ok += 1; }
                total_dim_match += r.dim_match;
                total_tested += r.tested;

                let pt_pct = if r.point_total > 0 {
                    format!("{:5.1}%", r.point_exact as f64 / r.point_total as f64 * 100.0)
                } else { "  n/a".into() };

                eprintln!("{:<35} {:>4} {:>5} {:>5} {:>6.1}% {:>8} {:>6} {:>5.2}",
                    r.name, r.ppem,
                    if r.fpgm_ok { "OK" } else { "FAIL" },
                    if r.prep_ok { "OK" } else { "FAIL" },
                    r.pixel_error_pct,
                    pt_pct, r.point_total,
                    r.max_point_delta);
            }
        }
    }

    eprintln!("{}", "-".repeat(90));
    eprintln!("Total: {} font×ppem combos, {} FPGM+PREP OK, {}/{} dim-match",
        total_fonts, total_ok, total_dim_match, total_tested);
}
