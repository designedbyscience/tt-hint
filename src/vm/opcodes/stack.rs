//! Stack opcodes: PUSHB[n], PUSHW[n], NPUSHB, NPUSHW, DUP, POP, CLEAR,
//! SWAP, DEPTH, CINDEX, MINDEX, ROLL.

use crate::vm::error::VmError;
use crate::vm::interpreter::Frame;
use crate::vm::Vm;

/// NPUSHB (0x40): read one count byte, then push that many unsigned bytes
/// onto the stack as zero-extended i32s.
pub(crate) fn npushb(vm: &mut Vm, frame: &mut Frame<'_>, offset: usize) -> Result<(), VmError> {
    let n = frame.read_byte()? as usize;
    for _ in 0..n {
        let b = frame.read_byte()?;
        vm.stack.push(b as i32, offset)?;
    }
    Ok(())
}

/// NPUSHW (0x41): read one count byte, then push that many signed 16-bit
/// big-endian words onto the stack as sign-extended i32s.
pub(crate) fn npushw(vm: &mut Vm, frame: &mut Frame<'_>, offset: usize) -> Result<(), VmError> {
    let n = frame.read_byte()? as usize;
    for _ in 0..n {
        let w = frame.read_word_be()? as i32;
        vm.stack.push(w, offset)?;
    }
    Ok(())
}

/// PUSHB[abc] (0xB0..=0xB7): the low three bits of the opcode encode
/// `count - 1`, so up to 8 unsigned bytes are pushed inline.
pub(crate) fn pushb(
    vm: &mut Vm,
    frame: &mut Frame<'_>,
    opcode: u8,
    offset: usize,
) -> Result<(), VmError> {
    let n = (opcode - 0xB0) as usize + 1;
    for _ in 0..n {
        let b = frame.read_byte()?;
        vm.stack.push(b as i32, offset)?;
    }
    Ok(())
}

/// PUSHW[abc] (0xB8..=0xBF): like PUSHB but signed 16-bit big-endian words.
pub(crate) fn pushw(
    vm: &mut Vm,
    frame: &mut Frame<'_>,
    opcode: u8,
    offset: usize,
) -> Result<(), VmError> {
    let n = (opcode - 0xB8) as usize + 1;
    for _ in 0..n {
        let w = frame.read_word_be()? as i32;
        vm.stack.push(w, offset)?;
    }
    Ok(())
}

pub(crate) fn dup(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    vm.stack.dup(offset)
}

pub(crate) fn pop(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    vm.stack.pop(offset).map(|_| ())
}

pub(crate) fn clear(vm: &mut Vm) -> Result<(), VmError> {
    vm.stack.clear();
    Ok(())
}

pub(crate) fn swap(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    vm.stack.swap(offset)
}

pub(crate) fn depth(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let d = vm.stack.depth() as i32;
    vm.stack.push(d, offset)
}

pub(crate) fn cindex(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let n = vm.stack.pop(offset)?;
    vm.stack.cindex(n, offset)
}

pub(crate) fn mindex(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let n = vm.stack.pop(offset)?;
    vm.stack.mindex(n, offset)
}

pub(crate) fn roll(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    vm.stack.roll(offset)
}
