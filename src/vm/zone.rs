//! Unified zone access for the glyph zone (Zone 1) and twilight zone
//! (Zone 0). Point opcodes in Phase 3 dispatch through `ZonePointer` to
//! reach the correct backing storage.

use crate::f26dot6::F26Dot6;
use crate::vm::graphics_state::UnitVector;
use crate::vm::twilight::TwilightPoint;

/// Alias — both zones use the same point layout.
pub type ZonePoint = TwilightPoint;

/// Glyph zone (Zone 1): holds the current glyph's outline points and
/// contour structure. Loaded per-glyph before the glyph program runs.
#[derive(Clone, Debug, Default)]
pub struct GlyphZone {
    pub points: Vec<ZonePoint>,
    /// End indices of each contour (0-based, inclusive). For example,
    /// a glyph with 10 points in one contour has `contour_ends = [9]`.
    pub contour_ends: Vec<u16>,
}

impl GlyphZone {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn num_points(&self) -> usize {
        self.points.len()
    }

    pub fn num_contours(&self) -> usize {
        self.contour_ends.len()
    }
}

// ---------------------------------------------------------------------------
// Projection and movement helpers
// ---------------------------------------------------------------------------

/// Project a coordinate pair onto a unit vector. Returns the dot product
/// of (x, y) and `vec` in F26Dot6 form.
///
/// Math: (x × vec.x + y × vec.y) where x,y are F26Dot6 and vec is
/// F2Dot14. The product 26.6 × 2.14 = 28.20; we shift right 14 to get
/// back to 26.6, with half-away-from-zero rounding.
#[inline]
pub fn project(vec: UnitVector, x: F26Dot6, y: F26Dot6) -> F26Dot6 {
    let raw =
        (x.raw() as i64 * vec.x as i64 + y.raw() as i64 * vec.y as i64 + 0x2000) >> 14;
    F26Dot6::from_raw(raw as i32)
}

/// Project the current position of a zone point onto the projection vector.
#[inline]
pub fn project_point(pv: UnitVector, point: &ZonePoint) -> F26Dot6 {
    project(pv, point.current_x, point.current_y)
}

/// Project the original position of a zone point onto a vector.
#[inline]
pub fn project_point_original(vec: UnitVector, point: &ZonePoint) -> F26Dot6 {
    project(vec, point.original_x, point.original_y)
}

/// Compute the dot product of two unit vectors (F2Dot14 × F2Dot14 → F2Dot14).
/// Used as the `F_dot_P` denominator in the general `move_point` formula.
#[inline]
pub fn f_dot_p(fv: UnitVector, pv: UnitVector) -> i64 {
    let dot = fv.x as i64 * pv.x as i64 + fv.y as i64 * pv.y as i64;
    (dot + 0x2000) >> 14
}

/// FreeType's `TT_MulFix14`: multiply an F26Dot6 value by a 2.14
/// fixed-point vector component. Used to decompose a scalar distance
/// along the freedom vector into X/Y coordinates for twilight zone
/// original coordinate initialization.
#[inline]
pub fn tt_mulfix14(a: i32, b: i16) -> i32 {
    let a64 = a as i64;
    let b64 = b as i64;
    let sign = if (a64 ^ b64) < 0 { -1i64 } else { 1i64 };
    let aa = a64.unsigned_abs();
    let bb = b64.unsigned_abs();
    let result = ((aa * bb + 0x2000) >> 14) as i64;
    (sign * result) as i32
}

/// Initialize a twilight zone point's original AND current coordinates
/// from a scalar distance along the freedom vector. This matches
/// FreeType's twilight zone handling in MIAP/MIRP/etc.
pub fn init_twilight_point(point: &mut ZonePoint, distance: F26Dot6, fv: UnitVector) {
    point.original_x = F26Dot6::from_raw(tt_mulfix14(distance.raw(), fv.x));
    point.original_y = F26Dot6::from_raw(tt_mulfix14(distance.raw(), fv.y));
    point.current_x = point.original_x;
    point.current_y = point.original_y;
}

/// Backward compatibility mode flags for `move_point`. Matches FreeType's
/// `TT_SUPPORT_SUBPIXEL_HINTING_MINIMAL` `Direct_Move` in `ttinterp.c`
/// (FreeType 2.14.3):
///
/// ```c
/// // X moves: only when backward_compatibility is OFF
/// if ( !exc->backward_compatibility )
///     zone->cur[point].x = ...;
///
/// // Y moves: unless backward_compatibility == 0x7 (both IUPs done)
/// if ( exc->backward_compatibility != 0x7 )
///     zone->cur[point].y = ...;
/// ```
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BackwardCompat {
    /// No restrictions — all moves proceed normally.
    Off,
    /// Backward compatibility active. `state` tracks IUP progress:
    /// 0x4 = initial, 0x5 = after IUP[x], 0x6 = after IUP[y], 0x7 = after both.
    On { state: u8 },
}

impl BackwardCompat {
    /// Whether X-axis moves are blocked. FreeType blocks X moves when
    /// backward_compatibility is any non-zero value.
    pub fn blocks_x(self) -> bool {
        matches!(self, BackwardCompat::On { state } if state > 0)
    }

    /// Whether Y-axis moves are blocked. FreeType blocks Y moves only
    /// when backward_compatibility == 0x7 (both IUP[x] and IUP[y] done).
    pub fn blocks_y(self) -> bool {
        matches!(self, BackwardCompat::On { state } if state >= 0x7)
    }
}

/// Move a point along the freedom vector by `distance` (measured along the
/// projection vector). Mirrors FreeType's `Direct_Move` (ttinterp.c).
///
/// In backward compatibility mode (the default for modern FreeType v40):
/// - X-axis coordinate changes are suppressed (only the touch flag is set)
/// - Y-axis changes are suppressed only after IUP has run on both axes
///
/// Pass `BackwardCompat::Off` to bypass these checks (e.g. for twilight
/// zone operations or when INSTCTRL disables backward compat).
pub fn move_point(
    fv: UnitVector,
    f_dot_p_val: i64,
    point: &mut ZonePoint,
    distance: F26Dot6,
    compat: BackwardCompat,
) {
    if f_dot_p_val == 0 {
        return;
    }

    let d = distance.raw() as i64;

    if fv.x != 0 {
        if !compat.blocks_x() {
            let dx = ft_muldiv(d, fv.x as i64, f_dot_p_val);
            point.current_x = F26Dot6::from_raw(
                (point.current_x.raw() as i64 + dx).clamp(i32::MIN as i64, i32::MAX as i64)
                    as i32,
            );
        }
        point.touched_x = true;
    }

    if fv.y != 0 {
        if !compat.blocks_y() {
            let dy = ft_muldiv(d, fv.y as i64, f_dot_p_val);
            point.current_y = F26Dot6::from_raw(
                (point.current_y.raw() as i64 + dy).clamp(i32::MIN as i64, i32::MAX as i64)
                    as i32,
            );
        }
        point.touched_y = true;
    }
}

/// Integer `(a * b) / c` with half-away-from-zero rounding, matching
/// FreeType's `FT_MulDiv` exactly: normalize all three arguments to
/// positive, compute `(|a|*|b| + |c|/2) / |c|`, then apply the tracked
/// composite sign.
pub fn ft_muldiv(a: i64, b: i64, c: i64) -> i64 {
    if c == 0 {
        return if (a ^ b) >= 0 { i64::MAX } else { i64::MIN };
    }
    // Track the overall sign: negative if an odd number of inputs are negative.
    let mut sign: i64 = 1;
    let mut aa = a;
    let mut bb = b;
    let mut cc = c;
    if aa < 0 { aa = -aa; sign = -sign; }
    if bb < 0 { bb = -bb; sign = -sign; }
    if cc < 0 { cc = -cc; sign = -sign; }
    let d = (aa * bb + cc / 2) / cc;
    if sign > 0 { d } else { -d }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_axis_aligned() {
        let x_axis = UnitVector::X;
        assert_eq!(
            project(x_axis, F26Dot6::from_pixels(3), F26Dot6::from_pixels(5)),
            F26Dot6::from_pixels(3)
        );
        let y_axis = UnitVector::Y;
        assert_eq!(
            project(y_axis, F26Dot6::from_pixels(3), F26Dot6::from_pixels(5)),
            F26Dot6::from_pixels(5)
        );
    }

    #[test]
    fn move_point_axis_aligned_x() {
        let fv = UnitVector::X;
        let pv = UnitVector::X;
        let fdp = f_dot_p(fv, pv);
        let mut p = ZonePoint {
            current_x: F26Dot6::from_pixels(10),
            current_y: F26Dot6::from_pixels(20),
            ..Default::default()
        };
        move_point(fv, fdp, &mut p, F26Dot6::from_pixels(3), BackwardCompat::Off);
        assert_eq!(p.current_x, F26Dot6::from_pixels(13));
        assert_eq!(p.current_y, F26Dot6::from_pixels(20)); // unchanged
        assert!(p.touched_x);
        assert!(!p.touched_y);
    }
}
