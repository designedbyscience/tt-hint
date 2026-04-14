//! VM storage area — a fixed-size indexed slot array of `i32` values that
//! lives for the duration of a font instance. Accessed via the RS / WS
//! opcodes (see `vm::opcodes::storage`).

use crate::vm::error::VmError;

/// Fixed-capacity storage area.
///
/// Size is determined at `Vm` construction from `maxp.maxStorage` (each
/// slot is one 32-bit word). Unlike the operand stack, storage indices
/// must be strictly less than capacity — there is no growth.
#[derive(Clone, Debug)]
pub struct Storage {
    slots: Vec<i32>,
}

impl Storage {
    pub fn new(capacity: usize) -> Self {
        Self {
            slots: vec![0; capacity],
        }
    }

    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    /// Read slot `index`. Used by the RS opcode.
    pub fn read(&self, index: usize, offset: usize) -> Result<i32, VmError> {
        self.slots
            .get(index)
            .copied()
            .ok_or(VmError::StorageOutOfRange {
                index,
                capacity: self.slots.len(),
                offset,
            })
    }

    /// Write slot `index`. Used by the WS opcode.
    pub fn write(&mut self, index: usize, value: i32, offset: usize) -> Result<(), VmError> {
        let capacity = self.slots.len();
        let slot = self.slots.get_mut(index).ok_or(VmError::StorageOutOfRange {
            index,
            capacity,
            offset,
        })?;
        *slot = value;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_write_roundtrip() {
        let mut s = Storage::new(4);
        s.write(2, 42, 0).unwrap();
        assert_eq!(s.read(2, 0).unwrap(), 42);
        // Unwritten slots are zero-initialized.
        assert_eq!(s.read(0, 0).unwrap(), 0);
    }

    #[test]
    fn out_of_range_errors() {
        let mut s = Storage::new(2);
        assert!(matches!(
            s.read(5, 10),
            Err(VmError::StorageOutOfRange {
                index: 5,
                capacity: 2,
                offset: 10
            })
        ));
        assert!(matches!(
            s.write(5, 0, 10),
            Err(VmError::StorageOutOfRange { .. })
        ));
    }
}
