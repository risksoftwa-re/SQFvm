use crate::{Symbol, Value};

/// Index of a command name in the VM's registry.
pub type CmdId = u32;

/// Stack bytecode. Commands are resolved to ids and variables to symbols at
/// compile time.
#[derive(Debug, Clone)]
pub enum Instr {
    Push(Value),
    Local(Symbol),
    Global(Symbol),
    Nular(CmdId),
    Unary(CmdId),
    Binary(CmdId),
    Assign(Symbol),
    AssignLocal(Symbol),
    AssignGlobal(Symbol),
    MakeArray(u32),
    /// Drops the previous statement's value.
    Clear,
}

impl PartialEq for Instr {
    fn eq(&self, other: &Self) -> bool {
        use Instr::*;
        match (self, other) {
            (Push(a), Push(b)) => a.equals(b),
            (Local(a), Local(b)) | (Global(a), Global(b)) => a == b,
            (Assign(a), Assign(b)) | (AssignLocal(a), AssignLocal(b)) | (AssignGlobal(a), AssignGlobal(b)) => a == b,
            (Nular(a), Nular(b)) | (Unary(a), Unary(b)) | (Binary(a), Binary(b)) => a == b,
            (MakeArray(a), MakeArray(b)) => a == b,
            (Clear, Clear) => true,
            _ => false,
        }
    }
}

/// A compiled block.
#[derive(Debug)]
pub struct Code {
    pub instructions: Vec<Instr>,
    /// Source line of each instruction.
    pub lines: Vec<u32>,
    /// Text `str` shows between the braces.
    pub source: String,
    /// `compileFinal`: variables holding it cannot be overwritten.
    pub is_final: bool,
}

impl Code {
    pub fn empty() -> Code {
        Code { instructions: Vec::new(), lines: Vec::new(), source: String::new(), is_final: false }
    }
}
