use std::rc::Rc;

use sqf_core::{Code, Result, Symbol, Value};

use crate::{Namespace, Vm};

/// The local variables of one scope. Scopes hold few names, so a vector beats a
/// hash map.
#[derive(Debug, Default)]
pub struct Locals(Vec<(Symbol, Value)>);

impl Locals {
    pub fn get(&self, name: Symbol) -> Option<&Value> {
        self.0.iter().find(|(n, _)| *n == name).map(|(_, v)| v)
    }

    pub fn get_mut(&mut self, name: Symbol) -> Option<&mut Value> {
        self.0.iter_mut().find(|(n, _)| *n == name).map(|(_, v)| v)
    }

    /// Creates or overwrites a variable in this scope.
    pub fn set(&mut self, name: Symbol, value: Value) {
        match self.get_mut(name) {
            Some(slot) => *slot = value,
            None => self.0.push((name, value)),
        }
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// What a finished block leads to.
pub enum Step {
    /// The command is complete with this value.
    Done(Value),
    /// Run the frame's block again, or switch to another one.
    Run(Option<Rc<Code>>),
    /// Like `Run`, but let other scripts run first.
    Yield(Option<Rc<Code>>),
}

/// The part of a command that runs after its script block: the next loop
/// iteration, the collected `apply` results, and so on.
pub trait Continuation {
    /// `locals` belong to the block's scope; set the next iteration's variables
    /// there.
    fn resume(&mut self, vm: &mut Vm, locals: &mut Locals, result: Value) -> Result<Step>;

    /// `break` and `continue` target loops.
    fn is_loop(&self) -> bool {
        false
    }
}

pub struct ErrorHandler {
    pub code: Rc<Code>,
    /// `except__` catches script errors too, `catch` only `throw`.
    pub catches_errors: bool,
}

/// One scope on a script's call stack.
pub struct Frame {
    pub(crate) code: Rc<Code>,
    pub(crate) ip: usize,
    /// Value stack height when the frame started.
    pub(crate) base: usize,
    pub locals: Locals,
    pub namespace: Option<Namespace>,
    pub continuation: Option<Box<dyn Continuation>>,
    pub on_error: Option<ErrorHandler>,
    /// Set by `scopeName`.
    pub name: Option<Rc<str>>,
    /// Finishing this frame also leaves the one below (`exitWith`).
    pub exits_parent: bool,
    /// `privateAll`: locals of outer scopes are invisible.
    pub barrier: bool,
    /// `isNil {code}` and similar: the block may not suspend.
    pub unscheduled: bool,
}

impl Frame {
    pub fn new(code: Rc<Code>) -> Frame {
        Frame {
            code,
            ip: 0,
            base: 0,
            locals: Locals::default(),
            namespace: None,
            continuation: None,
            on_error: None,
            name: None,
            exits_parent: false,
            barrier: false,
            unscheduled: false,
        }
    }

    pub fn with_local(mut self, name: Symbol, value: Value) -> Frame {
        self.locals.set(name, value);
        self
    }

    pub fn with_continuation(mut self, continuation: impl Continuation + 'static) -> Frame {
        self.continuation = Some(Box::new(continuation));
        self
    }
}
