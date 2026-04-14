//! Phase 2 conformance tests — synthetic bytecode exercising arithmetic,
//! boolean, rounding, graphics state, and measurement opcodes.

use tt_hint::vm::{Bytecodes, Program, Vm, VmConfig, VmError};
use tt_hint::F26Dot6;

fn new_vm() -> Vm {
    let mut v = Vm::new(VmConfig {
        max_stack_depth: 64,
        max_storage: 4,
        max_twilight_points: 0,
        max_function_defs: 8,
        cvt: vec![F26Dot6::from_pixels(10)],
        max_call_depth: 16,
    });
    v.ppem = 24;
    v.point_size = 12;
    v
}

fn run(vm: &mut Vm, code: Vec<u8>) -> Result<(), VmError> {
    let bc = Bytecodes::empty().with_fpgm(code);
    vm.run_program(&bc, Program::Fpgm)
}

/// Push one 16-bit value (PUSHW[0]) as part of a bytecode sequence.
fn pw(v: i16) -> [u8; 3] {
    [0xB8, (v >> 8) as u8, v as u8]
}

// ---------------------------------------------------------------------------
// Arithmetic binary ops
// ---------------------------------------------------------------------------

#[test]
fn add_sub_saturating() {
    let mut vm = new_vm();
    // 3.0 + 2.0 = 5.0 in 26.6: 192 + 128 = 320
    run(&mut vm, vec![0xB8, 0x00, 0xC0, 0xB8, 0x00, 0x80, 0x60]).unwrap();
    assert_eq!(vm.stack.as_slice(), &[320]);

    let mut vm = new_vm();
    // 5.0 - 2.0 = 3.0
    run(&mut vm, vec![0xB8, 0x01, 0x40, 0xB8, 0x00, 0x80, 0x61]).unwrap();
    assert_eq!(vm.stack.as_slice(), &[192]);
}

#[test]
fn mul_div_f26dot6() {
    let mut vm = new_vm();
    // 1.5 * 2.0 = 3.0 in 26.6: raw 96 * 128 / 64 = 192
    run(&mut vm, vec![0xB0, 96, 0xB8, 0x00, 0x80, 0x63]).unwrap();
    assert_eq!(vm.stack.as_slice(), &[192]);

    let mut vm = new_vm();
    // 3.0 / 2.0 = 1.5: raw (192 << 6) / 128 = 96
    run(&mut vm, vec![0xB8, 0x00, 0xC0, 0xB8, 0x00, 0x80, 0x62]).unwrap();
    assert_eq!(vm.stack.as_slice(), &[96]);
}

#[test]
fn max_min() {
    let mut vm = new_vm();
    // MAX(3, 7) = 7, MIN(3, 7) = 3
    run(&mut vm, vec![0xB1, 3, 7, 0x8B, 0xB1, 3, 7, 0x8C]).unwrap();
    assert_eq!(vm.stack.as_slice(), &[7, 3]);
}

// ---------------------------------------------------------------------------
// Arithmetic unary ops
// ---------------------------------------------------------------------------

#[test]
fn abs_neg_floor_ceiling() {
    let mut vm = new_vm();
    // ABS(-5) = 5
    let code = {
        let mut c = Vec::new();
        c.extend(pw(-5));
        c.push(0x64); // ABS
        c
    };
    run(&mut vm, code).unwrap();
    assert_eq!(vm.stack.as_slice(), &[5]);

    let mut vm = new_vm();
    // NEG(5) = -5
    run(&mut vm, vec![0xB0, 5, 0x65]).unwrap();
    assert_eq!(vm.stack.as_slice(), &[-5]);

    let mut vm = new_vm();
    // FLOOR(1.9 = raw 121) = 1.0 = 64
    run(&mut vm, vec![0xB0, 121, 0x66]).unwrap();
    assert_eq!(vm.stack.as_slice(), &[64]);

    let mut vm = new_vm();
    // CEILING(1.1 = raw 71) = 2.0 = 128
    run(&mut vm, vec![0xB0, 71, 0x67]).unwrap();
    assert_eq!(vm.stack.as_slice(), &[128]);
}

// ---------------------------------------------------------------------------
// Boolean / comparison
// ---------------------------------------------------------------------------

#[test]
fn boolean_and_or_not() {
    let mut vm = new_vm();
    // 1 AND 0 = 0; 1 OR 0 = 1; NOT 0 = 1
    run(
        &mut vm,
        vec![
            0xB1, 1, 0, 0x5A, // AND
            0xB1, 1, 0, 0x5B, // OR
            0xB0, 0, 0x5C, // NOT
        ],
    )
    .unwrap();
    assert_eq!(vm.stack.as_slice(), &[0, 1, 1]);
}

#[test]
fn comparison_ops() {
    let mut vm = new_vm();
    // LT(3,5)=1, GTEQ(5,5)=1, EQ(3,5)=0, NEQ(3,5)=1
    run(
        &mut vm,
        vec![
            0xB1, 3, 5, 0x50, // LT → 1
            0xB1, 5, 5, 0x53, // GTEQ → 1
            0xB1, 3, 5, 0x54, // EQ → 0
            0xB1, 3, 5, 0x55, // NEQ → 1
        ],
    )
    .unwrap();
    assert_eq!(vm.stack.as_slice(), &[1, 1, 0, 1]);
}

// ---------------------------------------------------------------------------
// Rounding state setters
// ---------------------------------------------------------------------------

#[test]
fn rounding_state_setters() {
    let mut vm = new_vm();
    // RTG, ROFF, RTHG, RDTG, RUTG, RTDG — each followed by ROUND of 1.5 (raw 96)
    let code = vec![
        // RTG + ROUND
        0x18, 0xB0, 96, 0x68,
        // ROFF + ROUND (identity)
        0x7A, 0xB0, 96, 0x68,
        // RTHG + ROUND (→ 1.5 = 96)
        0x19, 0xB0, 96, 0x68,
        // RDTG + ROUND (floor → 64)
        0x7D, 0xB0, 96, 0x68,
        // RUTG + ROUND (ceil → 128)
        0x7C, 0xB0, 96, 0x68,
    ];
    run(&mut vm, code).unwrap();
    assert_eq!(vm.stack.as_slice(), &[
        128, // RTG: 1.5 → 2.0 (half away from zero)
        96,  // ROFF: identity
        96,  // RTHG: 1.5 → 1.5
        64,  // RDTG: floor → 1.0
        128, // RUTG: ceil → 2.0
    ]);
}

#[test]
fn sround_decode_and_round() {
    let mut vm = new_vm();
    // SROUND selector 0x48: period selector=0x40(1px), phase=0, threshold=8
    // threshold: (8-4)*64/8 = 32 → rounding threshold is 0.5.
    // ROUND 0.6 (raw 38): (38 - 0 + 32 + 0) & -64 = 70 & -64 = 64. +0 = 64.
    let code = vec![
        0xB0, 0x48, // push selector
        0x76,       // SROUND
        0xB0, 38,   // push 0.59375
        0x68,       // ROUND
    ];
    run(&mut vm, code).unwrap();
    assert_eq!(vm.stack.as_slice(), &[64]);
}

// ---------------------------------------------------------------------------
// Graphics state setters
// ---------------------------------------------------------------------------

#[test]
fn svtca_sets_both_vectors() {
    let mut vm = new_vm();
    run(&mut vm, vec![0x00]).unwrap(); // SVTCA[y]
    assert_eq!(vm.graphics_state.projection_vector, tt_hint::vm::UnitVector::Y);
    assert_eq!(vm.graphics_state.freedom_vector, tt_hint::vm::UnitVector::Y);

    run(&mut vm, vec![0x01]).unwrap(); // SVTCA[x]
    assert_eq!(vm.graphics_state.projection_vector, tt_hint::vm::UnitVector::X);
}

#[test]
fn srp_szp_sloop_smd() {
    let mut vm = new_vm();
    let code = vec![
        0xB0, 5, 0x10, // SRP0(5)
        0xB0, 3, 0x11, // SRP1(3)
        0xB0, 0, 0x13, // SZP0(0) = twilight
        0xB0, 2, 0x17, // SLOOP(2)
        0xB0, 32, 0x1A, // SMD(0.5 px)
    ];
    run(&mut vm, code).unwrap();
    assert_eq!(vm.graphics_state.rp0, 5);
    assert_eq!(vm.graphics_state.rp1, 3);
    assert_eq!(vm.graphics_state.zp0, tt_hint::vm::ZonePointer::Twilight);
    assert_eq!(vm.graphics_state.loop_counter, 2);
    assert_eq!(vm.graphics_state.minimum_distance, F26Dot6::from_raw(32));
}

#[test]
fn flipon_flipoff() {
    let mut vm = new_vm();
    run(&mut vm, vec![0x4E]).unwrap(); // FLIPOFF
    assert!(!vm.graphics_state.auto_flip);
    run(&mut vm, vec![0x4D]).unwrap(); // FLIPON
    assert!(vm.graphics_state.auto_flip);
}

// ---------------------------------------------------------------------------
// Measurement: MPPEM, MPS, GETINFO
// ---------------------------------------------------------------------------

#[test]
fn mppem_and_mps() {
    let mut vm = new_vm();
    run(&mut vm, vec![0x4B, 0x4C]).unwrap();
    assert_eq!(vm.stack.as_slice(), &[24, 12]);
}

#[test]
fn getinfo_version_and_subpixel() {
    let mut vm = new_vm();
    // Selector 1 → version (40), selector 64 → subpixel hinting flag.
    // In FreeType v40 mode, grayscale bit (selector 32) is NOT set
    // (FreeType sets grayscale=FALSE in v40 mode). But subpixel hinting
    // bit (selector 64) IS set.
    run(
        &mut vm,
        vec![
            0xB0, 1, 0x88, // version
            0xB0, 64, 0x88, // subpixel hinting
        ],
    )
    .unwrap();
    let version = vm.stack.as_slice()[0];
    let subpixel = vm.stack.as_slice()[1];
    assert_eq!(version, 40);
    assert!(subpixel & (1 << 13) != 0, "subpixel hinting bit should be set");
}

// ---------------------------------------------------------------------------
// Regression: GETINFO v40 behavior details
// ---------------------------------------------------------------------------

#[test]
fn getinfo_grayscale_false_when_backward_compat_active() {
    let mut vm = new_vm();
    // Default instruct_control = 0 → backward compat active → grayscale=FALSE
    vm.graphics_state.instruct_control = 0;
    // Selector bit 5 (value 32) queries grayscale
    run(&mut vm, vec![0xB0, 32, 0x88]).unwrap();
    let result = vm.stack.as_slice()[0];
    assert_eq!(
        result & (1 << 12),
        0,
        "grayscale bit 12 should NOT be set in v40 backward compat mode"
    );
}

#[test]
fn getinfo_grayscale_true_when_compat_off() {
    let mut vm = new_vm();
    // Set instruct_control bit 2 → backward compat off → grayscale=TRUE
    vm.graphics_state.instruct_control = 0x04;
    run(&mut vm, vec![0xB0, 32, 0x88]).unwrap();
    let result = vm.stack.as_slice()[0];
    assert_ne!(
        result & (1 << 12),
        0,
        "grayscale bit 12 SHOULD be set when backward compat is off"
    );
}

#[test]
fn getinfo_subpixel_positioned_and_smoothing() {
    let mut vm = new_vm();
    // Selector bits 10 (1024) and 11 (2048) = 3072
    // Need PUSHW since 3072 > 255
    run(
        &mut vm,
        vec![
            0xB8, 0x0C, 0x00, // PUSHW[0] 3072 (0x0C00)
            0x88,             // GETINFO
        ],
    )
    .unwrap();
    let result = vm.stack.as_slice()[0];
    assert_ne!(
        result & (1 << 17),
        0,
        "subpixel positioned bit 17 should be set in v40"
    );
    assert_ne!(
        result & (1 << 18),
        0,
        "symmetrical smoothing bit 18 should be set in v40"
    );
}

// ---------------------------------------------------------------------------
// Real-font PREP with Phase 2 opcodes
// ---------------------------------------------------------------------------

#[test]
fn liberation_prep_advances_past_svtca() {
    let bytes = std::fs::read(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/corpus/tier1/LiberationSans-Regular.ttf"),
    )
    .unwrap();
    let raw = ttf_parser::RawFace::parse(&bytes, 0).unwrap();
    let fpgm = raw
        .table(ttf_parser::Tag::from_bytes(b"fpgm"))
        .unwrap_or(&[])
        .to_vec();
    let prep = raw
        .table(ttf_parser::Tag::from_bytes(b"prep"))
        .unwrap_or(&[])
        .to_vec();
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
        Ok(()) => eprintln!("Liberation PREP completed fully on Phase 2 VM!"),
        Err(VmError::UnimplementedOpcode { opcode, offset }) => {
            eprintln!(
                "Liberation PREP stopped at unimplemented 0x{:02X} (offset {})",
                opcode, offset
            );
            // The stop opcode should NOT be a Phase 2 opcode (arithmetic,
            // boolean, rounding, graphics state, MPPEM/MPS). It should be
            // a Phase 3 opcode (point geometry or delta).
            let phase2_opcodes: &[u8] = &[
                0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x0A, 0x0B, 0x0C, 0x0D,
                0x0E, 0x10, 0x11, 0x12, 0x13, 0x14, 0x15, 0x16, 0x17, 0x18,
                0x19, 0x1A, 0x1D, 0x1E, 0x1F, 0x3D, 0x4B, 0x4C, 0x4D, 0x4E,
                0x50, 0x51, 0x52, 0x53, 0x54, 0x55, 0x56, 0x57, 0x5A, 0x5B,
                0x5C, 0x5E, 0x5F, 0x60, 0x61, 0x62, 0x63, 0x64, 0x65, 0x66,
                0x67, 0x68, 0x69, 0x6A, 0x6B, 0x6C, 0x6D, 0x6E, 0x6F, 0x76,
                0x77, 0x7A, 0x7C, 0x7D, 0x7E, 0x7F, 0x85, 0x88, 0x8B, 0x8C,
                0x8D, 0x8E,
            ];
            assert!(
                !phase2_opcodes.contains(opcode),
                "PREP should not stop at a Phase 2 opcode (0x{:02X}); \
                 Phase 2 dispatch is incomplete.",
                opcode
            );
        }
        Err(other) => {
            panic!("unexpected PREP error: {:?}", other);
        }
    }
}
