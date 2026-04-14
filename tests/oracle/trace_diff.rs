//! Root-cause analysis: given divergent points from `PointDiff`,
//! cross-reference the `TraceLog` to find which opcodes caused each
//! divergent point's position.

use tt_hint::trace::{Axis, OpcodeCause, PointMove, TraceEvent, TraceLog, Zone};

use super::point_diff::PointDivergence;

/// A traced opcode that contributed to a point's divergence.
#[derive(Clone, Debug)]
pub struct DivergenceCause {
    pub point_index: u32,
    pub axis: Axis,
    pub cause: OpcodeCause,
    pub old_raw: i32,
    pub new_raw: i32,
}

/// Find all PointMove events that touched any of the divergent points.
pub fn find_causes(trace: &TraceLog, divergences: &[PointDivergence]) -> Vec<DivergenceCause> {
    let indices: std::collections::HashSet<u32> = divergences
        .iter()
        .filter(|d| !d.is_phantom)
        .map(|d| d.point_index)
        .collect();

    trace
        .point_mutations()
        .filter(|m| m.zone == Zone::Glyph && indices.contains(&m.point_index))
        .map(|m| DivergenceCause {
            point_index: m.point_index,
            axis: m.axis,
            cause: m.cause,
            old_raw: m.old.raw(),
            new_raw: m.new.raw(),
        })
        .collect()
}

/// For a single divergent point, find its full mutation history.
pub fn mutation_history<'a>(
    trace: &'a TraceLog,
    point_index: u32,
) -> Vec<&'a PointMove> {
    trace
        .point_mutations()
        .filter(|m| m.zone == Zone::Glyph && m.point_index == point_index)
        .collect()
}

/// Produce a diagnostic report for the top N divergent points.
pub fn diagnostic_report(
    trace: &TraceLog,
    divergences: &[PointDivergence],
    limit: usize,
) -> String {
    let mut sorted: Vec<_> = divergences
        .iter()
        .filter(|d| !d.is_phantom)
        .collect();
    sorted.sort_by(|a, b| {
        let ad = a.delta_x.abs().max(a.delta_y.abs());
        let bd = b.delta_x.abs().max(b.delta_y.abs());
        bd.cmp(&ad)
    });

    let mut report = String::new();

    for div in sorted.iter().take(limit) {
        report.push_str(&format!(
            "Point {}: tt({:.2},{:.2}) ft({:.2},{:.2}) Δ({:.2},{:.2})\n",
            div.point_index,
            div.tt_x.to_f64(),
            div.tt_y.to_f64(),
            div.ft_x.to_f64(),
            div.ft_y.to_f64(),
            div.delta_x as f64 / 64.0,
            div.delta_y as f64 / 64.0,
        ));

        let history = mutation_history(trace, div.point_index);
        if history.is_empty() {
            report.push_str("  (no PointMove events — point was never moved by hinting)\n");
        } else {
            for (i, m) in history.iter().enumerate() {
                let marker = if i + 1 == history.len() {
                    " ← LAST"
                } else {
                    ""
                };
                report.push_str(&format!(
                    "  [{}] {:?} {:?}: {:.2} → {:.2}{}\n",
                    i + 1,
                    m.cause,
                    m.axis,
                    m.old.to_f64(),
                    m.new.to_f64(),
                    marker,
                ));
            }
        }
    }

    // Aggregate: which opcodes are most commonly the last cause?
    let mut cause_counts: std::collections::HashMap<OpcodeCause, u32> =
        std::collections::HashMap::new();
    for div in divergences.iter().filter(|d| !d.is_phantom) {
        if let Some(last) = trace.last_mutation_of(Zone::Glyph, div.point_index) {
            *cause_counts.entry(last.cause).or_default() += 1;
        }
    }
    if !cause_counts.is_empty() {
        report.push_str("\nLast-cause opcode frequency:\n");
        let mut counts: Vec<_> = cause_counts.into_iter().collect();
        counts.sort_by(|a, b| b.1.cmp(&a.1));
        for (cause, count) in counts {
            report.push_str(&format!("  {:?}: {} points\n", cause, count));
        }
    }

    report
}
