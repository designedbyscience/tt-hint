/*
 * ft-render — minimal FreeType CLI oracle for tt-hint.
 *
 * Bitmap mode (default):
 *     ./ft-render <font.ttf> <glyph_index> <ppem>
 *     Output: [width:u32 LE] [height:u32 LE] [pixels: u8 * w*h]
 *
 * Points mode:
 *     ./ft-render --points <font.ttf> <glyph_index> <ppem>
 *     Output: hinted point coordinates (see format below)
 *
 * Rendering parameters:
 *     FT_LOAD_DEFAULT (hinting enabled)
 *     FT_RENDER_MODE_NORMAL (256-level grayscale, no LCD subpixel)
 */

#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>

#include <ft2build.h>
#include FT_FREETYPE_H

static void die(const char *msg, int ft_err) {
    if (ft_err)
        fprintf(stderr, "ft-render: %s (FT error 0x%02x)\n", msg, ft_err);
    else
        fprintf(stderr, "ft-render: %s\n", msg);
    exit(1);
}

static void write_u32_le(uint32_t v, FILE *out) {
    unsigned char buf[4];
    buf[0] = (unsigned char)(v & 0xFF);
    buf[1] = (unsigned char)((v >> 8) & 0xFF);
    buf[2] = (unsigned char)((v >> 16) & 0xFF);
    buf[3] = (unsigned char)((v >> 24) & 0xFF);
    if (fwrite(buf, 1, 4, out) != 4)
        die("short write", 0);
}

static void write_i32_le(int32_t v, FILE *out) {
    write_u32_le((uint32_t)v, out);
}

static void write_u16_le(uint16_t v, FILE *out) {
    unsigned char buf[2];
    buf[0] = (unsigned char)(v & 0xFF);
    buf[1] = (unsigned char)((v >> 8) & 0xFF);
    if (fwrite(buf, 1, 2, out) != 2)
        die("short write", 0);
}

static FT_Face load_glyph_common(FT_Library *lib, const char *font_path,
                                  long glyph_idx, long ppem) {
    FT_Error err;
    FT_Face face = NULL;

    err = FT_Init_FreeType(lib);
    if (err) die("FT_Init_FreeType failed", err);

    err = FT_New_Face(*lib, font_path, 0, &face);
    if (err) die("FT_New_Face failed", err);

    err = FT_Set_Pixel_Sizes(face, 0, (FT_UInt)ppem);
    if (err) die("FT_Set_Pixel_Sizes failed", err);

    err = FT_Load_Glyph(face, (FT_UInt)glyph_idx,
                         FT_LOAD_DEFAULT | FT_LOAD_NO_BITMAP);
    if (err) die("FT_Load_Glyph failed", err);

    return face;
}

/*
 * Points mode output format (all little-endian):
 *   [n_points   : u32]
 *   [n_contours : u16]
 *   Per point (n_points times):
 *     [x     : i32]   -- hinted coordinate, F26Dot6
 *     [y     : i32]
 *     [flags : u8]    -- bit 0 = on_curve
 *   Per contour (n_contours times):
 *     [end   : u16]
 *   Phantom points (4 times):
 *     [x : i32] [y : i32]
 */
static void output_points(FT_Face face) {
    FT_GlyphSlot slot = face->glyph;
    FT_Outline  *outline = &slot->outline;

    uint32_t n_points   = (uint32_t)outline->n_points;
    uint16_t n_contours = (uint16_t)outline->n_contours;

    write_u32_le(n_points, stdout);
    write_u16_le(n_contours, stdout);

    for (uint32_t i = 0; i < n_points; ++i) {
        write_i32_le((int32_t)outline->points[i].x, stdout);
        write_i32_le((int32_t)outline->points[i].y, stdout);
        unsigned char flag = (outline->tags[i] & FT_CURVE_TAG_ON) ? 1 : 0;
        if (fwrite(&flag, 1, 1, stdout) != 1)
            die("short write on flag", 0);
    }

    for (uint16_t i = 0; i < n_contours; ++i) {
        write_u16_le((uint16_t)outline->contours[i], stdout);
    }

    /* Phantom points derived from glyph metrics (already hinted, F26Dot6). */
    /* pp1: horizontal origin = (0, 0) */
    write_i32_le(0, stdout);
    write_i32_le(0, stdout);
    /* pp2: horizontal advance */
    write_i32_le((int32_t)slot->metrics.horiAdvance, stdout);
    write_i32_le(0, stdout);
    /* pp3: vertical origin (vertBearingY, or 0 if not available) */
    write_i32_le(0, stdout);
    write_i32_le((int32_t)slot->metrics.vertBearingY, stdout);
    /* pp4: vertical advance */
    write_i32_le(0, stdout);
    write_i32_le((int32_t)(slot->metrics.vertBearingY -
                            slot->metrics.vertAdvance), stdout);
}

static void output_bitmap(FT_Face face) {
    FT_Error err = FT_Render_Glyph(face->glyph, FT_RENDER_MODE_NORMAL);
    if (err) die("FT_Render_Glyph failed", err);

    FT_Bitmap *bmp = &face->glyph->bitmap;
    if (bmp->pixel_mode != FT_PIXEL_MODE_GRAY)
        die("unexpected pixel mode (expected 8-bit grayscale)", 0);

    uint32_t width  = (uint32_t)bmp->width;
    uint32_t height = (uint32_t)bmp->rows;
    int      pitch  = bmp->pitch;

    write_u32_le(width, stdout);
    write_u32_le(height, stdout);

    if (width > 0 && height > 0) {
        for (uint32_t y = 0; y < height; ++y) {
            const unsigned char *row;
            if (pitch >= 0)
                row = bmp->buffer + (size_t)y * (size_t)pitch;
            else
                row = bmp->buffer + (size_t)(height - 1 - y) * (size_t)(-pitch);
            if (fwrite(row, 1, width, stdout) != width)
                die("short write on pixel row", 0);
        }
    }
}

int main(int argc, char **argv) {
    int points_mode = 0;
    int arg_offset  = 0;

    if (argc >= 2 && strcmp(argv[1], "--points") == 0) {
        points_mode = 1;
        arg_offset  = 1;
    }

    if (argc - arg_offset != 4) {
        fprintf(stderr,
            "usage: %s [--points] <font.ttf> <glyph_index> <ppem>\n", argv[0]);
        return 2;
    }

    const char *font_path = argv[1 + arg_offset];
    long glyph_idx = strtol(argv[2 + arg_offset], NULL, 10);
    long ppem      = strtol(argv[3 + arg_offset], NULL, 10);

    if (glyph_idx < 0 || glyph_idx > 0xFFFF)
        die("glyph_index out of range", 0);
    if (ppem <= 0 || ppem > 4096)
        die("ppem out of range", 0);

    FT_Library library = NULL;
    FT_Face face = load_glyph_common(&library, font_path, glyph_idx, ppem);

    if (points_mode)
        output_points(face);
    else
        output_bitmap(face);

    FT_Done_Face(face);
    FT_Done_FreeType(library);
    return 0;
}
