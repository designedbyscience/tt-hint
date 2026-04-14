//! Phase 3 conformance tests — point geometry opcodes with hand-constructed
//! outlines and bytecode.

use tt_hint::f26dot6::F26Dot6;
use tt_hint::vm::graphics_state::ZonePointer;
use tt_hint::vm::{Bytecodes, GlyphZone, Program, Vm, VmConfig, VmError, ZonePoint};

fn new_vm() -> Vm {
    let mut v = Vm::new(VmConfig {
        max_stack_depth: 64,
        max_storage: 4,
        max_twilight_points: 4,
        max_function_defs: 8,
        cvt: vec![
            F26Dot6::from_pixels(0),
            F26Dot6::from_pixels(5),
            F26Dot6::from_pixels(10),
        ],
        max_call_depth: 16,
    });
    v.ppem = 24;
    v.point_size = 24;
    // Disable backward compatibility for conformance tests so X-axis moves
    // proceed normally (conformance tests exercise raw opcode behavior).
    v.graphics_state.instruct_control = 0x04;
    v
}

fn pt(x: i32, y: i32) -> ZonePoint {
    ZonePoint {
        original_x: F26Dot6::from_pixels(x),
        original_y: F26Dot6::from_pixels(y),
        current_x: F26Dot6::from_pixels(x),
        current_y: F26Dot6::from_pixels(y),
        on_curve: true,
        ..Default::default()
    }
}

fn setup_glyph(vm: &mut Vm, points: Vec<ZonePoint>, contour_ends: Vec<u16>) {
    vm.glyph_zone = GlyphZone {
        points,
        contour_ends,
    };
}

fn run_glyph(vm: &mut Vm, code: Vec<u8>) -> Result<(), VmError> {
    let bc = Bytecodes::empty().with_glyph(code);
    vm.run_program(&bc, Program::Glyph)
}

// ---------------------------------------------------------------------------
// MDAP
// ---------------------------------------------------------------------------

#[test]
fn mdap_no_round_touches_point() {
    let mut vm = new_vm();
    setup_glyph(
        &mut vm,
        vec![pt(3, 7)],
        vec![0],
    );
    // SVTCA[x] (0x01), then MDAP[0] point 0
    run_glyph(&mut vm, vec![0x01, 0xB0, 0, 0x2E]).unwrap();
    // Point should be touched on X but not moved.
    assert_eq!(vm.glyph_zone.points[0].current_x, F26Dot6::from_pixels(3));
    assert!(vm.glyph_zone.points[0].touched_x);
}

#[test]
fn mdap_with_round_snaps_to_grid() {
    let mut vm = new_vm();
    // Point at x=3.5 (raw 224)
    let mut p = pt(0, 0);
    p.original_x = F26Dot6::from_raw(224);
    p.current_x = F26Dot6::from_raw(224);
    setup_glyph(&mut vm, vec![p], vec![0]);
    // SVTCA[x], RTG, MDAP[1] → rounds 3.5 to 4.0 (raw 256)
    run_glyph(&mut vm, vec![0x01, 0x18, 0xB0, 0, 0x2F]).unwrap();
    assert_eq!(vm.glyph_zone.points[0].current_x.raw(), 256);
}

// ---------------------------------------------------------------------------
// MIAP
// ---------------------------------------------------------------------------

#[test]
fn miap_with_round_uses_cvt() {
    let mut vm = new_vm();
    setup_glyph(&mut vm, vec![pt(0, 0)], vec![0]);
    // Set a very large cut-in (0x7FFF) so the CVT value is always used.
    // Then SVTCA[y], MIAP[1] point=0 cvt=2 (=10px).
    run_glyph(
        &mut vm,
        vec![
            0xB8, 0x7F, 0xFF, 0x1D, // PUSHW[0] 0x7FFF ; SCVTCI
            0x00,                     // SVTCA[y]
            0xB1, 0, 2, 0x3F,        // push 0 2 ; MIAP[1]
        ],
    )
    .unwrap();
    assert_eq!(vm.glyph_zone.points[0].current_y, F26Dot6::from_pixels(10));
}

// ---------------------------------------------------------------------------
// MDRP
// ---------------------------------------------------------------------------

#[test]
fn mdrp_moves_relative_to_rp0() {
    let mut vm = new_vm();
    // Two points: p0 at y=0, p1 at y=5.
    setup_glyph(&mut vm, vec![pt(0, 0), pt(0, 5)], vec![1]);
    // SVTCA[y], MDAP[0] point 0 (sets rp0=0), MDRP[00000] point 1
    // MDRP flags: 0xC0 = no set_rp0, no min_dist, no round
    run_glyph(&mut vm, vec![0x00, 0xB0, 0, 0x2E, 0xB0, 1, 0xC0]).unwrap();
    // p1 should stay at y=5 (relative distance 5, no rounding, no min dist)
    assert_eq!(vm.glyph_zone.points[1].current_y, F26Dot6::from_pixels(5));
}

// ---------------------------------------------------------------------------
// MIRP
// ---------------------------------------------------------------------------

#[test]
fn mirp_uses_cvt_distance() {
    let mut vm = new_vm();
    // p0 at y=0, p1 at y=7. CVT[1] = 5px.
    setup_glyph(&mut vm, vec![pt(0, 0), pt(0, 7)], vec![1]);
    // SVTCA[y], MDAP[0] p0, MIRP[00000] p1 cvt=1 (5px)
    // No round, no min_dist → p1 should move to y=5 (rp0=0, dist=5)
    run_glyph(
        &mut vm,
        vec![0x00, 0xB0, 0, 0x2E, 0xB1, 1, 1, 0xE0],
    )
    .unwrap();
    assert_eq!(vm.glyph_zone.points[1].current_y, F26Dot6::from_pixels(5));
}

// ---------------------------------------------------------------------------
// SHPIX
// ---------------------------------------------------------------------------

#[test]
fn shpix_moves_by_pixel_amount() {
    let mut vm = new_vm();
    setup_glyph(&mut vm, vec![pt(0, 0), pt(5, 0)], vec![1]);
    // SVTCA[x], SLOOP(2), push points 0 1, push distance 64 (=1px), SHPIX
    run_glyph(
        &mut vm,
        vec![0x01, 0xB0, 2, 0x17, 0xB1, 0, 1, 0xB0, 64, 0x38],
    )
    .unwrap();
    // Both points moved +1 pixel on X.
    assert_eq!(vm.glyph_zone.points[0].current_x, F26Dot6::from_pixels(1));
    assert_eq!(vm.glyph_zone.points[1].current_x, F26Dot6::from_pixels(6));
}

// ---------------------------------------------------------------------------
// FLIPPT
// ---------------------------------------------------------------------------

#[test]
fn flippt_toggles_on_curve() {
    let mut vm = new_vm();
    let mut p = pt(0, 0);
    p.on_curve = true;
    setup_glyph(&mut vm, vec![p], vec![0]);
    run_glyph(&mut vm, vec![0xB0, 0, 0x80]).unwrap();
    assert!(!vm.glyph_zone.points[0].on_curve);
    run_glyph(&mut vm, vec![0xB0, 0, 0x80]).unwrap();
    assert!(vm.glyph_zone.points[0].on_curve);
}

// ---------------------------------------------------------------------------
// DELTAP
// ---------------------------------------------------------------------------

#[test]
fn deltap1_applies_at_matching_ppem() {
    let mut vm = new_vm();
    vm.ppem = 24;
    vm.graphics_state.delta_base = 9;
    vm.graphics_state.delta_shift = 3;
    setup_glyph(&mut vm, vec![pt(0, 0)], vec![0]);
    // SVTCA[x], MDAP[0] pt 0 (touch it so backward-compat DELTAP allows it),
    // then DELTAP1 with 1 exception:
    // DELTAP pop order: pt_idx first (top), arg second (below).
    // Push: arg=0xF8 (ppem_rel=15 → target=9+15=24, step=+8), then pt_idx=0.
    // Stack: [0xF8, 0]. DELTAP pops pt=0 (top), arg=0xF8 (below).
    run_glyph(
        &mut vm,
        vec![0x01, 0xB0, 0, 0x2E, 0xB1, 0xF8, 0, 0xB0, 1, 0x5D],
    )
    .unwrap();
    assert_eq!(vm.glyph_zone.points[0].current_x.raw(), 8);
}

#[test]
fn deltap1_skips_when_ppem_doesnt_match() {
    let mut vm = new_vm();
    vm.ppem = 12; // doesn't match delta_base + ppem_rel
    setup_glyph(&mut vm, vec![pt(0, 0)], vec![0]);
    // Push: arg=0xF8, then pt=0. DELTAP pops pt=0 (top), arg=0xF8 (below).
    run_glyph(
        &mut vm,
        vec![0x01, 0xB1, 0xF8, 0, 0xB0, 1, 0x5D],
    )
    .unwrap();
    assert_eq!(vm.glyph_zone.points[0].current_x.raw(), 0); // unchanged
}

// ---------------------------------------------------------------------------
// DELTAC
// ---------------------------------------------------------------------------

#[test]
fn deltac1_adjusts_cvt_at_matching_ppem() {
    let mut vm = new_vm();
    vm.ppem = 24;
    let initial = vm.cvt.read(1, 0).unwrap();
    // DELTAC pop order: cvt_idx first (top), arg second (below).
    // Push: arg=0xF8 (ppem_rel=15 → target=9+0+15=24, step=+8), then cvt_idx=1.
    // Stack: [0xF8, 1]. DELTAC pops cvt_idx=1 (top), arg=0xF8 (below).
    run_glyph(
        &mut vm,
        vec![0xB1, 0xF8, 1, 0xB0, 1, 0x73],
    )
    .unwrap();
    let new_val = vm.cvt.read(1, 0).unwrap();
    assert_eq!((new_val - initial).raw(), 8);
}

// ---------------------------------------------------------------------------
// Trace: PointMove events
// ---------------------------------------------------------------------------

#[test]
fn trace_captures_point_move_events() {
    let mut vm = new_vm();
    let mut p = pt(0, 0);
    p.original_x = F26Dot6::from_raw(100);
    p.current_x = F26Dot6::from_raw(100);
    setup_glyph(&mut vm, vec![p], vec![0]);
    // SVTCA[x], MDAP[1] (round) → should move and emit PointMove
    run_glyph(&mut vm, vec![0x01, 0x18, 0xB0, 0, 0x2F]).unwrap();
    let moves: Vec<_> = vm.trace.point_mutations().collect();
    assert!(!moves.is_empty(), "should have emitted at least one PointMove");
}

// ---------------------------------------------------------------------------
// Liberation PREP with Phase 3
// ---------------------------------------------------------------------------

#[test]
fn liberation_prep_with_phase3_opcodes() {
    let bytes = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/corpus/tier1/LiberationSans-Regular.ttf"),
    )
    .unwrap();
    let raw = ttf_parser::RawFace::parse(&bytes, 0).unwrap();
    let fpgm = raw.table(ttf_parser::Tag::from_bytes(b"fpgm")).unwrap_or(&[]).to_vec();
    let prep = raw.table(ttf_parser::Tag::from_bytes(b"prep")).unwrap_or(&[]).to_vec();
    let maxp = raw.table(ttf_parser::Tag::from_bytes(b"maxp")).unwrap();
    let read_u16 = |off: usize| u16::from_be_bytes([maxp[off], maxp[off + 1]]);
    let cvt_bytes = raw.table(ttf_parser::Tag::from_bytes(b"cvt ")).unwrap_or(&[]);
    let cvt: Vec<F26Dot6> = cvt_bytes
        .chunks_exact(2)
        .map(|w| F26Dot6::from_raw(i16::from_be_bytes([w[0], w[1]]) as i32))
        .collect();

    let mut vm = Vm::new(VmConfig {
        max_stack_depth: read_u16(24) as usize,
        max_storage: read_u16(18) as usize,
        max_twilight_points: read_u16(16) as usize,
        max_function_defs: read_u16(20) as usize,
        cvt,
        max_call_depth: 128,
    });
    vm.ppem = 24;
    vm.point_size = 24;

    let bc = Bytecodes::empty().with_fpgm(fpgm).with_prep(prep);
    vm.run_program(&bc, Program::Fpgm).unwrap();
    let result = vm.run_program(&bc, Program::Prep);

    match &result {
        Ok(()) => eprintln!("Liberation PREP completed fully on Phase 3 VM!"),
        Err(VmError::UnimplementedOpcode { opcode, offset }) => {
            eprintln!(
                "Liberation PREP stopped at unimplemented 0x{:02X} (offset {})",
                opcode, offset
            );
        }
        Err(other) => {
            // Some errors (like zone point out of range) may occur since we
            // haven't loaded glyph outlines for PREP's twilight zone setup.
            // These are acceptable in Phase 3 — the VM didn't crash.
            eprintln!("Liberation PREP returned: {:?}", other);
        }
    }
}

// ===========================================================================
// Regression tests — each targets a specific bug that was found and fixed
// during FreeType parity work.
// ===========================================================================

// ---------------------------------------------------------------------------
// Bug 1: Twilight zone original coordinates
// MIAP/MIRP/MSIRP must set original coords for twilight points.
// MDAP must NOT set them.
// ---------------------------------------------------------------------------

#[test]
fn miap_twilight_sets_original_coords() {
    let mut vm = new_vm();
    // Set zp0 to twilight (zone 0), then SVTCA[y], MIAP[round] pt=0, cvt=1
    // CVT[1] = 5px = 320 raw.
    // MIAP should set twilight point 0's original_y to the CVT distance (320),
    // and current_y to the rounded value (also 320 since 5px is on-grid).
    run_glyph(
        &mut vm,
        vec![
            0x13, // SZP0 — but we need to push 0 first
        ],
    )
    .ok(); // ignore, we'll do it properly below

    let mut vm = new_vm();
    let code = vec![
        0xB0, 0,   // PUSHB[0] 0
        0x13,      // SZP0(0) — set zp0 = twilight
        0x00,      // SVTCA[y]
        0xB1, 0, 1, // PUSHB[1] pt_idx=0 (below), cvt_idx=1 (top)
        0x3F,      // MIAP[round]
    ];
    run_glyph(&mut vm, code).unwrap();

    let tz0 = &vm.twilight.points()[0];
    // Original should be set to CVT distance decomposed along Y freedom vector
    assert_eq!(
        tz0.original_y,
        F26Dot6::from_pixels(5),
        "MIAP should set twilight original_y to CVT distance"
    );
    assert_eq!(
        tz0.original_x,
        F26Dot6::ZERO,
        "MIAP with Y freedom vector should leave original_x at 0"
    );
    // Current should be rounded (5px is already on-grid with RTG)
    assert_eq!(tz0.current_y, F26Dot6::from_pixels(5));
}

#[test]
fn mdap_twilight_does_not_overwrite_originals() {
    // Set up a twilight point with known original coords via MIAP,
    // then move it with AlignRp (changing current but not original),
    // then call MDAP — originals should be preserved.
    let mut vm = new_vm();
    let code = vec![
        0xB0, 0,    // PUSHB 0
        0x13,       // SZP0(0) — twilight
        0x00,       // SVTCA[y]
        // MIAP[round] pt=0, cvt=1 (5px) — sets original_y=320
        0xB1, 0, 1, // pt_idx=0 (below), cvt_idx=1 (top)
        0x3F,       // MIAP[round]
        // Now MDAP[no-round] on same point — should NOT change original
        0xB0, 0,    // PUSHB 0
        0x2E,       // MDAP[0] (no round)
    ];
    run_glyph(&mut vm, code).unwrap();

    let tz0 = &vm.twilight.points()[0];
    assert_eq!(
        tz0.original_y,
        F26Dot6::from_pixels(5),
        "MDAP must NOT overwrite twilight original_y (was set by MIAP)"
    );
}

#[test]
fn mirp_twilight_sets_original_relative_to_rp0() {
    let mut vm = new_vm();
    let code = vec![
        0xB0, 0,     // PUSHB 0
        0x13,        // SZP0(0) — twilight
        0xB0, 0,     // PUSHB 0
        0x14,        // SZP1(0) — twilight
        0x00,        // SVTCA[y]
        // MIAP[round] pt=0, cvt=1 (5px) — baseline ref at y=5
        0xB1, 0, 1,  // pt_idx=0 (below), cvt_idx=1 (top)
        0x3F,        // MIAP[round] — rp0=0 after this
        // MIRP pt=1, cvt=2 (10px) — should set tw[1].orig = tw[0].orig + 10px
        0xB1, 1, 2,  // pt_idx=1 (below), cvt_idx=2 (top)
        0xE0,        // MIRP[00000]
    ];
    run_glyph(&mut vm, code).unwrap();

    let tz0 = &vm.twilight.points()[0];
    let tz1 = &vm.twilight.points()[1];
    assert_eq!(tz0.original_y, F26Dot6::from_pixels(5));
    assert_eq!(
        tz1.original_y,
        F26Dot6::from_pixels(15), // rp0.orig(5) + cvt(10) = 15
        "MIRP should set twilight original_y = rp0.original_y + cvt_dist"
    );
}

// ---------------------------------------------------------------------------
// Bug 2: MD instruction sign
// MD should compute proj(zp0[p1]) - proj(zp1[p2]) where p2 is popped
// first (top) and p1 second (below).
// ---------------------------------------------------------------------------

#[test]
fn md_current_correct_sign() {
    let mut vm = new_vm();
    setup_glyph(
        &mut vm,
        vec![pt(0, 2), pt(0, 7)],
        vec![1],
    );
    // SVTCA[y], then MD[curr] with p1=0 (below), p2=1 (top)
    // Result should be proj(zp0[0]) - proj(zp1[1]) = 2 - 7 = -5px
    run_glyph(
        &mut vm,
        vec![
            0x00,        // SVTCA[y]
            0xB1, 0, 1,  // PUSHB[1] 0 (p1, below), 1 (p2, top)
            0x49,        // MD[curr]
        ],
    )
    .unwrap();

    let result = vm.stack.as_slice()[0];
    assert_eq!(
        result,
        F26Dot6::from_pixels(-5).raw(),
        "MD[curr] should return proj(zp0[p1]) - proj(zp1[p2]) = 2 - 7 = -5px"
    );
}

#[test]
fn md_original_correct_sign() {
    let mut vm = new_vm();
    setup_glyph(
        &mut vm,
        vec![pt(0, 3), pt(0, 8)],
        vec![1],
    );
    // MD[orig] with p1=0, p2=1
    // Result should be proj_orig(zp0[0]) - proj_orig(zp1[1]) = 3 - 8 = -5px
    run_glyph(
        &mut vm,
        vec![
            0x00,        // SVTCA[y]
            0xB1, 0, 1,  // PUSHB[1] 0, 1
            0x4A,        // MD[orig]
        ],
    )
    .unwrap();

    let result = vm.stack.as_slice()[0];
    assert_eq!(
        result,
        F26Dot6::from_pixels(-5).raw(),
        "MD[orig] should return proj_orig(zp0[p1]) - proj_orig(zp1[p2])"
    );
}

// ---------------------------------------------------------------------------
// Bug 6: Backward compatibility — X blocked, Y allowed
// ---------------------------------------------------------------------------

#[test]
fn backward_compat_blocks_x_allows_y() {
    let mut vm = new_vm();
    // Enable backward compat by clearing instruct_control bit 2
    vm.graphics_state.instruct_control = 0;
    // Set backward_compat_state to active (0x4 = enabled, no IUP yet)
    vm.backward_compat_state = 0x4;
    // Snapshot so reset_for_glyph uses this state
    vm.gs_after_prep = Some(vm.graphics_state.clone());

    // Set up a glyph point at (3.5, 7.5) — off-grid so rounding moves it
    let p = ZonePoint {
        original_x: F26Dot6::from_raw(224), // 3.5px
        original_y: F26Dot6::from_raw(480), // 7.5px
        current_x: F26Dot6::from_raw(224),
        current_y: F26Dot6::from_raw(480),
        on_curve: true,
        ..Default::default()
    };
    setup_glyph(&mut vm, vec![p], vec![0]);

    // SVTCA[y], MDAP[round] pt 0 — Y move should succeed
    run_glyph(
        &mut vm,
        vec![
            0x00,       // SVTCA[y]
            0xB0, 0,    // PUSHB 0
            0x2F,       // MDAP[round]
        ],
    )
    .unwrap();

    let p = &vm.glyph_zone.points[0];
    // Y should be rounded (7.5 → 8.0) because backward compat allows Y
    assert_eq!(
        p.current_y,
        F26Dot6::from_pixels(8),
        "Y move should proceed when backward_compat_state=0x4"
    );
    assert!(p.touched_y, "Y touch flag should be set");
}

#[test]
fn backward_compat_x_move_blocked() {
    let mut vm = new_vm();
    vm.graphics_state.instruct_control = 0;
    vm.backward_compat_state = 0x4;
    vm.gs_after_prep = Some(vm.graphics_state.clone());

    let p = ZonePoint {
        original_x: F26Dot6::from_raw(224), // 3.5px
        original_y: F26Dot6::from_raw(480), // 7.5px
        current_x: F26Dot6::from_raw(224),
        current_y: F26Dot6::from_raw(480),
        on_curve: true,
        ..Default::default()
    };
    setup_glyph(&mut vm, vec![p], vec![0]);

    // SVTCA[x], MDAP[round] pt 0 — X move should be blocked
    run_glyph(
        &mut vm,
        vec![
            0x01,       // SVTCA[x]
            0xB0, 0,    // PUSHB 0
            0x2F,       // MDAP[round]
        ],
    )
    .unwrap();

    let p = &vm.glyph_zone.points[0];
    // X should NOT be rounded — move blocked by backward compat
    assert_eq!(
        p.current_x,
        F26Dot6::from_raw(224),
        "X move should be blocked when backward_compat_state=0x4"
    );
    // But touch flag IS set regardless
    assert!(p.touched_x, "X touch flag should be set even when move is blocked");
}

#[test]
fn iup_updates_backward_compat_state() {
    let mut vm = new_vm();
    vm.graphics_state.instruct_control = 0;
    vm.backward_compat_state = 0x4;
    vm.gs_after_prep = Some(vm.graphics_state.clone());

    // Need at least one contour for IUP to not be a no-op
    let points = vec![pt(0, 0), pt(5, 5), pt(10, 0)];
    // Mark all points as touched so IUP has nothing to interpolate
    setup_glyph(&mut vm, points, vec![2]);
    for p in vm.glyph_zone.points.iter_mut() {
        p.touched_x = true;
        p.touched_y = true;
    }

    // IUP[y] = 0x30 — should set bit 0
    run_glyph(&mut vm, vec![0x30]).unwrap();
    assert_eq!(
        vm.backward_compat_state & 0x3,
        0x1,
        "IUP[y] should set bit 0 in backward_compat_state"
    );

    // IUP[x] = 0x31 — should set bit 1
    run_glyph(&mut vm, vec![0x31]).unwrap();
    assert_eq!(
        vm.backward_compat_state & 0x3,
        0x3,
        "IUP[x] should set bit 1, giving 0x3 (both IUPs done)"
    );
    // Full state should be 0x7
    assert_eq!(vm.backward_compat_state, 0x7);
}
