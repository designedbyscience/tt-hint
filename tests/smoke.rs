//! Phase 0 end-to-end smoke test: drive the FreeType oracle, render 'A'
//! from Liberation Sans, and assert the returned bitmap is non-empty.
//!
//! If `tools/ft-render/ft-render` hasn't been built yet, the test prints a
//! skip message and succeeds. Build it with `make -C tools/ft-render`.

#[path = "oracle/mod.rs"]
mod oracle;

use std::path::PathBuf;

#[test]
fn freetype_oracle_renders_liberation_sans_capital_a() {
    if !oracle::oracle_available() {
        eprintln!(
            "skipping smoke test: ft-render binary not built. \
             Run `make -C tools/ft-render` to enable."
        );
        return;
    }

    let font_path: PathBuf = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/corpus/tier1/LiberationSans-Regular.ttf");
    assert!(
        font_path.exists(),
        "LiberationSans-Regular.ttf missing from tests/corpus/tier1; \
         see docs/font-corpus.md for instructions"
    );

    let glyph_id = resolve_char_to_gid(&font_path, 'A');
    let harness = oracle::FreeTypeOracle::discover().expect("ft-render located");
    let bitmap = harness
        .render(&font_path, glyph_id, 24)
        .expect("oracle render succeeded");

    assert!(
        bitmap.width > 0 && bitmap.height > 0,
        "bitmap had zero extent: {}x{}",
        bitmap.width,
        bitmap.height
    );
    assert_eq!(
        bitmap.pixels.len(),
        (bitmap.width * bitmap.height) as usize,
        "pixel buffer size mismatch"
    );
    assert!(
        bitmap.pixels.iter().any(|&p| p > 0),
        "rendered 'A' bitmap was entirely blank — oracle pipeline broken"
    );
}

/// Use `ttf-parser` to turn a character literal into a glyph index,
/// avoiding brittle hardcoded IDs that change between font releases.
fn resolve_char_to_gid(font: &std::path::Path, ch: char) -> u16 {
    let bytes = std::fs::read(font).expect("read font bytes");
    let face = ttf_parser::Face::parse(&bytes, 0).expect("parse font");
    face.glyph_index(ch)
        .expect("font contained the requested character")
        .0
}
