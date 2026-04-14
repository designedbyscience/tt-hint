//! Outline assembly: convert hinted `ZonePoint` arrays + contour structure
//! into a flat list of directed edges ready for scanline rasterization.
//!
//! TrueType outlines use on-curve and off-curve points:
//! - On → On: straight line segment
//! - On → Off → On: conic (quadratic) bezier
//! - Off → Off: implied on-curve midpoint between the two off-curve points
//! - Contours are closed (last point connects back to first)
//!
//! Conic beziers are flattened to line segments at sub-pixel tolerance so
//! the scanline rasterizer only needs to handle lines.

use crate::vm::zone::ZonePoint;

/// A directed edge from `(x0, y0)` to `(x1, y1)` in pixel coordinates
/// (f64, derived from F26Dot6). The edge carries a winding direction:
/// +1 if going upward in glyph space (y increases), -1 if downward.
/// Horizontal edges (y0 == y1) are discarded since they don't contribute
/// crossings.
#[derive(Clone, Debug)]
pub struct Edge {
    pub x0: f64,
    pub y0: f64,
    pub x1: f64,
    pub y1: f64,
    /// +1 = upward, -1 = downward (in glyph Y-up space).
    pub dir: i32,
}

/// Flatten a glyph outline into directed edges.
///
/// `points` and `contour_ends` come from `GlyphZone` after hinting.
/// Coordinates are converted from F26Dot6 to f64 pixels.
pub fn flatten_outline(points: &[ZonePoint], contour_ends: &[u16]) -> Vec<Edge> {
    let mut edges = Vec::new();
    let mut start = 0usize;

    for &end_u16 in contour_ends {
        let end = end_u16 as usize;
        if end >= points.len() {
            break;
        }
        flatten_contour(points, start, end, &mut edges);
        start = end + 1;
    }

    edges
}

fn flatten_contour(points: &[ZonePoint], start: usize, end: usize, edges: &mut Vec<Edge>) {
    let n = end - start + 1;
    if n < 2 {
        return;
    }

    // Build a list of on-curve vertices for this contour by resolving
    // TrueType's implicit midpoint convention. We walk through the
    // contour's points, emitting line or conic segments as we go.
    let pt = |i: usize| -> (f64, f64) {
        let p = &points[start + i % n];
        (p.current_x.to_f64(), p.current_y.to_f64())
    };
    let is_on = |i: usize| -> bool {
        points[start + i % n].on_curve
    };

    // Find the first on-curve point to start from. If the contour starts
    // with off-curve points, the TrueType convention is to start at the
    // midpoint of the first and last points.
    let (start_xy, first_idx) = if is_on(0) {
        (pt(0), 0)
    } else if is_on(n - 1) {
        (pt(n - 1), n - 1)
    } else {
        // Both first and last are off-curve → start at their midpoint.
        let (x0, y0) = pt(0);
        let (x1, y1) = pt(n - 1);
        (((x0 + x1) * 0.5, (y0 + y1) * 0.5), 0)
    };

    let mut cur = start_xy;
    let mut i = (first_idx + 1) % n;
    let limit = n; // visit every point once
    let mut visited = 0;

    while visited < limit {
        if is_on(i) {
            // Line: cur → pt(i)
            let next = pt(i);
            emit_line(cur, next, edges);
            cur = next;
            i = (i + 1) % n;
            visited += 1;
        } else {
            // Off-curve control point(s).
            let ctrl = pt(i);
            let next_i = (i + 1) % n;
            visited += 1;

            let end_pt = if is_on(next_i) {
                visited += 1;
                i = (next_i + 1) % n;
                pt(next_i)
            } else {
                // Next is also off-curve → implied on-curve midpoint.
                let np = pt(next_i);
                i = next_i;
                ((ctrl.0 + np.0) * 0.5, (ctrl.1 + np.1) * 0.5)
            };

            // Flatten the conic bezier cur → ctrl → end_pt.
            flatten_conic(cur, ctrl, end_pt, edges);
            cur = end_pt;
        }
    }

    // Close the contour: cur back to start_xy.
    emit_line(cur, start_xy, edges);
}

fn emit_line(p0: (f64, f64), p1: (f64, f64), edges: &mut Vec<Edge>) {
    let (x0, y0) = p0;
    let (x1, y1) = p1;
    // Skip horizontal edges — they contribute no scanline crossings.
    if (y0 - y1).abs() < 1e-10 {
        return;
    }
    // Orient so the edge has a consistent direction for winding.
    let dir = if y0 < y1 { 1 } else { -1 };
    edges.push(Edge { x0, y0, x1, y1, dir });
}

/// Recursively flatten a conic (quadratic) bezier into line segments.
/// Uses de Casteljau subdivision until the curve is flat within tolerance.
fn flatten_conic(
    p0: (f64, f64),
    ctrl: (f64, f64),
    p2: (f64, f64),
    edges: &mut Vec<Edge>,
) {
    // Flatness test: distance from the control point to the line p0→p2.
    let mid_x = (p0.0 + p2.0) * 0.5;
    let mid_y = (p0.1 + p2.1) * 0.5;
    let dx = ctrl.0 - mid_x;
    let dy = ctrl.1 - mid_y;
    // Tolerance: 1/4 pixel. The scanline rasterizer uses 8 vertical
    // sub-rows (1/8 pixel spacing), so flattening error under ~1/8 pixel
    // is invisible. 1/4 pixel gives a comfortable margin while cutting
    // edge counts roughly in half vs the old 1/16 pixel tolerance.
    if dx * dx + dy * dy < (1.0 / 4.0) * (1.0 / 4.0) {
        emit_line(p0, p2, edges);
        return;
    }
    // Subdivide at t=0.5 using de Casteljau.
    let m01 = ((p0.0 + ctrl.0) * 0.5, (p0.1 + ctrl.1) * 0.5);
    let m12 = ((ctrl.0 + p2.0) * 0.5, (ctrl.1 + p2.1) * 0.5);
    let m = ((m01.0 + m12.0) * 0.5, (m01.1 + m12.1) * 0.5);
    flatten_conic(p0, m01, m, edges);
    flatten_conic(m, m12, p2, edges);
}
