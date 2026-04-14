//! TrueType VM graphics state. All fields exist with spec-mandated
//! defaults; Phase 2 wires the setter opcodes (SVTCA/SRPn/SLOOP/...) and
//! Phase 3 reads them in the point-manipulation opcodes (MIRP, MDRP, IP).
//!
//! The defaults here are the values the state holds _before_ PREP runs
//! (OpenType spec § TrueType instructions). PREP may modify them;
//! per-glyph execution starts from the post-PREP state with a few fields
//! (rp0/rp1/rp2, loop) reset to defaults.

use crate::f26dot6::{F26Dot6, RoundState};

/// A unit vector in 2.14 fixed-point form. Matches the storage format
/// TrueType uses for projection, freedom, and dual-projection vectors.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct UnitVector {
    pub x: i16,
    pub y: i16,
}

impl UnitVector {
    /// Unit-X axis, (1.0, 0.0) in 2.14 form.
    pub const X: Self = Self { x: 0x4000, y: 0 };
    /// Unit-Y axis, (0.0, 1.0) in 2.14 form.
    pub const Y: Self = Self { x: 0, y: 0x4000 };
}

impl Default for UnitVector {
    fn default() -> Self {
        UnitVector::X
    }
}

/// Zone pointer: 0 = twilight zone, 1 = glyph zone.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ZonePointer {
    Twilight,
    Glyph,
}

impl Default for ZonePointer {
    fn default() -> Self {
        ZonePointer::Glyph
    }
}

#[derive(Clone, Debug)]
pub struct GraphicsState {
    /// Projection vector — direction along which distances are measured.
    pub projection_vector: UnitVector,
    /// Dual-projection vector — used by SDPVTL etc.
    pub dual_projection_vector: UnitVector,
    /// Freedom vector — direction along which points are allowed to move.
    pub freedom_vector: UnitVector,

    /// Reference points (indices into the current zone).
    pub rp0: u32,
    pub rp1: u32,
    pub rp2: u32,

    /// Zone pointers used by point-manipulation opcodes.
    pub zp0: ZonePointer,
    pub zp1: ZonePointer,
    pub zp2: ZonePointer,

    /// Loop counter consumed by opcodes like SHP, IP, FLIPPT, ALIGNRP.
    pub loop_counter: u32,

    /// Current rounding mode.
    pub round_state: RoundState,

    /// Minimum distance enforced by MDRP/MIRP when rounding is on.
    pub minimum_distance: F26Dot6,

    /// CVT cut-in threshold for MIRP: if the difference between the CVT
    /// value and the measured distance is below this, the CVT value is
    /// used directly.
    pub control_value_cut_in: F26Dot6,

    /// Single-width cut-in threshold (used by SSW-adjacent opcodes).
    pub single_width_cut_in: F26Dot6,
    pub single_width_value: F26Dot6,

    /// Delta opcode base ppem and shift (SDB / SDS).
    pub delta_base: u32,
    pub delta_shift: u32,

    pub auto_flip: bool,
    pub scan_control: bool,
    pub scan_type: i32,
    pub instruct_control: i32,
}

impl Default for GraphicsState {
    fn default() -> Self {
        Self {
            projection_vector: UnitVector::X,
            dual_projection_vector: UnitVector::X,
            freedom_vector: UnitVector::X,
            rp0: 0,
            rp1: 0,
            rp2: 0,
            zp0: ZonePointer::Glyph,
            zp1: ZonePointer::Glyph,
            zp2: ZonePointer::Glyph,
            loop_counter: 1,
            round_state: RoundState::ToGrid,
            // 1 pixel in 26.6.
            minimum_distance: F26Dot6::ONE,
            // 17/16 pixels ≈ 68/64 raw = 17*4 = 68 — spec default.
            control_value_cut_in: F26Dot6::from_raw(68),
            single_width_cut_in: F26Dot6::ZERO,
            single_width_value: F26Dot6::ZERO,
            delta_base: 9,
            delta_shift: 3,
            auto_flip: true,
            scan_control: false,
            scan_type: 0,
            instruct_control: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_matches_spec() {
        let gs = GraphicsState::default();
        assert_eq!(gs.freedom_vector, UnitVector::X);
        assert_eq!(gs.projection_vector, UnitVector::X);
        assert_eq!(gs.loop_counter, 1);
        assert_eq!(gs.minimum_distance, F26Dot6::ONE);
        assert_eq!(gs.delta_base, 9);
        assert_eq!(gs.delta_shift, 3);
        assert!(gs.auto_flip);
        assert!(!gs.scan_control);
        assert_eq!(gs.round_state, RoundState::ToGrid);
        assert_eq!(gs.zp0, ZonePointer::Glyph);
    }

    #[test]
    fn unit_vector_constants_are_2_14_form() {
        assert_eq!(UnitVector::X.x, 0x4000);
        assert_eq!(UnitVector::X.y, 0);
        assert_eq!(UnitVector::Y.x, 0);
        assert_eq!(UnitVector::Y.y, 0x4000);
    }
}
