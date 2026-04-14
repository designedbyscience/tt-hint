//! Scanline fill with analytic fractional coverage.
//!
//! Uses multiple sub-rows for vertical sampling. For each sub-row, edge
//! crossings determine filled spans. At span boundaries, per-pixel
//! X-fractional coverage is computed (how much of the pixel's width falls
//! within the span), giving true 256-level output that closely matches
//! FreeType's smooth rasterizer.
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

/// An edge with precomputed y_min/y_max for fast scanline rejection.
struct SortedEdge {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    dir: i32,
    y_min: f64,
    y_max: f64,
}

/// Render edges into a grayscale bitmap using a pre-computed bounding box.
/// The bbox comes from `compute_cbox` in `raster/mod.rs` which matches
/// FreeType's `FT_PIX_FLOOR`/`FT_PIX_CEIL` logic.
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

    // Pre-sort edges by y_max descending (highest first), since we scan
    // from top to bottom. This lets us use a cursor to skip edges whose
    // y_max is below the current sub-row.
    let mut sorted_edges: Vec<SortedEdge> = edges
        .iter()
        .map(|e| {
            let (y_min, y_max) = if e.y0 < e.y1 {
                (e.y0, e.y1)
            } else {
                (e.y1, e.y0)
            };
            SortedEdge {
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
    // Sort by y_max descending — edges with highest y_max come first.
    // As we scan downward, once an edge's y_max < gy, all subsequent
    // edges also have y_max < gy and can be skipped.
    sorted_edges.sort_by(|a, b| b.y_max.partial_cmp(&a.y_max).unwrap());

    // Coverage buffer: each entry accumulates X-fractional coverage
    // across all sub-rows. Range: 0 .. SUB_ROWS * X_PRECISION.
    let mut coverage = vec![0u32; width * height];

    let origin_x = px_min_x as f64;
    let origin_y_top = px_max_y as f64; // top of bitmap in glyph-space Y

    // Reusable crossings buffer — hoisted out of the sub-row loop to
    // avoid per-sub-row heap allocation. The Vec grows to its high-water
    // mark on the first few rows, then .clear() is O(1) afterwards.
    let mut crossings: Vec<(f64, i32)> = Vec::new();

    for py in 0..height {
        for sub in 0..SUB_ROWS {
            // Glyph-space Y for this sub-row center (Y-flip: bitmap row 0
            // maps to highest glyph Y).
            let gy = origin_y_top
                - (py as f64)
                - ((sub as f64) + 0.5) / (SUB_ROWS as f64);

            // Collect edge crossings. Since edges are sorted by y_max
            // descending, we can stop as soon as y_max < gy.
            crossings.clear();
            for e in &sorted_edges {
                if e.y_max <= gy {
                    // All remaining edges have y_max <= this one, so
                    // none can intersect gy. Early exit.
                    break;
                }
                if gy < e.y_min {
                    // This edge is entirely above the current sub-row.
                    continue;
                }
                let t = (gy - e.y0) / (e.y1 - e.y0);
                let x = e.x0 + t * (e.x1 - e.x0);
                crossings.push((x, e.dir));
            }

            crossings
                .sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));

            // Walk crossings with non-zero winding rule, accumulating
            // fractional coverage per pixel.
            let mut winding: i32 = 0;
            let mut ci = 0;
            while ci < crossings.len() {
                let (cx, dir) = crossings[ci];
                winding += dir;
                ci += 1;

                if winding != 0 {
                    let span_start = cx;
                    while ci < crossings.len() {
                        let (nx, nd) = crossings[ci];
                        winding += nd;
                        ci += 1;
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

    // Downsample: total range per pixel is 0 .. SUB_ROWS * X_PRECISION.
    // Divide by SUB_ROWS to get 0 .. X_PRECISION (= 256), clamp to 255.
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
/// sub-row. For each pixel the span overlaps, the contribution is
/// proportional to the fraction of the pixel's width that falls within
/// the span. This gives true analytic X-coverage.
fn fill_span_fractional(coverage: &mut [u32], width: usize, py: usize, x0: f64, x1: f64) {
    if x0 >= x1 {
        return;
    }

    let px_start = (x0.floor() as usize).min(width);
    let px_end = (x1.ceil() as usize).min(width);

    for px in px_start..px_end {
        let left = (px as f64).max(x0);
        let right = ((px + 1) as f64).min(x1);
        let frac = right - left; // 0.0 to 1.0

        // Convert to fixed-point: frac * X_PRECISION.
        let contrib = (frac * X_PRECISION as f64) as u32;

        let idx = py * width + px;
        if idx < coverage.len() {
            coverage[idx] += contrib;
        }
    }
}
