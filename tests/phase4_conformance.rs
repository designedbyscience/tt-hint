//! Phase 4 rasterizer conformance tests: hand-constructed outlines
//! rendered to bitmaps and verified for basic geometric correctness.

use tt_hint::f26dot6::F26Dot6;
use tt_hint::raster;
use tt_hint::vm::zone::ZonePoint;

fn on_pt(x: i32, y: i32) -> ZonePoint {
    ZonePoint {
        original_x: F26Dot6::from_pixels(x),
        original_y: F26Dot6::from_pixels(y),
        current_x: F26Dot6::from_pixels(x),
        current_y: F26Dot6::from_pixels(y),
        on_curve: true,
        ..Default::default()
    }
}

#[test]
fn unit_square_has_nonzero_coverage() {
    // A 10×10 pixel square: (0,0) → (10,0) → (10,10) → (0,10), CCW in
    // TrueType's Y-up convention.
    let points = vec![
        on_pt(0, 0),
        on_pt(10, 0),
        on_pt(10, 10),
        on_pt(0, 10),
    ];
    let contour_ends = vec![3u16];

    let bmp = raster::render(&points, &contour_ends);
    assert!(bmp.width > 0 && bmp.height > 0, "bitmap should have extent");
    let non_zero = bmp.pixels.iter().filter(|&&p| p > 0).count();
    assert!(
        non_zero > 0,
        "a 10×10 square should produce non-zero pixels"
    );
    eprintln!(
        "10×10 square: {}×{} bitmap, {} non-zero pixels",
        bmp.width, bmp.height, non_zero
    );
}

#[test]
fn triangle_produces_bitmap() {
    // Right triangle: (0,0) → (8,0) → (0,8), CCW.
    let points = vec![
        on_pt(0, 0),
        on_pt(8, 0),
        on_pt(0, 8),
    ];
    let contour_ends = vec![2u16];

    let bmp = raster::render(&points, &contour_ends);
    assert!(bmp.width > 0 && bmp.height > 0);
    let non_zero = bmp.pixels.iter().filter(|&&p| p > 0).count();
    assert!(non_zero > 0, "triangle should have non-zero pixels");
    // The triangle covers roughly half of an 8×8 box = ~32 pixels.
    // With AA some border pixels will be partial.
    eprintln!(
        "triangle: {}×{} bitmap, {} non-zero pixels",
        bmp.width, bmp.height, non_zero
    );
}

#[test]
fn empty_outline_produces_empty_bitmap() {
    let bmp = raster::render(&[], &[]);
    assert_eq!(bmp.width, 0);
    assert_eq!(bmp.height, 0);
    assert!(bmp.pixels.is_empty());
}

#[test]
fn square_fully_covers_interior_pixels() {
    // A 4×4 pixel square. Interior pixels (away from edges) should be
    // fully covered (value 255).
    let points = vec![
        on_pt(0, 0),
        on_pt(4, 0),
        on_pt(4, 4),
        on_pt(0, 4),
    ];
    let contour_ends = vec![3u16];

    let bmp = raster::render(&points, &contour_ends);
    assert_eq!(bmp.width, 4);
    assert_eq!(bmp.height, 4);

    // Count fully-covered pixels. With 4x4 supersampling, pixels whose
    // centers are well inside the square should get coverage = SS = 4
    // sub-rows → scaled to 255.
    let full_count = bmp.pixels.iter().filter(|&&p| p == 255).count();
    eprintln!(
        "4×4 square: {} fully-covered pixels (out of {})",
        full_count,
        bmp.pixels.len()
    );
    // We expect at least some pixels to be fully covered.
    assert!(
        full_count > 0,
        "some interior pixels should be fully covered"
    );
}
