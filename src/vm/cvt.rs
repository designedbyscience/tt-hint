//! Control Value Table — font-provided hinted distances, scaled to the
//! current size during PREP and read/written by the RCVT/WCVTP/WCVTF
//! opcodes during hinting.
//!
//! Phase 1 treats the CVT as an indexed `F26Dot6` array. Loading CVT data
//! from a font and applying the ppem scale happens outside this module
//! (in the `Vm::new` constructor, which accepts a pre-scaled `Cvt`).

use crate::f26dot6::F26Dot6;
use crate::vm::error::VmError;

#[derive(Clone, Debug)]
pub struct Cvt {
    entries: Vec<F26Dot6>,
}

impl Cvt {
    pub fn new(entries: Vec<F26Dot6>) -> Self {
        Self { entries }
    }

    pub fn empty() -> Self {
        Self { entries: Vec::new() }
    }

    pub fn capacity(&self) -> usize {
        self.entries.len()
    }

    pub fn read(&self, index: usize, offset: usize) -> Result<F26Dot6, VmError> {
        self.entries
            .get(index)
            .copied()
            .ok_or(VmError::CvtOutOfRange {
                index,
                capacity: self.entries.len(),
                offset,
            })
    }

    pub fn write(
        &mut self,
        index: usize,
        value: F26Dot6,
        offset: usize,
    ) -> Result<F26Dot6, VmError> {
        let capacity = self.entries.len();
        let slot = self
            .entries
            .get_mut(index)
            .ok_or(VmError::CvtOutOfRange {
                index,
                capacity,
                offset,
            })?;
        let old = *slot;
        *slot = value;
        Ok(old)
    }

    pub fn as_slice(&self) -> &[F26Dot6] {
        &self.entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_old_value() {
        let mut cvt = Cvt::new(vec![F26Dot6::from_pixels(1), F26Dot6::from_pixels(2)]);
        assert_eq!(cvt.read(0, 0).unwrap(), F26Dot6::from_pixels(1));
        let old = cvt.write(0, F26Dot6::from_pixels(5), 0).unwrap();
        assert_eq!(old, F26Dot6::from_pixels(1));
        assert_eq!(cvt.read(0, 0).unwrap(), F26Dot6::from_pixels(5));
    }

    #[test]
    fn out_of_range_errors() {
        let mut cvt = Cvt::new(vec![F26Dot6::ZERO]);
        assert!(matches!(
            cvt.read(3, 12),
            Err(VmError::CvtOutOfRange {
                index: 3,
                capacity: 1,
                offset: 12
            })
        ));
        assert!(matches!(
            cvt.write(3, F26Dot6::ONE, 12),
            Err(VmError::CvtOutOfRange { .. })
        ));
    }
}
