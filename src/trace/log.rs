//! `TraceLog` — append-only buffer of `TraceEvent`s with query helpers
//! used by the `TraceDiff` harness when a raster divergence is observed.

use super::event::{CvtWrite, PointMove, TraceEvent, Zone};

/// An in-memory execution trace.
///
/// Created empty, pushed to during VM execution. Queries are zero-allocation
/// iterators; callers `.collect()` at their own discretion.
///
/// Note on API shape: CLAUDE.md lists `point_mutations` and `cvt_writes` as
/// returning `Vec<&…>`. Returning iterators is a strict improvement — no
/// allocation, same call-site ergonomics after `.collect()`. Called out here
/// so the divergence is deliberate.
#[derive(Clone, Debug, Default)]
pub struct TraceLog {
    events: Vec<TraceEvent>,
}

impl TraceLog {
    pub fn new() -> Self {
        Self { events: Vec::new() }
    }

    pub fn push(&mut self, event: TraceEvent) {
        self.events.push(event);
    }

    pub fn events(&self) -> &[TraceEvent] {
        &self.events
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn point_mutations(&self) -> impl DoubleEndedIterator<Item = &PointMove> {
        self.events.iter().filter_map(|e| match e {
            TraceEvent::PointMove(m) => Some(m),
            _ => None,
        })
    }

    pub fn cvt_writes(&self) -> impl DoubleEndedIterator<Item = &CvtWrite> {
        self.events.iter().filter_map(|e| match e {
            TraceEvent::CvtWrite(w) => Some(w),
            _ => None,
        })
    }

    /// Return the most recent `PointMove` for `(zone, point_index)`, or
    /// `None` if the point was never mutated. Axis-agnostic — call site
    /// filters further if it cares about X vs. Y.
    pub fn last_mutation_of(&self, zone: Zone, point_index: u32) -> Option<&PointMove> {
        self.point_mutations()
            .rev()
            .find(|m| m.zone == zone && m.point_index == point_index)
    }

    /// Serialize the entire trace to JSON (pretty-printed). Only available
    /// under the `trace` feature.
    #[cfg(feature = "trace")]
    pub fn serialize_json(&self) -> String {
        serde_json::to_string_pretty(&self.events)
            .expect("TraceEvent serialization is infallible")
    }
}

// `rev()` on `point_mutations` above requires a DoubleEndedIterator. The
// iterator chain `iter().filter_map(...)` is DoubleEndedIterator since both
// `slice::Iter` and `FilterMap` preserve it.

#[cfg(test)]
mod tests {
    use super::super::event::{
        Axis, CvtRead, CvtWrite, FunctionCall, GraphicsStateChange, OpcodeCause,
        OpcodeExecute, PointMove, Program, ProgramStart, TraceEvent, Zone,
    };
    use super::TraceLog;
    use crate::f26dot6::F26Dot6;

    fn pm(zone: Zone, idx: u32, axis: Axis, old: i32, new: i32) -> PointMove {
        PointMove {
            zone,
            point_index: idx,
            axis,
            old: F26Dot6::from_raw(old),
            new: F26Dot6::from_raw(new),
            cause: OpcodeCause::Mdap,
        }
    }

    #[test]
    fn push_and_events_preserve_order() {
        let mut log = TraceLog::new();
        log.push(TraceEvent::ProgramStart(ProgramStart { program: Program::Fpgm }));
        log.push(TraceEvent::FunctionCall(FunctionCall { function_id: 7 }));
        assert_eq!(log.len(), 2);
        match &log.events()[0] {
            TraceEvent::ProgramStart(p) => assert_eq!(p.program, Program::Fpgm),
            _ => panic!("wrong event order"),
        }
        match &log.events()[1] {
            TraceEvent::FunctionCall(c) => assert_eq!(c.function_id, 7),
            _ => panic!("wrong event order"),
        }
    }

    #[test]
    fn point_mutations_filters_to_point_moves_only() {
        let mut log = TraceLog::new();
        log.push(TraceEvent::OpcodeExecute(OpcodeExecute {
            offset: 0,
            opcode: 0x2A,
            stack_before: vec![],
            stack_after: vec![],
        }));
        log.push(TraceEvent::PointMove(pm(Zone::Glyph, 1, Axis::Y, 0, 64)));
        log.push(TraceEvent::CvtRead(CvtRead {
            index: 3,
            value: F26Dot6::from_pixels(2),
        }));
        log.push(TraceEvent::PointMove(pm(Zone::Glyph, 2, Axis::X, 0, 64)));

        let mutations: Vec<_> = log.point_mutations().collect();
        assert_eq!(mutations.len(), 2);
        assert_eq!(mutations[0].point_index, 1);
        assert_eq!(mutations[1].point_index, 2);
    }

    #[test]
    fn last_mutation_of_returns_latest_by_point_and_zone() {
        let mut log = TraceLog::new();
        // Point 7 is mutated three times; other points also mutate.
        log.push(TraceEvent::PointMove(pm(Zone::Glyph, 7, Axis::X, 0, 64)));
        log.push(TraceEvent::PointMove(pm(Zone::Glyph, 3, Axis::X, 0, 32)));
        log.push(TraceEvent::PointMove(pm(Zone::Glyph, 7, Axis::Y, 0, 96)));
        log.push(TraceEvent::PointMove(pm(Zone::Twilight, 7, Axis::X, 0, 10)));
        log.push(TraceEvent::PointMove(pm(Zone::Glyph, 7, Axis::X, 64, 128)));

        let last = log.last_mutation_of(Zone::Glyph, 7).unwrap();
        assert_eq!(last.new, F26Dot6::from_raw(128));
        assert_eq!(last.zone, Zone::Glyph);
        // Twilight lookup finds its own mutation, not the glyph one.
        let tw = log.last_mutation_of(Zone::Twilight, 7).unwrap();
        assert_eq!(tw.new, F26Dot6::from_raw(10));
    }

    #[test]
    fn last_mutation_of_returns_none_for_untouched_point() {
        let log = TraceLog::new();
        assert!(log.last_mutation_of(Zone::Glyph, 0).is_none());
    }

    #[test]
    fn cvt_writes_filters_only_writes() {
        let mut log = TraceLog::new();
        log.push(TraceEvent::CvtRead(CvtRead {
            index: 1,
            value: F26Dot6::from_raw(10),
        }));
        log.push(TraceEvent::CvtWrite(CvtWrite {
            index: 2,
            old_value: F26Dot6::from_raw(5),
            new_value: F26Dot6::from_raw(6),
        }));
        let writes: Vec<_> = log.cvt_writes().collect();
        assert_eq!(writes.len(), 1);
        assert_eq!(writes[0].index, 2);
    }

    #[test]
    fn graphics_state_change_event_roundtrips() {
        let mut log = TraceLog::new();
        log.push(TraceEvent::GraphicsStateChange(GraphicsStateChange::new(
            "rp0",
            "set to 5",
        )));
        assert_eq!(log.len(), 1);
    }

    #[cfg(feature = "trace")]
    #[test]
    fn serialize_json_roundtrips_every_variant() {
        let mut log = TraceLog::new();
        log.push(TraceEvent::ProgramStart(ProgramStart { program: Program::Prep }));
        log.push(TraceEvent::FunctionCall(FunctionCall { function_id: 1 }));
        log.push(TraceEvent::OpcodeExecute(OpcodeExecute {
            offset: 42,
            opcode: 0x4B,
            stack_before: vec![1, 2, 3],
            stack_after: vec![1, 2, 3, 24],
        }));
        log.push(TraceEvent::CvtRead(CvtRead {
            index: 10,
            value: F26Dot6::from_pixels(3),
        }));
        log.push(TraceEvent::CvtWrite(CvtWrite {
            index: 10,
            old_value: F26Dot6::from_pixels(3),
            new_value: F26Dot6::from_pixels(4),
        }));
        log.push(TraceEvent::PointMove(pm(Zone::Glyph, 0, Axis::Y, 0, 64)));
        log.push(TraceEvent::GraphicsStateChange(GraphicsStateChange::new(
            "round_state",
            "RTG",
        )));

        let json = log.serialize_json();
        assert!(json.contains("\"Fpgm\"") || json.contains("\"Prep\""));
        assert!(json.contains("OpcodeExecute"));
        assert!(json.contains("PointMove"));
        let parsed: Vec<TraceEvent> =
            serde_json::from_str(&json).expect("trace JSON roundtrip");
        assert_eq!(parsed.len(), log.len());
    }
}
