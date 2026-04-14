//! VM error type. All Phase 1+ fallible operations return `Result<_, VmError>`.
//!
//! Design goal: a typed error from every failure site so callers can tell a
//! benign "opcode not implemented in this phase" outcome apart from real
//! bugs (stack underflow, OOB writes, bytecode truncation, etc.). This is
//! what lets CLAUDE.md's "without crashing" criterion hold for Phase 1:
//! the interpreter never panics; it always returns a classified error.

use crate::trace::Program;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VmError {
    /// PC ran off the end of the program, or a PUSH operand was truncated.
    BytecodeTruncated {
        program: Program,
        offset: usize,
    },
    /// Pop from an empty stack.
    StackUnderflow { offset: usize },
    /// Push beyond the configured stack capacity.
    StackOverflow { capacity: usize, offset: usize },
    /// Storage index out of configured range.
    StorageOutOfRange {
        index: usize,
        capacity: usize,
        offset: usize,
    },
    /// CVT index out of configured range.
    CvtOutOfRange {
        index: usize,
        capacity: usize,
        offset: usize,
    },
    /// CALL or LOOPCALL of a function id that was never FDEF'd.
    FunctionNotDefined { id: u32, offset: usize },
    /// FDEF encountered without a matching ENDF in the remaining bytecode.
    UnbalancedFdef { offset: usize },
    /// IF encountered without a matching EIF in the remaining bytecode.
    UnbalancedIf { offset: usize },
    /// Call stack exceeded the configured maximum depth — typically
    /// indicates a malicious or malformed font with recursive FDEFs.
    CallDepthExceeded { depth: u32, offset: usize },
    /// Jump target out of bytecode range.
    JumpOutOfRange {
        target: i64,
        len: usize,
        offset: usize,
    },
    /// Opcode not yet implemented in the current phase. Benign — callers
    /// can treat this as "VM ran successfully up to an unsupported op".
    UnimplementedOpcode { opcode: u8, offset: usize },
    /// A count argument (loop count, push count, etc.) was negative.
    NegativeCount { offset: usize },
    /// CINDEX / MINDEX argument was zero or negative.
    InvalidStackIndex { index: i32, offset: usize },
}

impl std::fmt::Display for VmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VmError::BytecodeTruncated { program, offset } => {
                write!(f, "{:?} bytecode truncated at offset {offset}", program)
            }
            VmError::StackUnderflow { offset } => {
                write!(f, "stack underflow at offset {offset}")
            }
            VmError::StackOverflow { capacity, offset } => write!(
                f,
                "stack overflow at offset {offset} (capacity {capacity})"
            ),
            VmError::StorageOutOfRange {
                index,
                capacity,
                offset,
            } => write!(
                f,
                "storage index {index} out of range (capacity {capacity}) at offset {offset}"
            ),
            VmError::CvtOutOfRange {
                index,
                capacity,
                offset,
            } => write!(
                f,
                "cvt index {index} out of range (capacity {capacity}) at offset {offset}"
            ),
            VmError::FunctionNotDefined { id, offset } => {
                write!(f, "function {id} not defined (CALL at offset {offset})")
            }
            VmError::UnbalancedFdef { offset } => {
                write!(f, "FDEF at offset {offset} has no matching ENDF")
            }
            VmError::UnbalancedIf { offset } => {
                write!(f, "IF at offset {offset} has no matching EIF")
            }
            VmError::CallDepthExceeded { depth, offset } => {
                write!(f, "call depth {depth} exceeded at offset {offset}")
            }
            VmError::JumpOutOfRange { target, len, offset } => write!(
                f,
                "jump to {target} out of range 0..{len} at offset {offset}"
            ),
            VmError::UnimplementedOpcode { opcode, offset } => write!(
                f,
                "opcode 0x{:02X} not implemented in current phase (at offset {offset})",
                opcode
            ),
            VmError::NegativeCount { offset } => {
                write!(f, "negative count at offset {offset}")
            }
            VmError::InvalidStackIndex { index, offset } => {
                write!(f, "invalid stack index {index} at offset {offset}")
            }
        }
    }
}

impl std::error::Error for VmError {}
