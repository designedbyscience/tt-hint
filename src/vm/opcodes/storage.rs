//! Storage opcodes: RS (read storage) and WS (write storage).
//!
//! The storage area is an indexed array of untyped 32-bit values used by
//! TrueType programs as general-purpose persistent state across CVT/glyph
//! programs. Size is fixed at `Vm` construction from `maxp.maxStorage`.

use crate::vm::error::VmError;
use crate::vm::Vm;

/// RS (0x43): pop index, push storage[index].
pub(crate) fn rs(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let index = vm.stack.pop(offset)?;
    if index < 0 {
        return Err(VmError::StorageOutOfRange {
            index: index as usize,
            capacity: vm.storage.capacity(),
            offset,
        });
    }
    let value = vm.storage.read(index as usize, offset)?;
    vm.stack.push(value, offset)
}

/// WS (0x42): pop value, then index; write storage[index] = value.
/// Spec: index is top of stack, value is beneath it.
pub(crate) fn ws(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let value = vm.stack.pop(offset)?;
    let index = vm.stack.pop(offset)?;
    if index < 0 {
        return Err(VmError::StorageOutOfRange {
            index: index as usize,
            capacity: vm.storage.capacity(),
            offset,
        });
    }
    vm.storage.write(index as usize, value, offset)
}
