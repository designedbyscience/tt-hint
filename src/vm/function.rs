//! Function table: the index of user-defined functions (FDEF/ENDF) that
//! CALL and LOOPCALL dispatch through.
//!
//! TrueType functions are byte-range views into the program they were
//! defined in (FPGM, PREP, or a glyph program). We store (program, start,
//! end) rather than copying bytes, so `CALL` can reconstruct the callee's
//! bytecode slice from the `Bytecodes` container at call time.

use std::collections::HashMap;

use crate::trace::Program;

/// Definition of a single TrueType function.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct FunctionDef {
    /// Which bytecode table the function body lives in.
    pub program: Program,
    /// Byte offset of the first instruction in the function body
    /// (immediately after the FDEF opcode).
    pub start: usize,
    /// Byte offset of the matching ENDF opcode. The function body is the
    /// half-open range `start..end`; ENDF itself is never executed.
    pub end: usize,
}

/// Map from function id → definition. Used by CALL/LOOPCALL/IDEF lookup.
///
/// Redefinition is allowed — the FreeType interpreter permits later FDEFs
/// to override earlier ones with the same id. Spec is silent on this;
/// matching FreeType is the project policy when the spec is quiet.
#[derive(Clone, Debug, Default)]
pub struct FunctionTable {
    map: HashMap<u32, FunctionDef>,
}

impl FunctionTable {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn define(&mut self, id: u32, def: FunctionDef) {
        self.map.insert(id, def);
    }

    pub fn get(&self, id: u32) -> Option<FunctionDef> {
        self.map.get(&id).copied()
    }

    pub fn contains(&self, id: u32) -> bool {
        self.map.contains_key(&id)
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn define_lookup_and_redefine() {
        let mut t = FunctionTable::new();
        assert!(!t.contains(1));
        t.define(
            1,
            FunctionDef {
                program: Program::Fpgm,
                start: 10,
                end: 20,
            },
        );
        assert_eq!(t.len(), 1);
        assert_eq!(t.get(1).unwrap().start, 10);
        // Redefine is allowed.
        t.define(
            1,
            FunctionDef {
                program: Program::Prep,
                start: 0,
                end: 5,
            },
        );
        assert_eq!(t.len(), 1);
        assert_eq!(t.get(1).unwrap().program, Program::Prep);
        assert_eq!(t.get(1).unwrap().start, 0);
    }
}
