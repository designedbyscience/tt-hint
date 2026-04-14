//! Integration tests for `oracle::diff` — verifying the RasterDiff utility
//! without needing the FreeType oracle binary.

#[path = "oracle/mod.rs"]
mod oracle;

use oracle::{diff, Rect};
use tt_hint::GlyphBitmap;

fn bitmap(w: u32, h: u32, pixels: Vec<u8>) -> GlyphBitmap {
    assert_eq!(pixels.len(), (w * h) as usize);
    GlyphBitmap {
        width: w,
        height: h,
        pixels,
    }
}

#[test]
fn identical_bitmaps_report_zero_error() {
    let a = bitmap(8, 8, vec![42; 64]);
    let b = bitmap(8, 8, vec![42; 64]);
    let d = diff(&a, &b);
    assert_eq!(d.pixel_error_count, 0);
    assert_eq!(d.max_pixel_error, 0);
    assert_eq!(d.mean_pixel_error, 0.0);
    assert!(d.divergent_regions.is_empty());
}

#[test]
fn single_differing_pixel_yields_one_1x1_region() {
    let mut a = vec![0u8; 64];
    let mut b = vec![0u8; 64];
    // differ at (3, 5) — index = y*w + x = 5*8 + 3 = 43
    a[43] = 255;
    b[43] = 10;
    let d = diff(&bitmap(8, 8, a), &bitmap(8, 8, b));
    assert_eq!(d.pixel_error_count, 1);
    assert_eq!(d.max_pixel_error, 245);
    assert_eq!(d.divergent_regions.len(), 1);
    assert_eq!(
        d.divergent_regions[0],
        Rect {
            x: 3,
            y: 5,
            w: 1,
            h: 1
        }
    );
}

#[test]
fn two_disjoint_clusters_yield_two_regions() {
    let mut a = vec![0u8; 64];
    let b = vec![0u8; 64];
    // Cluster 1: (0,0) and (1,0).
    a[0] = 100;
    a[1] = 100;
    // Cluster 2: (6,7) alone.
    a[7 * 8 + 6] = 200;
    let d = diff(&bitmap(8, 8, a), &bitmap(8, 8, b));
    assert_eq!(d.pixel_error_count, 3);
    assert_eq!(d.divergent_regions.len(), 2);
    // Regions are discovered in row-major order, so cluster 1 comes first.
    assert_eq!(
        d.divergent_regions[0],
        Rect {
            x: 0,
            y: 0,
            w: 2,
            h: 1
        }
    );
    assert_eq!(
        d.divergent_regions[1],
        Rect {
            x: 6,
            y: 7,
            w: 1,
            h: 1
        }
    );
}

#[test]
fn mismatched_dimensions_yield_fully_divergent_sentinel() {
    let a = bitmap(4, 4, vec![0; 16]);
    let b = bitmap(8, 8, vec![0; 64]);
    let d = diff(&a, &b);
    assert_eq!(d.pixel_error_count, 64);
    assert_eq!(d.max_pixel_error, 255);
    assert_eq!(d.divergent_regions.len(), 1);
    assert_eq!(
        d.divergent_regions[0],
        Rect {
            x: 0,
            y: 0,
            w: 8,
            h: 8
        }
    );
}

#[test]
fn four_connected_cluster_merges_l_shape() {
    // A 2x2 L shape should come back as one region.
    let mut a = vec![0u8; 16];
    // (0,0), (0,1), (1,1)
    a[0] = 50;
    a[4] = 50;
    a[5] = 50;
    let d = diff(&bitmap(4, 4, a), &bitmap(4, 4, vec![0; 16]));
    assert_eq!(d.pixel_error_count, 3);
    assert_eq!(d.divergent_regions.len(), 1);
    assert_eq!(
        d.divergent_regions[0],
        Rect {
            x: 0,
            y: 0,
            w: 2,
            h: 2
        }
    );
}
