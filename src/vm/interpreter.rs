//! Bytecode interpreter loop: fetch, decode, dispatch, trace.
//!
//! The interpreter walks a bytecode slice using a [`Frame`] that owns the
//! program type, a reference to the current bytecode, and the program
//! counter. It keeps the `&mut Vm` borrow disjoint from the immutable
//! `&Bytecodes` borrow — this is the split that lets CALL/LOOPCALL
//! construct a child frame pointing at a different bytecode slice without
//! fighting the borrow checker.

use crate::trace::{OpcodeExecute, Program, TraceEvent};
use crate::vm::bytecode::Bytecodes;
use crate::vm::error::VmError;
use crate::vm::opcodes::{
    arithmetic, control, cvt as cvt_op, delta, graphics, measure, point,
    rounding, stack as stack_op, storage,
};
use crate::vm::Vm;

// ---------------------------------------------------------------------------
// Opcode constants (subset needed by the interpreter core — individual
// handlers in `vm::opcodes::*` work from raw bytes too).
// ---------------------------------------------------------------------------

pub(crate) const OP_NPUSHB: u8 = 0x40;
pub(crate) const OP_NPUSHW: u8 = 0x41;
pub(crate) const OP_PUSHB_BASE: u8 = 0xB0; // 0xB0..=0xB7
pub(crate) const OP_PUSHB_LAST: u8 = 0xB7;
pub(crate) const OP_PUSHW_BASE: u8 = 0xB8; // 0xB8..=0xBF
pub(crate) const OP_PUSHW_LAST: u8 = 0xBF;
pub(crate) const OP_IF: u8 = 0x58;
pub(crate) const OP_ELSE: u8 = 0x1B;
pub(crate) const OP_EIF: u8 = 0x59;
pub(crate) const OP_FDEF: u8 = 0x2C;
pub(crate) const OP_ENDF: u8 = 0x2D;

// ---------------------------------------------------------------------------
// Frame
// ---------------------------------------------------------------------------

/// A single execution context — one instance of a running bytecode range.
///
/// Top-level calls to `run_program` use a frame that spans the entire
/// bytecode slice. Nested CALL/LOOPCALL invocations build a child frame
/// whose `start`/`end` point into the function body.
pub(crate) struct Frame<'a> {
    pub program: Program,
    pub bytecode: &'a [u8],
    pub pc: usize,
    pub end: usize,
}

impl<'a> Frame<'a> {
    /// Read the byte at `pc`, returning a `BytecodeTruncated` error if
    /// `pc` is at or past `end`. Used by opcode handlers that need to
    /// consume inline operand bytes.
    pub fn read_byte(&mut self) -> Result<u8, VmError> {
        if self.pc >= self.end {
            return Err(VmError::BytecodeTruncated {
                program: self.program,
                offset: self.pc,
            });
        }
        let b = self.bytecode[self.pc];
        self.pc += 1;
        Ok(b)
    }

    pub fn read_word_be(&mut self) -> Result<i16, VmError> {
        let hi = self.read_byte()? as i16;
        let lo = self.read_byte()? as i16;
        Ok((hi << 8) | lo)
    }
}

// ---------------------------------------------------------------------------
// instruction_length — used by skip_to when scanning past function bodies
// or unexecuted branches of an IF.
// ---------------------------------------------------------------------------

/// Byte length of the instruction beginning at `pc` in `bytecode`,
/// including any inline operand bytes for the PUSH family.
///
/// Returns `BytecodeTruncated` if the operand count byte of an NPUSH
/// instruction runs off the end of the slice.
pub(crate) fn instruction_length(
    program: Program,
    bytecode: &[u8],
    pc: usize,
) -> Result<usize, VmError> {
    if pc >= bytecode.len() {
        return Err(VmError::BytecodeTruncated { program, offset: pc });
    }
    let op = bytecode[pc];
    match op {
        OP_NPUSHB => {
            let n = *bytecode
                .get(pc + 1)
                .ok_or(VmError::BytecodeTruncated { program, offset: pc })?;
            Ok(2 + n as usize)
        }
        OP_NPUSHW => {
            let n = *bytecode
                .get(pc + 1)
                .ok_or(VmError::BytecodeTruncated { program, offset: pc })?;
            Ok(2 + 2 * n as usize)
        }
        OP_PUSHB_BASE..=OP_PUSHB_LAST => {
            let n = (op - OP_PUSHB_BASE) as usize + 1;
            Ok(1 + n)
        }
        OP_PUSHW_BASE..=OP_PUSHW_LAST => {
            let n = (op - OP_PUSHW_BASE) as usize + 1;
            Ok(1 + 2 * n)
        }
        _ => Ok(1),
    }
}

// ---------------------------------------------------------------------------
// skip_to — bytecode scanner used by IF (false-branch skip), ELSE
// (end-of-true-branch skip), and FDEF (body scan).
// ---------------------------------------------------------------------------

pub(crate) enum SkipMode {
    /// IF with false condition: find matching ELSE or EIF at depth 0.
    IfFalseBranch,
    /// End of true branch: find matching EIF at depth 0 (skipping any
    /// nested IF blocks inside the else body).
    ElseToEif,
    /// Scanning an FDEF body: find the ENDF that closes it.
    FdefToEndf,
}

/// Scan forward from `start` in `bytecode` until the target delimiter for
/// the given `mode` is reached. Returns the byte offset of the delimiter
/// (not past it); callers advance past if that's what they want.
pub(crate) fn skip_to(
    program: Program,
    bytecode: &[u8],
    mut pc: usize,
    end: usize,
    mode: SkipMode,
) -> Result<usize, VmError> {
    let mut depth: usize = 0;
    while pc < end {
        let op = bytecode[pc];
        let len = instruction_length(program, bytecode, pc)?;
        match mode {
            SkipMode::IfFalseBranch => {
                if op == OP_IF {
                    depth += 1;
                } else if op == OP_EIF {
                    if depth == 0 {
                        return Ok(pc);
                    }
                    depth -= 1;
                } else if op == OP_ELSE && depth == 0 {
                    return Ok(pc);
                }
            }
            SkipMode::ElseToEif => {
                if op == OP_IF {
                    depth += 1;
                } else if op == OP_EIF {
                    if depth == 0 {
                        return Ok(pc);
                    }
                    depth -= 1;
                }
            }
            SkipMode::FdefToEndf => {
                if op == OP_ENDF {
                    return Ok(pc);
                }
            }
        }
        pc += len;
    }
    Err(match mode {
        SkipMode::IfFalseBranch | SkipMode::ElseToEif => {
            VmError::UnbalancedIf { offset: start_of(bytecode, end) }
        }
        SkipMode::FdefToEndf => VmError::UnbalancedFdef {
            offset: start_of(bytecode, end),
        },
    })
}

fn start_of(_bytecode: &[u8], end: usize) -> usize {
    // The caller passes `end` as the frame end; the real "where did the
    // IF/FDEF start" is carried in a more precise error by the opcode
    // handler. This helper is a fallback for the rare truncated case.
    end
}

// ---------------------------------------------------------------------------
// run_frame / step / dispatch
// ---------------------------------------------------------------------------

pub(crate) fn run_frame(
    vm: &mut Vm,
    bytecodes: &Bytecodes,
    program: Program,
    start: usize,
    end: usize,
) -> Result<(), VmError> {
    let bytecode = bytecodes.program(program);
    if end > bytecode.len() {
        return Err(VmError::BytecodeTruncated { program, offset: end });
    }
    let mut frame = Frame {
        program,
        bytecode,
        pc: start,
        end,
    };
    while frame.pc < frame.end {
        step(vm, bytecodes, &mut frame)?;
    }
    Ok(())
}

fn step(vm: &mut Vm, bytecodes: &Bytecodes, frame: &mut Frame<'_>) -> Result<(), VmError> {
    let opcode_offset = frame.pc;
    let op = frame.bytecode[opcode_offset];
    frame.pc += 1;

    if vm.trace_enabled {
        let stack_before = vm.trace_stack_snapshot();
        dispatch(vm, bytecodes, frame, op, opcode_offset)?;
        let stack_after = vm.trace_stack_snapshot();
        vm.trace
            .push(TraceEvent::OpcodeExecute(OpcodeExecute {
                offset: opcode_offset as u32,
                opcode: op,
                stack_before,
                stack_after,
            }));
    } else {
        dispatch(vm, bytecodes, frame, op, opcode_offset)?;
    }
    Ok(())
}

fn dispatch(
    vm: &mut Vm,
    bytecodes: &Bytecodes,
    frame: &mut Frame<'_>,
    op: u8,
    offset: usize,
) -> Result<(), VmError> {
    match op {
        // Stack pushes
        OP_NPUSHB => stack_op::npushb(vm, frame, offset),
        OP_NPUSHW => stack_op::npushw(vm, frame, offset),
        OP_PUSHB_BASE..=OP_PUSHB_LAST => stack_op::pushb(vm, frame, op, offset),
        OP_PUSHW_BASE..=OP_PUSHW_LAST => stack_op::pushw(vm, frame, op, offset),
        // Stack manipulation
        0x20 => stack_op::dup(vm, offset),
        0x21 => stack_op::pop(vm, offset),
        0x22 => stack_op::clear(vm),
        0x23 => stack_op::swap(vm, offset),
        0x24 => stack_op::depth(vm, offset),
        0x25 => stack_op::cindex(vm, offset),
        0x26 => stack_op::mindex(vm, offset),
        0x8A => stack_op::roll(vm, offset),
        // Flow control
        OP_IF => control::op_if(vm, frame, offset),
        OP_ELSE => control::op_else(vm, frame, offset),
        OP_EIF => Ok(()), // no-op; structural marker
        0x1C => control::op_jmpr(vm, frame, offset),
        0x78 => control::op_jrot(vm, frame, offset),
        0x79 => control::op_jrof(vm, frame, offset),
        // Function management
        OP_FDEF => control::op_fdef(vm, frame, offset),
        OP_ENDF => control::op_endf(frame),
        0x2B => control::op_call(vm, bytecodes, frame, offset),
        0x2A => control::op_loopcall(vm, bytecodes, frame, offset),
        0x89 => control::op_idef(vm, frame, offset),
        0x4F => control::op_debug(vm, offset),
        // Storage
        0x43 => storage::rs(vm, offset),
        0x42 => storage::ws(vm, offset),
        // CVT
        0x45 => cvt_op::rcvt(vm, offset),
        0x44 => cvt_op::wcvtp(vm, offset),
        0x70 => cvt_op::wcvtf(vm, offset),
        // === Phase 2: Arithmetic ===
        0x60 => arithmetic::add(vm, offset),
        0x61 => arithmetic::sub(vm, offset),
        0x62 => arithmetic::div(vm, offset),
        0x63 => arithmetic::mul(vm, offset),
        0x64 => arithmetic::abs(vm, offset),
        0x65 => arithmetic::neg(vm, offset),
        0x66 => arithmetic::floor(vm, offset),
        0x67 => arithmetic::ceiling(vm, offset),
        0x8B => arithmetic::max(vm, offset),
        0x8C => arithmetic::min(vm, offset),
        // === Phase 2: Boolean / comparison ===
        0x50 => arithmetic::lt(vm, offset),
        0x51 => arithmetic::lteq(vm, offset),
        0x52 => arithmetic::gt(vm, offset),
        0x53 => arithmetic::gteq(vm, offset),
        0x54 => arithmetic::eq(vm, offset),
        0x55 => arithmetic::neq(vm, offset),
        0x56 => arithmetic::odd(vm, offset),
        0x57 => arithmetic::even(vm, offset),
        0x5A => arithmetic::and(vm, offset),
        0x5B => arithmetic::or(vm, offset),
        0x5C => arithmetic::not(vm, offset),
        // === Phase 2: Rounding state setters ===
        0x18 => rounding::rtg(vm),
        0x19 => rounding::rthg(vm),
        0x3D => rounding::rtdg(vm),
        0x7D => rounding::rdtg(vm),
        0x7C => rounding::rutg(vm),
        0x7A => rounding::roff(vm),
        0x76 => rounding::sround(vm, offset),
        0x77 => rounding::s45round(vm, offset),
        // === Phase 2: ROUND / NROUND ===
        0x68..=0x6B => rounding::round(vm, offset),
        0x6C..=0x6F => rounding::nround(vm, offset),
        // === Phase 2: Graphics state setters ===
        0x00..=0x01 => graphics::svtca(vm, op, offset),
        0x02..=0x03 => graphics::spvtca(vm, op, offset),
        0x04..=0x05 => graphics::sfvtca(vm, op, offset),
        0x0A => graphics::spvfs(vm, offset),
        0x0B => graphics::sfvfs(vm, offset),
        0x0C => graphics::gpv(vm, offset),
        0x0D => graphics::gfv(vm, offset),
        0x0E => graphics::sfvtpv(vm),
        0x10 => graphics::srp0(vm, offset),
        0x11 => graphics::srp1(vm, offset),
        0x12 => graphics::srp2(vm, offset),
        0x13 => graphics::szp0(vm, offset),
        0x14 => graphics::szp1(vm, offset),
        0x15 => graphics::szp2(vm, offset),
        0x16 => graphics::szps(vm, offset),
        0x17 => graphics::sloop(vm, offset),
        0x1A => graphics::smd(vm, offset),
        0x1D => graphics::scvtci(vm, offset),
        0x1E => graphics::sswci(vm, offset),
        0x1F => graphics::ssw(vm, offset),
        0x4D => graphics::flipon(vm),
        0x4E => graphics::flipoff(vm),
        0x5E => graphics::sdb(vm, offset),
        0x5F => graphics::sds(vm, offset),
        0x7E => graphics::sangw(vm, offset),
        0x7F => graphics::aa(vm, offset),
        0x85 => graphics::scanctrl(vm, offset),
        0x8D => graphics::scantype(vm, offset),
        0x8E => graphics::instctrl(vm, offset),
        // === Phase 2: Measurement ===
        0x4B => measure::mppem(vm, offset),
        0x4C => measure::mps(vm, offset),
        0x88 => measure::getinfo(vm, offset),
        // === Phase 3: Point-derived vector setters ===
        0x06..=0x07 => point::spvtl(vm, op, offset),
        0x08..=0x09 => point::sfvtl(vm, op, offset),
        0x86..=0x87 => point::sdpvtl(vm, op, offset),
        // === Phase 3: Point geometry ===
        0x0F => point::isect(vm, offset),
        0x27 => point::alignpts(vm, offset),
        0x29 => point::utp(vm, offset),
        0x2E..=0x2F => point::mdap(vm, op, offset),
        0x30..=0x31 => point::iup(vm, op, offset),
        0x32..=0x33 => point::shp(vm, op, offset),
        0x34..=0x35 => point::shc(vm, op, offset),
        0x36..=0x37 => point::shz(vm, op, offset),
        0x38 => point::shpix(vm, offset),
        0x39 => point::ip(vm, offset),
        0x3A..=0x3B => point::msirp(vm, op, offset),
        0x3C => point::alignrp(vm, offset),
        0x3E..=0x3F => point::miap(vm, op, offset),
        0x46..=0x47 => point::gc(vm, op, offset),
        0x48 => point::scfs(vm, offset),
        0x49..=0x4A => point::md(vm, op, offset),
        0x80 => point::flippt(vm, offset),
        0x81 => point::fliprgon(vm, offset),
        0x82 => point::fliprgoff(vm, offset),
        // === Phase 3: MDRP / MIRP (32 variants each) ===
        0xC0..=0xDF => point::mdrp(vm, op, offset),
        0xE0..=0xFF => point::mirp(vm, op, offset),
        // === Phase 3: DELTA ===
        0x5D => delta::deltap(vm, op, offset),
        0x71..=0x72 => delta::deltap(vm, op, offset),
        0x73..=0x75 => delta::deltac(vm, op, offset),
        _ => Err(VmError::UnimplementedOpcode { opcode: op, offset }),
    }
}

impl Vm {
    /// Snapshot the operand stack for a trace event. Only used by the
    /// interpreter's `step` loop — kept as an inherent method so the
    /// borrow stays local and doesn't clash with the stack-mutating
    /// dispatch call.
    fn trace_stack_snapshot(&self) -> Vec<i32> {
        self.stack.snapshot()
    }
}
