//! FreeType oracle harness: spawns `tools/ft-render/ft-render` and parses
//! its binary output into a `GlyphBitmap`.

use std::path::{Path, PathBuf};
use std::process::Command;

use tt_hint::f26dot6::F26Dot6;
use tt_hint::GlyphBitmap;

/// Errors returned by the oracle harness.
#[derive(Debug)]
pub enum OracleError {
    /// The configured `ft-render` binary does not exist on disk.
    BinaryMissing(PathBuf),
    /// Spawning or waiting on the subprocess failed.
    Spawn(std::io::Error),
    /// The subprocess exited non-zero. `stderr` is captured for diagnosis.
    NonZeroExit { code: Option<i32>, stderr: String },
    /// The subprocess output was too short to contain the header + pixels.
    ShortOutput { expected: usize, actual: usize },
}

impl std::fmt::Display for OracleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OracleError::BinaryMissing(p) => {
                write!(f, "ft-render binary not found at {}", p.display())
            }
            OracleError::Spawn(e) => write!(f, "ft-render spawn failed: {e}"),
            OracleError::NonZeroExit { code, stderr } => {
                write!(f, "ft-render exited {:?}: {}", code, stderr.trim())
            }
            OracleError::ShortOutput { expected, actual } => write!(
                f,
                "ft-render returned {actual} bytes, expected {expected}"
            ),
        }
    }
}

impl std::error::Error for OracleError {}

/// Handle to the `ft-render` CLI, located once and reused for multiple
/// render calls.
pub struct FreeTypeOracle {
    binary_path: PathBuf,
}

impl FreeTypeOracle {
    /// Locate the `ft-render` binary.
    ///
    /// Honors the `FT_RENDER_BIN` env var. Otherwise falls back to
    /// `tools/ft-render/ft-render` resolved relative to `CARGO_MANIFEST_DIR`.
    /// Returns `Err(BinaryMissing)` if the resolved path does not exist —
    /// tests should check `oracle_available()` first and skip in that case.
    pub fn discover() -> Result<Self, OracleError> {
        let path = resolve_binary_path();
        if !path.exists() {
            return Err(OracleError::BinaryMissing(path));
        }
        Ok(Self { binary_path: path })
    }

    /// Render `glyph` from `font` at `ppem` using FreeType and return the
    /// resulting grayscale `GlyphBitmap`.
    pub fn render(
        &self,
        font: &Path,
        glyph: u16,
        ppem: u16,
    ) -> Result<GlyphBitmap, OracleError> {
        let output = Command::new(&self.binary_path)
            .arg(font)
            .arg(glyph.to_string())
            .arg(ppem.to_string())
            .output()
            .map_err(OracleError::Spawn)?;

        if !output.status.success() {
            return Err(OracleError::NonZeroExit {
                code: output.status.code(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            });
        }

        parse_bitmap(&output.stdout)
    }
}

/// A single hinted point from FreeType.
#[derive(Clone, Debug)]
pub struct OraclePoint {
    pub x: F26Dot6,
    pub y: F26Dot6,
    pub on_curve: bool,
}

/// Hinted point data from FreeType for a single glyph.
#[derive(Clone, Debug)]
pub struct OraclePoints {
    pub points: Vec<OraclePoint>,
    pub contour_ends: Vec<u16>,
    pub phantom_points: [OraclePoint; 4],
}

impl FreeTypeOracle {
    /// Load hinted point positions from FreeType (--points mode).
    pub fn load_points(
        &self,
        font: &Path,
        glyph: u16,
        ppem: u16,
    ) -> Result<OraclePoints, OracleError> {
        let output = Command::new(&self.binary_path)
            .arg("--points")
            .arg(font)
            .arg(glyph.to_string())
            .arg(ppem.to_string())
            .output()
            .map_err(OracleError::Spawn)?;

        if !output.status.success() {
            return Err(OracleError::NonZeroExit {
                code: output.status.code(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            });
        }

        parse_points(&output.stdout)
    }
}

fn parse_points(bytes: &[u8]) -> Result<OraclePoints, OracleError> {
    if bytes.len() < 6 {
        return Err(OracleError::ShortOutput {
            expected: 6,
            actual: bytes.len(),
        });
    }
    let n_points = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    let n_contours = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;

    let expected_len = 6 + n_points * 9 + n_contours * 2 + 4 * 8;
    if bytes.len() < expected_len {
        return Err(OracleError::ShortOutput {
            expected: expected_len,
            actual: bytes.len(),
        });
    }

    let mut off = 6;
    let mut points = Vec::with_capacity(n_points);
    for _ in 0..n_points {
        let x = i32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]);
        let y = i32::from_le_bytes([
            bytes[off + 4],
            bytes[off + 5],
            bytes[off + 6],
            bytes[off + 7],
        ]);
        let flag = bytes[off + 8];
        points.push(OraclePoint {
            x: F26Dot6::from_raw(x),
            y: F26Dot6::from_raw(y),
            on_curve: flag & 1 != 0,
        });
        off += 9;
    }

    let mut contour_ends = Vec::with_capacity(n_contours);
    for _ in 0..n_contours {
        contour_ends.push(u16::from_le_bytes([bytes[off], bytes[off + 1]]));
        off += 2;
    }

    let mut phantom = [
        OraclePoint { x: F26Dot6::ZERO, y: F26Dot6::ZERO, on_curve: false },
        OraclePoint { x: F26Dot6::ZERO, y: F26Dot6::ZERO, on_curve: false },
        OraclePoint { x: F26Dot6::ZERO, y: F26Dot6::ZERO, on_curve: false },
        OraclePoint { x: F26Dot6::ZERO, y: F26Dot6::ZERO, on_curve: false },
    ];
    for pp in phantom.iter_mut() {
        let x = i32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]]);
        let y = i32::from_le_bytes([
            bytes[off + 4],
            bytes[off + 5],
            bytes[off + 6],
            bytes[off + 7],
        ]);
        pp.x = F26Dot6::from_raw(x);
        pp.y = F26Dot6::from_raw(y);
        off += 8;
    }

    Ok(OraclePoints {
        points,
        contour_ends,
        phantom_points: phantom,
    })
}

/// Quick check used by tests that want to skip cleanly when the oracle
/// binary hasn't been built yet. Never panics.
pub fn oracle_available() -> bool {
    resolve_binary_path().exists()
}

fn resolve_binary_path() -> PathBuf {
    if let Some(v) = std::env::var_os("FT_RENDER_BIN") {
        return PathBuf::from(v);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tools")
        .join("ft-render")
        .join("ft-render")
}

fn parse_bitmap(bytes: &[u8]) -> Result<GlyphBitmap, OracleError> {
    if bytes.len() < 8 {
        return Err(OracleError::ShortOutput {
            expected: 8,
            actual: bytes.len(),
        });
    }
    let width = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    let height = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let pixel_count = (width as usize) * (height as usize);
    let expected = 8 + pixel_count;
    if bytes.len() != expected {
        return Err(OracleError::ShortOutput {
            expected,
            actual: bytes.len(),
        });
    }
    Ok(GlyphBitmap {
        width,
        height,
        pixels: bytes[8..].to_vec(),
    })
}
