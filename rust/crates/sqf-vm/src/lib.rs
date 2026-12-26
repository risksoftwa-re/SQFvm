//! The interpreter: command registry, scopes, control flow and the script
//! scheduler. It has no commands of its own; command crates register them.
//!
//! Commands never recurse into the interpreter. To run script code they return
//! [`Flow::Call`] with a [`Frame`], optionally carrying a [`Continuation`] that
//! decides what happens when the block finishes. Scripts can therefore suspend
//! anywhere and deep script recursion cannot overflow the native stack.

pub mod args;
mod frame;
mod registry;
mod vm;

pub use frame::{Continuation, ErrorHandler, Frame, Locals, Step};
pub use registry::{Flow, Registry, Unwind};
pub use vm::{Namespace, ScriptHandle, ScriptState, Vm, VmOptions};

pub use sqf_core::{
    format_number, set_fixed_decimals, Array, Code, Error, Extension, Instr, Key, Map, Result, Symbol, Type, TypeMask,
    Value,
};

#[cfg(test)]
mod tests;
