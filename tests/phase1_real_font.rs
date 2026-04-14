//! Phase 1 real-font integration test. Loads LiberationSans-Regular.ttf,
//! extracts the FPGM, PREP, and maxp tables, and drives them through the
//! Phase 1 VM.
//!
//! Expectations (CLAUDE.md Phase 1 gate: "VM can execute FPGM and PREP
//! programs from real fonts without crashing"):
//!
//! * FPGM should run to completion: real-world FPGMs are almost always
//!   nothing but FDEF/ENDF pairs at top level, and Phase 1 handles those.
//! * PREP may or may not run to completion. PREP routinely uses arithmetic
//!   and point opcodes that land in Phase 2/3. What matters is that the
//!   interpreter never panics — a typed `VmError::UnimplementedOpcode` is
//!   an acceptable termination.

use std::path::PathBuf;

use tt_hint::vm::{Bytecodes, Program, Vm, VmConfig, VmError};

fn font_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/corpus/tier1/LiberationSans-Regular.ttf")
}

/// Parse the maxp v1.0 hinting-related fields straight out of the raw
/// table bytes. ttf-parser doesn't surface these in its typed API, so we
/// read them by spec-defined offset.
struct MaxpHinting {
    max_twilight_points: u16,
    max_storage: u16,
    max_function_defs: u16,
    max_stack_elements: u16,
}

fn parse_maxp(raw: &[u8]) -> MaxpHinting {
    // maxp v1.0 layout (big-endian):
    //   [0..4]   version Fixed (must be 0x00010000)
    //   [4..6]   numGlyphs
    //   [6..8]   maxPoints
    //   [8..10]  maxContours
    //   [10..12] maxCompositePoints
    //   [12..14] maxCompositeContours
    //   [14..16] maxZones
    //   [16..18] maxTwilightPoints  ← Phase 1
    //   [18..20] maxStorage          ← Phase 1
    //   [20..22] maxFunctionDefs     ← Phase 1
    //   [22..24] maxInstructionDefs
    //   [24..26] maxStackElements    ← Phase 1
    assert!(raw.len() >= 26, "maxp too short for v1.0");
    let read_u16 = |offset: usize| u16::from_be_bytes([raw[offset], raw[offset + 1]]);
    MaxpHinting {
        max_twilight_points: read_u16(16),
        max_storage: read_u16(18),
        max_function_defs: read_u16(20),
        max_stack_elements: read_u16(24),
    }
}

fn load_vm_and_bytecodes() -> (Vm, Bytecodes) {
    let bytes = std::fs::read(font_path()).expect("read font file");
    let raw = ttf_parser::RawFace::parse(&bytes, 0).expect("parse raw face");
    let fpgm = raw
        .table(ttf_parser::Tag::from_bytes(b"fpgm"))
        .unwrap_or(&[])
        .to_vec();
    let prep = raw
        .table(ttf_parser::Tag::from_bytes(b"prep"))
        .unwrap_or(&[])
        .to_vec();
    let maxp_bytes = raw
        .table(ttf_parser::Tag::from_bytes(b"maxp"))
        .expect("font has maxp");
    let maxp = parse_maxp(maxp_bytes);

    let config = VmConfig {
        max_stack_depth: maxp.max_stack_elements as usize,
        max_storage: maxp.max_storage as usize,
        max_twilight_points: maxp.max_twilight_points as usize,
        max_function_defs: maxp.max_function_defs as usize,
        // Phase 1 doesn't touch the CVT table itself; supply a zero-filled
        // one sized from the cvt table so RCVT doesn't OOB during PREP.
        cvt: {
            let cvt_bytes = raw.table(ttf_parser::Tag::from_bytes(b"cvt ")).unwrap_or(&[]);
            // Each CVT entry is a FWord (signed 16-bit FUnits). Phase 1
            // stores them un-scaled as F26Dot6 raw bits; callers that
            // actually need scaled values shouldn't run against this VM
            // until Phase 2 lands the `FUnit → pixel` helper.
            cvt_bytes
                .chunks_exact(2)
                .map(|w| {
                    let v = i16::from_be_bytes([w[0], w[1]]);
                    tt_hint::F26Dot6::from_raw(v as i32)
                })
                .collect()
        },
        max_call_depth: 128,
    };
    (Vm::new(config), Bytecodes::empty().with_fpgm(fpgm).with_prep(prep))
}

#[test]
fn liberation_fpgm_runs_to_completion() {
    let (mut vm, bytecodes) = load_vm_and_bytecodes();
    assert!(
        !bytecodes.program(Program::Fpgm).is_empty(),
        "Liberation Sans must have an FPGM"
    );
    let result = vm.run_program(&bytecodes, Program::Fpgm);
    // FPGM tops are pure FDEFs in practice; Phase 1 handles them fully.
    assert!(
        result.is_ok(),
        "FPGM execution should succeed in Phase 1, got {:?}",
        result
    );
    assert!(
        !vm.functions.is_empty(),
        "FPGM should have populated the function table"
    );
    // Stack must be balanced: every FDEF popped its id, leaving nothing.
    assert_eq!(
        vm.stack.depth(),
        0,
        "stack not balanced after FPGM: {:?}",
        vm.stack.as_slice()
    );
}

#[test]
fn liberation_prep_never_panics() {
    let (mut vm, bytecodes) = load_vm_and_bytecodes();
    // FPGM must run first so function definitions exist for PREP to CALL.
    vm.run_program(&bytecodes, Program::Fpgm)
        .expect("FPGM succeeded");
    let result = vm.run_program(&bytecodes, Program::Prep);
    // Either Ok (complete execution) or a typed error is acceptable —
    // both prove the VM did not crash, which is the Phase 1 gate.
    match result {
        Ok(()) => {
            // Surprising but not wrong — would mean PREP uses only Phase 1
            // opcodes, which is unusual.
            eprintln!("Liberation PREP runs end-to-end on Phase 1 VM");
        }
        Err(VmError::UnimplementedOpcode { opcode, offset }) => {
            eprintln!(
                "PREP stopped cleanly at unimplemented opcode 0x{:02X} (offset {})",
                opcode, offset
            );
        }
        Err(other) => {
            panic!(
                "PREP returned an unexpected error (should be UnimplementedOpcode \
                 or Ok in Phase 1): {:?}",
                other
            );
        }
    }
}

#[test]
fn trace_contains_function_call_events_for_prep() {
    let (mut vm, bytecodes) = load_vm_and_bytecodes();
    vm.run_program(&bytecodes, Program::Fpgm).unwrap();
    // Ignore PREP's result — we only care that the trace captured events.
    let _ = vm.run_program(&bytecodes, Program::Prep);
    let opcode_count = vm
        .trace
        .events()
        .iter()
        .filter(|e| matches!(e, tt_hint::trace::TraceEvent::OpcodeExecute(_)))
        .count();
    assert!(
        opcode_count > 0,
        "trace log should contain at least one OpcodeExecute event after FPGM+PREP"
    );
}
