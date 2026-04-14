//! Twilight zone — Zone 0 in TrueType terms. A fixed-size pool of synthetic
//! points that the hinting program can use as temporaries (e.g. to express
//! reference positions that don't exist in the glyph outline).
//!
//! Phase 1 only allocates the storage; the opcodes that move points into
//! and out of the twilight zone land in Phase 3.

use crate::f26dot6::F26Dot6;

/// One twilight-zone point. Matches the fields a glyph-outline point has
/// so that Phase 3 point opcodes can operate uniformly on either zone.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct TwilightPoint {
    pub original_x: F26Dot6,
    pub original_y: F26Dot6,
    pub current_x: F26Dot6,
    pub current_y: F26Dot6,
    pub touched_x: bool,
    pub touched_y: bool,
    pub on_curve: bool,
}

#[derive(Clone, Debug)]
pub struct Twilight {
    points: Vec<TwilightPoint>,
}

impl Twilight {
    pub fn new(capacity: usize) -> Self {
        Self {
            points: vec![TwilightPoint::default(); capacity],
        }
    }

    pub fn capacity(&self) -> usize {
        self.points.len()
    }

    pub fn points(&self) -> &[TwilightPoint] {
        &self.points
    }

    pub fn points_mut(&mut self) -> &mut [TwilightPoint] {
        &mut self.points
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twilight_is_zero_initialized() {
        let t = Twilight::new(8);
        assert_eq!(t.capacity(), 8);
        for p in t.points() {
            assert_eq!(p.original_x, F26Dot6::ZERO);
            assert_eq!(p.current_x, F26Dot6::ZERO);
            assert!(!p.touched_x);
        }
    }
}
