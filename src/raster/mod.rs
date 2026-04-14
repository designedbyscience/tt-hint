//! Scan-conversion rasterizer: hinted outline → grayscale `GlyphBitmap`.
//!
//! Takes the hinted glyph zone (points + contour structure) and produces
//! an 8-bit grayscale bitmap via analytic fractional-coverage scanline fill.

pub mod outline;
pub mod scanline;

use crate::vm::zone::ZonePoint;
use crate::GlyphBitmap;

/// Render a hinted glyph outline to a grayscale bitmap.
///
/// The bounding box is computed from the raw F26Dot6 point coordinates
/// using FreeType-compatible bitwise floor/ceil (`FT_PIX_FLOOR`/`FT_PIX_CEIL`)
/// to ensure bitmap dimensions match FreeType's output exactly.
pub fn render(points: &[ZonePoint], contour_ends: &[u16]) -> GlyphBitmap {
    let edges = outline::flatten_outline(points, contour_ends);
    let bbox = compute_cbox(points, contour_ends);
    scanline::render_with_bbox(&edges, bbox)
}

/// Compute the control box (CBox) of the hinted outline in pixel coordinates,
/// matching FreeType's `FT_Outline_Get_CBox` + `FT_PIX_FLOOR`/`FT_PIX_CEIL`.
///
/// Returns `(px_min_x, px_min_y, px_max_x, px_max_y)` in integer pixels.
/// Only outline points (up to the last contour end) are scanned — phantom
/// points are excluded.
fn compute_cbox(
    points: &[ZonePoint],
    contour_ends: &[u16],
) -> (i32, i32, i32, i32) {
    let n = contour_ends
        .last()
        .map_or(0, |&e| (e as usize + 1).min(points.len()));
    if n == 0 {
        return (0, 0, 0, 0);
    }

    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;

    for p in &points[..n] {
        min_x = min_x.min(p.current_x.raw());
        min_y = min_y.min(p.current_y.raw());
        max_x = max_x.max(p.current_x.raw());
        max_y = max_y.max(p.current_y.raw());
    }

    // FT_PIX_FLOOR(x) = x & ~63, FT_PIX_CEIL(x) = (x + 63) & ~63
    // Then >> 6 to convert from F26Dot6 to integer pixels.
    let px_floor = |v: i32| (v & !63) >> 6;
    let px_ceil = |v: i32| ((v + 63) & !63) >> 6;

    (px_floor(min_x), px_floor(min_y), px_ceil(max_x), px_ceil(max_y))
}
