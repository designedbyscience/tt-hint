//! Scanline fill with analytic fractional coverage.
//!
//! Uses multiple sub-rows for vertical sampling with an active edge table
//! (AET) for efficient scanline processing. For each sub-row, only edges
//! that actually intersect the scanline are considered. At span boundaries,
//! per-pixel X-fractional coverage is computed, giving true 256-level
//! output that closely matches FreeType's smooth rasterizer.
//!
//! TrueType Y-up → bitmap Y-down flip is applied when mapping scanlines
//! to pixel rows.

use crate::raster::outline::Edge;
use crate::GlyphBitmap;

/// Number of vertical sub-rows per pixel. 8 gives smooth results;
/// combined with fractional X coverage this yields 256-level output.
const SUB_ROWS: usize = 8;
/// Fixed-point scale for coverage accumulation. Each sub-row can
/// contribute up to 256 units of X-coverage per pixel.
const X_PRECISION: u32 = 256;

/// An edge prepared for scanline processing, with precomputed slope
/// for incremental X intersection updates.
struct AetEdge {
    /// Current X intersection with the active scanline.
    x_at_gy: f64,
    /// Change in X per unit change in Y: (x1 - x0) / (y1 - y0).
    dx_dy: f64,
    /// Winding direction: +1 upward, -1 downward.
    dir: i32,
    /// Lower Y bound of this edge.
    y_min: f64,
}

/// An edge from the input, sorted by y_max descending for activation.
struct PendingEdge {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    dir: i32,
    y_min: f64,
    y_max: f64,
}

/// Render edges into a grayscale bitmap using a pre-computed bounding box.
pub fn render_with_bbox(
    edges: &[Edge],
    bbox: (i32, i32, i32, i32),
) -> GlyphBitmap {
    let (px_min_x, px_min_y, px_max_x, px_max_y) = bbox;

    let width = (px_max_x - px_min_x).max(0) as usize;
    let height = (px_max_y - px_min_y).max(0) as usize;
    if width == 0 || height == 0 {
        return GlyphBitmap {
            width: 0,
            height: 0,
            pixels: Vec::new(),
        };
    }

    // Sort edges by y_max descending for activation order. As we scan
    // top-to-bottom (decreasing gy), we activate edges when gy < y_max.
    let mut pending: Vec<PendingEdge> = edges
        .iter()
        .map(|e| {
            let (y_min, y_max) = if e.y0 < e.y1 {
                (e.y0, e.y1)
            } else {
                (e.y1, e.y0)
            };
            PendingEdge {
                x0: e.x0,
                y0: e.y0,
                x1: e.x1,
                y1: e.y1,
                dir: e.dir,
                y_min,
                y_max,
            }
        })
        .collect();
    pending.sort_by(|a, b| b.y_max.partial_cmp(&a.y_max).unwrap());

    let mut coverage = vec![0u32; width * height];
    let origin_x = px_min_x as f64;
    let origin_y_top = px_max_y as f64;

    // Active edge table: edges currently intersecting the scanline,
    // maintained in X-sorted order.
    let mut aet: Vec<AetEdge> = Vec::new();
    // Cursor into pending edges: all edges before this index have
    // y_max > first_gy (already considered for activation).
    let mut pending_cursor: usize = 0;

    for py in 0..height {
        for sub in 0..SUB_ROWS {
            let gy = origin_y_top
                - (py as f64)
                - ((sub as f64) + 0.5) / (SUB_ROWS as f64);

            // Remove expired edges (y_min >= gy).
            aet.retain(|e| e.y_min < gy);

            // Activate new edges whose y_max > gy.
            while pending_cursor < pending.len() && pending[pending_cursor].y_max > gy {
                let pe = &pending[pending_cursor];
                pending_cursor += 1;
                if pe.y_min >= gy {
                    // Edge is entirely above this sub-row — skip.
                    continue;
                }
                let dy = pe.y1 - pe.y0;
                let dx_dy = if dy.abs() > 1e-12 {
                    (pe.x1 - pe.x0) / dy
                } else {
                    0.0
                };
                let t = (gy - pe.y0) / dy;
                let x_at_gy = pe.x0 + t * (pe.x1 - pe.x0);

                // Insert into AET maintaining X-sorted order.
                let pos = aet
                    .iter()
                    .position(|a| a.x_at_gy > x_at_gy)
                    .unwrap_or(aet.len());
                aet.insert(pos, AetEdge {
                    x_at_gy,
                    dx_dy,
                    dir: pe.dir,
                    y_min: pe.y_min,
                });
            }

            // Update X intersections for existing active edges and
            // re-sort. Between sub-rows, edges shift by dx_dy * dy_step.
            // For the first sub-row of each pixel row, edges were
            // already at the right position from activation or the
            // previous sub-row's update.
            if sub > 0 {
                let dy_step = -1.0 / (SUB_ROWS as f64);
                for e in aet.iter_mut() {
                    e.x_at_gy += e.dx_dy * dy_step;
                }
                // Re-sort: the AET is nearly sorted (edges shift by
                // small amounts), so insertion sort is efficient.
                for i in 1..aet.len() {
                    let mut j = i;
                    while j > 0 && aet[j - 1].x_at_gy > aet[j].x_at_gy {
                        aet.swap(j - 1, j);
                        j -= 1;
                    }
                }
            }

            // Walk the AET with non-zero winding rule.
            let mut winding: i32 = 0;
            let mut i = 0;
            while i < aet.len() {
                let cx = aet[i].x_at_gy;
                winding += aet[i].dir;
                i += 1;

                if winding != 0 {
                    let span_start = cx;
                    while i < aet.len() {
                        let nx = aet[i].x_at_gy;
                        winding += aet[i].dir;
                        i += 1;
                        if winding == 0 {
                            fill_span_fractional(
                                &mut coverage,
                                width,
                                py,
                                span_start - origin_x,
                                nx - origin_x,
                            );
                            break;
                        }
                    }
                }
            }
        }
    }

    let pixels: Vec<u8> = coverage
        .iter()
        .map(|&c| {
            let v = c / (SUB_ROWS as u32);
            v.min(255) as u8
        })
        .collect();

    GlyphBitmap {
        width: width as u32,
        height: height as u32,
        pixels,
    }
}

/// Accumulate fractional coverage for one filled span within a single
/// sub-row.
fn fill_span_fractional(coverage: &mut [u32], width: usize, py: usize, x0: f64, x1: f64) {
    if x0 >= x1 {
        return;
    }

    let px_start = (x0.floor() as usize).min(width);
    let px_end = (x1.ceil() as usize).min(width);

    for px in px_start..px_end {
        let left = (px as f64).max(x0);
        let right = ((px + 1) as f64).min(x1);
        let frac = right - left;

        let contrib = (frac * X_PRECISION as f64) as u32;

        let idx = py * width + px;
        if idx < coverage.len() {
            coverage[idx] += contrib;
        }
    }
}
