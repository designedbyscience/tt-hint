//! CVT opcodes: RCVT (read), WCVTP (write in pixels), WCVTF (write in
//! FUnits). Phase 1 treats WCVTF as WCVTP — the FUnit-to-pixel scaling
//! happens in `Vm::new` at CVT load time, not at WCVTF time, so for now
//! both writers store raw `F26Dot6` values. Phase 2 will revisit when
//! arithmetic opcodes actually need the two forms to differ.

use crate::f26dot6::F26Dot6;
use crate::trace::{CvtRead, CvtWrite, TraceEvent};
use crate::vm::error::VmError;
use crate::vm::Vm;

/// RCVT (0x45): pop an index, push `cvt[index]` as a raw 26.6 integer.
pub(crate) fn rcvt(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let index = vm.stack.pop(offset)?;
    if index < 0 {
        return Err(VmError::CvtOutOfRange {
            index: index as usize,
            capacity: vm.cvt.capacity(),
            offset,
        });
    }
    let value = vm.cvt.read(index as usize, offset)?;
    vm.trace_push(TraceEvent::CvtRead(CvtRead {
        index: index as u32,
        value,
    }));
    vm.stack.push(value.raw(), offset)
}

/// WCVTP (0x44): pop a pixel value (raw 26.6) and an index; write to CVT.
pub(crate) fn wcvtp(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let value_raw = vm.stack.pop(offset)?;
    let index = vm.stack.pop(offset)?;
    write_cvt(vm, index, F26Dot6::from_raw(value_raw), offset)
}

/// WCVTF (0x70): pop a FUnit value and an index; write to CVT.
/// Phase 1 stores it raw (treating the FUnit as already pre-scaled).
/// Phase 2 will apply `FUnit → pixel` conversion using `ppem` / `upem`.
pub(crate) fn wcvtf(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let value_funits = vm.stack.pop(offset)? as i64;
    let index = vm.stack.pop(offset)?;
    // Scale from FUnits to F26Dot6 pixels: raw = funit * ppem * 64 / upem.
    let upem = vm.upem as i64;
    let ppem64 = vm.ppem as i64 * 64;
    let raw = if upem > 0 {
        (value_funits * ppem64 + upem / 2) / upem
    } else {
        value_funits // fallback if upem not set
    };
    write_cvt(vm, index, F26Dot6::from_raw(raw as i32), offset)
}

fn write_cvt(vm: &mut Vm, index: i32, value: F26Dot6, offset: usize) -> Result<(), VmError> {
    if index < 0 {
        return Err(VmError::CvtOutOfRange {
            index: index as usize,
            capacity: vm.cvt.capacity(),
            offset,
        });
    }
    let old_value = vm.cvt.write(index as usize, value, offset)?;
    vm.trace_push(TraceEvent::CvtWrite(CvtWrite {
        index: index as u32,
        old_value,
        new_value: value,
    }));
    Ok(())
}
