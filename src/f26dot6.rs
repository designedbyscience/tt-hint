//! `F26Dot6` — signed 26.6 fixed-point type used throughout the VM.
//!
//! 26 integer bits + 6 fractional bits stored in a single `i32`, matching
//! TrueType's native 1/64-pixel precision. Floating point is never used in
//! the arithmetic path; `to_f64` exists purely for trace output.
//!
//! Semantics are modeled on FreeType (`ftcalc.c`, `ttinterp.c`). Where this
//! type intentionally differs from spec ambiguities, FreeType wins per the
//! project's divergence policy (see `CLAUDE.md`).

use core::fmt;
use core::ops::{Add, AddAssign, Div, Mul, Neg, Sub, SubAssign};

#[cfg(feature = "trace")]
use serde::{Deserialize, Serialize};

/// A signed 26.6 fixed-point number.
#[derive(Copy, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[cfg_attr(feature = "trace", derive(Serialize, Deserialize))]
pub struct F26Dot6(i32);

impl F26Dot6 {
    /// `0.0` in 26.6.
    pub const ZERO: F26Dot6 = F26Dot6(0);
    /// `1.0` in 26.6.
    pub const ONE: F26Dot6 = F26Dot6(64);
    /// Smallest representable value.
    pub const MIN: F26Dot6 = F26Dot6(i32::MIN);
    /// Largest representable value.
    pub const MAX: F26Dot6 = F26Dot6(i32::MAX);

    /// Build from an integer pixel count.
    #[inline]
    pub const fn from_pixels(px: i32) -> Self {
        // Saturating shift-left so absurd pixel counts don't wrap.
        match px.checked_shl(6) {
            Some(v) => F26Dot6(v),
            None => {
                if px >= 0 {
                    F26Dot6(i32::MAX)
                } else {
                    F26Dot6(i32::MIN)
                }
            }
        }
    }

    /// Build from a raw 26.6 integer (the same layout FreeType uses on disk).
    #[inline]
    pub const fn from_raw(raw: i32) -> Self {
        F26Dot6(raw)
    }

    /// Alias matching the more specific name used in some callers.
    #[inline]
    pub const fn from_i26dot6(raw: i32) -> Self {
        F26Dot6(raw)
    }

    /// Return the raw 26.6 integer.
    #[inline]
    pub const fn raw(self) -> i32 {
        self.0
    }

    /// Floor to integer pixels. Uses arithmetic shift, so negative values
    /// round toward negative infinity (matching `FT_PIX_FLOOR >> 6`).
    #[inline]
    pub const fn to_pixels(self) -> i32 {
        self.0 >> 6
    }

    /// Convert to `f64` for debug and trace rendering only. **Never** use
    /// this in the arithmetic path — fixed-point is the only source of truth.
    #[inline]
    pub fn to_f64(self) -> f64 {
        self.0 as f64 / 64.0
    }

    #[inline]
    pub const fn abs(self) -> F26Dot6 {
        // Saturate to avoid the `i32::MIN.abs()` overflow trap.
        if self.0 == i32::MIN {
            F26Dot6(i32::MAX)
        } else if self.0 < 0 {
            F26Dot6(-self.0)
        } else {
            self
        }
    }

    #[inline]
    pub fn min(self, rhs: F26Dot6) -> F26Dot6 {
        F26Dot6(self.0.min(rhs.0))
    }

    #[inline]
    pub fn max(self, rhs: F26Dot6) -> F26Dot6 {
        F26Dot6(self.0.max(rhs.0))
    }

    /// Round toward negative infinity. Matches FreeType's `FT_PIX_FLOOR`.
    #[inline]
    pub const fn floor(self) -> F26Dot6 {
        F26Dot6(self.0 & !63)
    }

    /// Round toward positive infinity, saturating on overflow.
    #[inline]
    pub const fn ceil(self) -> F26Dot6 {
        match self.0.checked_add(63) {
            Some(v) => F26Dot6(v & !63),
            None => F26Dot6(i32::MAX & !63),
        }
    }

    /// Round half-away-from-zero to the nearest integer pixel. This is the
    /// semantics of TrueType's default "round to grid" mode.
    pub fn round_half_away_from_zero(self) -> F26Dot6 {
        if self.0 >= 0 {
            F26Dot6(((self.0 as i64 + 32) & !63).clamp(i32::MIN as i64, i32::MAX as i64) as i32)
        } else {
            let neg = -(self.0 as i64);
            let rounded = (neg + 32) & !63;
            F26Dot6((-rounded).clamp(i32::MIN as i64, i32::MAX as i64) as i32)
        }
    }

    /// Round half-to-even (banker's rounding). Rarely used — provided for
    /// completeness of the rounding-mode surface.
    pub fn round_half_to_even(self) -> F26Dot6 {
        let floor = self.0 & !63;
        let frac = self.0 - floor;
        if frac < 32 {
            F26Dot6(floor)
        } else if frac > 32 {
            // Saturating add in case we're at the top of the range.
            F26Dot6(floor.saturating_add(64))
        } else {
            // Exactly half — round to even integer.
            let floor_pixels = floor >> 6;
            if floor_pixels % 2 == 0 {
                F26Dot6(floor)
            } else {
                F26Dot6(floor.saturating_add(64))
            }
        }
    }

    /// Dispatch to the rounding mode currently selected by the VM graphics
    /// state, with zero compensation.
    ///
    /// The full TrueType round functions accept a `compensation` term
    /// provided by opcodes like MDRP/MIRP; callers that need it should use
    /// [`F26Dot6::round_with`]. The no-compensation path lives here for
    /// Phase 0 tests and for call sites that operate outside a VM context.
    pub fn round(self, state: RoundState) -> F26Dot6 {
        self.round_with(state, F26Dot6::ZERO)
    }

    /// Like [`F26Dot6::round`], but threads an opcode-supplied `compensation`
    /// through the rounding formula exactly as FreeType's `Round_*` functions
    /// do. Phase 2 will start passing real compensations from MDRP/MIRP.
    pub fn round_with(self, state: RoundState, compensation: F26Dot6) -> F26Dot6 {
        let d = self.0 as i64;
        let c = compensation.0 as i64;
        let raw = match state {
            RoundState::Off => d,
            RoundState::ToGrid => round_to_grid_i64(d, c),
            RoundState::ToHalfGrid => round_to_half_grid_i64(d, c),
            RoundState::ToDoubleGrid => round_to_double_grid_i64(d, c),
            RoundState::DownToGrid => round_down_to_grid_i64(d, c),
            RoundState::UpToGrid => round_up_to_grid_i64(d, c),
            RoundState::Super { period, phase, threshold } => {
                round_super_i64(d, c, period.0 as i64, phase.0 as i64, threshold.0 as i64)
            }
            RoundState::Super45 { period, phase, threshold } => {
                // S45ROUND periods may not be powers of 2, so use
                // `/ period * period` (proper floor-to-multiple via integer
                // division) instead of `& -period` (bit-masking, only correct
                // for power-of-two periods). This matches FreeType's
                // `Round_Super_45` vs `Round_Super` distinction.
                round_super45_i64(d, c, period.0 as i64, phase.0 as i64, threshold.0 as i64)
            }
        };
        F26Dot6(saturate_i64_to_i32(raw))
    }
}

// ---------------------------------------------------------------------------
// Rounding primitives, mirroring FreeType's Round_* functions.
// All arithmetic is done in i64 to keep the compensation/threshold sums out
// of overflow territory. The final saturation back to i32 is the caller's
// responsibility.
// ---------------------------------------------------------------------------

fn round_to_grid_i64(distance: i64, compensation: i64) -> i64 {
    // FreeType Round_To_Grid (ttinterp.c)
    if distance >= 0 {
        let v = distance + compensation + 32;
        if v > 0 {
            v & !63
        } else {
            0
        }
    } else {
        let v = -((compensation - distance + 32) & !63);
        if v > 0 {
            0
        } else {
            v
        }
    }
}

fn round_to_half_grid_i64(distance: i64, compensation: i64) -> i64 {
    if distance >= 0 {
        let v = ((distance + compensation) & !63) + 32;
        if v < 0 {
            32
        } else {
            v
        }
    } else {
        let v = -(((compensation - distance) & !63) + 32);
        if v > 0 {
            -32
        } else {
            v
        }
    }
}

fn round_to_double_grid_i64(distance: i64, compensation: i64) -> i64 {
    if distance >= 0 {
        let v = (distance + compensation + 16) & !31;
        if v < 0 {
            0
        } else {
            v
        }
    } else {
        let v = -((compensation - distance + 16) & !31);
        if v > 0 {
            0
        } else {
            v
        }
    }
}

fn round_down_to_grid_i64(distance: i64, compensation: i64) -> i64 {
    if distance >= 0 {
        let v = distance + compensation;
        if v > 0 {
            v & !63
        } else {
            0
        }
    } else {
        let v = -((compensation - distance) & !63);
        if v > 0 {
            0
        } else {
            v
        }
    }
}

fn round_up_to_grid_i64(distance: i64, compensation: i64) -> i64 {
    if distance >= 0 {
        let v = distance + compensation + 63;
        if v > 0 {
            v & !63
        } else {
            0
        }
    } else {
        let v = -((compensation - distance + 63) & !63);
        if v > 0 {
            0
        } else {
            v
        }
    }
}

fn round_super_i64(distance: i64, compensation: i64, period: i64, phase: i64, threshold: i64) -> i64 {
    // FreeType's Round_Super (ttinterp.c) — relies on `period` being a
    // power of two so `-period` == `!(period - 1)` as a mask.
    debug_assert!(period > 0, "SROUND period must be positive");
    debug_assert!(
        period & (period - 1) == 0,
        "SROUND period must be a power of two"
    );
    if distance >= 0 {
        let mut v = (distance - phase + threshold + compensation) & -period;
        v += phase;
        if v < 0 {
            phase
        } else {
            v
        }
    } else {
        let mut v = -((threshold - phase - distance + compensation) & -period);
        v -= phase;
        if v > 0 {
            -phase
        } else {
            v
        }
    }
}

fn round_super45_i64(distance: i64, compensation: i64, period: i64, phase: i64, threshold: i64) -> i64 {
    // FreeType's Round_Super_45 (ttinterp.c) — uses `/ period * period`
    // for correct floor-to-multiple semantics when period is NOT a power
    // of two (which is the case for S45ROUND with sqrt(2)/2 periods).
    debug_assert!(period > 0, "S45ROUND period must be positive");
    if distance >= 0 {
        let mut v = ((distance - phase + threshold + compensation) / period) * period;
        v += phase;
        if v < 0 {
            phase
        } else {
            v
        }
    } else {
        let mut v = -(((threshold - phase - distance + compensation) / period) * period);
        v -= phase;
        if v > 0 {
            -phase
        } else {
            v
        }
    }
}

#[inline]
fn saturate_i64_to_i32(v: i64) -> i32 {
    if v > i32::MAX as i64 {
        i32::MAX
    } else if v < i32::MIN as i64 {
        i32::MIN
    } else {
        v as i32
    }
}

// ---------------------------------------------------------------------------
// Operator overloads — all saturating on overflow so the VM never wraps.
// ---------------------------------------------------------------------------

impl Add for F26Dot6 {
    type Output = F26Dot6;
    #[inline]
    fn add(self, rhs: F26Dot6) -> F26Dot6 {
        F26Dot6(self.0.saturating_add(rhs.0))
    }
}

impl AddAssign for F26Dot6 {
    #[inline]
    fn add_assign(&mut self, rhs: F26Dot6) {
        self.0 = self.0.saturating_add(rhs.0);
    }
}

impl Sub for F26Dot6 {
    type Output = F26Dot6;
    #[inline]
    fn sub(self, rhs: F26Dot6) -> F26Dot6 {
        F26Dot6(self.0.saturating_sub(rhs.0))
    }
}

impl SubAssign for F26Dot6 {
    #[inline]
    fn sub_assign(&mut self, rhs: F26Dot6) {
        self.0 = self.0.saturating_sub(rhs.0);
    }
}

impl Neg for F26Dot6 {
    type Output = F26Dot6;
    #[inline]
    fn neg(self) -> F26Dot6 {
        if self.0 == i32::MIN {
            F26Dot6(i32::MAX)
        } else {
            F26Dot6(-self.0)
        }
    }
}

impl Mul for F26Dot6 {
    type Output = F26Dot6;
    /// 26.6 × 26.6 → 26.6 with half-away-from-zero rounding, matching
    /// FreeType's `FT_MulDiv` (`ftcalc.c`).
    fn mul(self, rhs: F26Dot6) -> F26Dot6 {
        let a = self.0 as i64;
        let b = rhs.0 as i64;
        let product = a * b; // cannot overflow i64 from two i32s.
        let rounded = if product >= 0 {
            (product + 32) >> 6
        } else {
            -(((-product) + 32) >> 6)
        };
        F26Dot6(saturate_i64_to_i32(rounded))
    }
}

impl Div for F26Dot6 {
    type Output = F26Dot6;
    /// 26.6 / 26.6 → 26.6 with half-away-from-zero rounding. Division by
    /// zero saturates with the sign of the numerator, mirroring FreeType's
    /// defensive behavior rather than panicking.
    fn div(self, rhs: F26Dot6) -> F26Dot6 {
        if rhs.0 == 0 {
            return if self.0 >= 0 { F26Dot6::MAX } else { F26Dot6::MIN };
        }
        let numer = (self.0 as i64) << 6;
        let denom = rhs.0 as i64;
        let abs_n = numer.unsigned_abs() as i64;
        let abs_d = denom.unsigned_abs() as i64;
        let q = (abs_n + abs_d / 2) / abs_d;
        let neg = (numer < 0) ^ (denom < 0);
        let signed = if neg { -q } else { q };
        F26Dot6(saturate_i64_to_i32(signed))
    }
}

impl fmt::Display for F26Dot6 {
    /// Decimal rendering for readable trace output (e.g. `1.234`).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.3}", self.to_f64())
    }
}

impl fmt::Debug for F26Dot6 {
    /// Low-level rendering that shows both the raw 26.6 integer and the
    /// decimal form. Used by `panic!` messages in tests.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "F26Dot6({} = {:.3})", self.0, self.to_f64())
    }
}

// ---------------------------------------------------------------------------
// Rounding state
// ---------------------------------------------------------------------------

/// TrueType rounding modes.
///
/// The `Super` and `Super45` variants carry their decoded period/phase/
/// threshold triple so `F26Dot6::round_with` can apply the formula without
/// re-parsing the SROUND/S45ROUND opcode operand. Decoding happens in
/// `vm::opcodes::rounding` when those opcodes come online in Phase 2.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "trace", derive(Serialize, Deserialize))]
pub enum RoundState {
    /// Round-to-grid. Default after ROFF/PREP reset.
    ToGrid,
    /// Round-to-half-grid.
    ToHalfGrid,
    /// Round-to-double-grid (nearest 0.5 pixel).
    ToDoubleGrid,
    /// Round-down-to-grid (floor).
    DownToGrid,
    /// Round-up-to-grid (ceil).
    UpToGrid,
    /// Rounding off (identity).
    Off,
    /// Generic super round (SROUND).
    Super {
        period: F26Dot6,
        phase: F26Dot6,
        threshold: F26Dot6,
    },
    /// 45-degree super round (S45ROUND).
    Super45 {
        period: F26Dot6,
        phase: F26Dot6,
        threshold: F26Dot6,
    },
}

impl Default for RoundState {
    fn default() -> Self {
        RoundState::ToGrid
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixel_roundtrip() {
        assert_eq!(F26Dot6::from_pixels(3).to_pixels(), 3);
        assert_eq!(F26Dot6::from_pixels(-5).to_pixels(), -5);
        assert_eq!(F26Dot6::from_pixels(0).raw(), 0);
    }

    #[test]
    fn from_raw_matches_literal() {
        assert_eq!(F26Dot6::from_raw(64), F26Dot6::ONE);
        assert_eq!(F26Dot6::from_raw(96).to_f64(), 1.5);
    }

    #[test]
    fn add_sub_neg_roundtrip() {
        let a = F26Dot6::from_pixels(3);
        let b = F26Dot6::from_raw(48); // 0.75
        assert_eq!((a + b).raw(), 3 * 64 + 48);
        assert_eq!((a - b).raw(), 3 * 64 - 48);
        assert_eq!((-a).raw(), -(3 * 64));
    }

    #[test]
    fn multiplication_is_26dot6_correct() {
        // 1.5 * 2.0 = 3.0 → raw: (0x60 * 0x80) / 64 = 0xC0
        let a = F26Dot6::from_raw(0x60);
        let b = F26Dot6::from_raw(0x80);
        assert_eq!((a * b).raw(), 0xC0);
        // 0.5 * 0.5 = 0.25 → raw 32 * 32 / 64 = 16
        let h = F26Dot6::from_raw(32);
        assert_eq!((h * h).raw(), 16);
        // Negative: -1.5 * 2.0 = -3.0
        assert_eq!(((-a) * b).raw(), -0xC0);
    }

    #[test]
    fn multiplication_rounds_half_away_from_zero() {
        // Choose values where the product has a fractional half-bit.
        // raw 1 (=1/64) * raw 32 (=0.5) → 32 / 64 = 0.5 → rounds to 1.
        let a = F26Dot6::from_raw(1);
        let b = F26Dot6::from_raw(32);
        assert_eq!((a * b).raw(), 1);
        // Negative symmetric:
        assert_eq!(((-a) * b).raw(), -1);
    }

    #[test]
    fn division_is_26dot6_correct() {
        // 3.0 / 2.0 = 1.5
        let a = F26Dot6::from_pixels(3);
        let b = F26Dot6::from_pixels(2);
        assert_eq!((a / b).raw(), 96);
        // 1.0 / 0.5 = 2.0
        assert_eq!((F26Dot6::ONE / F26Dot6::from_raw(32)).raw(), 128);
        // Signs:
        assert_eq!(((-a) / b).raw(), -96);
        assert_eq!(((-a) / (-b)).raw(), 96);
    }

    #[test]
    fn division_by_zero_saturates_with_sign() {
        assert_eq!(F26Dot6::from_pixels(1) / F26Dot6::ZERO, F26Dot6::MAX);
        assert_eq!(F26Dot6::from_pixels(-1) / F26Dot6::ZERO, F26Dot6::MIN);
    }

    #[test]
    fn floor_ceil_round_handle_negatives() {
        // 1.9
        let p = F26Dot6::from_raw(121);
        assert_eq!(p.floor().raw(), 64);
        assert_eq!(p.ceil().raw(), 128);
        assert_eq!(p.round_half_away_from_zero().raw(), 128);
        // -1.9 — raw = -121
        let n = F26Dot6::from_raw(-121);
        assert_eq!(n.floor().raw(), -128);
        assert_eq!(n.ceil().raw(), -64);
        assert_eq!(n.round_half_away_from_zero().raw(), -128);
        // -1.1 → raw -71
        let nh = F26Dot6::from_raw(-71);
        assert_eq!(nh.round_half_away_from_zero().raw(), -64);
    }

    #[test]
    fn round_to_grid_uses_half_away_from_zero() {
        // 1.4 → 1.0
        let v = F26Dot6::from_raw(90); // 1.40625
        assert_eq!(v.round(RoundState::ToGrid).raw(), 64);
        // 1.6 → 2.0
        let v = F26Dot6::from_raw(102); // 1.59375
        assert_eq!(v.round(RoundState::ToGrid).raw(), 128);
        // Exactly 1.5 → 2.0 (half away from zero)
        let v = F26Dot6::from_raw(96);
        assert_eq!(v.round(RoundState::ToGrid).raw(), 128);
    }

    #[test]
    fn round_to_half_grid_lands_on_half_integer() {
        // 1.0 → 1.5
        assert_eq!(
            F26Dot6::ONE.round(RoundState::ToHalfGrid).raw(),
            96
        );
        // 1.5 → 1.5 (exactly on grid)
        assert_eq!(
            F26Dot6::from_raw(96).round(RoundState::ToHalfGrid).raw(),
            96
        );
        // 0.9 → 0.5 — raw 58
        assert_eq!(
            F26Dot6::from_raw(58).round(RoundState::ToHalfGrid).raw(),
            32
        );
    }

    #[test]
    fn round_to_double_grid_snaps_to_half_pixels() {
        // 0.7 → 0.5 (raw 45 → 32)
        assert_eq!(
            F26Dot6::from_raw(45).round(RoundState::ToDoubleGrid).raw(),
            32
        );
        // 0.8 → 1.0 (raw 51 → 64)
        assert_eq!(
            F26Dot6::from_raw(51).round(RoundState::ToDoubleGrid).raw(),
            64
        );
    }

    #[test]
    fn round_down_to_grid_is_floor() {
        // 1.9 → 1.0
        assert_eq!(
            F26Dot6::from_raw(121)
                .round(RoundState::DownToGrid)
                .raw(),
            64
        );
        // 2.0 → 2.0
        assert_eq!(
            F26Dot6::from_raw(128)
                .round(RoundState::DownToGrid)
                .raw(),
            128
        );
    }

    #[test]
    fn round_up_to_grid_is_ceiling() {
        // 1.1 → 2.0
        assert_eq!(
            F26Dot6::from_raw(71).round(RoundState::UpToGrid).raw(),
            128
        );
        // 1.0 → 1.0
        assert_eq!(
            F26Dot6::ONE.round(RoundState::UpToGrid).raw(),
            64
        );
    }

    #[test]
    fn round_off_is_identity() {
        let v = F26Dot6::from_raw(123);
        assert_eq!(v.round(RoundState::Off), v);
    }

    #[test]
    fn add_saturates_on_overflow() {
        let big = F26Dot6::from_raw(i32::MAX);
        assert_eq!((big + F26Dot6::from_raw(1)).raw(), i32::MAX);
        let small = F26Dot6::from_raw(i32::MIN);
        assert_eq!((small + F26Dot6::from_raw(-1)).raw(), i32::MIN);
    }

    #[test]
    fn neg_of_min_saturates() {
        assert_eq!((-F26Dot6::from_raw(i32::MIN)).raw(), i32::MAX);
    }

    #[test]
    fn super_round_with_hand_computed_case() {
        // period = 1.0 (raw 64), phase = 0, threshold = 0 → equivalent to
        // plain round-to-grid (floor of (d + 0) masked to multiples of 64).
        // 1.4 → raw 89 → (89 & -64) = 64 → 64 + 0 = 64 ✓
        let s = RoundState::Super {
            period: F26Dot6::from_raw(64),
            phase: F26Dot6::ZERO,
            threshold: F26Dot6::ZERO,
        };
        assert_eq!(F26Dot6::from_raw(89).round(s).raw(), 64);

        // period = 1.0, phase = 0.5 (raw 32), threshold = 0 → round to the
        // nearest (integer + 0.5). 1.0 → phase 0.5 offset, so:
        //   (64 - 32 + 0) & -64 = 0, + 32 = 32  → raw 32 = 0.5
        // Hand-computed expectation.
        let s = RoundState::Super {
            period: F26Dot6::from_raw(64),
            phase: F26Dot6::from_raw(32),
            threshold: F26Dot6::ZERO,
        };
        assert_eq!(F26Dot6::from_raw(64).round(s).raw(), 32);
    }

    #[test]
    fn display_is_decimal_and_debug_is_raw() {
        let v = F26Dot6::from_raw(96); // 1.5
        assert_eq!(format!("{}", v), "1.500");
        assert!(format!("{:?}", v).contains("96"));
    }

    #[test]
    fn min_max_abs() {
        let a = F26Dot6::from_raw(-50);
        let b = F26Dot6::from_raw(70);
        assert_eq!(a.min(b), a);
        assert_eq!(a.max(b), b);
        assert_eq!(a.abs().raw(), 50);
        assert_eq!(F26Dot6::from_raw(i32::MIN).abs().raw(), i32::MAX);
    }

    #[test]
    fn round_half_to_even_tie_goes_to_even() {
        // 0.5 → 0 (nearest even)
        assert_eq!(
            F26Dot6::from_raw(32).round_half_to_even().raw(),
            0
        );
        // 1.5 → 2 (nearest even)
        assert_eq!(
            F26Dot6::from_raw(96).round_half_to_even().raw(),
            128
        );
        // 2.5 → 2
        assert_eq!(
            F26Dot6::from_raw(160).round_half_to_even().raw(),
            128
        );
        // 3.5 → 4
        assert_eq!(
            F26Dot6::from_raw(224).round_half_to_even().raw(),
            256
        );
    }
}
