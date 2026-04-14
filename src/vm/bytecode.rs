//! Bytecode container: owns the raw bytes of the three TrueType programs
//! (FPGM, PREP, glyph). Deliberately separate from `Vm` so the interpreter
//! can hold an immutable borrow of the bytecode while mutating VM state —
//! without this split, the borrow checker would force us to clone slices
//! on every CALL.

use crate::trace::Program;

/// Raw bytes of the three TrueType programs a font can provide.
///
/// Glyph bytecode is loaded per-glyph by Phase 3+; for Phase 1 the VM only
/// exercises FPGM and PREP, and the `glyph` field is typically empty.
#[derive(Clone, Debug, Default)]
pub struct Bytecodes {
    pub fpgm: Vec<u8>,
    pub prep: Vec<u8>,
    pub glyph: Vec<u8>,
}

impl Bytecodes {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn with_fpgm(mut self, fpgm: impl Into<Vec<u8>>) -> Self {
        self.fpgm = fpgm.into();
        self
    }

    pub fn with_prep(mut self, prep: impl Into<Vec<u8>>) -> Self {
        self.prep = prep.into();
        self
    }

    pub fn with_glyph(mut self, glyph: impl Into<Vec<u8>>) -> Self {
        self.glyph = glyph.into();
        self
    }

    /// Borrow the bytecode for a given program. Returns an empty slice if
    /// the font does not provide that program.
    pub fn program(&self, program: Program) -> &[u8] {
        match program {
            Program::Fpgm => &self.fpgm,
            Program::Prep => &self.prep,
            Program::Glyph => &self.glyph,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builder_and_lookup() {
        let bc = Bytecodes::empty()
            .with_fpgm(vec![1, 2, 3])
            .with_prep(vec![4, 5]);
        assert_eq!(bc.program(Program::Fpgm), &[1, 2, 3]);
        assert_eq!(bc.program(Program::Prep), &[4, 5]);
        assert_eq!(bc.program(Program::Glyph), &[] as &[u8]);
    }
}
