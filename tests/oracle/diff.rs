//! Pixel-difference utility for comparing an oracle bitmap against a
//! tt-hint bitmap. Used by Phase-5+ parity tests; exercised in Phase 0 by
//! `tests/diff_tests.rs`.

use std::collections::VecDeque;

use tt_hint::GlyphBitmap;

/// A rectangular region, inclusive on all sides.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// Result of comparing two glyph bitmaps at the same resolution.
#[derive(Clone, Debug)]
pub struct RasterDiff {
    /// Number of pixels where the two bitmaps differ.
    pub pixel_error_count: u32,
    /// Maximum absolute per-pixel error.
    pub max_pixel_error: u8,
    /// Mean absolute per-pixel error over all pixels (not just divergent
    /// ones). `0.0` when either bitmap is empty.
    pub mean_pixel_error: f32,
    /// Bounding boxes of connected-component clusters of divergent pixels.
    /// Empty when `pixel_error_count == 0`.
    pub divergent_regions: Vec<Rect>,
}

impl RasterDiff {
    /// Sentinel returned when the inputs have different dimensions. The
    /// single region covers the union of the two bitmaps' extents.
    fn dimensions_mismatch(a: &GlyphBitmap, b: &GlyphBitmap) -> Self {
        let w = a.width.max(b.width);
        let h = a.height.max(b.height);
        Self {
            pixel_error_count: w * h,
            max_pixel_error: 255,
            mean_pixel_error: 255.0,
            divergent_regions: vec![Rect { x: 0, y: 0, w, h }],
        }
    }
}

/// Compute a pixel-diff between two bitmaps. Caller is responsible for
/// ensuring the two bitmaps were rendered with comparable parameters.
pub fn diff(a: &GlyphBitmap, b: &GlyphBitmap) -> RasterDiff {
    if a.width != b.width || a.height != b.height {
        return RasterDiff::dimensions_mismatch(a, b);
    }
    let w = a.width as usize;
    let h = a.height as usize;
    let total = w * h;
    if total == 0 {
        return RasterDiff {
            pixel_error_count: 0,
            max_pixel_error: 0,
            mean_pixel_error: 0.0,
            divergent_regions: Vec::new(),
        };
    }

    let mut diff_mask = vec![false; total];
    let mut count: u32 = 0;
    let mut max_err: u8 = 0;
    let mut sum_err: u64 = 0;

    for i in 0..total {
        let d = (a.pixels[i] as i16 - b.pixels[i] as i16).unsigned_abs() as u8;
        sum_err += d as u64;
        if d > 0 {
            diff_mask[i] = true;
            count += 1;
            if d > max_err {
                max_err = d;
            }
        }
    }

    let mean = (sum_err as f32) / (total as f32);
    let regions = connected_component_bounding_boxes(&diff_mask, w, h);

    RasterDiff {
        pixel_error_count: count,
        max_pixel_error: max_err,
        mean_pixel_error: mean,
        divergent_regions: regions,
    }
}

/// Four-connected BFS over `mask`, returning a bounding box per connected
/// component of `true` cells. The mask is consumed as the visited set so a
/// single pass suffices.
fn connected_component_bounding_boxes(
    mask: &[bool],
    width: usize,
    height: usize,
) -> Vec<Rect> {
    let mut mask = mask.to_vec(); // mutable visited mask
    let mut rects = Vec::new();
    let mut queue: VecDeque<(usize, usize)> = VecDeque::new();

    for start_y in 0..height {
        for start_x in 0..width {
            if !mask[start_y * width + start_x] {
                continue;
            }
            // Seed a new component.
            mask[start_y * width + start_x] = false;
            queue.clear();
            queue.push_back((start_x, start_y));
            let mut min_x = start_x;
            let mut max_x = start_x;
            let mut min_y = start_y;
            let mut max_y = start_y;

            while let Some((x, y)) = queue.pop_front() {
                if x < min_x {
                    min_x = x;
                }
                if x > max_x {
                    max_x = x;
                }
                if y < min_y {
                    min_y = y;
                }
                if y > max_y {
                    max_y = y;
                }
                // 4-connected neighbors.
                if x + 1 < width && mask[y * width + x + 1] {
                    mask[y * width + x + 1] = false;
                    queue.push_back((x + 1, y));
                }
                if x > 0 && mask[y * width + x - 1] {
                    mask[y * width + x - 1] = false;
                    queue.push_back((x - 1, y));
                }
                if y + 1 < height && mask[(y + 1) * width + x] {
                    mask[(y + 1) * width + x] = false;
                    queue.push_back((x, y + 1));
                }
                if y > 0 && mask[(y - 1) * width + x] {
                    mask[(y - 1) * width + x] = false;
                    queue.push_back((x, y - 1));
                }
            }

            rects.push(Rect {
                x: min_x as u32,
                y: min_y as u32,
                w: (max_x - min_x + 1) as u32,
                h: (max_y - min_y + 1) as u32,
            });
        }
    }

    rects
}
