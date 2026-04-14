# FreeType Divergence Log

Running log of places where tt-hint intentionally differs from the OpenType
spec, intentionally matches FreeType against the spec, or matches a FreeType
special case. Entries follow the format in `CLAUDE.md` § "Divergence Log
Format". Phase-0 bringup issues belong in commit messages, not here — this
file is reserved for Phase-5+ parity findings.

Categories:
- `Spec bug` — tt-hint was wrong, spec is clear
- `Spec ambiguity` — spec unclear, FreeType interpretation adopted
- `FreeType extension` — FreeType behavior not in spec, adopted for parity
- `Won't fix` — divergence acceptable, documented reason

---

## 2026-04-12: Phase 5 initial baseline — Liberation Sans parity

**Font:** Liberation Sans Regular
**Glyph:** 'A' (and A-Z, a-z, 0-9)
**ppem:** 12, 16, 24

**Observed:**
- At 24ppem, 'A' bitmap dimensions match FreeType (16×17). Pixel error: 31.2%
  (85/272 pixels), max single-pixel error 218, 6 divergent regions.
- At 24ppem aggregate over 62 glyphs: 38.3% overall pixel error.
- At 12/16ppem: many glyphs show dimension mismatches (100% error). Aggregate
  error 96-97%.

**Root cause (initial analysis):**
Multiple contributing factors, not yet separated:
1. **Hinting divergence**: tt-hint's VM moves points differently from FreeType
   in some opcode paths. Likely causes: MIRP/MDRP compensation handling
   (Phase 5 skips engine compensation), WCVTF FUnit scaling (stubbed in
   Phase 1, partially fixed in Phase 5 for CVT loading but not for the
   WCVTF opcode itself), and possible differences in the F_dot_P / move_point
   scaling for non-axis-aligned vectors.
2. **Rasterizer divergence**: tt-hint's 4×4 supersampled scanline fill
   produces different AA profiles than FreeType's span-based rasterizer
   (FreeType uses 256 levels of coverage computed analytically, not via
   supersampling). Expected to contribute ~5-15% pixel error even with
   perfect hinting.
3. **Phantom point positioning**: pp3/pp4 (vertical metrics) are zeroed;
   fonts that reference these during hinting would get wrong values. Most
   horizontal-only fonts don't, but some PREP functions may.
4. **Per-glyph graphics state reset**: Only rp0/rp1/rp2/loop_counter are
   reset between glyphs. FreeType resets additional fields (e.g.
   instruction control flags, zone pointers). Missing resets cause
   cross-glyph state bleeding.

**Category:** Multiple — investigation ongoing
**Fix:** To be addressed iteratively in Phase 5 and Phase 6 work.

---

## 2026-04-13: IP (Interpolate Point) rounding divergence

**Font:** Liberation Sans Regular (and all tier 1/tier 4 fonts)
**Glyph:** all hinted glyphs
**ppem:** all sizes
**Opcode:** IP (0x39)

**Observed:** 98 of 762 divergent outline points across A-Z/a-z at 24ppem
had IP as their last-cause opcode. Typical delta: 0.02 px (1 F26Dot6 unit).
Some larger deltas (~1.25 px) when the rounding error compounded across
multiple interpolation passes.

**Root cause:** Two bugs in the IP implementation:
1. **Division rounding sign handling:** The interpolation formula
   `(old_dist * cur_range + old_range/2) / old_range` used `old_range/2`
   directly as the rounding bias. When `old_range` is negative,
   `old_range/2` is also negative, effectively subtracting the rounding
   bias instead of adding it. FreeType's `FT_MulDiv` normalizes all three
   arguments to positive first, computes `(|a|*|b| + |c|/2) / |c|`, then
   applies the tracked composite sign.
2. **Degenerate case (old_range == 0):** tt-hint shifted the point by half
   of `cur_range`, which is wrong. FreeType sets `new_dist = 0` (no
   movement) when the original range is zero, because interpolation is
   undefined when the reference points coincide.

**Fix:** Rewrote `ft_muldiv` to match FreeType's sign-normalization
exactly. Updated IP to call `zone::ft_muldiv(old_dist, cur_range,
old_range)` instead of inline arithmetic. Fixed degenerate case to leave
the point at its current position.

**Result:** 381/1143 → 743/1143 exact-match points (33.3% → 65.0%).
IP-caused divergences dropped from 98 to 18. Bitmap error for 'A' at
24ppem: 14.3% → 11.8%.

**Category:** Spec bug — tt-hint's rounding was incorrect
**Spec reference:** OpenType spec § IP instruction
**FreeType source:** ttinterp.c Ins_IP, ftcalc.c FT_MulDiv

---

## 2026-04-13: DELTAP backward compatibility skip on untouched points

**Font:** Liberation Sans Regular (glyph 'M', gid 48)
**Glyph:** 'M' (and other glyphs with DELTAP on untouched points)
**ppem:** 24
**Opcode:** DELTAP2 (0x71)
**Bytecode offset:** 0xFE (254 in glyph function)

**Observed:** Point 20 Y-coordinate: 3.688 (tt-hint) vs 2.438 (FreeType).
tt-hint applied a +1.25px DELTAP delta that FreeType skipped.

**Root cause:** FreeType's `TT_SUPPORT_SUBPIXEL_HINTING_MINIMAL` backward
compatibility mode (enabled by default in modern FreeType) skips DELTAP on
points that haven't been explicitly touched on the affected axis. Point 20
was untouched on Y before the DELTAP sequence, so FreeType skipped the
delta. tt-hint applied it unconditionally.

The backward compatibility check in FreeType (ttinterp.c, Ins_DELTAP):
```c
if ( exc->backward_compatibility )
{
    if ( ( exc->zp0.tags[A] & FT_CURVE_TAG_TOUCH_Y ) )
        exc->func_move( ... );  // only if already touched
}
```

**Fix:** Added backward compatibility check to `deltap()`: when
`instruct_control & 0x04 == 0` (backward compat enabled, the default),
skip DELTAP on glyph-zone points that haven't been touched on the
freedom-vector axis.

**Result:** 'M' outlier eliminated (point 20 now matches FreeType).
Max delta across A-Z/a-z at 24ppem reduced from 1.25px to 1.00px.

**Category:** FreeType extension — behavior not in spec, adopted for parity
**Spec reference:** Not in OpenType spec — this is FreeType's interpretation
of backward compatibility for subpixel hinting
**FreeType source:** ttinterp.c Ins_DELTAP, conditional on
TT_SUPPORT_SUBPIXEL_HINTING_MINIMAL

---

## 2026-04-13: Backward compat blocks X-axis moves + IUP tracking

**Font:** All fonts (Liberation Sans, Verdana, Georgia, Tahoma)
**Glyph:** All hinted glyphs
**ppem:** All sizes
**Opcode:** All point-moving opcodes (MDAP, MIAP, MDRP, MIRP, SHP, SHPIX, etc.)

**Observed:** Investigation of 'G' glyph 1.00px outlier led to discovery
that FreeType's `TT_SUPPORT_SUBPIXEL_HINTING_MINIMAL` backward compatibility
mode blocks ALL X-axis point coordinate moves. In backward compat mode
(the default when `INSTCTRL bit 2` is not set):
- `Direct_Move_X`: X movement suppressed entirely (only touch flag set)
- `Direct_Move_Y`: Y movement suppressed only after IUP runs on both axes
  (backward_compatibility state reaches 0x7)
- `Direct_Move` (diagonal): X component blocked, Y blocked only post-IUP

This affects every point-moving opcode, not just DELTAP.

**Root cause:** FreeType's `zone.rs:move_point()` equivalent (`Direct_Move_X/Y`)
gates coordinate changes on `backward_compatibility` state. Our `move_point`
applied moves unconditionally on both axes.

Additionally, FreeType tracks IUP progress: after IUP runs on both axes
(state 0x7), subsequent IUP calls are skipped and all Y-axis moves are
also blocked.

**Fix:**
1. Added `BackwardCompat` enum to `zone::move_point` with `blocks_x()`
   and `blocks_y()` checks matching FreeType's conditions
2. Added `backward_compat_state` to `Vm` tracking IUP progress (0x4→0x7)
3. `Vm::backward_compat()` returns the current restriction based on
   `instruct_control` bit 2 and the IUP state
4. IUP now updates `backward_compat_state` and skips if both axes done

**Result:** 869→879 exact match points (76.0%→76.9%). IP divergences
13→9. No more 100% bitmap errors at 24ppem (worst went from 'x'@100% to
'8'@47.5%). 24ppem aggregate bitmap error 22.81%→21.85%.

**Category:** FreeType extension — subpixel hinting backward compatibility,
not in the OpenType spec
**FreeType source:** ttinterp.c Direct_Move_X/Y/Direct_Move, all gated on
`exc->backward_compatibility`

---

## 2026-04-13: DELTAC pop order reversed (cvt_idx/arg swap)

**Font:** Verdana Regular (and all fonts using DELTAC in PREP)
**Glyph:** All — DELTAC is used during PREP to normalize CVT values
**ppem:** All sizes
**Opcode:** DELTAC1 (0x73), DELTAC2 (0x74), DELTAC3 (0x75)

**Observed:** Verdana 'b' bitmap height: 18px (ours) vs 19px (FreeType).
Point 12 Y: 18.0 (ours) vs 19.0 (FreeType). Traced to CVT[1] = 1152
(ours) vs 1216 (FreeType). CVT[1] is copied from CVT[182] during PREP's
CVT normalization. CVT[182] starts at 1167 (scaled from FUnit 1556).
FreeType's DELTAC1 at PREP offset 614 adds +64 raw (1.0px) to CVT[182]
at ppem 24, making it 1231. Our DELTAC didn't fire because the pop order
was wrong.

**Root cause:** DELTAC pops in the OPPOSITE order from DELTAP:
- DELTAP: A = arg_byte (first pop/top), B = point_idx (second pop/below)
- DELTAC: A = cvt_idx (first pop/top), B = arg_byte (second pop/below)

Our implementation used the same pop order for both (arg first, index
second), matching DELTAP but not DELTAC. FreeType's source confirms:
```c
// DELTAP: A = (FT_UShort)exc->stack[exc->args + 1];  // arg
//         B = exc->stack[exc->args];                   // point
// DELTAC: A = (FT_ULong)*(--args);                    // cvt_idx
//         B = *(--args);                               // arg
```

With the wrong pop order, our DELTAC read the CVT index as the arg byte
and vice versa. The ppem matching failed (used cvt_idx as ppem_rel
instead of the actual arg byte), so DELTACs never fired during PREP.

**Fix:** Swapped pop order in `deltac()`: cvt_idx first, arg second.

**Result:** Verdana dimension mismatches: 11 → 5 (6 fixed: b, d, f, h, k, l).
Point exact matches: 831 → 852 (51.6% → 53.0%). Liberation unchanged.

**Category:** Spec bug — our DELTAC pop order was wrong
**Spec reference:** OpenType spec § DELTAC1 instruction
**FreeType source:** ttinterp.c Ins_DELTAC, lines A=*(--args), B=*(--args)

---

**Fixes applied in Phase 6:**
- WCVTF now properly scales FUnits to F26Dot6 using `funit * ppem * 64 / upem`
- Per-glyph GS reset now restores post-PREP state and resets zone pointers,
  reference points, loop counter, and stack (matching FreeType's `tt_loader_init`)
- Composite glyph loading implemented: component records, XY offsets,
  2×2 transforms, recursive loading, phantom points on the composite
- `load_glyph` unified entry point dispatches simple vs composite

---

## 2026-04-13: Phase 6 adversarial font testing — Verdana, Georgia, Tahoma

**Fonts:** Verdana Regular, Georgia Regular, Tahoma Regular (system fonts)
**Glyph set:** A-Z, a-z (52 characters)
**ppem:** 12, 24

**Observed:**
All three fonts: FPGM completes, PREP completes, no crashes or panics. VM
handles adversarial hinting programs (21-69 functions per font) successfully.

| Font    | ppem | Dim-match | Pixel error |
|---------|------|-----------|-------------|
| Verdana | 12   | 40/52     | 75.0%       |
| Verdana | 24   | 42/52     | 49.8%       |
| Georgia | 12   | 32/52     | 77.0%       |
| Georgia | 24   | 20/52     | 80.2%       |
| Tahoma  | 12   | 19/52     | 88.0%       |
| Tahoma  | 24   | 15/52     | 86.3%       |

**Analysis:**
The high error rate has two primary components:
1. **Hinting divergence** — the VM produces different point positions from
   FreeType, causing different outline shapes and bitmap dimensions.
   Leading causes: engine compensation in MDRP/MIRP (not implemented),
   possible differences in MIAP/MIRP cut-in handling for edge cases,
   and missing INSTCTRL-based behavior modifiers.
2. **Rasterizer divergence** — the 4×4 supersampled scanline fill differs
   structurally from FreeType's analytic coverage rasterizer. Even with
   identical outlines, pixel values would differ by ~5-15%.

Verdana at 24ppem shows the best parity (49.8% pixel error, 42/52 dimension
matches), suggesting the hinting is closest for larger sizes with simple
programs.

**Category:** Multiple — infrastructure complete, iterative convergence needed
**Next steps:**
- Implement engine compensation (MDRP/MIRP distance types)
- Add INSTCTRL flag handling (backward compatibility modes)
- Replace supersampled rasterizer with analytic coverage for lower error floor
- Modify ft-render to output hinted point coordinates for isolated hinting
  comparison
