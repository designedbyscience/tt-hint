//! DELTA opcodes: DELTAP1-3 (point exceptions) and DELTAC1-3 (CVT exceptions).
//!
//! DELTAs apply pixel-specific adjustments at particular ppem values. Each
//! takes 2n+1 values from the stack: n (arg, point/cvt) pairs plus a count.
//! The `arg` byte encodes both the ppem (relative to `delta_base`) and the
//! step magnitude (in 1/(2^delta_shift) pixel increments).

use crate::f26dot6::F26Dot6;
use crate::trace::{Axis, CvtWrite, OpcodeCause, PointMove, TraceEvent, Zone as TraceZone};
use crate::vm::error::VmError;
use crate::vm::graphics_state::ZonePointer;
use crate::vm::zone;
use crate::vm::Vm;

/// DELTAP1 (0x5D), DELTAP2 (0x71), DELTAP3 (0x72): per-ppem point moves.
/// The three variants differ only in the ppem range offset:
///   DELTAP1: delta_base + 0..15
///   DELTAP2: delta_base + 16..31
///   DELTAP3: delta_base + 32..47
pub(crate) fn deltap(vm: &mut Vm, opcode: u8, offset: usize) -> Result<(), VmError> {
    let range_offset = match opcode {
        0x5D => 0u32,
        0x71 => 16,
        0x72 => 32,
        _ => 0,
    };
    let n = vm.stack.pop(offset)? as usize;
    let zp0 = vm.graphics_state.zp0;
    let ppem = vm.ppem as u32;
    let delta_base = vm.graphics_state.delta_base;
    let delta_shift = vm.graphics_state.delta_shift;

    let fv = vm.graphics_state.freedom_vector;
    let fdp = zone::f_dot_p(fv, vm.graphics_state.projection_vector);
    let tz = match zp0 {
        ZonePointer::Twilight => TraceZone::Twilight,
        ZonePointer::Glyph => TraceZone::Glyph,
    };
    // FreeType's backward compatibility mode (TT_SUPPORT_SUBPIXEL_HINTING_MINIMAL):
    // DELTAP only moves points that are already touched on the relevant axis.
    // backward_compatibility is ENABLED when INSTCTRL bit 2 is NOT set.
    let backward_compat = vm.graphics_state.instruct_control & 0x04 == 0;

    for _ in 0..n {
        // DELTAP pop order: point_idx first (top), arg second (below).
        // FreeType: A = *(--args) [point], B = *(--args) [arg].
        // This matches DELTAC's order (cvt_idx first, arg second).
        let pt_idx = vm.stack.pop(offset)? as usize;
        let arg = vm.stack.pop(offset)? as u32;

        let ppem_rel = (arg >> 4) & 0xF;
        let target_ppem = delta_base + range_offset + ppem_rel;

        if ppem != target_ppem {
            continue;
        }

        let step = decode_delta_step(arg, delta_shift);

        // In backward compatibility mode, skip DELTAP on untouched points.
        // This matches FreeType's behavior under TT_SUPPORT_SUBPIXEL_HINTING_MINIMAL.
        if backward_compat && zp0 == ZonePointer::Glyph {
            if let Some(p) = vm.zone_point(zp0, pt_idx) {
                let dominated_by_y = fv.y != 0;
                if dominated_by_y && !p.touched_y {
                    continue;
                }
                if !dominated_by_y && fv.x != 0 && !p.touched_x {
                    continue;
                }
            }
        }

        let compat = vm.backward_compat();
        let (old_snap, new_snap) = if let Some(p) = vm.zone_point_mut(zp0, pt_idx) {
            let old_snap = *p;
            zone::move_point(fv, fdp, p, step, compat);
            (old_snap, *p)
        } else {
            continue;
        };
        if old_snap.current_x != new_snap.current_x {
            vm.trace.push(TraceEvent::PointMove(PointMove {
                zone: tz,
                point_index: pt_idx as u32,
                axis: Axis::X,
                old: old_snap.current_x,
                new: new_snap.current_x,
                cause: OpcodeCause::Delta,
            }));
        }
        if old_snap.current_y != new_snap.current_y {
            vm.trace.push(TraceEvent::PointMove(PointMove {
                zone: tz,
                point_index: pt_idx as u32,
                axis: Axis::Y,
                old: old_snap.current_y,
                new: new_snap.current_y,
                cause: OpcodeCause::Delta,
            }));
        }
    }
    Ok(())
}

/// DELTAC1 (0x73), DELTAC2 (0x74), DELTAC3 (0x75): per-ppem CVT adjustments.
pub(crate) fn deltac(vm: &mut Vm, opcode: u8, offset: usize) -> Result<(), VmError> {
    let range_offset = match opcode {
        0x73 => 0u32,
        0x74 => 16,
        0x75 => 32,
        _ => 0,
    };
    let n = vm.stack.pop(offset)? as usize;
    let ppem = vm.ppem as u32;
    let delta_base = vm.graphics_state.delta_base;
    let delta_shift = vm.graphics_state.delta_shift;

    for _ in 0..n {
        // DELTAC pop order: cvt_idx first (top), arg second (below).
        // This is the OPPOSITE of DELTAP (which pops arg first, pt_idx second).
        // FreeType: A = *(--args) [cvt_idx], B = *(--args) [arg_byte].
        let cvt_idx = vm.stack.pop(offset)? as usize;
        let arg = vm.stack.pop(offset)? as u32;

        let ppem_rel = (arg >> 4) & 0xF;
        let target_ppem = delta_base + range_offset + ppem_rel;

        if ppem != target_ppem {
            continue;
        }

        let step = decode_delta_step(arg, delta_shift);
        let old_value = vm.cvt.read(cvt_idx, offset)?;
        let new_value = old_value + step;
        vm.cvt.write(cvt_idx, new_value, offset)?;
        vm.trace.push(TraceEvent::CvtWrite(CvtWrite {
            index: cvt_idx as u32,
            old_value,
            new_value,
        }));
    }
    Ok(())
}

/// Decode the step magnitude from the low 4 bits of a delta arg.
/// Steps are 1/(2^delta_shift) pixel increments, signed:
///   bits 0..7 → -8, -7, ..., -1, 1, 2, ..., 8
fn decode_delta_step(arg: u32, delta_shift: u32) -> F26Dot6 {
    let selector = (arg & 0xF) as i32;
    let step = if selector < 8 {
        -(8 - selector)
    } else {
        selector - 7
    };
    // Convert from delta units to F26Dot6: each unit = 64 >> delta_shift.
    let raw = (step as i64 * 64) >> delta_shift;
    F26Dot6::from_raw(raw as i32)
}
