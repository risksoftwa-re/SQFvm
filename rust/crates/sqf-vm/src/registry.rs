use std::collections::HashMap;

use sqf_core::{CmdId, Result, Type, TypeMask, Value};
use sqf_syntax::{Arity, Operators, KNOWN_COMMANDS};

use crate::{Frame, Vm};

/// What a flow command asks the interpreter to do.
pub enum Flow {
    /// The command finished with a value.
    Value(Value),
    /// Run a block; its result becomes the command's result.
    Call(Box<Frame>),
    /// Leave one or more scopes.
    Unwind(Unwind),
    /// Suspend the script for this many seconds.
    Sleep(f32),
}

impl Flow {
    pub fn call(frame: Frame) -> Flow {
        Flow::Call(Box::new(frame))
    }
}

pub enum Unwind {
    /// Finish the current scope (a matched `case`).
    Scope(Value),
    /// `break` / `breakWith`: leave the innermost loop.
    Break(Value),
    /// `continue` / `continueWith`: finish the loop's current iteration.
    Continue(Value),
    /// `breakOut`: leave the scope with this name.
    Named(String, Value),
    /// `breakTo`: continue in the scope with this name.
    To(String),
    /// Stop the whole script.
    Script,
}

pub(crate) enum NularFn {
    Pure(fn(&mut Vm) -> Result<Value>),
    Flow(fn(&mut Vm) -> Result<Flow>),
}

#[derive(Clone, Copy)]
pub(crate) enum UnaryFn {
    Pure(fn(&mut Vm, Value) -> Result<Value>),
    Flow(fn(&mut Vm, Value) -> Result<Flow>),
}

#[derive(Clone, Copy)]
pub(crate) enum BinaryFn {
    Pure(fn(&mut Vm, Value, Value) -> Result<Value>),
    Flow(fn(&mut Vm, Value, Value) -> Result<Flow>),
}

pub(crate) struct Command {
    pub name: Box<str>,
    pub arity: Arity,
    pub nular: Option<NularFn>,
    pub unary: Vec<(TypeMask, UnaryFn)>,
    pub binary: Vec<(TypeMask, TypeMask, BinaryFn)>,
}

impl Command {
    pub fn find_unary(&self, right: Type) -> Option<UnaryFn> {
        self.unary.iter().find(|(m, _)| m.contains(right)).map(|(_, f)| *f)
    }

    pub fn find_binary(&self, left: Type, right: Type) -> Option<BinaryFn> {
        self.binary.iter().find(|(l, r, _)| l.contains(left) && r.contains(right)).map(|(_, _, f)| *f)
    }
}

/// All command names and their implementations.
///
/// Every command of the C++ implementation is pre-declared, so scripts parse the
/// same way even where no handler exists yet.
pub struct Registry {
    pub(crate) commands: Vec<Command>,
    ids: HashMap<Box<str>, CmdId>,
}

impl Default for Registry {
    fn default() -> Self {
        let mut registry = Registry { commands: Vec::new(), ids: HashMap::new() };
        for &(name, nular, unary, binary) in KNOWN_COMMANDS {
            registry.declare(name, Arity { nular, unary, binary });
        }
        registry
    }
}

impl Registry {
    fn declare(&mut self, name: &str, arity: Arity) -> CmdId {
        let lower = name.to_ascii_lowercase();
        if let Some(&id) = self.ids.get(lower.as_str()) {
            return id;
        }
        let id = self.commands.len() as CmdId;
        self.commands.push(Command { name: name.into(), arity, nular: None, unary: Vec::new(), binary: Vec::new() });
        self.ids.insert(lower.into(), id);
        id
    }

    fn entry(&mut self, name: &str) -> &mut Command {
        let id = self.declare(name, Arity::default());
        let command = &mut self.commands[id as usize];
        // Keep the spelling of the registration for messages.
        command.name = name.into();
        command
    }

    fn set_nular(&mut self, name: &str, f: NularFn) {
        let command = self.entry(name);
        command.arity.nular = true;
        command.nular = Some(f);
    }

    fn add_unary(&mut self, name: &str, right: TypeMask, f: UnaryFn) {
        let command = self.entry(name);
        command.arity.unary = true;
        command.unary.push((right, f));
    }

    fn add_binary(&mut self, name: &str, left: TypeMask, right: TypeMask, f: BinaryFn) {
        let command = self.entry(name);
        if command.arity.binary == 0 {
            command.arity.binary = 4;
        }
        command.binary.push((left, right, f));
    }

    pub fn nular(&mut self, name: &str, f: fn(&mut Vm) -> Result<Value>) {
        self.set_nular(name, NularFn::Pure(f));
    }

    pub fn nular_flow(&mut self, name: &str, f: fn(&mut Vm) -> Result<Flow>) {
        self.set_nular(name, NularFn::Flow(f));
    }

    /// Overloads are tried in the order they were added. A nil argument only
    /// matches a mask that includes [`TypeMask::NOTHING`] (as `ANY` does);
    /// otherwise the command returns nil, as the game does.
    pub fn unary(&mut self, name: &str, right: TypeMask, f: fn(&mut Vm, Value) -> Result<Value>) {
        self.add_unary(name, right, UnaryFn::Pure(f));
    }

    pub fn unary_flow(&mut self, name: &str, right: TypeMask, f: fn(&mut Vm, Value) -> Result<Flow>) {
        self.add_unary(name, right, UnaryFn::Flow(f));
    }

    pub fn binary(
        &mut self,
        name: &str,
        left: TypeMask,
        right: TypeMask,
        f: fn(&mut Vm, Value, Value) -> Result<Value>,
    ) {
        self.add_binary(name, left, right, BinaryFn::Pure(f));
    }

    pub fn binary_flow(
        &mut self,
        name: &str,
        left: TypeMask,
        right: TypeMask,
        f: fn(&mut Vm, Value, Value) -> Result<Flow>,
    ) {
        self.add_binary(name, left, right, BinaryFn::Flow(f));
    }

    /// Names with at least one handler, and all declared names.
    pub fn coverage(&self) -> (usize, usize) {
        let done = self.commands.iter().filter(|c| c.nular.is_some() || !c.unary.is_empty() || !c.binary.is_empty());
        (done.count(), self.commands.len())
    }

    pub fn name(&self, id: CmdId) -> &str {
        &self.commands[id as usize].name
    }
}

impl Operators for Registry {
    fn arity(&self, name: &str) -> Arity {
        self.ids.get(name).map(|&id| self.commands[id as usize].arity).unwrap_or_default()
    }
}

impl sqf_compiler::Commands for Registry {
    fn id(&self, name: &str) -> Option<CmdId> {
        self.ids.get(name).copied()
    }
}
