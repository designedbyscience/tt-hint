//! Graphics state setter opcodes and vector getters/setters.
//!
//! Phase 2 implements axis-aligned setters (SVTCA, SPVTCA, SFVTCA),
//! stack-based vector setters (SPVFS, SFVFS), vector getters (GPV, GFV),
//! SFVTPV, and the numerous simple field setters (SRP0/1/2, SZP0/1/2,
//! SZPS, SLOOP, SMD, SCVTCI, SSWCI, SSW, SDB, SDS, FLIPON, FLIPOFF,
//! SCANCTRL, SCANTYPE, INSTCTRL, SANGW, AA).
//!
//! Point-derived vector opcodes (SPVTL, SFVTL, SDPVTL) need glyph/twilight
//! point access and are deferred to Phase 3.

use crate::f26dot6::F26Dot6;
use crate::trace::{GraphicsStateChange, TraceEvent};
use crate::vm::error::VmError;
use crate::vm::graphics_state::{UnitVector, ZonePointer};
use crate::vm::Vm;

// ---------------------------------------------------------------------------
// Axis-aligned vector setters
// ---------------------------------------------------------------------------

/// SVTCA[y] (0x00): set both projection and freedom vectors to the Y axis.
/// SVTCA[x] (0x01): set both to the X axis.
pub(crate) fn svtca(vm: &mut Vm, opcode: u8, _offset: usize) -> Result<(), VmError> {
    let vec = if opcode & 1 == 1 { UnitVector::X } else { UnitVector::Y };
    vm.graphics_state.projection_vector = vec;
    vm.graphics_state.freedom_vector = vec;
    vm.graphics_state.dual_projection_vector = vec;
    trace_gs(vm, "pv+fv", if opcode & 1 == 1 { "X" } else { "Y" });
    Ok(())
}

/// SPVTCA[y] (0x02) / SPVTCA[x] (0x03): set projection vector only.
pub(crate) fn spvtca(vm: &mut Vm, opcode: u8, _offset: usize) -> Result<(), VmError> {
    let vec = if opcode & 1 == 1 { UnitVector::X } else { UnitVector::Y };
    vm.graphics_state.projection_vector = vec;
    vm.graphics_state.dual_projection_vector = vec;
    trace_gs(vm, "pv", if opcode & 1 == 1 { "X" } else { "Y" });
    Ok(())
}

/// SFVTCA[y] (0x04) / SFVTCA[x] (0x05): set freedom vector only.
pub(crate) fn sfvtca(vm: &mut Vm, opcode: u8, _offset: usize) -> Result<(), VmError> {
    let vec = if opcode & 1 == 1 { UnitVector::X } else { UnitVector::Y };
    vm.graphics_state.freedom_vector = vec;
    trace_gs(vm, "fv", if opcode & 1 == 1 { "X" } else { "Y" });
    Ok(())
}

/// SFVTPV (0x0E): set freedom vector to current projection vector.
pub(crate) fn sfvtpv(vm: &mut Vm) -> Result<(), VmError> {
    vm.graphics_state.freedom_vector = vm.graphics_state.projection_vector;
    trace_gs(vm, "fv", "= pv");
    Ok(())
}

// ---------------------------------------------------------------------------
// Stack-based vector set/get
// ---------------------------------------------------------------------------

/// SPVFS (0x0A): pop (y, x) from stack, set projection vector.
/// Values are F2Dot14 (i16 range).
pub(crate) fn spvfs(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let y = vm.stack.pop(offset)? as i16;
    let x = vm.stack.pop(offset)? as i16;
    vm.graphics_state.projection_vector = UnitVector { x, y };
    vm.graphics_state.dual_projection_vector = UnitVector { x, y };
    Ok(())
}

/// SFVFS (0x0B): pop (y, x) from stack, set freedom vector.
pub(crate) fn sfvfs(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let y = vm.stack.pop(offset)? as i16;
    let x = vm.stack.pop(offset)? as i16;
    vm.graphics_state.freedom_vector = UnitVector { x, y };
    Ok(())
}

/// GPV (0x0C): push projection vector (x, y) onto stack.
pub(crate) fn gpv(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let pv = vm.graphics_state.projection_vector;
    vm.stack.push(pv.x as i32, offset)?;
    vm.stack.push(pv.y as i32, offset)
}

/// GFV (0x0D): push freedom vector (x, y) onto stack.
pub(crate) fn gfv(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let fv = vm.graphics_state.freedom_vector;
    vm.stack.push(fv.x as i32, offset)?;
    vm.stack.push(fv.y as i32, offset)
}

// ---------------------------------------------------------------------------
// Reference-point setters
// ---------------------------------------------------------------------------

pub(crate) fn srp0(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    vm.graphics_state.rp0 = vm.stack.pop(offset)? as u32;
    Ok(())
}

pub(crate) fn srp1(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    vm.graphics_state.rp1 = vm.stack.pop(offset)? as u32;
    Ok(())
}

pub(crate) fn srp2(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    vm.graphics_state.rp2 = vm.stack.pop(offset)? as u32;
    Ok(())
}

// ---------------------------------------------------------------------------
// Zone pointer setters
// ---------------------------------------------------------------------------

fn zone_from_value(v: i32) -> ZonePointer {
    if v == 0 {
        ZonePointer::Twilight
    } else {
        ZonePointer::Glyph
    }
}

pub(crate) fn szp0(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let v = vm.stack.pop(offset)?;
    vm.graphics_state.zp0 = zone_from_value(v);
    Ok(())
}

pub(crate) fn szp1(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let v = vm.stack.pop(offset)?;
    vm.graphics_state.zp1 = zone_from_value(v);
    Ok(())
}

pub(crate) fn szp2(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let v = vm.stack.pop(offset)?;
    vm.graphics_state.zp2 = zone_from_value(v);
    Ok(())
}

/// SZPS (0x16): set all three zone pointers at once.
pub(crate) fn szps(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let v = vm.stack.pop(offset)?;
    let zp = zone_from_value(v);
    vm.graphics_state.zp0 = zp;
    vm.graphics_state.zp1 = zp;
    vm.graphics_state.zp2 = zp;
    Ok(())
}

// ---------------------------------------------------------------------------
// Misc scalar setters
// ---------------------------------------------------------------------------

/// SLOOP (0x17): set the loop counter used by SHP, IP, FLIPPT, ALIGNRP.
pub(crate) fn sloop(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let v = vm.stack.pop(offset)?;
    vm.graphics_state.loop_counter = v.max(1) as u32;
    Ok(())
}

/// SMD (0x1A): set minimum_distance.
pub(crate) fn smd(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let v = vm.stack.pop(offset)?;
    vm.graphics_state.minimum_distance = F26Dot6::from_raw(v);
    Ok(())
}

/// SCVTCI (0x1D): set control_value_cut_in.
pub(crate) fn scvtci(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let v = vm.stack.pop(offset)?;
    vm.graphics_state.control_value_cut_in = F26Dot6::from_raw(v);
    Ok(())
}

/// SSWCI (0x1E): set single_width_cut_in.
pub(crate) fn sswci(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let v = vm.stack.pop(offset)?;
    vm.graphics_state.single_width_cut_in = F26Dot6::from_raw(v);
    Ok(())
}

/// SSW (0x1F): set single_width_value. The value is in FUnits (not pixels);
/// Phase 2 stores it raw and defers FUnit→pixel scaling to Phase 3.
pub(crate) fn ssw(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let v = vm.stack.pop(offset)?;
    vm.graphics_state.single_width_value = F26Dot6::from_raw(v);
    Ok(())
}

/// SDB (0x5E): set delta_base.
pub(crate) fn sdb(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let v = vm.stack.pop(offset)?;
    vm.graphics_state.delta_base = v as u32;
    Ok(())
}

/// SDS (0x5F): set delta_shift.
pub(crate) fn sds(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let v = vm.stack.pop(offset)?;
    vm.graphics_state.delta_shift = v as u32;
    Ok(())
}

/// FLIPON (0x4D): set auto_flip = true.
pub(crate) fn flipon(vm: &mut Vm) -> Result<(), VmError> {
    vm.graphics_state.auto_flip = true;
    Ok(())
}

/// FLIPOFF (0x4E): set auto_flip = false.
pub(crate) fn flipoff(vm: &mut Vm) -> Result<(), VmError> {
    vm.graphics_state.auto_flip = false;
    Ok(())
}

/// SCANCTRL (0x85): pop a value and set scan_control. Spec says the value
/// encodes threshold+flags; Phase 2 stores the raw value and defers
/// interpretation to the rasterizer (Phase 4).
pub(crate) fn scanctrl(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let v = vm.stack.pop(offset)?;
    vm.graphics_state.scan_control = v != 0;
    Ok(())
}

/// SCANTYPE (0x8D): pop a value and set scan_type.
pub(crate) fn scantype(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let v = vm.stack.pop(offset)?;
    vm.graphics_state.scan_type = v;
    Ok(())
}

/// INSTCTRL (0x8E): pop (selector, value). Sets instruct_control bits
/// and backward compatibility state.
pub(crate) fn instctrl(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let selector = vm.stack.pop(offset)?;
    let value = vm.stack.pop(offset)?;
    if selector >= 1 && selector <= 3 {
        let bit = 1 << (selector - 1);
        if value != 0 {
            vm.graphics_state.instruct_control |= bit;
        } else {
            vm.graphics_state.instruct_control &= !bit;
        }
    }
    // Selector 3: backward compatibility control.
    // FreeType: exc->backward_compatibility = (L & 4) ^ 4
    // L=0 (bit 2 clear) → backward_compat = 4 (enabled)
    // L=4 (bit 2 set)   → backward_compat = 0 (disabled, "native ClearType waiver")
    if selector == 3 {
        vm.backward_compat_state = if value & 4 != 0 { 0 } else { 0x4 };
    }
    Ok(())
}

/// SANGW (0x7E): set angle weight — deprecated and always a no-op in
/// modern interpreters (FreeType ignores it). Pop and discard.
pub(crate) fn sangw(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    vm.stack.pop(offset)?;
    Ok(())
}

/// AA (0x7F): adjust angle — also deprecated and a no-op. Pop and discard.
pub(crate) fn aa(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    vm.stack.pop(offset)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Trace helper
// ---------------------------------------------------------------------------

fn trace_gs(vm: &mut Vm, field: &'static str, desc: &str) {
    vm.trace
        .push(TraceEvent::GraphicsStateChange(GraphicsStateChange::new(
            field,
            desc.to_string(),
        )));
}
