//! Glyph loader: parse simple glyphs from a TrueType font's `glyf` table,
//! scale from FUnits to F26Dot6 pixels, and produce a `GlyphData` ready
//! for the VM's glyph zone.
//!
//! Phase 5 deliverable. Handles simple glyphs only; composite glyphs
//! (negative `numberOfContours`) are deferred to Phase 6.

use crate::f26dot6::F26Dot6;
use crate::vm::zone::ZonePoint;

/// Parsed glyph data ready for the VM's glyph zone.
#[derive(Clone, Debug)]
pub struct GlyphData {
    pub points: Vec<ZonePoint>,
    pub contour_ends: Vec<u16>,
    pub instructions: Vec<u8>,
}

/// Font-level tables needed by the glyph loader.
pub struct FontTables<'a> {
    pub head: &'a [u8],
    pub maxp: &'a [u8],
    pub loca: &'a [u8],
    pub glyf: &'a [u8],
    pub hmtx: &'a [u8],
    pub hhea: &'a [u8],
    /// OS/2 table (optional — used for vertical metrics/phantom pp3).
    pub os2: Option<&'a [u8]>,
}

impl<'a> FontTables<'a> {
    pub fn units_per_em(&self) -> u16 {
        // head table offset 18: unitsPerEm (u16 BE)
        u16::from_be_bytes([self.head[18], self.head[19]])
    }

    pub fn index_to_loc_format(&self) -> i16 {
        // head table offset 50: indexToLocFormat (i16 BE)
        i16::from_be_bytes([self.head[50], self.head[51]])
    }

    pub fn num_glyphs(&self) -> u16 {
        // maxp offset 4: numGlyphs (u16 BE)
        u16::from_be_bytes([self.maxp[4], self.maxp[5]])
    }

    /// Ascender from OS/2 sTypoAscender, or hhea ascender as fallback.
    pub fn ascender(&self) -> i16 {
        if let Some(os2) = self.os2 {
            if os2.len() >= 70 {
                return i16::from_be_bytes([os2[68], os2[69]]); // sTypoAscender
            }
        }
        // hhea offset 4: ascender
        i16::from_be_bytes([self.hhea[4], self.hhea[5]])
    }

    /// Descender from OS/2 sTypoDescender, or hhea descender as fallback.
    pub fn descender(&self) -> i16 {
        if let Some(os2) = self.os2 {
            if os2.len() >= 72 {
                return i16::from_be_bytes([os2[70], os2[71]]); // sTypoDescender
            }
        }
        i16::from_be_bytes([self.hhea[6], self.hhea[7]])
    }

    pub fn num_h_metrics(&self) -> u16 {
        // hhea offset 34: numberOfHMetrics (u16 BE)
        u16::from_be_bytes([self.hhea[34], self.hhea[35]])
    }

    /// Read advance width and left side bearing from hmtx for a glyph.
    pub fn h_metrics(&self, glyph_id: u16) -> (u16, i16) {
        let num_hm = self.num_h_metrics() as usize;
        if (glyph_id as usize) < num_hm {
            let off = glyph_id as usize * 4;
            let aw = u16::from_be_bytes([self.hmtx[off], self.hmtx[off + 1]]);
            let lsb = i16::from_be_bytes([self.hmtx[off + 2], self.hmtx[off + 3]]);
            (aw, lsb)
        } else {
            // Use the last entry's advance width.
            let last = (num_hm - 1) * 4;
            let aw = u16::from_be_bytes([self.hmtx[last], self.hmtx[last + 1]]);
            let lsb_off = num_hm * 4 + (glyph_id as usize - num_hm) * 2;
            let lsb = if lsb_off + 2 <= self.hmtx.len() {
                i16::from_be_bytes([self.hmtx[lsb_off], self.hmtx[lsb_off + 1]])
            } else {
                0
            };
            (aw, lsb)
        }
    }
}

/// Load a simple glyph from the font, scaled to the given ppem.
///
/// Returns `None` if the glyph is empty (zero-length in loca), composite,
/// or the glyph ID is out of range. Composite glyph support is Phase 6.
pub fn load_simple_glyph(
    tables: &FontTables<'_>,
    glyph_id: u16,
    ppem: u16,
) -> Option<GlyphData> {
    let upem = tables.units_per_em() as i64;
    if upem == 0 {
        return None;
    }
    let is_long = tables.index_to_loc_format() != 0;

    // Look up glyph offset and length from loca.
    let (offset, next_offset) = if is_long {
        let base = glyph_id as usize * 4;
        if base + 8 > tables.loca.len() {
            return None;
        }
        let o = read_u32(tables.loca, base) as usize;
        let n = read_u32(tables.loca, base + 4) as usize;
        (o, n)
    } else {
        let base = glyph_id as usize * 2;
        if base + 4 > tables.loca.len() {
            return None;
        }
        let o = read_u16(tables.loca, base) as usize * 2;
        let n = read_u16(tables.loca, base + 2) as usize * 2;
        (o, n)
    };

    if offset == next_offset {
        return None; // empty glyph (e.g. space)
    }
    if offset >= tables.glyf.len() {
        return None;
    }

    let data = &tables.glyf[offset..];
    let num_contours = read_i16(data, 0);
    if num_contours < 0 {
        return None; // composite glyph — Phase 6
    }
    let num_contours = num_contours as usize;
    if num_contours == 0 {
        return None;
    }

    // Skip bounding box (4 × i16 = 8 bytes after numberOfContours).
    let mut cursor = 10; // 2 (numContours) + 8 (bbox)

    // Read endPtsOfContours.
    let mut contour_ends = Vec::with_capacity(num_contours);
    for _ in 0..num_contours {
        if cursor + 2 > data.len() {
            return None;
        }
        contour_ends.push(read_u16(data, cursor));
        cursor += 2;
    }

    let num_points = *contour_ends.last()? as usize + 1;

    // Read instructions.
    if cursor + 2 > data.len() {
        return None;
    }
    let instr_len = read_u16(data, cursor) as usize;
    cursor += 2;
    if cursor + instr_len > data.len() {
        return None;
    }
    let instructions = data[cursor..cursor + instr_len].to_vec();
    cursor += instr_len;

    // Read flags (with repeat compression).
    let mut flags = Vec::with_capacity(num_points);
    while flags.len() < num_points {
        if cursor >= data.len() {
            return None;
        }
        let flag = data[cursor];
        cursor += 1;
        flags.push(flag);
        if flag & 0x08 != 0 {
            // REPEAT_FLAG
            if cursor >= data.len() {
                return None;
            }
            let repeat = data[cursor] as usize;
            cursor += 1;
            for _ in 0..repeat {
                flags.push(flag);
            }
        }
    }
    flags.truncate(num_points);

    // Read X coordinates (relative, variable-length).
    let mut x_coords = Vec::with_capacity(num_points);
    let mut x: i32 = 0;
    for &flag in &flags {
        if flag & 0x02 != 0 {
            // X_SHORT_VECTOR: 1 byte
            if cursor >= data.len() {
                return None;
            }
            let dx = data[cursor] as i32;
            cursor += 1;
            if flag & 0x10 != 0 {
                x += dx; // positive
            } else {
                x -= dx; // negative
            }
        } else if flag & 0x10 != 0 {
            // X_IS_SAME: no delta, x unchanged
        } else {
            // 2-byte signed delta
            if cursor + 2 > data.len() {
                return None;
            }
            let dx = read_i16(data, cursor) as i32;
            cursor += 2;
            x += dx;
        }
        x_coords.push(x);
    }

    // Read Y coordinates.
    let mut y_coords = Vec::with_capacity(num_points);
    let mut y: i32 = 0;
    for &flag in &flags {
        if flag & 0x04 != 0 {
            // Y_SHORT_VECTOR
            if cursor >= data.len() {
                return None;
            }
            let dy = data[cursor] as i32;
            cursor += 1;
            if flag & 0x20 != 0 {
                y += dy;
            } else {
                y -= dy;
            }
        } else if flag & 0x20 != 0 {
            // Y_IS_SAME
        } else {
            if cursor + 2 > data.len() {
                return None;
            }
            let dy = read_i16(data, cursor) as i32;
            cursor += 2;
            y += dy;
        }
        y_coords.push(y);
    }

    // Scale from FUnits to F26Dot6 pixels, matching FreeType's two-step
    // approach: FT_DivFix to compute a 16.16 scale factor, then FT_MulFix
    // per coordinate. This ensures rounding matches FreeType exactly.
    let scale_16_16 = ft_divfix(ppem as i64 * 64, upem);
    let scale = |funit: i32| -> F26Dot6 {
        F26Dot6::from_raw(ft_mulfix(funit as i64, scale_16_16) as i32)
    };

    let mut points = Vec::with_capacity(num_points + 4); // +4 phantom points
    for i in 0..num_points {
        let sx = scale(x_coords[i]);
        let sy = scale(y_coords[i]);
        points.push(ZonePoint {
            original_x: sx,
            original_y: sy,
            current_x: sx,
            current_y: sy,
            on_curve: flags[i] & 0x01 != 0,
            touched_x: false,
            touched_y: false,
        });
    }

    // Append 4 phantom points (indices N..N+3). These are essential:
    // glyph programs reference them by index for advance/bearing control.
    let (advance_width, _lsb) = tables.h_metrics(glyph_id);
    let phantom = |x: i32, y: i32| ZonePoint {
        original_x: scale(x),
        original_y: scale(y),
        current_x: scale(x),
        current_y: scale(y),
        on_curve: false,
        touched_x: false,
        touched_y: false,
    };
    points.push(phantom(0, 0));                          // pp1: horizontal origin
    points.push(phantom(advance_width as i32, 0));       // pp2: horizontal advance
    let asc = tables.ascender() as i32;
    let desc = tables.descender() as i32;
    points.push(phantom(0, asc));                        // pp3: vertical origin (ascender)
    points.push(phantom(0, desc));                       // pp4: vertical advance (descender)

    Some(GlyphData {
        points,
        contour_ends,
        instructions,
    })
}

/// Load a glyph (simple or composite), scaled to the given ppem.
///
/// This is the main entry point: it dispatches to `load_simple_glyph` or
/// `load_composite_glyph` based on `numberOfContours`.
pub fn load_glyph(
    tables: &FontTables<'_>,
    glyph_id: u16,
    ppem: u16,
) -> Option<GlyphData> {
    let upem = tables.units_per_em() as i64;
    if upem == 0 {
        return None;
    }
    let is_long = tables.index_to_loc_format() != 0;
    let (offset, next_offset) = glyph_offset(tables, glyph_id, is_long)?;
    if offset == next_offset || offset >= tables.glyf.len() {
        return None;
    }

    let data = &tables.glyf[offset..];
    let num_contours = read_i16(data, 0);

    if num_contours >= 0 {
        load_simple_glyph(tables, glyph_id, ppem)
    } else {
        load_composite_glyph(tables, glyph_id, ppem, data)
    }
}

/// Load a composite glyph: parse component records, recursively load
/// each component's outline, apply transforms, combine.
fn load_composite_glyph(
    tables: &FontTables<'_>,
    glyph_id: u16,
    ppem: u16,
    data: &[u8],
) -> Option<GlyphData> {
    let upem = tables.units_per_em() as i64;
    let scale_16_16 = ft_divfix(ppem as i64 * 64, upem);
    let scale_f = |funit: i32| -> F26Dot6 {
        F26Dot6::from_raw(ft_mulfix(funit as i64, scale_16_16) as i32)
    };

    // Composite glyph header: numberOfContours (i16, negative) + bbox (8 bytes)
    let mut cursor = 10usize;
    let mut all_points: Vec<ZonePoint> = Vec::new();
    let mut all_contour_ends: Vec<u16> = Vec::new();
    let mut composite_instructions: Vec<u8> = Vec::new();

    // Composite component flags
    const ARG_1_AND_2_ARE_WORDS: u16 = 0x0001;
    const ARGS_ARE_XY_VALUES: u16 = 0x0002;
    const WE_HAVE_A_SCALE: u16 = 0x0008;
    const MORE_COMPONENTS: u16 = 0x0020;
    const WE_HAVE_AN_X_AND_Y_SCALE: u16 = 0x0040;
    const WE_HAVE_A_TWO_BY_TWO: u16 = 0x0080;
    const WE_HAVE_INSTRUCTIONS: u16 = 0x0100;

    loop {
        if cursor + 4 > data.len() {
            break;
        }
        let flags = read_u16(data, cursor);
        let comp_glyph_id = read_u16(data, cursor + 2);
        cursor += 4;

        // Read arguments (offset or point indices).
        let (arg1, arg2) = if flags & ARG_1_AND_2_ARE_WORDS != 0 {
            if cursor + 4 > data.len() { break; }
            let a1 = read_i16(data, cursor) as i32;
            let a2 = read_i16(data, cursor + 2) as i32;
            cursor += 4;
            (a1, a2)
        } else {
            if cursor + 2 > data.len() { break; }
            let a1 = data[cursor] as i8 as i32;
            let a2 = data[cursor + 1] as i8 as i32;
            cursor += 2;
            (a1, a2)
        };

        // Read optional scale/transform.
        let (scale_x, scale_01, scale_10, scale_y) = if flags & WE_HAVE_A_SCALE != 0 {
            if cursor + 2 > data.len() { break; }
            let s = read_i16(data, cursor) as f64 / 16384.0; // F2Dot14
            cursor += 2;
            (s, 0.0, 0.0, s)
        } else if flags & WE_HAVE_AN_X_AND_Y_SCALE != 0 {
            if cursor + 4 > data.len() { break; }
            let sx = read_i16(data, cursor) as f64 / 16384.0;
            let sy = read_i16(data, cursor + 2) as f64 / 16384.0;
            cursor += 4;
            (sx, 0.0, 0.0, sy)
        } else if flags & WE_HAVE_A_TWO_BY_TWO != 0 {
            if cursor + 8 > data.len() { break; }
            let xx = read_i16(data, cursor) as f64 / 16384.0;
            let xy = read_i16(data, cursor + 2) as f64 / 16384.0;
            let yx = read_i16(data, cursor + 4) as f64 / 16384.0;
            let yy = read_i16(data, cursor + 6) as f64 / 16384.0;
            cursor += 8;
            (xx, xy, yx, yy)
        } else {
            (1.0, 0.0, 0.0, 1.0) // identity
        };

        let has_transform = scale_x != 1.0 || scale_y != 1.0
            || scale_01 != 0.0 || scale_10 != 0.0;

        // Recursively load the component glyph (guard against infinite recursion).
        if comp_glyph_id == glyph_id {
            break; // self-referencing composite
        }
        let component = load_glyph(tables, comp_glyph_id, ppem);
        if let Some(comp) = component {
            let point_offset = all_points.len() as u16;

            // Determine the offset to apply to each component point.
            let (dx, dy) = if flags & ARGS_ARE_XY_VALUES != 0 {
                (scale_f(arg1), scale_f(arg2))
            } else {
                // Args are point indices — match points from previous and
                // current component. This is rare; simplified by treating
                // as zero offset.
                (F26Dot6::ZERO, F26Dot6::ZERO)
            };

            // Append component points (excluding phantom points — the
            // composite's own phantoms are added at the end).
            let num_comp_outline = if comp.contour_ends.is_empty() {
                0
            } else {
                *comp.contour_ends.last().unwrap() as usize + 1
            };

            for i in 0..num_comp_outline {
                let mut p = comp.points[i];
                if has_transform {
                    // Apply 2×2 transform.
                    let ox = p.original_x.to_f64();
                    let oy = p.original_y.to_f64();
                    p.original_x = F26Dot6::from_raw(
                        (ox * scale_x + oy * scale_10).round() as i32
                    );
                    p.original_y = F26Dot6::from_raw(
                        (ox * scale_01 + oy * scale_y).round() as i32
                    );
                    let cx = p.current_x.to_f64();
                    let cy = p.current_y.to_f64();
                    p.current_x = F26Dot6::from_raw(
                        (cx * scale_x + cy * scale_10).round() as i32
                    );
                    p.current_y = F26Dot6::from_raw(
                        (cx * scale_01 + cy * scale_y).round() as i32
                    );
                }
                p.original_x = p.original_x + dx;
                p.original_y = p.original_y + dy;
                p.current_x = p.current_x + dx;
                p.current_y = p.current_y + dy;
                all_points.push(p);
            }

            // Adjust contour ends.
            for &ce in &comp.contour_ends {
                all_contour_ends.push(ce + point_offset);
            }
        }

        if flags & MORE_COMPONENTS == 0 {
            // Check for instructions after the last component.
            if flags & WE_HAVE_INSTRUCTIONS != 0 {
                if cursor + 2 <= data.len() {
                    let instr_len = read_u16(data, cursor) as usize;
                    cursor += 2;
                    if cursor + instr_len <= data.len() {
                        composite_instructions = data[cursor..cursor + instr_len].to_vec();
                    }
                }
            }
            break;
        }
    }

    if all_points.is_empty() {
        return None;
    }

    // Append phantom points for the composite glyph.
    let (advance_width, _lsb) = tables.h_metrics(glyph_id);
    let phantom = |x: i32, y: i32| ZonePoint {
        original_x: scale_f(x),
        original_y: scale_f(y),
        current_x: scale_f(x),
        current_y: scale_f(y),
        on_curve: false,
        touched_x: false,
        touched_y: false,
    };
    all_points.push(phantom(0, 0));
    all_points.push(phantom(advance_width as i32, 0));
    all_points.push(phantom(0, 0));
    all_points.push(phantom(0, 0));

    Some(GlyphData {
        points: all_points,
        contour_ends: all_contour_ends,
        instructions: composite_instructions,
    })
}

/// Helper to look up a glyph's offset range in the glyf table.
fn glyph_offset(tables: &FontTables<'_>, glyph_id: u16, is_long: bool) -> Option<(usize, usize)> {
    if is_long {
        let base = glyph_id as usize * 4;
        if base + 8 > tables.loca.len() { return None; }
        Some((read_u32(tables.loca, base) as usize, read_u32(tables.loca, base + 4) as usize))
    } else {
        let base = glyph_id as usize * 2;
        if base + 4 > tables.loca.len() { return None; }
        Some((read_u16(tables.loca, base) as usize * 2, read_u16(tables.loca, base + 2) as usize * 2))
    }
}

/// FreeType's `FT_DivFix`: compute `(a << 16) / b` as a 16.16 fixed-point
/// value, with half-away-from-zero rounding and sign normalization.
fn ft_divfix(a: i64, b: i64) -> i64 {
    if b == 0 {
        return if a >= 0 { i64::MAX } else { i64::MIN };
    }
    let mut s: i64 = 1;
    let mut aa = a;
    let mut bb = b;
    if aa < 0 { aa = -aa; s = -s; }
    if bb < 0 { bb = -bb; s = -s; }
    let q = ((aa << 16) + (bb >> 1)) / bb;
    if s < 0 { -q } else { q }
}

/// FreeType's `FT_MulFix`: compute `(a * b + 0x8000) >> 16` with sign
/// normalization. `a` is typically FUnits (or 26.6), `b` is 16.16.
fn ft_mulfix(a: i64, b: i64) -> i64 {
    let mut s: i64 = 1;
    let mut aa = a;
    let mut bb = b;
    if aa < 0 { aa = -aa; s = -s; }
    if bb < 0 { bb = -bb; s = -s; }
    let c = (aa * bb + 0x8000) >> 16;
    if s < 0 { -c } else { c }
}

fn read_u16(data: &[u8], offset: usize) -> u16 {
    u16::from_be_bytes([data[offset], data[offset + 1]])
}

fn read_i16(data: &[u8], offset: usize) -> i16 {
    i16::from_be_bytes([data[offset], data[offset + 1]])
}

fn read_u32(data: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes([data[offset], data[offset + 1], data[offset + 2], data[offset + 3]])
}
