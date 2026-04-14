//! Rounding-state opcodes and the ROUND/NROUND opcode pair.
//!
//! Rounding-state setters (RTG, RTHG, etc.) update `GraphicsState::round_state`.
//! SROUND/S45ROUND decode their operand into period/phase/threshold per
//! FreeType's `SetSuperRound` and store the decoded triple in the
//! `RoundState::Super` / `RoundState::Super45` arms.
//!
//! ROUND applies the current round state to a value on the stack. NROUND
//! is a no-op (returns the value unchanged), but the opcode still pops and
//! pushes so the stack is balanced.

use crate::f26dot6::{F26Dot6, RoundState};
use crate::vm::error::VmError;
use crate::vm::Vm;

// ---------------------------------------------------------------------------
// Simple round-state setters (no operand — just set gs.round_state)
// ---------------------------------------------------------------------------

pub(crate) fn rtg(vm: &mut Vm) -> Result<(), VmError> {
    vm.graphics_state.round_state = RoundState::ToGrid;
    Ok(())
}

pub(crate) fn rthg(vm: &mut Vm) -> Result<(), VmError> {
    vm.graphics_state.round_state = RoundState::ToHalfGrid;
    Ok(())
}

pub(crate) fn rtdg(vm: &mut Vm) -> Result<(), VmError> {
    vm.graphics_state.round_state = RoundState::ToDoubleGrid;
    Ok(())
}

pub(crate) fn rdtg(vm: &mut Vm) -> Result<(), VmError> {
    vm.graphics_state.round_state = RoundState::DownToGrid;
    Ok(())
}

pub(crate) fn rutg(vm: &mut Vm) -> Result<(), VmError> {
    vm.graphics_state.round_state = RoundState::UpToGrid;
    Ok(())
}

pub(crate) fn roff(vm: &mut Vm) -> Result<(), VmError> {
    vm.graphics_state.round_state = RoundState::Off;
    Ok(())
}

// ---------------------------------------------------------------------------
// SROUND / S45ROUND: decode operand into Super { period, phase, threshold }
// ---------------------------------------------------------------------------

/// SROUND (0x76): pop a selector byte, decode into period/phase/threshold,
/// and set round_state to `Super`.
pub(crate) fn sround(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let selector = vm.stack.pop(offset)?;
    let (period, phase, threshold) = decode_super_round(0x4000, selector);
    vm.graphics_state.round_state = RoundState::Super {
        period,
        phase,
        threshold,
    };
    Ok(())
}

/// S45ROUND (0x77): like SROUND but the grid period is sqrt(2)/2 in 2.14
/// fixed point (0x2D41).
pub(crate) fn s45round(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let selector = vm.stack.pop(offset)?;
    let (period, phase, threshold) = decode_super_round(0x2D41, selector);
    vm.graphics_state.round_state = RoundState::Super45 {
        period,
        phase,
        threshold,
    };
    Ok(())
}

/// FreeType's `SetSuperRound` (ttobjs.c) — transliterated to Rust.
///
/// `grid_period` is an F2Dot14 value: 0x4000 (= 1.0) for SROUND,
/// 0x2D41 (≈ sqrt(2)/2) for S45ROUND.
///
/// Returns `(period, phase, threshold)` as `F26Dot6` values suitable
/// for direct use by `F26Dot6::round_with`.
fn decode_super_round(grid_period: i64, selector: i32) -> (F26Dot6, F26Dot6, F26Dot6) {
    // Period selector: bits 7-6
    let period = match selector & 0xC0 {
        0x00 => grid_period / 2,
        0x40 => grid_period,
        0x80 => grid_period * 2,
        _    => grid_period * 2, // 0xC0 reserved; FreeType uses 2×
    };

    // Phase selector: bits 5-4
    let phase = match selector & 0x30 {
        0x00 => 0,
        0x10 => period / 4,
        0x20 => period / 2,
        _    => period * 3 / 4, // 0x30
    };

    // Threshold selector: bits 3-0
    let threshold = {
        let t = selector & 0x0F;
        if t == 0 {
            period - 1
        } else {
            ((t as i64) - 4) * period / 8
        }
    };

    // Convert from intermediate (F2Dot14-scaled) to F26Dot6 by dividing
    // by 256. This is the `exc->period /= 256` step in FreeType.
    (
        F26Dot6::from_raw((period / 256) as i32),
        F26Dot6::from_raw((phase / 256) as i32),
        F26Dot6::from_raw((threshold / 256) as i32),
    )
}

// ---------------------------------------------------------------------------
// ROUND / NROUND: apply (or skip) the current round state
// ---------------------------------------------------------------------------

/// ROUND[gray|black|white|reserved] (0x68..=0x6B): pop a 26.6 distance,
/// round it per the current round_state, and push the result. The
/// gray/black/white selector indicates the distance type for engine
/// compensation; Phase 2 ignores the selector bits and passes zero
/// compensation. Phase 5 will revisit if font parity requires it.
pub(crate) fn round(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let d = vm.stack.pop(offset)?;
    let rounded = F26Dot6::from_raw(d).round(vm.graphics_state.round_state);
    vm.stack.push(rounded.raw(), offset)
}

/// NROUND[gray|black|white|reserved] (0x6C..=0x6F): pop and push
/// unchanged. NROUND is effectively a "round with Off state" regardless
/// of the current round_state — a deliberate no-op that exists so
/// bytecode can mark distances as intentionally unrounded.
pub(crate) fn nround(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let d = vm.stack.pop(offset)?;
    vm.stack.push(d, offset)
}
