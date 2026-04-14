//! Point geometry opcodes — the core of TrueType hinting.
//!
//! Phase 3 deliverable: MDAP, MIAP, MDRP, MIRP, IP, IUP, SHP, SHPIX,
//! SHC, SHZ, ALIGNRP, ALIGNPTS, ISECT, FLIPPT, FLIPRGON, FLIPRGOFF,
//! MSIRP, SCFS, GC, MD, UTP, SPVTL, SFVTL, SDPVTL.
//!
//! Every point mutator emits `TraceEvent::PointMove` so the trace-based
//! divergence pipeline (Phase 5) can root-cause bad output to a single
//! opcode and point.

use crate::f26dot6::F26Dot6;
use crate::trace::{Axis, OpcodeCause, PointMove, TraceEvent, Zone as TraceZone};
use crate::vm::error::VmError;
use crate::vm::graphics_state::{UnitVector, ZonePointer};
use crate::vm::zone::{self, ZonePoint};
use crate::vm::Vm;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn trace_zone(zp: ZonePointer) -> TraceZone {
    match zp {
        ZonePointer::Twilight => TraceZone::Twilight,
        ZonePointer::Glyph => TraceZone::Glyph,
    }
}

fn emit_point_move(
    vm: &mut Vm,
    zp: ZonePointer,
    point_index: u32,
    old: &ZonePoint,
    new: &ZonePoint,
    cause: OpcodeCause,
) {
    let tz = trace_zone(zp);
    if old.current_x != new.current_x {
        vm.trace_push(TraceEvent::PointMove(PointMove {
            zone: tz,
            point_index,
            axis: Axis::X,
            old: old.current_x,
            new: new.current_x,
            cause,
        }));
    }
    if old.current_y != new.current_y {
        vm.trace_push(TraceEvent::PointMove(PointMove {
            zone: tz,
            point_index,
            axis: Axis::Y,
            old: old.current_y,
            new: new.current_y,
            cause,
        }));
    }
}

/// Read a point from a zone, returning an error if out of range.
fn get_point(vm: &Vm, zp: ZonePointer, idx: usize, offset: usize) -> Result<ZonePoint, VmError> {
    vm.zone_point(zp, idx)
        .copied()
        .ok_or(VmError::InvalidStackIndex {
            index: idx as i32,
            offset,
        })
}

/// Write a point back to its zone.
fn set_point(vm: &mut Vm, zp: ZonePointer, idx: usize, p: ZonePoint) {
    if let Some(slot) = vm.zone_point_mut(zp, idx) {
        *slot = p;
    }
}

/// Project current position of a point onto the projection vector.
fn cur_proj(vm: &Vm, p: &ZonePoint) -> F26Dot6 {
    zone::project_point(vm.graphics_state.projection_vector, p)
}

/// Project original position of a point onto the dual projection vector.
fn orig_proj(vm: &Vm, p: &ZonePoint) -> F26Dot6 {
    zone::project_point_original(vm.graphics_state.dual_projection_vector, p)
}

/// Compute F_dot_P for the current graphics state.
fn cur_f_dot_p(vm: &Vm) -> i64 {
    zone::f_dot_p(
        vm.graphics_state.freedom_vector,
        vm.graphics_state.projection_vector,
    )
}

/// Move a glyph-zone point by `distance` along the freedom vector.
/// Applies backward-compatibility restrictions for the glyph zone.
fn move_pt(vm: &Vm, p: &mut ZonePoint, distance: F26Dot6) {
    zone::move_point(
        vm.graphics_state.freedom_vector,
        cur_f_dot_p(vm),
        p,
        distance,
        vm.backward_compat(),
    );
}

/// Move a twilight-zone point — no backward compat restrictions.
fn move_pt_unchecked(vm: &Vm, p: &mut ZonePoint, distance: F26Dot6) {
    zone::move_point(
        vm.graphics_state.freedom_vector,
        cur_f_dot_p(vm),
        p,
        distance,
        zone::BackwardCompat::Off,
    );
}

// ---------------------------------------------------------------------------
// MDAP — Move Direct Absolute Point
// ---------------------------------------------------------------------------

/// MDAP[a] (0x2E–0x2F): pop a point index. If `a` = 1, round the point's
/// current projected position to grid; if `a` = 0, just touch it.
/// Sets rp0 and rp1 to the point.
pub(crate) fn mdap(vm: &mut Vm, opcode: u8, offset: usize) -> Result<(), VmError> {
    let do_round = opcode & 1 == 1;
    let idx = vm.stack.pop(offset)? as usize;
    let zp0 = vm.graphics_state.zp0;

    // Note: FreeType's MDAP does NOT set original coordinates for twilight
    // zone points (unlike MIAP which does). MDAP only moves current coords
    // and sets touch flags.

    let old = get_point(vm, zp0, idx, offset)?;
    let mut p = old;

    if do_round {
        let cur = cur_proj(vm, &p);
        let rounded = cur.round(vm.graphics_state.round_state);
        let delta = rounded - cur;
        move_pt(vm, &mut p, delta);
    } else {
        // Just touch the point on the freedom-vector axes.
        let fv = vm.graphics_state.freedom_vector;
        if fv.x != 0 { p.touched_x = true; }
        if fv.y != 0 { p.touched_y = true; }
    }

    set_point(vm, zp0, idx, p);
    emit_point_move(vm, zp0, idx as u32, &old, &p, OpcodeCause::Mdap);
    vm.graphics_state.rp0 = idx as u32;
    vm.graphics_state.rp1 = idx as u32;
    Ok(())
}

// ---------------------------------------------------------------------------
// MIAP — Move Indirect Absolute Point
// ---------------------------------------------------------------------------

/// MIAP[a] (0x3E–0x3F): pop CVT index and point index. Move point to the
/// CVT value, optionally rounding. Cut-in applies when `a` = 1.
pub(crate) fn miap(vm: &mut Vm, opcode: u8, offset: usize) -> Result<(), VmError> {
    let do_round = opcode & 1 == 1;
    let cvt_idx = vm.stack.pop(offset)? as usize;
    let pt_idx = vm.stack.pop(offset)? as usize;
    let zp0 = vm.graphics_state.zp0;

    let cvt_distance = vm.cvt.read(cvt_idx, offset)?;

    // Twilight zone: set original AND current coordinates from CVT distance
    // before computing the move. FreeType's Ins_MIAP does:
    //   zp0.org[point] = distance * freeVector
    //   zp0.cur[point] = zp0.org[point]
    if zp0 == ZonePointer::Twilight {
        let mut p = get_point(vm, zp0, pt_idx, offset)?;
        zone::init_twilight_point(
            &mut p,
            cvt_distance,
            vm.graphics_state.freedom_vector,
        );
        set_point(vm, zp0, pt_idx, p);
    }

    let old = get_point(vm, zp0, pt_idx, offset)?;
    let mut p = old;

    let cur = cur_proj(vm, &p);
    let mut new_pos = cvt_distance;

    if do_round {
        let diff = (cur - cvt_distance).abs();
        if diff > vm.graphics_state.control_value_cut_in {
            new_pos = cur;
        }
        new_pos = new_pos.round(vm.graphics_state.round_state);
    }

    move_pt(vm, &mut p, new_pos - cur);
    set_point(vm, zp0, pt_idx, p);
    emit_point_move(vm, zp0, pt_idx as u32, &old, &p, OpcodeCause::Miap);
    vm.graphics_state.rp0 = pt_idx as u32;
    vm.graphics_state.rp1 = pt_idx as u32;
    Ok(())
}

// ---------------------------------------------------------------------------
// MDRP — Move Direct Relative Point
// ---------------------------------------------------------------------------

/// MDRP[abcde] (0xC0–0xDF): move point relative to rp0, measuring from
/// original outlines. Flags encoded in the opcode:
/// - bit 4: set rp0 to the point after move
/// - bit 3: keep minimum distance
/// - bit 2: round the distance
/// - bits 1–0: distance type (engine compensation — Phase 5)
pub(crate) fn mdrp(vm: &mut Vm, opcode: u8, offset: usize) -> Result<(), VmError> {
    let set_rp0 = opcode & 0x10 != 0;
    let keep_min = opcode & 0x08 != 0;
    let do_round = opcode & 0x04 != 0;
    // bits 1-0: distance type — ignored until Phase 5 engine compensation

    let pt_idx = vm.stack.pop(offset)? as usize;
    let zp0 = vm.graphics_state.zp0;
    let zp1 = vm.graphics_state.zp1;
    let rp0 = vm.graphics_state.rp0 as usize;

    let rp0_pt = get_point(vm, zp0, rp0, offset)?;
    let old = get_point(vm, zp1, pt_idx, offset)?;
    let mut p = old;

    // Measure distance from original positions.
    let orig_dist = orig_proj(vm, &p) - orig_proj(vm, &rp0_pt);
    let mut dist = orig_dist;

    if do_round {
        dist = dist.round(vm.graphics_state.round_state);
    }
    if keep_min {
        let min = vm.graphics_state.minimum_distance;
        if orig_dist >= F26Dot6::ZERO {
            dist = dist.max(min);
        } else {
            dist = dist.min(-min);
        }
    }

    // Desired position = rp0 current + adjusted distance.
    let rp0_cur = cur_proj(vm, &rp0_pt);
    let new_pos = rp0_cur + dist;
    let cur = cur_proj(vm, &p);
    move_pt(vm, &mut p, new_pos - cur);

    set_point(vm, zp1, pt_idx, p);
    emit_point_move(vm, zp1, pt_idx as u32, &old, &p, OpcodeCause::Mdrp);
    vm.graphics_state.rp1 = vm.graphics_state.rp0;
    vm.graphics_state.rp2 = pt_idx as u32;
    if set_rp0 {
        vm.graphics_state.rp0 = pt_idx as u32;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// MIRP — Move Indirect Relative Point
// ---------------------------------------------------------------------------

/// MIRP[abcde] (0xE0–0xFF): like MDRP but uses a CVT value for the
/// target distance. Cut-in applies when rounding is on.
pub(crate) fn mirp(vm: &mut Vm, opcode: u8, offset: usize) -> Result<(), VmError> {
    let set_rp0 = opcode & 0x10 != 0;
    let keep_min = opcode & 0x08 != 0;
    let do_round = opcode & 0x04 != 0;

    let cvt_idx = vm.stack.pop(offset)? as usize;
    let pt_idx = vm.stack.pop(offset)? as usize;
    let zp0 = vm.graphics_state.zp0;
    let zp1 = vm.graphics_state.zp1;
    let rp0 = vm.graphics_state.rp0 as usize;

    let rp0_pt = get_point(vm, zp0, rp0, offset)?;
    let cvt_dist = vm.cvt.read(cvt_idx, offset)?;

    // Twilight zone target: set original coordinates to rp0.org + cvt_dist * fv.
    // FreeType: zp1.org[point] = zp0.org[rp0] + distance * freeVector
    if zp1 == ZonePointer::Twilight {
        let fv = vm.graphics_state.freedom_vector;
        let mut p = get_point(vm, zp1, pt_idx, offset)?;
        p.original_x = rp0_pt.original_x + F26Dot6::from_raw(zone::tt_mulfix14(cvt_dist.raw(), fv.x));
        p.original_y = rp0_pt.original_y + F26Dot6::from_raw(zone::tt_mulfix14(cvt_dist.raw(), fv.y));
        p.current_x = p.original_x;
        p.current_y = p.original_y;
        set_point(vm, zp1, pt_idx, p);
    }

    let old = get_point(vm, zp1, pt_idx, offset)?;
    let mut p = old;

    let orig_dist = orig_proj(vm, &p) - orig_proj(vm, &rp0_pt);

    // Auto-flip: if the sign of the original distance doesn't match the
    // sign of the CVT value, negate the CVT value.
    let mut dist = cvt_dist;
    if vm.graphics_state.auto_flip && ((orig_dist.raw() ^ dist.raw()) < 0) {
        dist = -dist;
    }

    if do_round {
        // CVT cut-in
        let diff = (orig_dist - dist).abs();
        if diff > vm.graphics_state.control_value_cut_in {
            dist = orig_dist;
        }
        dist = dist.round(vm.graphics_state.round_state);
    }
    if keep_min {
        let min = vm.graphics_state.minimum_distance;
        if orig_dist >= F26Dot6::ZERO {
            dist = dist.max(min);
        } else {
            dist = dist.min(-min);
        }
    }

    let rp0_cur = cur_proj(vm, &rp0_pt);
    let new_pos = rp0_cur + dist;
    let cur = cur_proj(vm, &p);
    move_pt(vm, &mut p, new_pos - cur);

    set_point(vm, zp1, pt_idx, p);
    emit_point_move(vm, zp1, pt_idx as u32, &old, &p, OpcodeCause::Mirp);
    vm.graphics_state.rp1 = vm.graphics_state.rp0;
    vm.graphics_state.rp2 = pt_idx as u32;
    if set_rp0 {
        vm.graphics_state.rp0 = pt_idx as u32;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// IP — Interpolate Point
// ---------------------------------------------------------------------------

/// IP (0x39): interpolate points between rp1 and rp2. Consumes
/// `loop_counter` point indices from the stack.
pub(crate) fn ip(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let count = vm.graphics_state.loop_counter;
    vm.graphics_state.loop_counter = 1;

    let zp0 = vm.graphics_state.zp0;
    let zp1 = vm.graphics_state.zp1;
    let zp2 = vm.graphics_state.zp2;
    let rp1 = vm.graphics_state.rp1 as usize;
    let rp2 = vm.graphics_state.rp2 as usize;

    let rp1_pt = get_point(vm, zp0, rp1, offset)?;
    let rp2_pt = get_point(vm, zp1, rp2, offset)?;

    let rp1_orig = orig_proj(vm, &rp1_pt);
    let rp2_orig = orig_proj(vm, &rp2_pt);
    let rp1_cur = cur_proj(vm, &rp1_pt);
    let rp2_cur = cur_proj(vm, &rp2_pt);

    let orig_range = rp2_orig - rp1_orig;
    let cur_range = rp2_cur - rp1_cur;

    for _ in 0..count {
        let pt_idx = vm.stack.pop(offset)? as usize;
        let old = get_point(vm, zp2, pt_idx, offset)?;
        let mut p = old;

        let pt_orig = orig_proj(vm, &p);
        let pt_cur = cur_proj(vm, &p);

        let new_pos = if orig_range.raw() != 0 {
            let old_dist = (pt_orig - rp1_orig).raw() as i64;
            let new_dist = zone::ft_muldiv(
                old_dist,
                cur_range.raw() as i64,
                orig_range.raw() as i64,
            );
            let result = F26Dot6::from_raw(rp1_cur.raw() + new_dist as i32);
                    result
        } else {
            pt_cur
        };

        move_pt(vm, &mut p, new_pos - pt_cur);
        set_point(vm, zp2, pt_idx, p);
        emit_point_move(vm, zp2, pt_idx as u32, &old, &p, OpcodeCause::Ip);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// IUP — Interpolate Untouched Points
// ---------------------------------------------------------------------------

/// IUP[y] (0x30) / IUP[x] (0x31): for each contour, interpolate all
/// untouched points between pairs of touched points.
pub(crate) fn iup(vm: &mut Vm, opcode: u8, _offset: usize) -> Result<(), VmError> {
    let do_x = opcode & 1 == 1;

    // Track IUP progress for backward compatibility mode.
    // FreeType: backward_compatibility |= 1 << (opcode & 1)
    // IUP[y] (0x30) sets bit 1, IUP[x] (0x31) sets bit 0.
    // After both: state goes from 0x4 → 0x5/0x6 → 0x7 (post-IUP on both axes).
    if vm.graphics_state.instruct_control & 0x04 == 0 {
        // Check if IUP was already called on both axes (state 0x7) — if so, skip.
        if vm.backward_compat_state == 0x7 {
            return Ok(());
        }
        vm.backward_compat_state |= 1 << (opcode & 1);
    }

    let num_points = vm.glyph_zone.num_points();
    if num_points == 0 {
        return Ok(());
    }

    let contour_ends = vm.glyph_zone.contour_ends.clone();
    let mut start = 0usize;

    for &end_u16 in &contour_ends {
        let end = end_u16 as usize;
        if end >= num_points {
            break;
        }
        iup_contour(vm, start, end, do_x);
        start = end + 1;
    }
    Ok(())
}

fn iup_contour(vm: &mut Vm, start: usize, end: usize, do_x: bool) {
    // Find a touched point in the contour to anchor the interpolation.
    let mut first_touched = None;
    for i in start..=end {
        let p = &vm.glyph_zone.points[i];
        if (do_x && p.touched_x) || (!do_x && p.touched_y) {
            first_touched = Some(i);
            break;
        }
    }
    let Some(first) = first_touched else {
        return; // no touched points in contour — nothing to interpolate
    };

    // Walk the contour, interpolating between consecutive touched points.
    let contour_len = end - start + 1;
    let mut anchor = first;
    loop {
        // Find next touched point after `anchor`, wrapping around.
        let mut next = anchor;
        loop {
            next = start + (next - start + 1) % contour_len;
            if next == anchor {
                break; // wrapped fully — only one touched point
            }
            let p = &vm.glyph_zone.points[next];
            if (do_x && p.touched_x) || (!do_x && p.touched_y) {
                break;
            }
        }

        // Interpolate untouched points between anchor and next.
        iup_segment(vm, start, end, anchor, next, do_x);

        anchor = next;
        if anchor == first {
            break;
        }
    }
}

fn iup_segment(vm: &mut Vm, start: usize, end: usize, a: usize, b: usize, do_x: bool) {
    let contour_len = end - start + 1;
    let get_orig = |idx: usize| -> i32 {
        let p = &vm.glyph_zone.points[idx];
        if do_x { p.original_x.raw() } else { p.original_y.raw() }
    };
    let get_cur = |idx: usize| -> i32 {
        let p = &vm.glyph_zone.points[idx];
        if do_x { p.current_x.raw() } else { p.current_y.raw() }
    };

    let a_orig = get_orig(a);
    let b_orig = get_orig(b);
    let a_cur = get_cur(a);
    let b_cur = get_cur(b);

    let mut idx = start + (a - start + 1) % contour_len;
    while idx != b {
        let p = &vm.glyph_zone.points[idx];
        if (do_x && !p.touched_x) || (!do_x && !p.touched_y) {
            let p_orig = if do_x { p.original_x.raw() } else { p.original_y.raw() };

            let new_val = if a_orig == b_orig {
                // Both reference points have the same original coord → shift
                // by the delta of reference point `a` (FreeType uses the
                // delta of the first touched point in the pair).
                let delta_a = a_cur - a_orig;
                p_orig + delta_a
            } else {
                // Interpolate or extrapolate.
                let (lo_orig, hi_orig, lo_cur, hi_cur) = if a_orig < b_orig {
                    (a_orig, b_orig, a_cur, b_cur)
                } else {
                    (b_orig, a_orig, b_cur, a_cur)
                };

                if p_orig <= lo_orig {
                    // Extrapolate below.
                    lo_cur + (p_orig - lo_orig)
                } else if p_orig >= hi_orig {
                    // Extrapolate above.
                    hi_cur + (p_orig - hi_orig)
                } else {
                    // Interpolate using FT_MulDiv for rounding parity.
                    let new_dist = zone::ft_muldiv(
                        p_orig as i64 - lo_orig as i64,
                        hi_cur as i64 - lo_cur as i64,
                        hi_orig as i64 - lo_orig as i64,
                    );
                    lo_cur + new_dist as i32
                }
            };

            let p = &mut vm.glyph_zone.points[idx];
            if do_x {
                p.current_x = F26Dot6::from_raw(new_val);
            } else {
                p.current_y = F26Dot6::from_raw(new_val);
            }
        }
        idx = start + (idx - start + 1) % contour_len;
    }
}

// ---------------------------------------------------------------------------
// SHP — Shift Point
// ---------------------------------------------------------------------------

/// SHP[a] (0x32–0x33): shift `loop` points by the same displacement as
/// rp2 (a=0) or rp1 (a=1).
pub(crate) fn shp(vm: &mut Vm, opcode: u8, offset: usize) -> Result<(), VmError> {
    let count = vm.graphics_state.loop_counter;
    vm.graphics_state.loop_counter = 1;

    let (rp_zp, rp_idx) = if opcode & 1 == 0 {
        (vm.graphics_state.zp1, vm.graphics_state.rp2 as usize)
    } else {
        (vm.graphics_state.zp0, vm.graphics_state.rp1 as usize)
    };
    let zp2 = vm.graphics_state.zp2;

    let rp = get_point(vm, rp_zp, rp_idx, offset)?;
    let displacement = cur_proj(vm, &rp) - orig_proj(vm, &rp);

    for _ in 0..count {
        let pt_idx = vm.stack.pop(offset)? as usize;
        let old = get_point(vm, zp2, pt_idx, offset)?;
        let mut p = old;
        move_pt(vm, &mut p, displacement);
        set_point(vm, zp2, pt_idx, p);
        emit_point_move(vm, zp2, pt_idx as u32, &old, &p, OpcodeCause::Shp);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// SHPIX — Shift Point by Pixel Amount
// ---------------------------------------------------------------------------

/// SHPIX (0x38): pop `distance`, then pop `loop` point indices. Move each
/// point by `distance` along the freedom vector (not the projection vector).
pub(crate) fn shpix(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let distance = F26Dot6::from_raw(vm.stack.pop(offset)?);
    let count = vm.graphics_state.loop_counter;
    vm.graphics_state.loop_counter = 1;
    let zp2 = vm.graphics_state.zp2;

    for _ in 0..count {
        let pt_idx = vm.stack.pop(offset)? as usize;
        let old = get_point(vm, zp2, pt_idx, offset)?;
        let mut p = old;
        move_pt(vm, &mut p, distance);
        set_point(vm, zp2, pt_idx, p);
        emit_point_move(vm, zp2, pt_idx as u32, &old, &p, OpcodeCause::Shpix);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// SHC — Shift Contour
// ---------------------------------------------------------------------------

/// SHC[a] (0x34–0x35): shift all points of a contour by the same
/// displacement as the reference point.
pub(crate) fn shc(vm: &mut Vm, opcode: u8, offset: usize) -> Result<(), VmError> {
    let contour_idx = vm.stack.pop(offset)? as usize;
    let (rp_zp, rp_idx) = if opcode & 1 == 0 {
        (vm.graphics_state.zp1, vm.graphics_state.rp2 as usize)
    } else {
        (vm.graphics_state.zp0, vm.graphics_state.rp1 as usize)
    };
    let rp = get_point(vm, rp_zp, rp_idx, offset)?;
    let displacement = cur_proj(vm, &rp) - orig_proj(vm, &rp);

    // Determine contour point range (SHC always operates on glyph zone).
    let start = if contour_idx == 0 {
        0usize
    } else {
        vm.glyph_zone.contour_ends.get(contour_idx - 1).map_or(0, |&e| e as usize + 1)
    };
    let end = vm.glyph_zone.contour_ends.get(contour_idx).map_or(0, |&e| e as usize);

    for i in start..=end {
        if i >= vm.glyph_zone.points.len() { break; }
        let old = vm.glyph_zone.points[i];
        let mut p = old;
        move_pt(vm, &mut p, displacement);
        vm.glyph_zone.points[i] = p;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// SHZ — Shift Zone
// ---------------------------------------------------------------------------

/// SHZ[a] (0x36–0x37): shift all points in a zone by the reference
/// point's displacement.
pub(crate) fn shz(vm: &mut Vm, opcode: u8, offset: usize) -> Result<(), VmError> {
    let zone_val = vm.stack.pop(offset)?;
    let (rp_zp, rp_idx) = if opcode & 1 == 0 {
        (vm.graphics_state.zp1, vm.graphics_state.rp2 as usize)
    } else {
        (vm.graphics_state.zp0, vm.graphics_state.rp1 as usize)
    };

    let rp = get_point(vm, rp_zp, rp_idx, offset)?;
    let displacement = cur_proj(vm, &rp) - orig_proj(vm, &rp);
    let fv = vm.graphics_state.freedom_vector;
    let fdp = cur_f_dot_p(vm);

    let target_zp = if zone_val == 0 { ZonePointer::Twilight } else { ZonePointer::Glyph };
    let len = vm.zone_len(target_zp);
    for i in 0..len {
        if let Some(p) = vm.zone_point_mut(target_zp, i) {
            zone::move_point(fv, fdp, p, displacement, zone::BackwardCompat::Off);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// ALIGNRP — Align to Reference Point
// ---------------------------------------------------------------------------

/// ALIGNRP (0x3C): move `loop` points so their projected position matches rp0.
pub(crate) fn alignrp(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let count = vm.graphics_state.loop_counter;
    vm.graphics_state.loop_counter = 1;
    let zp0 = vm.graphics_state.zp0;
    let zp1 = vm.graphics_state.zp1;
    let rp0 = vm.graphics_state.rp0 as usize;

    let rp0_cur = cur_proj(vm, &get_point(vm, zp0, rp0, offset)?);

    for _ in 0..count {
        let pt_idx = vm.stack.pop(offset)? as usize;
        let old = get_point(vm, zp1, pt_idx, offset)?;
        let mut p = old;
        let cur = cur_proj(vm, &p);
        move_pt(vm, &mut p, rp0_cur - cur);
        set_point(vm, zp1, pt_idx, p);
        emit_point_move(vm, zp1, pt_idx as u32, &old, &p, OpcodeCause::AlignRp);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// ALIGNPTS — Align Points
// ---------------------------------------------------------------------------

/// ALIGNPTS (0x27): pop two point indices, move each to the average of
/// their projected positions.
pub(crate) fn alignpts(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let pt2 = vm.stack.pop(offset)? as usize;
    let pt1 = vm.stack.pop(offset)? as usize;
    let zp0 = vm.graphics_state.zp0;
    let zp1 = vm.graphics_state.zp1;

    let p1 = get_point(vm, zp0, pt1, offset)?;
    let p2 = get_point(vm, zp1, pt2, offset)?;

    let c1 = cur_proj(vm, &p1);
    let c2 = cur_proj(vm, &p2);
    let mid = F26Dot6::from_raw((c1.raw() + c2.raw()) >> 1);

    let mut np1 = p1;
    let mut np2 = p2;
    move_pt(vm, &mut np1, mid - c1);
    move_pt(vm, &mut np2, mid - c2);
    set_point(vm, zp0, pt1, np1);
    set_point(vm, zp1, pt2, np2);
    emit_point_move(vm, zp0, pt1 as u32, &p1, &np1, OpcodeCause::AlignPts);
    emit_point_move(vm, zp1, pt2 as u32, &p2, &np2, OpcodeCause::AlignPts);
    Ok(())
}

// ---------------------------------------------------------------------------
// ISECT — Move Point to Intersection
// ---------------------------------------------------------------------------

/// ISECT (0x0F): pop 5 point indices (a1, a0, b1, b0, p), move p to the
/// intersection of lines (a0,a1) and (b0,b1).
pub(crate) fn isect(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let a1 = vm.stack.pop(offset)? as usize;
    let a0 = vm.stack.pop(offset)? as usize;
    let b1 = vm.stack.pop(offset)? as usize;
    let b0 = vm.stack.pop(offset)? as usize;
    let pt = vm.stack.pop(offset)? as usize;

    let zp2 = vm.graphics_state.zp2;
    let zp0 = vm.graphics_state.zp0;
    let zp1 = vm.graphics_state.zp1;

    let pa0 = get_point(vm, zp1, a0, offset)?;
    let pa1 = get_point(vm, zp1, a1, offset)?;
    let pb0 = get_point(vm, zp0, b0, offset)?;
    let pb1 = get_point(vm, zp0, b1, offset)?;
    let old = get_point(vm, zp2, pt, offset)?;

    // Line intersection using 2D cross product (all in F26Dot6).
    let ax = pa1.current_x.raw() as i64 - pa0.current_x.raw() as i64;
    let ay = pa1.current_y.raw() as i64 - pa0.current_y.raw() as i64;
    let bx = pb1.current_x.raw() as i64 - pb0.current_x.raw() as i64;
    let by = pb1.current_y.raw() as i64 - pb0.current_y.raw() as i64;

    let denom = ax * by - ay * bx;
    let mut p = old;
    if denom != 0 {
        let dx = pb0.current_x.raw() as i64 - pa0.current_x.raw() as i64;
        let dy = pb0.current_y.raw() as i64 - pa0.current_y.raw() as i64;
        let t = (dx * by - dy * bx) * 64 / denom; // scale to 26.6
        p.current_x = F26Dot6::from_raw(
            (pa0.current_x.raw() as i64 + (ax * t + 32) / 64) as i32,
        );
        p.current_y = F26Dot6::from_raw(
            (pa0.current_y.raw() as i64 + (ay * t + 32) / 64) as i32,
        );
    } else {
        // Lines are parallel — put point at midpoint of the four endpoints.
        p.current_x = F26Dot6::from_raw(
            ((pa0.current_x.raw() as i64 + pa1.current_x.raw() as i64
                + pb0.current_x.raw() as i64 + pb1.current_x.raw() as i64 + 2) / 4) as i32,
        );
        p.current_y = F26Dot6::from_raw(
            ((pa0.current_y.raw() as i64 + pa1.current_y.raw() as i64
                + pb0.current_y.raw() as i64 + pb1.current_y.raw() as i64 + 2) / 4) as i32,
        );
    }
    p.touched_x = true;
    p.touched_y = true;
    set_point(vm, zp2, pt, p);
    emit_point_move(vm, zp2, pt as u32, &old, &p, OpcodeCause::Isect);
    Ok(())
}

// ---------------------------------------------------------------------------
// FLIPPT / FLIPRGON / FLIPRGOFF — on-curve flag manipulation
// ---------------------------------------------------------------------------

/// FLIPPT (0x80): toggle the on-curve flag for `loop` points.
pub(crate) fn flippt(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let count = vm.graphics_state.loop_counter;
    vm.graphics_state.loop_counter = 1;
    for _ in 0..count {
        let idx = vm.stack.pop(offset)? as usize;
        if let Some(p) = vm.glyph_zone.points.get_mut(idx) {
            p.on_curve = !p.on_curve;
        }
    }
    Ok(())
}

/// FLIPRGON (0x81): set on-curve flag for a range of points.
pub(crate) fn fliprgon(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let hi = vm.stack.pop(offset)? as usize;
    let lo = vm.stack.pop(offset)? as usize;
    for idx in lo..=hi {
        if let Some(p) = vm.glyph_zone.points.get_mut(idx) {
            p.on_curve = true;
        }
    }
    Ok(())
}

/// FLIPRGOFF (0x82): clear on-curve flag for a range of points.
pub(crate) fn fliprgoff(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let hi = vm.stack.pop(offset)? as usize;
    let lo = vm.stack.pop(offset)? as usize;
    for idx in lo..=hi {
        if let Some(p) = vm.glyph_zone.points.get_mut(idx) {
            p.on_curve = false;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// MSIRP — Move Stack Indirect Relative Point
// ---------------------------------------------------------------------------

/// MSIRP[a] (0x3A–0x3B): pop distance and point index. Move point so its
/// projected distance from rp0 equals the popped distance.
pub(crate) fn msirp(vm: &mut Vm, opcode: u8, offset: usize) -> Result<(), VmError> {
    let set_rp0 = opcode & 1 == 1;
    let distance = F26Dot6::from_raw(vm.stack.pop(offset)?);
    let pt_idx = vm.stack.pop(offset)? as usize;
    let zp0 = vm.graphics_state.zp0;
    let zp1 = vm.graphics_state.zp1;
    let rp0 = vm.graphics_state.rp0 as usize;

    let rp0_pt = get_point(vm, zp0, rp0, offset)?;

    // Twilight zone target: set original coordinates
    if zp1 == ZonePointer::Twilight {
        let fv = vm.graphics_state.freedom_vector;
        let mut p = get_point(vm, zp1, pt_idx, offset)?;
        p.original_x = rp0_pt.original_x + F26Dot6::from_raw(zone::tt_mulfix14(distance.raw(), fv.x));
        p.original_y = rp0_pt.original_y + F26Dot6::from_raw(zone::tt_mulfix14(distance.raw(), fv.y));
        p.current_x = p.original_x;
        p.current_y = p.original_y;
        set_point(vm, zp1, pt_idx, p);
    }

    let old = get_point(vm, zp1, pt_idx, offset)?;
    let mut p = old;

    let rp0_cur = cur_proj(vm, &rp0_pt);
    let pt_cur = cur_proj(vm, &p);
    let target = rp0_cur + distance;
    move_pt(vm, &mut p, target - pt_cur);

    set_point(vm, zp1, pt_idx, p);
    emit_point_move(vm, zp1, pt_idx as u32, &old, &p, OpcodeCause::Other);
    vm.graphics_state.rp1 = vm.graphics_state.rp0;
    vm.graphics_state.rp2 = pt_idx as u32;
    if set_rp0 {
        vm.graphics_state.rp0 = pt_idx as u32;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// SCFS — Set Coordinate From Stack
// ---------------------------------------------------------------------------

/// SCFS (0x48): pop value, then point index. Set point's projected
/// coordinate to the value.
pub(crate) fn scfs(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let value = F26Dot6::from_raw(vm.stack.pop(offset)?);
    let pt_idx = vm.stack.pop(offset)? as usize;
    let zp2 = vm.graphics_state.zp2;

    let old = get_point(vm, zp2, pt_idx, offset)?;
    let mut p = old;
    let cur = cur_proj(vm, &p);
    move_pt(vm, &mut p, value - cur);
    set_point(vm, zp2, pt_idx, p);
    emit_point_move(vm, zp2, pt_idx as u32, &old, &p, OpcodeCause::Other);
    Ok(())
}

// ---------------------------------------------------------------------------
// GC — Get Coordinate
// ---------------------------------------------------------------------------

/// GC[cur] (0x46) / GC[orig] (0x47): pop a point index, push its projected
/// coordinate (current or original).
pub(crate) fn gc(vm: &mut Vm, opcode: u8, offset: usize) -> Result<(), VmError> {
    let pt_idx = vm.stack.pop(offset)? as usize;
    let zp2 = vm.graphics_state.zp2;
    let p = get_point(vm, zp2, pt_idx, offset)?;
    let value = if opcode & 1 == 1 {
        zone::project_point_original(vm.graphics_state.projection_vector, &p)
    } else {
        cur_proj(vm, &p)
    };
    vm.stack.push(value.raw(), offset)
}

// ---------------------------------------------------------------------------
// MD — Measure Distance
// ---------------------------------------------------------------------------

/// MD[grid] (0x49) / MD[orig] (0x4A): pop two point indices, push the
/// projected distance between them (current grid-fitted or original).
pub(crate) fn md(vm: &mut Vm, opcode: u8, offset: usize) -> Result<(), VmError> {
    let pt2 = vm.stack.pop(offset)? as usize;
    let pt1 = vm.stack.pop(offset)? as usize;
    let zp0 = vm.graphics_state.zp0;
    let zp1 = vm.graphics_state.zp1;

    let p1 = get_point(vm, zp0, pt1, offset)?;
    let p2 = get_point(vm, zp1, pt2, offset)?;

    // FreeType: D = PROJECT(zp0.cur + L, zp1.cur + K) where L=args[0], K=args[1].
    // PROJECT(a, b) = project(a) - project(b). So D = proj(zp0[p1]) - proj(zp1[p2]).
    let dist = if opcode == 0x49 {
        cur_proj(vm, &p1) - cur_proj(vm, &p2)
    } else {
        orig_proj(vm, &p1) - orig_proj(vm, &p2)
    };
    vm.stack.push(dist.raw(), offset)
}

// ---------------------------------------------------------------------------
// UTP — Untouch Point
// ---------------------------------------------------------------------------

/// UTP (0x29): clear the touched flag for a point on the current freedom
/// vector axes.
pub(crate) fn utp(vm: &mut Vm, offset: usize) -> Result<(), VmError> {
    let pt_idx = vm.stack.pop(offset)? as usize;
    let zp0 = vm.graphics_state.zp0;
    let fv = vm.graphics_state.freedom_vector;
    if let Some(p) = vm.zone_point_mut(zp0, pt_idx) {
        if fv.x != 0 { p.touched_x = false; }
        if fv.y != 0 { p.touched_y = false; }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// SPVTL / SFVTL / SDPVTL — Vector from line (needs point access)
// ---------------------------------------------------------------------------

/// SPVTL[par/perp] (0x06–0x07): set projection vector to line direction.
pub(crate) fn spvtl(vm: &mut Vm, opcode: u8, offset: usize) -> Result<(), VmError> {
    let (vec, _) = compute_line_vector(vm, opcode, offset)?;
    vm.graphics_state.projection_vector = vec;
    vm.graphics_state.dual_projection_vector = vec;
    Ok(())
}

/// SFVTL[par/perp] (0x08–0x09): set freedom vector to line direction.
pub(crate) fn sfvtl(vm: &mut Vm, opcode: u8, offset: usize) -> Result<(), VmError> {
    let (vec, _) = compute_line_vector(vm, opcode, offset)?;
    vm.graphics_state.freedom_vector = vec;
    Ok(())
}

/// SDPVTL[par/perp] (0x86–0x87): set dual projection vector to line.
pub(crate) fn sdpvtl(vm: &mut Vm, opcode: u8, offset: usize) -> Result<(), VmError> {
    let (vec, _) = compute_line_vector(vm, opcode, offset)?;
    vm.graphics_state.dual_projection_vector = vec;
    // Also sets projection vector in FreeType.
    vm.graphics_state.projection_vector = vec;
    Ok(())
}

fn compute_line_vector(
    vm: &mut Vm,
    opcode: u8,
    offset: usize,
) -> Result<(UnitVector, (F26Dot6, F26Dot6)), VmError> {
    let perp = opcode & 1 == 1;
    let pt2 = vm.stack.pop(offset)? as usize;
    let pt1 = vm.stack.pop(offset)? as usize;
    let zp1 = vm.graphics_state.zp1;
    let zp2 = vm.graphics_state.zp2;

    let p1 = get_point(vm, zp1, pt1, offset)?;
    let p2 = get_point(vm, zp2, pt2, offset)?;

    let dx = p2.current_x.raw() as i64 - p1.current_x.raw() as i64;
    let dy = p2.current_y.raw() as i64 - p1.current_y.raw() as i64;

    let (vx, vy) = if perp { (dy, -dx) } else { (dx, dy) };

    // Normalize to F2Dot14. The magnitude is sqrt(vx² + vy²). We scale
    // so the result is a unit vector in 2.14 form.
    let len_sq = vx * vx + vy * vy;
    let vec = if len_sq == 0 {
        UnitVector::X // degenerate — default to X
    } else {
        let len = (len_sq as f64).sqrt(); // OK to use f64 for normalization only
        let nx = ((vx as f64 / len) * 16384.0).round() as i16;
        let ny = ((vy as f64 / len) * 16384.0).round() as i16;
        UnitVector { x: nx, y: ny }
    };

    Ok((vec, (F26Dot6::from_raw(dx as i32), F26Dot6::from_raw(dy as i32))))
}
