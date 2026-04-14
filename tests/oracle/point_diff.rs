//! Point-level comparison between tt-hint and FreeType hinted positions.

use tt_hint::f26dot6::F26Dot6;
use tt_hint::vm::zone::ZonePoint;

use super::runner::OraclePoints;

/// A single divergent point.
#[derive(Clone, Debug)]
pub struct PointDivergence {
    pub point_index: u32,
    pub tt_x: F26Dot6,
    pub tt_y: F26Dot6,
    pub ft_x: F26Dot6,
    pub ft_y: F26Dot6,
    pub delta_x: i32, // raw F26Dot6 units
    pub delta_y: i32,
    pub is_phantom: bool,
}

/// Aggregate result of comparing all points.
#[derive(Clone, Debug)]
pub struct PointDiff {
    pub total_outline_points: u32,
    pub divergent_count: u32,
    pub exact_match_count: u32,
    pub max_delta: i32, // max of abs(delta_x), abs(delta_y) across all points
    pub mean_delta: f64,
    pub divergences: Vec<PointDivergence>,
    /// If original (pre-hinting) coordinates disagree, this is a scaling
    /// bug in the glyph loader, not a hinting bug.
    pub original_mismatch_count: u32,
}

impl PointDiff {
    /// Compare tt-hint glyph zone points against FreeType oracle points.
    ///
    /// `tt_points` should include phantom points at indices N..N+3 (where N
    /// is the number of outline points). `ft` has outline points in `.points`
    /// and phantom points in `.phantom_points`.
    pub fn compare(tt_points: &[ZonePoint], ft: &OraclePoints) -> Self {
        let ft_n = ft.points.len();
        let n = ft_n.min(tt_points.len());

        let mut divergences = Vec::new();
        let mut exact = 0u32;
        let mut max_d: i32 = 0;
        let mut sum_d: i64 = 0;

        // Compare outline points.
        for i in 0..n {
            let tt = &tt_points[i];
            let ftp = &ft.points[i];

            let dx = tt.current_x.raw() - ftp.x.raw();
            let dy = tt.current_y.raw() - ftp.y.raw();

            let ad = dx.abs().max(dy.abs());
            max_d = max_d.max(ad);
            sum_d += dx.abs() as i64 + dy.abs() as i64;

            if dx == 0 && dy == 0 {
                exact += 1;
            } else {
                divergences.push(PointDivergence {
                    point_index: i as u32,
                    tt_x: tt.current_x,
                    tt_y: tt.current_y,
                    ft_x: ftp.x,
                    ft_y: ftp.y,
                    delta_x: dx,
                    delta_y: dy,
                    is_phantom: false,
                });
            }
        }

        // Compare phantom points (tt indices N..N+3).
        for (pi, ftp) in ft.phantom_points.iter().enumerate() {
            let tt_idx = ft_n + pi;
            if tt_idx < tt_points.len() {
                let tt = &tt_points[tt_idx];
                let dx = tt.current_x.raw() - ftp.x.raw();
                let dy = tt.current_y.raw() - ftp.y.raw();
                if dx != 0 || dy != 0 {
                    divergences.push(PointDivergence {
                        point_index: tt_idx as u32,
                        tt_x: tt.current_x,
                        tt_y: tt.current_y,
                        ft_x: ftp.x,
                        ft_y: ftp.y,
                        delta_x: dx,
                        delta_y: dy,
                        is_phantom: true,
                    });
                }
            }
        }

        // Check original coordinates for scaling sanity.
        let mut orig_mismatch = 0u32;
        for i in 0..n {
            let tt = &tt_points[i];
            let ftp = &ft.points[i];
            // We can't compare originals directly because FreeType doesn't
            // output originals in our current format. Skip for now.
            let _ = (tt, ftp);
        }

        let total = n as u32;
        let mean = if total > 0 {
            sum_d as f64 / (2.0 * total as f64)
        } else {
            0.0
        };

        PointDiff {
            total_outline_points: total,
            divergent_count: divergences.iter().filter(|d| !d.is_phantom).count() as u32,
            exact_match_count: exact,
            max_delta: max_d,
            mean_delta: mean,
            divergences,
            original_mismatch_count: orig_mismatch,
        }
    }

    pub fn summary(&self) -> String {
        format!(
            "{}/{} points exact, {} divergent, max delta {:.2} px, mean delta {:.3} px",
            self.exact_match_count,
            self.total_outline_points,
            self.divergent_count,
            self.max_delta as f64 / 64.0,
            self.mean_delta / 64.0,
        )
    }

    pub fn detailed_report(&self, limit: usize) -> String {
        let mut s = self.summary();
        s.push('\n');
        let mut sorted = self.divergences.clone();
        sorted.sort_by(|a, b| {
            let ad = a.delta_x.abs().max(a.delta_y.abs());
            let bd = b.delta_x.abs().max(b.delta_y.abs());
            bd.cmp(&ad) // largest first
        });
        for d in sorted.iter().take(limit) {
            let tag = if d.is_phantom { " (phantom)" } else { "" };
            s.push_str(&format!(
                "  pt[{}]{}: tt({:.2},{:.2}) ft({:.2},{:.2}) Δ({:.2},{:.2})\n",
                d.point_index,
                tag,
                d.tt_x.to_f64(),
                d.tt_y.to_f64(),
                d.ft_x.to_f64(),
                d.ft_y.to_f64(),
                d.delta_x as f64 / 64.0,
                d.delta_y as f64 / 64.0,
            ));
        }
        s
    }
}
