//! Phase 1 conformance tests: hand-constructed bytecode programs that
//! exercise each feature the VM skeleton is required to support.
//!
//! Every test builds a `Bytecodes` container, runs it with
//! `Vm::run_program`, and checks the resulting state or error.
//! These tests never touch a real font — they live here (rather than
//! in `src/vm/` inline) so they can call the public API.

use tt_hint::vm::{Bytecodes, Program, Vm, VmConfig, VmError};

fn vm(max_stack: usize, max_storage: usize) -> Vm {
    Vm::new(VmConfig {
        max_stack_depth: max_stack,
        max_storage,
        max_twilight_points: 0,
        max_function_defs: 16,
        cvt: vec![
            tt_hint::F26Dot6::from_pixels(0),
            tt_hint::F26Dot6::from_pixels(1),
            tt_hint::F26Dot6::from_pixels(2),
            tt_hint::F26Dot6::from_pixels(3),
        ],
        max_call_depth: 16,
    })
}

fn run(vm_ref: &mut Vm, code: Vec<u8>) -> Result<(), VmError> {
    let bc = Bytecodes::empty().with_fpgm(code);
    vm_ref.run_program(&bc, Program::Fpgm)
}

// ---------------------------------------------------------------------------
// PUSH opcodes
// ---------------------------------------------------------------------------

#[test]
fn pushb_inline_count_encoding() {
    let mut vm = vm(64, 0);
    // PUSHB[2] 0x10 0x20 0x30 — op 0xB2 = PUSHB[2], pushes 3 bytes
    run(&mut vm, vec![0xB2, 0x10, 0x20, 0x30]).unwrap();
    assert_eq!(vm.stack.as_slice(), &[0x10, 0x20, 0x30]);
}

#[test]
fn pushw_signed_big_endian() {
    let mut vm = vm(64, 0);
    // PUSHW[1] pushes 2 big-endian signed 16-bit words.
    // 0xFF 0xFF → -1. 0x01 0x23 → 0x0123 = 291.
    run(&mut vm, vec![0xB9, 0xFF, 0xFF, 0x01, 0x23]).unwrap();
    assert_eq!(vm.stack.as_slice(), &[-1, 0x0123]);
}

#[test]
fn npushb_then_npushw() {
    let mut vm = vm(64, 0);
    // NPUSHB 3, bytes 1 2 3; NPUSHW 2, words 0x0004 -0x0001
    let code = vec![
        0x40, 3, 1, 2, 3, // NPUSHB 3: push 1, 2, 3
        0x41, 2, 0x00, 0x04, 0xFF, 0xFF, // NPUSHW 2: push 4, -1
    ];
    run(&mut vm, code).unwrap();
    assert_eq!(vm.stack.as_slice(), &[1, 2, 3, 4, -1]);
}

// ---------------------------------------------------------------------------
// Stack manipulation
// ---------------------------------------------------------------------------

#[test]
fn dup_pop_swap_clear_depth() {
    let mut vm = vm(64, 0);
    run(
        &mut vm,
        vec![
            0xB1, 0x05, 0x06, // push 5, 6
            0x20, // DUP → 5, 6, 6
            0x23, // SWAP → 5, 6, 6  (top two are 6, 6 → unchanged)
            0x21, // POP → 5, 6
            0x24, // DEPTH → 5, 6, 2
        ],
    )
    .unwrap();
    assert_eq!(vm.stack.as_slice(), &[5, 6, 2]);
}

#[test]
fn roll_rotates_top_three() {
    let mut vm = vm(64, 0);
    // Push 1 2 3, ROLL → 2 3 1 (third-from-top to top).
    run(&mut vm, vec![0xB2, 1, 2, 3, 0x8A]).unwrap();
    assert_eq!(vm.stack.as_slice(), &[2, 3, 1]);
}

#[test]
fn cindex_and_mindex() {
    let mut vm = vm(64, 0);
    // Push 10 20 30 40, then CINDEX(2) → copies 30 to top: 10 20 30 40 30
    run(
        &mut vm,
        vec![
            0xB3, 10, 20, 30, 40, // push 10 20 30 40
            0xB0, 2, // push 2
            0x25, // CINDEX
        ],
    )
    .unwrap();
    assert_eq!(vm.stack.as_slice(), &[10, 20, 30, 40, 30]);

    // MINDEX(3) → move third-from-top (the middle 30) to top.
    let mut vm2 = vm_resume(&vm);
    run(&mut vm2, vec![0xB0, 3, 0x26]).unwrap();
    assert_eq!(vm2.stack.as_slice(), &[10, 20, 40, 30, 30]);
}

fn vm_resume(source: &Vm) -> Vm {
    // Helper: construct a new VM with the same stack state as `source`
    // so we can continue the conformance scenario from where the previous
    // call left off. (Simpler than threading state through multiple calls.)
    let mut v = vm(64, 0);
    for &val in source.stack.as_slice() {
        v.stack.push(val, 0).unwrap();
    }
    v
}

// ---------------------------------------------------------------------------
// Control flow: IF / ELSE / EIF, JMPR, JROT, JROF
// ---------------------------------------------------------------------------

#[test]
fn if_true_branch_executes() {
    let mut vm = vm(64, 0);
    // PUSHB[0] 1 ; IF ; PUSHB[0] 42 ; EIF ; PUSHB[0] 7
    run(&mut vm, vec![0xB0, 1, 0x58, 0xB0, 42, 0x59, 0xB0, 7]).unwrap();
    assert_eq!(vm.stack.as_slice(), &[42, 7]);
}

#[test]
fn if_false_branch_skips_body() {
    let mut vm = vm(64, 0);
    run(&mut vm, vec![0xB0, 0, 0x58, 0xB0, 42, 0x59, 0xB0, 7]).unwrap();
    assert_eq!(vm.stack.as_slice(), &[7]);
}

#[test]
fn if_else_eif_true_branch() {
    let mut vm = vm(64, 0);
    // 1 IF 10 ELSE 20 EIF → 10
    run(
        &mut vm,
        vec![0xB0, 1, 0x58, 0xB0, 10, 0x1B, 0xB0, 20, 0x59],
    )
    .unwrap();
    assert_eq!(vm.stack.as_slice(), &[10]);
}

#[test]
fn if_else_eif_false_branch() {
    let mut vm = vm(64, 0);
    // 0 IF 10 ELSE 20 EIF → 20
    run(
        &mut vm,
        vec![0xB0, 0, 0x58, 0xB0, 10, 0x1B, 0xB0, 20, 0x59],
    )
    .unwrap();
    assert_eq!(vm.stack.as_slice(), &[20]);
}

#[test]
fn nested_if_inside_else() {
    let mut vm = vm(64, 0);
    // 0 IF (42) ELSE 1 IF 10 EIF 20 EIF → 10, 20
    let code = vec![
        0xB0, 0, // push 0
        0x58, // IF
        0xB0, 42, // push 42 (skipped)
        0x1B, // ELSE
        0xB0, 1, // push 1
        0x58, // IF
        0xB0, 10, // push 10
        0x59, // EIF
        0xB0, 20, // push 20
        0x59, // EIF
    ];
    run(&mut vm, code).unwrap();
    assert_eq!(vm.stack.as_slice(), &[10, 20]);
}

#[test]
fn jmpr_forward_skips_instructions() {
    let mut vm = vm(64, 0);
    // Offsets:
    //   [0]: 0xB0 PUSHB[0]
    //   [1]: 3      (value → stack)
    //   [2]: 0xB0 PUSHB[0]
    //   [3]: 3      (delta → popped by JMPR)
    //   [4]: 0x1C JMPR → target = 4 + 3 = 7
    //   [5]: 0xB0 PUSHB[0]   (skipped)
    //   [6]: 99
    //   [7]: 0xB0 PUSHB[0]
    //   [8]: 7
    let code = vec![0xB0, 3, 0xB0, 3, 0x1C, 0xB0, 99, 0xB0, 7];
    run(&mut vm, code).unwrap();
    assert_eq!(vm.stack.as_slice(), &[3, 7]);
}

#[test]
fn jrof_takes_jump_when_zero() {
    let mut vm = vm(64, 0);
    // Stack: delta=4, e=0 → JROF jumps (delta on bottom, e on top).
    // At offset 0: PUSHB[0] 4 (delta)
    // At offset 2: PUSHB[0] 0 (e)
    // At offset 4: JROF → jump to 4 + 4 = 8
    // [5-6]: PUSHB[0] 99 skipped
    // [7-8]: PUSHB[0] 5
    let code = vec![
        0xB0, 4, // push delta 4
        0xB0, 0, // push e 0
        0x79, // JROF at offset 4
        0xB0, 99, // skipped
        0xB0, 5, // at offset 7, but pc lands on byte 8
    ];
    // Offset calculation: JROF opcode at 4, delta 4 → target 8.
    // byte 8 is the literal `5`; byte 7 is 0xB0. So we land mid-instruction
    // if delta is exactly 4. That's wrong. Fix the delta: we want to land
    // on byte 7 (the PUSHB opcode). Delta = 7 - 4 = 3.
    let _ = code; // drop the bad version
    let code = vec![
        0xB0, 3, // push delta 3
        0xB0, 0, // push e 0
        0x79, // JROF at offset 4 → target = 4 + 3 = 7
        0xB0, 99, // skipped
        0xB0, 5, // lands here
    ];
    run(&mut vm, code).unwrap();
    assert_eq!(vm.stack.as_slice(), &[5]);
}

// ---------------------------------------------------------------------------
// Function management: FDEF / CALL / LOOPCALL
// ---------------------------------------------------------------------------

#[test]
fn fdef_and_call_runs_body() {
    let mut vm = vm(64, 0);
    // Define function 7: pushes 42. Call it.
    // PUSHB[0] 7 ; FDEF ; PUSHB[0] 42 ; ENDF ; PUSHB[0] 7 ; CALL
    let code = vec![
        0xB0, 7, // push function id 7
        0x2C, // FDEF
        0xB0, 42, // body: push 42
        0x2D, // ENDF
        0xB0, 7, // push function id 7
        0x2B, // CALL
    ];
    run(&mut vm, code).unwrap();
    assert_eq!(vm.stack.as_slice(), &[42]);
    assert!(vm.functions.contains(7));
}

#[test]
fn loopcall_runs_function_n_times() {
    let mut vm = vm(64, 0);
    // Define function 1: pushes 5. LOOPCALL 3 1 → run it 3 times.
    let code = vec![
        0xB0, 1, 0x2C, 0xB0, 5, 0x2D, // FDEF 1 { push 5 }
        0xB0, 3, // push count
        0xB0, 1, // push function id
        0x2A, // LOOPCALL
    ];
    run(&mut vm, code).unwrap();
    assert_eq!(vm.stack.as_slice(), &[5, 5, 5]);
}

#[test]
fn nested_call_chains_function_bodies() {
    let mut vm = vm(64, 0);
    // fn1: push 10, CALL fn2. fn2: push 20.
    // Main: CALL fn1 → [10, 20].
    let code = vec![
        // FDEF fn2: push 20
        0xB0, 2, 0x2C, 0xB0, 20, 0x2D,
        // FDEF fn1: push 10, push 2, CALL
        0xB0, 1, 0x2C, 0xB0, 10, 0xB0, 2, 0x2B, 0x2D,
        // Main: CALL fn1
        0xB0, 1, 0x2B,
    ];
    run(&mut vm, code).unwrap();
    assert_eq!(vm.stack.as_slice(), &[10, 20]);
}

#[test]
fn call_of_undefined_function_errors() {
    let mut vm = vm(64, 0);
    let code = vec![0xB0, 99, 0x2B];
    let err = run(&mut vm, code).unwrap_err();
    assert!(matches!(
        err,
        VmError::FunctionNotDefined { id: 99, .. }
    ));
}

// ---------------------------------------------------------------------------
// Storage: RS / WS
// ---------------------------------------------------------------------------

#[test]
fn ws_then_rs_roundtrip() {
    let mut vm = vm(64, 8);
    // WS index=3 value=123, then RS index=3.
    let code = vec![
        0xB1, 3, 123, // push index 3, value 123
        0x42, // WS
        0xB0, 3, // push index 3
        0x43, // RS
    ];
    run(&mut vm, code).unwrap();
    assert_eq!(vm.stack.as_slice(), &[123]);
}

#[test]
fn ws_out_of_range_errors_typed() {
    let mut vm = vm(64, 2);
    let code = vec![0xB1, 5, 10, 0x42];
    let err = run(&mut vm, code).unwrap_err();
    assert!(matches!(
        err,
        VmError::StorageOutOfRange { capacity: 2, .. }
    ));
}

// ---------------------------------------------------------------------------
// CVT: RCVT / WCVTP
// ---------------------------------------------------------------------------

#[test]
fn rcvt_reads_initial_values() {
    // vm() helper pre-loads CVT = [0, 1, 2, 3] in pixels.
    let mut vm = vm(64, 0);
    // RCVT index=2 → push 2 pixels in raw 26.6 (= 128).
    run(&mut vm, vec![0xB0, 2, 0x45]).unwrap();
    assert_eq!(vm.stack.as_slice(), &[128]);
}

#[test]
fn wcvtp_then_rcvt_roundtrip() {
    let mut vm = vm(64, 0);
    // WCVTP index=1 value=256 (= 4.0 pixels), then RCVT → 256
    let code = vec![
        0xB0, 1, 0xB1, 1, 0x00, // push index 1, value 256 (0x0100 via PUSHW)
        0x44, // WCVTP
        0xB0, 1, 0x45, // RCVT 1
    ];
    // Wait, PUSHW[1] encoding: 0xB9, two bytes for word 1, two for word 2.
    // I only want one word. PUSHW[0] = 0xB8 pushes one word. Let me rewrite.
    let _ = code;
    let code = vec![
        0xB0, 1, // push index 1
        0xB8, 0x01, 0x00, // PUSHW[0] push 0x0100 = 256
        0x44, // WCVTP
        0xB0, 1, // push index 1
        0x45, // RCVT
    ];
    run(&mut vm, code).unwrap();
    assert_eq!(vm.stack.as_slice(), &[256]);
}

// ---------------------------------------------------------------------------
// Errors: stack underflow, unimplemented opcode
// ---------------------------------------------------------------------------

#[test]
fn stack_underflow_is_typed_error() {
    let mut vm = vm(64, 0);
    let err = run(&mut vm, vec![0x21]).unwrap_err(); // POP from empty
    assert!(matches!(err, VmError::StackUnderflow { .. }));
}

#[test]
fn unimplemented_opcode_is_typed_error() {
    let mut vm = vm(64, 0);
    // 0x28 is an undefined opcode (gap in the spec) — always unimplemented.
    let err = run(&mut vm, vec![0xB0, 1, 0x28]).unwrap_err();
    assert!(matches!(
        err,
        VmError::UnimplementedOpcode { opcode: 0x28, .. }
    ));
}

// ---------------------------------------------------------------------------
// Trace: OpcodeExecute events captured for every dispatched opcode
// ---------------------------------------------------------------------------

#[test]
fn trace_captures_every_opcode() {
    let mut vm = vm(64, 0);
    run(&mut vm, vec![0xB0, 5, 0x20, 0x21]).unwrap();
    // Events: PUSHB[0], DUP, POP = 3 OpcodeExecute
    let opcode_events: Vec<_> = vm
        .trace
        .events()
        .iter()
        .filter_map(|e| match e {
            tt_hint::trace::TraceEvent::OpcodeExecute(oe) => Some(oe),
            _ => None,
        })
        .collect();
    assert_eq!(opcode_events.len(), 3);
    assert_eq!(opcode_events[0].opcode, 0xB0);
    assert_eq!(opcode_events[1].opcode, 0x20);
    assert_eq!(opcode_events[2].opcode, 0x21);
    // Stack before/after for DUP: before [5], after [5, 5]
    assert_eq!(opcode_events[1].stack_before, vec![5]);
    assert_eq!(opcode_events[1].stack_after, vec![5, 5]);
}

// ===========================================================================
// Regression: GS snapshot after PREP
// ===========================================================================

#[test]
fn gs_snapshot_preserves_specific_fields_not_vectors() {
    use tt_hint::vm::graphics_state::{UnitVector, ZonePointer};

    let mut v = Vm::new(VmConfig {
        max_stack_depth: 16,
        max_storage: 4,
        max_twilight_points: 4,
        max_function_defs: 4,
        cvt: vec![tt_hint::F26Dot6::from_pixels(5)],
        max_call_depth: 16,
    });
    v.ppem = 24;
    v.point_size = 24;

    // Set non-default values for fields that SHOULD be preserved
    v.graphics_state.minimum_distance = tt_hint::F26Dot6::from_raw(99);
    v.graphics_state.control_value_cut_in = tt_hint::F26Dot6::from_raw(42);
    v.graphics_state.delta_base = 15;
    v.graphics_state.delta_shift = 2;
    v.graphics_state.auto_flip = false;

    // Set non-default vectors that should NOT be preserved
    v.graphics_state.projection_vector = UnitVector::Y;
    v.graphics_state.freedom_vector = UnitVector::Y;

    // Snapshot and reset
    v.snapshot_gs_after_prep();
    v.reset_for_glyph();

    // Vectors should revert to defaults (X axis), NOT be preserved from PREP
    assert_eq!(
        v.graphics_state.projection_vector,
        UnitVector::X,
        "projection_vector must revert to X after reset_for_glyph"
    );
    assert_eq!(
        v.graphics_state.freedom_vector,
        UnitVector::X,
        "freedom_vector must revert to X after reset_for_glyph"
    );

    // These fields SHOULD be preserved from the PREP snapshot
    assert_eq!(v.graphics_state.minimum_distance, tt_hint::F26Dot6::from_raw(99));
    assert_eq!(v.graphics_state.control_value_cut_in, tt_hint::F26Dot6::from_raw(42));
    assert_eq!(v.graphics_state.delta_base, 15);
    assert_eq!(v.graphics_state.delta_shift, 2);
    assert_eq!(v.graphics_state.auto_flip, false);

    // Per-glyph resets should be applied regardless
    assert_eq!(v.graphics_state.rp0, 0);
    assert_eq!(v.graphics_state.rp1, 0);
    assert_eq!(v.graphics_state.rp2, 0);
    assert_eq!(v.graphics_state.loop_counter, 1);
    assert_eq!(v.graphics_state.zp0, ZonePointer::Glyph);
}

#[test]
fn gs_snapshot_backward_compat_from_instctrl() {
    let mut v = Vm::new(VmConfig {
        max_stack_depth: 16,
        max_storage: 4,
        max_twilight_points: 0,
        max_function_defs: 4,
        cvt: vec![],
        max_call_depth: 16,
    });

    // Case 1: instruct_control bit 2 NOT set → backward compat enabled (0x4)
    v.graphics_state.instruct_control = 0;
    v.snapshot_gs_after_prep();
    assert_eq!(v.backward_compat_state, 0x4, "(ic & 4) ^ 4 = 4 → compat enabled");

    // Case 2: instruct_control bit 2 set → backward compat disabled (0x0)
    v.graphics_state.instruct_control = 0x04;
    v.snapshot_gs_after_prep();
    assert_eq!(v.backward_compat_state, 0x0, "(ic & 4) ^ 4 = 0 → compat disabled");
}
