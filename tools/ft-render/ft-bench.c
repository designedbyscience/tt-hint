/*
 * ft-bench — FreeType performance benchmark for comparison with tt-hint.
 *
 * Usage: ./ft-bench <font.ttf> <glyph_index> <ppem> <iterations>
 *
 * Loads the font once, then loops FT_Load_Glyph + FT_Render_Glyph the
 * requested number of iterations. Reports total wall-clock nanoseconds
 * and per-glyph nanoseconds to stderr for easy parsing.
 */

#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <mach/mach_time.h>

#include <ft2build.h>
#include FT_FREETYPE_H

static void die(const char *msg, int ft_err) {
    if (ft_err)
        fprintf(stderr, "ft-bench: %s (FT error 0x%02x)\n", msg, ft_err);
    else
        fprintf(stderr, "ft-bench: %s\n", msg);
    exit(1);
}

int main(int argc, char **argv) {
    if (argc != 5) {
        fprintf(stderr,
            "usage: %s <font.ttf> <glyph_index> <ppem> <iterations>\n", argv[0]);
        return 2;
    }

    const char *font_path = argv[1];
    long glyph_idx = strtol(argv[2], NULL, 10);
    long ppem = strtol(argv[3], NULL, 10);
    long iterations = strtol(argv[4], NULL, 10);

    if (iterations <= 0) die("iterations must be > 0", 0);

    FT_Library library;
    FT_Face face;
    FT_Error err;

    err = FT_Init_FreeType(&library);
    if (err) die("FT_Init_FreeType", err);

    err = FT_New_Face(library, font_path, 0, &face);
    if (err) die("FT_New_Face", err);

    err = FT_Set_Pixel_Sizes(face, 0, (FT_UInt)ppem);
    if (err) die("FT_Set_Pixel_Sizes", err);

    /* Warm up: load once to trigger FPGM + PREP */
    err = FT_Load_Glyph(face, (FT_UInt)glyph_idx,
                         FT_LOAD_DEFAULT | FT_LOAD_NO_BITMAP);
    if (err) die("FT_Load_Glyph (warmup)", err);
    err = FT_Render_Glyph(face->glyph, FT_RENDER_MODE_NORMAL);
    if (err) die("FT_Render_Glyph (warmup)", err);

    /* Get timebase info for mach_absolute_time → nanoseconds */
    mach_timebase_info_data_t info;
    mach_timebase_info(&info);

    /* Benchmark: FT_Load_Glyph + FT_Render_Glyph in a tight loop */
    uint64_t start = mach_absolute_time();

    for (long i = 0; i < iterations; i++) {
        FT_Load_Glyph(face, (FT_UInt)glyph_idx,
                       FT_LOAD_DEFAULT | FT_LOAD_NO_BITMAP);
        FT_Render_Glyph(face->glyph, FT_RENDER_MODE_NORMAL);
    }

    uint64_t end = mach_absolute_time();
    uint64_t elapsed_ticks = end - start;
    uint64_t elapsed_ns = elapsed_ticks * info.numer / info.denom;
    double per_glyph_ns = (double)elapsed_ns / (double)iterations;
    double per_glyph_us = per_glyph_ns / 1000.0;

    fprintf(stderr, "FreeType: %ld iterations in %.2f ms (%.2f us/glyph)\n",
            iterations, (double)elapsed_ns / 1e6, per_glyph_us);

    /* Machine-readable output to stdout */
    printf("%llu %ld %.2f\n", (unsigned long long)elapsed_ns, iterations, per_glyph_us);

    FT_Done_Face(face);
    FT_Done_FreeType(library);
    return 0;
}
