//! Arithmetic, boolean, and comparison opcodes.
//!
//! TrueType arithmetic operates on raw 26.6 integers (`i32`). The spec
//! treats them as signed; MUL and DIV follow F26Dot6 semantics (via
//! `F26Dot6::Mul` / `F26Dot6::Div`), while ADD/SUB are plain saturating
//! integer ops (they add/sub the raw 26.6 bits directly, same as F26Dot6
//! `impl Add`/`impl Sub`).
//!
//! Boolean ops treat zero as false, non-zero as true. Comparison ops push
//! 1 (true) or 0 (false). This matches FreeType.

use crate::f26dot6::F26Dot6;
use crate::vm::error::VmError;
use crate::vm::Vm;

// ---------------------------------------------------------------------------
// Arithmetic binary: pop 2, push 1
// ---------------------------------------------------------------------------

/// ADD (0x60): a + b (saturating).
pub(crate) fn add(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let b = vm.stack.pop(offset)?;
    let a = vm.stack.pop(offset)?;
    vm.stack.push(a.saturating_add(b), offset)
}

/// SUB (0x61): a - b (saturating). Stack: b on top, a below → push a - b.
pub(crate) fn sub(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let b = vm.stack.pop(offset)?;
    let a = vm.stack.pop(offset)?;
    vm.stack.push(a.saturating_sub(b), offset)
}

/// MUL (0x63): (a * b) / 64 with half-away-from-zero rounding (F26Dot6
/// multiplication). Uses i64 intermediate.
pub(crate) fn mul(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let b = vm.stack.pop(offset)?;
    let a = vm.stack.pop(offset)?;
    let result = (F26Dot6::from_raw(a) * F26Dot6::from_raw(b)).raw();
    vm.stack.push(result, offset)
}

/// DIV (0x62): (a << 6) / b with half-away-from-zero rounding (F26Dot6
/// division). Division by zero saturates with the sign of the numerator.
pub(crate) fn div(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let b = vm.stack.pop(offset)?;
    let a = vm.stack.pop(offset)?;
    let result = (F26Dot6::from_raw(a) / F26Dot6::from_raw(b)).raw();
    vm.stack.push(result, offset)
}

/// MAX (0x8B): push max(a, b).
pub(crate) fn max(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let b = vm.stack.pop(offset)?;
    let a = vm.stack.pop(offset)?;
    vm.stack.push(a.max(b), offset)
}

/// MIN (0x8C): push min(a, b).
pub(crate) fn min(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let b = vm.stack.pop(offset)?;
    let a = vm.stack.pop(offset)?;
    vm.stack.push(a.min(b), offset)
}

// ---------------------------------------------------------------------------
// Arithmetic unary: pop 1, push 1
// ---------------------------------------------------------------------------

/// ABS (0x64): push |a|.
pub(crate) fn abs(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let a = vm.stack.pop(offset)?;
    vm.stack.push(F26Dot6::from_raw(a).abs().raw(), offset)
}

/// NEG (0x65): push -a.
pub(crate) fn neg(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let a = vm.stack.pop(offset)?;
    vm.stack.push((-F26Dot6::from_raw(a)).raw(), offset)
}

/// FLOOR (0x66): push floor(a) (clear fractional 26.6 bits toward -∞).
pub(crate) fn floor(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let a = vm.stack.pop(offset)?;
    vm.stack.push(F26Dot6::from_raw(a).floor().raw(), offset)
}

/// CEILING (0x67): push ceil(a) (round fractional 26.6 bits toward +∞).
pub(crate) fn ceiling(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let a = vm.stack.pop(offset)?;
    vm.stack.push(F26Dot6::from_raw(a).ceil().raw(), offset)
}

// ---------------------------------------------------------------------------
// Boolean / comparison: pop 2 push 1 (or pop 1 push 1 for NOT)
// ---------------------------------------------------------------------------

fn bool_i32(b: bool) -> i32 {
    if b { 1 } else { 0 }
}

pub(crate) fn and(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let b = vm.stack.pop(offset)?;
    let a = vm.stack.pop(offset)?;
    vm.stack.push(bool_i32(a != 0 && b != 0), offset)
}

pub(crate) fn or(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let b = vm.stack.pop(offset)?;
    let a = vm.stack.pop(offset)?;
    vm.stack.push(bool_i32(a != 0 || b != 0), offset)
}

pub(crate) fn not(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let a = vm.stack.pop(offset)?;
    vm.stack.push(bool_i32(a == 0), offset)
}

pub(crate) fn lt(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let b = vm.stack.pop(offset)?;
    let a = vm.stack.pop(offset)?;
    vm.stack.push(bool_i32(a < b), offset)
}

pub(crate) fn lteq(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let b = vm.stack.pop(offset)?;
    let a = vm.stack.pop(offset)?;
    vm.stack.push(bool_i32(a <= b), offset)
}

pub(crate) fn gt(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let b = vm.stack.pop(offset)?;
    let a = vm.stack.pop(offset)?;
    vm.stack.push(bool_i32(a > b), offset)
}

pub(crate) fn gteq(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let b = vm.stack.pop(offset)?;
    let a = vm.stack.pop(offset)?;
    vm.stack.push(bool_i32(a >= b), offset)
}

pub(crate) fn eq(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let b = vm.stack.pop(offset)?;
    let a = vm.stack.pop(offset)?;
    vm.stack.push(bool_i32(a == b), offset)
}

pub(crate) fn neq(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let b = vm.stack.pop(offset)?;
    let a = vm.stack.pop(offset)?;
    vm.stack.push(bool_i32(a != b), offset)
}

/// ODD (0x56): round value using current round state, then push 1 if the
/// pixel value is odd, 0 otherwise.
pub(crate) fn odd(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let a = vm.stack.pop(offset)?;
    let rounded = F26Dot6::from_raw(a).round(vm.graphics_state.round_state);
    let pixel = rounded.to_pixels();
    vm.stack.push(bool_i32(pixel & 1 != 0), offset)
}

/// EVEN (0x57): round value using current round state, then push 1 if the
/// pixel value is even, 0 otherwise.
pub(crate) fn even(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let a = vm.stack.pop(offset)?;
    let rounded = F26Dot6::from_raw(a).round(vm.graphics_state.round_state);
    let pixel = rounded.to_pixels();
    vm.stack.push(bool_i32(pixel & 1 == 0), offset)
}
