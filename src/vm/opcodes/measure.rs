//! Measurement opcodes: MPPEM, MPS, GETINFO.
//!
//! Phase 2 scope. GC (get coordinate) and MD (measure distance) need
//! point access and are deferred to Phase 3.

use crate::vm::error::VmError;
use crate::vm::Vm;

/// MPPEM (0x4B): push the current pixels-per-em value.
pub(crate) fn mppem(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    vm.stack.push(vm.ppem as i32, offset)
}

/// MPS (0x4C): push the current point size.
pub(crate) fn mps(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    vm.stack.push(vm.point_size as i32, offset)
}

/// GETINFO (0x88): pop a selector, push flags.
///
/// Emulates FreeType v40 with `TT_SUPPORT_SUBPIXEL_HINTING_MINIMAL`.
/// This is the modern rendering path used by FreeType >= 2.7.
///
/// Selector→result bit mapping (per FreeType's Ins_GETINFO in ttinterp.c):
///   bit 0  → version (result: 40 = TT_INTERPRETER_VERSION_40)
///   bit 1  → rotation (result bit 8: 0, we never rotate)
///   bit 2  → stretch (result bit 9: 0, we never stretch)
///   bit 5  → grayscale (result bit 12: 0 in v40 mode — grayscale=FALSE)
///   bit 6  → subpixel hinting (result bit 13: 1 in v40 non-mono)
///   bit 8  → vertical LCD (result bit 15: 0)
///   bit 10 → subpixel positioned (result bit 17: 1 in v40)
///   bit 11 → symmetrical smoothing (result bit 18: 1 in v40 non-mono)
pub(crate) fn getinfo(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let selector = vm.stack.pop(offset)?;
    let mut result: i32 = 0;

    // Bit 0: engine version
    if selector & 1 != 0 {
        result |= 40;
    }
    // Bit 1: rotation → 0
    // Bit 2: stretch → 0
    // Bit 5: grayscale — FALSE in v40 mode (FreeType sets grayscale=FALSE
    // when TT_INTERPRETER_VERSION_40 is active, even for FT_RENDER_MODE_NORMAL).
    // Only set if backward compat is explicitly disabled via INSTCTRL(3, 4).
    if selector & (1 << 5) != 0 {
        if vm.graphics_state.instruct_control & 0x04 != 0 {
            result |= 1 << 12;
        }
    }
    // Bit 6: subpixel hinting — always set in v40 non-mono mode.
    if selector & (1 << 6) != 0 {
        result |= 1 << 13;
    }
    // Bit 8: vertical LCD → 0 (we don't do LCD_V)
    // Bit 10: subpixel positioned — set in v40.
    if selector & (1 << 10) != 0 {
        result |= 1 << 17;
    }
    // Bit 11: symmetrical smoothing — set in v40 non-mono.
    if selector & (1 << 11) != 0 {
        result |= 1 << 18;
    }

    vm.stack.push(result, offset)
}
