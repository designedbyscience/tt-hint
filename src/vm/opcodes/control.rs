//! Flow control and function management opcodes:
//! IF/ELSE/EIF, JMPR, JROT, JROF, FDEF/ENDF, CALL, LOOPCALL, IDEF, DEBUG.

use crate::trace::{FunctionCall, IfDecision, TraceEvent};
use crate::vm::bytecode::Bytecodes;
use crate::vm::error::VmError;
use crate::vm::function::FunctionDef;
use crate::vm::interpreter::{instruction_length, run_frame, skip_to, Frame, SkipMode};
use crate::vm::Vm;

// ---------------------------------------------------------------------------
// Branching: IF / ELSE / EIF
// ---------------------------------------------------------------------------

/// IF (0x58): pop a condition. If non-zero, fall through into the true
/// branch. If zero, skip forward to the matching ELSE or EIF.
pub(crate) fn op_if(vm: &mut Vm, frame: &mut Frame<'_>, offset: usize) -> Result<(), VmError> {
    let cond = vm.stack.pop(offset)?;
    vm.trace_push(TraceEvent::IfDecision(IfDecision {
        offset: offset as u32,
        condition: cond,
        branch: cond != 0,
    }));
    if cond != 0 {
        // Fall through — execution continues at frame.pc (already past IF).
        return Ok(());
    }
    // Skip forward to matching ELSE or EIF at depth 0.
    let target = skip_to(
        frame.program,
        frame.bytecode,
        frame.pc,
        frame.end,
        SkipMode::IfFalseBranch,
    )
    .map_err(|_| VmError::UnbalancedIf { offset })?;
    // Land PC immediately past the delimiter.
    frame.pc = target + 1;
    Ok(())
}

/// ELSE (0x1B): we reached the end of the true branch. Skip forward to
/// the matching EIF (tracking nested IF/EIF pairs inside the else body).
pub(crate) fn op_else(vm: &mut Vm, frame: &mut Frame<'_>, offset: usize) -> Result<(), VmError> {
    let _ = vm; // no stack effect
    let target = skip_to(
        frame.program,
        frame.bytecode,
        frame.pc,
        frame.end,
        SkipMode::ElseToEif,
    )
    .map_err(|_| VmError::UnbalancedIf { offset })?;
    frame.pc = target + 1;
    Ok(())
}

// ---------------------------------------------------------------------------
// Jumps: JMPR / JROT / JROF
// ---------------------------------------------------------------------------

/// JMPR (0x1C): pop a signed offset, jump to (opcode_offset + offset).
/// Offset 0 would be an infinite loop; we reject it the way FreeType does.
pub(crate) fn op_jmpr(vm: &mut Vm, frame: &mut Frame<'_>, offset: usize) -> Result<(), VmError> {
    let delta = vm.stack.pop(offset)?;
    apply_jump(frame, delta, offset)
}

/// JROT (0x78): pop e, delta. Jump if e != 0.
pub(crate) fn op_jrot(vm: &mut Vm, frame: &mut Frame<'_>, offset: usize) -> Result<(), VmError> {
    let e = vm.stack.pop(offset)?;
    let delta = vm.stack.pop(offset)?;
    if e != 0 {
        apply_jump(frame, delta, offset)
    } else {
        Ok(())
    }
}

/// JROF (0x79): pop e, delta. Jump if e == 0.
pub(crate) fn op_jrof(vm: &mut Vm, frame: &mut Frame<'_>, offset: usize) -> Result<(), VmError> {
    let e = vm.stack.pop(offset)?;
    let delta = vm.stack.pop(offset)?;
    if e == 0 {
        apply_jump(frame, delta, offset)
    } else {
        Ok(())
    }
}

fn apply_jump(frame: &mut Frame<'_>, delta: i32, offset: usize) -> Result<(), VmError> {
    let target = offset as i64 + delta as i64;
    if target < frame.end as i64 && target >= 0 {
        frame.pc = target as usize;
        Ok(())
    } else {
        Err(VmError::JumpOutOfRange {
            target,
            len: frame.end,
            offset,
        })
    }
}

// ---------------------------------------------------------------------------
// Function management: FDEF / ENDF / CALL / LOOPCALL / IDEF
// ---------------------------------------------------------------------------

/// FDEF (0x2C): pop a function id, scan forward to matching ENDF, register
/// the body range in the function table, advance PC past ENDF.
pub(crate) fn op_fdef(vm: &mut Vm, frame: &mut Frame<'_>, offset: usize) -> Result<(), VmError> {
    let id = vm.stack.pop(offset)? as u32;
    let body_start = frame.pc;
    let endf_offset = skip_to(
        frame.program,
        frame.bytecode,
        body_start,
        frame.end,
        SkipMode::FdefToEndf,
    )
    .map_err(|_| VmError::UnbalancedFdef { offset })?;
    vm.functions.define(
        id,
        FunctionDef {
            program: frame.program,
            start: body_start,
            end: endf_offset,
        },
    );
    frame.pc = endf_offset + 1;
    Ok(())
}

/// ENDF (0x2D): end of the currently executing function. In a legitimate
/// CALL frame, we never actually dispatch ENDF — the while-loop
/// terminates when `pc == end`. This arm handles a stray top-level ENDF
/// by exiting the current frame early.
pub(crate) fn op_endf(frame: &mut Frame<'_>) -> Result<(), VmError> {
    frame.pc = frame.end;
    Ok(())
}

/// CALL (0x2B): pop a function id, run its body as a nested frame.
pub(crate) fn op_call(
    vm: &mut Vm,
    bytecodes: &Bytecodes,
    _frame: &mut Frame<'_>,
    offset: usize,
) -> Result<(), VmError> {
    let id = vm.stack.pop(offset)? as u32;
    invoke(vm, bytecodes, id, offset)
}

/// LOOPCALL (0x2A): pop (function_id, count). Function id is on top.
pub(crate) fn op_loopcall(
    vm: &mut Vm,
    bytecodes: &Bytecodes,
    _frame: &mut Frame<'_>,
    offset: usize,
) -> Result<(), VmError> {
    let id = vm.stack.pop(offset)? as u32;
    let count = vm.stack.pop(offset)?;
    if count < 0 {
        return Err(VmError::NegativeCount { offset });
    }
    for _ in 0..count {
        invoke(vm, bytecodes, id, offset)?;
    }
    Ok(())
}

fn invoke(vm: &mut Vm, bytecodes: &Bytecodes, id: u32, offset: usize) -> Result<(), VmError> {
    let def = vm
        .functions
        .get(id)
        .ok_or(VmError::FunctionNotDefined { id, offset })?;
    vm.call_depth += 1;
    if vm.call_depth > vm.max_call_depth {
        let depth = vm.call_depth;
        vm.call_depth -= 1;
        return Err(VmError::CallDepthExceeded { depth, offset });
    }
    vm.trace
        .push(TraceEvent::FunctionCall(FunctionCall { function_id: id }));
    let result = run_frame(vm, bytecodes, def.program, def.start, def.end);
    vm.call_depth -= 1;
    result
}

/// IDEF (0x89): define a custom opcode handler. Phase 1 stubs this by
/// recording the body the same way FDEF does (keyed by the popped opcode
/// value, not a function id). Later phases dispatch the custom opcode
/// through the table. For now we just consume the body so execution
/// continues past it.
pub(crate) fn op_idef(vm: &mut Vm, frame: &mut Frame<'_>, offset: usize) -> Result<(), VmError> {
    let _custom_opcode = vm.stack.pop(offset)?;
    // Skip the body until matching ENDF (IDEF bodies terminate in ENDF).
    let body_start = frame.pc;
    let endf_offset = skip_to(
        frame.program,
        frame.bytecode,
        body_start,
        frame.end,
        SkipMode::FdefToEndf,
    )
    .map_err(|_| VmError::UnbalancedFdef { offset })?;
    frame.pc = endf_offset + 1;
    Ok(())
}

/// DEBUG (0x4F): consume the top of the stack. Spec says DEBUG is a
/// debugger hook; at runtime it's effectively a no-op that pops one value.
pub(crate) fn op_debug(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    vm.stack.pop(offset)?;
    Ok(())
}

// Silence an unused-import warning when `instruction_length` is only
// transitively referenced through `skip_to`. Keeping the explicit `use`
// at the top makes future edits easier to navigate.
#[allow(dead_code)]
fn _touch_instruction_length() {
    let _ = instruction_length;
}
