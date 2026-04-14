//! VM operand stack. Untyped 32-bit values, as per the TrueType spec —
//! callers interpret each word as i32, u32, or raw `F26Dot6` depending on
//! the opcode's semantics.

use crate::vm::error::VmError;

/// LIFO operand stack of `i32` values with a configured capacity.
///
/// Capacity comes from `maxp.maxStackElements` in the font and is enforced
/// so that a malformed or hostile font cannot exhaust memory by pushing in
/// a loop. Underflow and overflow both surface as typed `VmError`s with the
/// bytecode offset of the opcode that triggered them.
#[derive(Clone, Debug)]
pub struct Stack {
    values: Vec<i32>,
    capacity: usize,
}

impl Stack {
    pub fn new(capacity: usize) -> Self {
        Self {
            values: Vec::new(),
            capacity,
        }
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    pub fn depth(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    pub fn clear(&mut self) {
        self.values.clear();
    }

    /// Read-only view of the current stack from bottom to top.
    pub fn as_slice(&self) -> &[i32] {
        &self.values
    }

    /// Snapshot the stack for a trace event. Clones, so pre/post snapshots
    /// can be compared even after the opcode mutates the backing `Vec`.
    pub fn snapshot(&self) -> Vec<i32> {
        self.values.clone()
    }

    pub fn push(&mut self, v: i32, offset: usize) -> Result<(), VmError> {
        if self.values.len() >= self.capacity {
            return Err(VmError::StackOverflow {
                capacity: self.capacity,
                offset,
            });
        }
        self.values.push(v);
        Ok(())
    }

    pub fn pop(&mut self, offset: usize) -> Result<i32, VmError> {
        self.values
            .pop()
            .ok_or(VmError::StackUnderflow { offset })
    }

    /// Pop and interpret as an unsigned u32 (reinterpret bits — TrueType
    /// spec treats all stack values as 32-bit so sign is context-dependent).
    pub fn pop_u32(&mut self, offset: usize) -> Result<u32, VmError> {
        self.pop(offset).map(|v| v as u32)
    }

    /// Pop and require a non-negative count, converting to `usize`.
    pub fn pop_count(&mut self, offset: usize) -> Result<usize, VmError> {
        let v = self.pop(offset)?;
        if v < 0 {
            return Err(VmError::NegativeCount { offset });
        }
        Ok(v as usize)
    }

    /// Peek the value at position `n` from the top (1-indexed, matching
    /// TrueType's CINDEX/MINDEX semantics).
    pub fn peek_from_top(&self, n: usize, offset: usize) -> Result<i32, VmError> {
        if n == 0 || n > self.values.len() {
            return Err(VmError::StackUnderflow { offset });
        }
        Ok(self.values[self.values.len() - n])
    }

    /// CINDEX: copy the value at position `n` from the top onto the top.
    pub fn cindex(&mut self, n: i32, offset: usize) -> Result<(), VmError> {
        if n <= 0 {
            return Err(VmError::InvalidStackIndex { index: n, offset });
        }
        let idx = n as usize;
        if idx > self.values.len() {
            return Err(VmError::StackUnderflow { offset });
        }
        let value = self.values[self.values.len() - idx];
        self.push(value, offset)
    }

    /// MINDEX: move the value at position `n` from the top to the top,
    /// removing it from its original position.
    pub fn mindex(&mut self, n: i32, offset: usize) -> Result<(), VmError> {
        if n <= 0 {
            return Err(VmError::InvalidStackIndex { index: n, offset });
        }
        let idx = n as usize;
        if idx > self.values.len() {
            return Err(VmError::StackUnderflow { offset });
        }
        let pos = self.values.len() - idx;
        let value = self.values.remove(pos);
        // Push doesn't need a capacity check because we just removed one.
        self.values.push(value);
        Ok(())
    }

    /// DUP: duplicate the top value.
    pub fn dup(&mut self, offset: usize) -> Result<(), VmError> {
        let top = *self
            .values
            .last()
            .ok_or(VmError::StackUnderflow { offset })?;
        self.push(top, offset)
    }

    /// SWAP: swap the top two values.
    pub fn swap(&mut self, offset: usize) -> Result<(), VmError> {
        let len = self.values.len();
        if len < 2 {
            return Err(VmError::StackUnderflow { offset });
        }
        self.values.swap(len - 1, len - 2);
        Ok(())
    }

    /// ROLL: rotate the top three values. Matches FreeType's `ttinterp.c`
    /// semantics: old (..., C, B, A) becomes (..., B, A, C) — i.e. the
    /// third-from-top is lifted to the top.
    pub fn roll(&mut self, offset: usize) -> Result<(), VmError> {
        let len = self.values.len();
        if len < 3 {
            return Err(VmError::StackUnderflow { offset });
        }
        let a = self.values[len - 1];
        let b = self.values[len - 2];
        let c = self.values[len - 3];
        self.values[len - 1] = c;
        self.values[len - 2] = a;
        self.values[len - 3] = b;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_pop_roundtrip() {
        let mut s = Stack::new(16);
        s.push(10, 0).unwrap();
        s.push(20, 0).unwrap();
        assert_eq!(s.depth(), 2);
        assert_eq!(s.pop(0).unwrap(), 20);
        assert_eq!(s.pop(0).unwrap(), 10);
        assert!(matches!(s.pop(0), Err(VmError::StackUnderflow { .. })));
    }

    #[test]
    fn overflow_fires_at_capacity() {
        let mut s = Stack::new(2);
        s.push(1, 0).unwrap();
        s.push(2, 0).unwrap();
        assert!(matches!(
            s.push(3, 10),
            Err(VmError::StackOverflow { capacity: 2, offset: 10 })
        ));
    }

    #[test]
    fn dup_swap_roll() {
        let mut s = Stack::new(8);
        s.push(1, 0).unwrap();
        s.push(2, 0).unwrap();
        s.push(3, 0).unwrap();
        // dup
        s.dup(0).unwrap();
        assert_eq!(s.as_slice(), &[1, 2, 3, 3]);
        // swap
        s.swap(0).unwrap();
        assert_eq!(s.as_slice(), &[1, 2, 3, 3]); // same because both are 3
        // pop one and redo to get a visible swap
        s.pop(0).unwrap();
        s.swap(0).unwrap();
        assert_eq!(s.as_slice(), &[1, 3, 2]);
        // roll: old (1, 3, 2) → new (3, 2, 1)
        s.roll(0).unwrap();
        assert_eq!(s.as_slice(), &[3, 2, 1]);
    }

    #[test]
    fn cindex_copies_mindex_moves() {
        let mut s = Stack::new(8);
        for v in [10, 20, 30, 40] {
            s.push(v, 0).unwrap();
        }
        // CINDEX 2 → copy second-from-top (30) onto top
        s.cindex(2, 0).unwrap();
        assert_eq!(s.as_slice(), &[10, 20, 30, 40, 30]);
        // MINDEX 3 → move third-from-top (the middle 30) to top, removing it
        s.mindex(3, 0).unwrap();
        assert_eq!(s.as_slice(), &[10, 20, 40, 30, 30]);
    }

    #[test]
    fn cindex_out_of_range_errors() {
        let mut s = Stack::new(4);
        s.push(1, 0).unwrap();
        assert!(matches!(s.cindex(2, 0), Err(VmError::StackUnderflow { .. })));
        assert!(matches!(
            s.cindex(0, 0),
            Err(VmError::InvalidStackIndex { index: 0, .. })
        ));
        assert!(matches!(
            s.cindex(-1, 0),
            Err(VmError::InvalidStackIndex { index: -1, .. })
        ));
    }

    #[test]
    fn pop_count_rejects_negative() {
        let mut s = Stack::new(4);
        s.push(-1, 0).unwrap();
        assert!(matches!(
            s.pop_count(5),
            Err(VmError::NegativeCount { offset: 5 })
        ));
    }

    #[test]
    fn clear_and_snapshot() {
        let mut s = Stack::new(4);
        s.push(1, 0).unwrap();
        s.push(2, 0).unwrap();
        let snap = s.snapshot();
        s.clear();
        assert!(s.is_empty());
        assert_eq!(snap, vec![1, 2]); // snapshot wasn't affected
    }
}
