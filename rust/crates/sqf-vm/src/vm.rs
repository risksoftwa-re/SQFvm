use std::any::{Any, TypeId};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::io::Write;
use std::rc::Rc;
use std::time::{Duration, Instant};

use sqf_core::{CmdId, Code, Error, Extension, Instr, Result, Symbol, Type, Value};

use crate::registry::{BinaryFn, NularFn, UnaryFn};
use crate::{Flow, Frame, Registry, Step, Unwind};

/// Call depth at which a script is stopped.
const MAX_FRAMES: usize = 10_000;
/// Instructions a script runs before the next one gets a turn.
const TIME_SLICE: u32 = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Namespace {
    Mission,
    Ui,
    Parsing,
    Profile,
    MissionProfile,
    Local,
    /// `customNamespace__`, numbered in creation order.
    Custom(u16),
}

const NAMESPACES: usize = 6;

#[derive(Debug, Default, Clone)]
pub struct VmOptions {
    pub max_runtime: Option<Duration>,
}

/// State of a spawned script that handles can observe.
#[derive(Debug, Default)]
pub struct ScriptState {
    pub name: String,
    pub done: bool,
    pub terminate: bool,
    pub result: Value,
    /// `continueWith` blocks and their `_thisArgs`.
    pub continuations: Vec<(Rc<Code>, Value)>,
}

#[derive(Debug, Clone, Default)]
pub struct ScriptHandle(pub Rc<RefCell<ScriptState>>);

impl Extension for ScriptHandle {
    fn value_type(&self) -> Type {
        Type::Script
    }
    fn format(&self) -> String {
        let state = self.0.borrow();
        if state.name.is_empty() {
            "<spawn>".into()
        } else {
            state.name.clone()
        }
    }
    fn equals(&self, other: &dyn Extension) -> bool {
        other.as_any().downcast_ref::<ScriptHandle>().is_some_and(|o| Rc::ptr_eq(&self.0, &o.0))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

pub(crate) struct Script {
    pub frames: Vec<Frame>,
    pub stack: Vec<Value>,
    pub handle: ScriptHandle,
    pub scheduled: bool,
    wake_at: Option<Instant>,
}

impl Script {
    fn new(frame: Frame, scheduled: bool) -> Script {
        Script { frames: vec![frame], stack: Vec::new(), handle: ScriptHandle::default(), scheduled, wake_at: None }
    }
}

enum Pause {
    Finished(Value),
    /// Time slice used up, or the script yielded or sleeps.
    Yielded,
}

pub struct Vm {
    pub registry: Rc<Registry>,
    pub(crate) current: Script,
    queue: VecDeque<Script>,
    namespaces: Vec<HashMap<Symbol, Value>>,
    custom_names: Vec<String>,
    states: HashMap<TypeId, Box<dyn Any>>,
    /// Where `diag_log` and `systemChat` go.
    pub out: Box<dyn Write>,
    /// Where script errors go.
    pub err: Box<dyn Write>,
    pub options: VmOptions,
    /// Set by `exitCode__`.
    pub exit_code: Option<i32>,
    /// Script errors that no handler caught.
    pub error_count: u32,
    started: Instant,
    executed: u64,
}

impl Vm {
    pub fn new(registry: Registry) -> Vm {
        Vm {
            registry: Rc::new(registry),
            current: Script::new(Frame::new(Rc::new(Code::empty())), true),
            queue: VecDeque::new(),
            namespaces: (0..NAMESPACES).map(|_| HashMap::new()).collect(),
            custom_names: Vec::new(),
            states: HashMap::new(),
            out: Box::new(std::io::stdout()),
            err: Box::new(std::io::stderr()),
            options: VmOptions::default(),
            exit_code: None,
            error_count: 0,
            started: Instant::now(),
            executed: 0,
        }
    }

    pub fn compile(&self, source: &str) -> Result<Code> {
        sqf_compiler::compile(source, self.registry.as_ref())
    }

    /// Per-library state, created on first use.
    pub fn state<T: Default + 'static>(&mut self) -> &mut T {
        self.states
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Box::new(T::default()))
            .downcast_mut()
            .expect("state is stored under its own type")
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// Instructions executed since the VM was created.
    pub fn instructions_executed(&self) -> u64 {
        self.executed
    }

    pub fn log(&mut self, message: &str) {
        let _ = writeln!(self.out, "{message}");
    }

    pub fn warn(&mut self, message: &str) {
        let _ = writeln!(self.err, "[WRN] {message}");
    }

    /// Runs a script and everything it spawns. Returns the value of the script.
    pub fn run(&mut self, code: Code) -> Result<Value> {
        self.run_in(code, Namespace::Mission)
    }

    /// Like [`Vm::run`], with the script's global variables in `namespace`.
    pub fn run_in(&mut self, code: Code, namespace: Namespace) -> Result<Value> {
        let mut frame = Frame::new(Rc::new(code));
        frame.namespace = Some(namespace);
        let main = Script::new(frame, true);
        let main_state = main.handle.clone();
        self.queue.push_back(main);
        let mut main_result = Ok(Value::Nil);
        let mut idle = 0usize;
        while let Some(script) = self.queue.pop_front() {
            if self.exit_code.is_some() {
                break;
            }
            self.check_runtime()?;
            if let Some(wake) = script.wake_at {
                let now = Instant::now();
                if wake > now && !script.handle.0.borrow().terminate {
                    self.queue.push_back(script);
                    idle += 1;
                    if idle >= self.queue.len() {
                        // Every script sleeps: wait for the first to wake.
                        let next = self.queue.iter().filter_map(|s| s.wake_at).min().unwrap_or(now);
                        let mut wait = next.saturating_duration_since(now);
                        if let Some(limit) = self.options.max_runtime {
                            wait = wait.min(limit.saturating_sub(self.elapsed()));
                        }
                        std::thread::sleep(wait);
                        idle = 0;
                    }
                    continue;
                }
            }
            idle = 0;
            let is_main = Rc::ptr_eq(&script.handle.0, &main_state.0);
            self.current = script;
            self.current.wake_at = None;
            let pause = if self.current.handle.0.borrow().terminate {
                Ok(Pause::Finished(self.current.handle.0.borrow().result.clone()))
            } else {
                self.execute(TIME_SLICE)
            };
            match pause {
                Ok(Pause::Yielded) => {
                    let placeholder = Script::new(Frame::new(Rc::new(Code::empty())), true);
                    let script = std::mem::replace(&mut self.current, placeholder);
                    self.queue.push_back(script);
                }
                Ok(Pause::Finished(value)) => {
                    self.finish_script(value.clone());
                    if is_main {
                        main_result = Ok(value);
                    }
                }
                Err(error) => {
                    self.error_count += 1;
                    let _ = writeln!(self.err, "[ERR] {error}");
                    self.finish_script(Value::Nil);
                    if is_main {
                        main_result = Err(error);
                    }
                }
            }
        }
        self.queue.clear();
        main_result
    }

    fn finish_script(&mut self, value: Value) {
        let continuations = {
            let mut state = self.current.handle.0.borrow_mut();
            state.done = true;
            state.result = value.clone();
            std::mem::take(&mut state.continuations)
        };
        for (code, args) in continuations {
            self.spawn_continuation(code, value.clone(), args);
        }
    }

    /// Queues a new scheduled script.
    pub fn spawn(&mut self, frame: Frame) -> ScriptHandle {
        let script = Script::new(frame, true);
        let handle = script.handle.clone();
        self.queue.push_back(script);
        handle
    }

    pub fn spawn_continuation(&mut self, code: Rc<Code>, result: Value, args: Value) {
        let frame =
            Frame::new(code).with_local(Symbol::new("_this"), result).with_local(Symbol::new("_thisArgs"), args);
        self.spawn(frame);
    }

    pub fn current_script(&self) -> ScriptHandle {
        self.current.handle.clone()
    }

    pub fn can_suspend(&self) -> bool {
        self.current.scheduled && !self.current.frames.iter().any(|f| f.unscheduled)
    }

    /// The innermost scope. Only empty between scripts.
    pub fn frame(&mut self) -> &mut Frame {
        self.current.frames.last_mut().expect("a command runs inside a frame")
    }

    /// A local as seen from the innermost scope.
    pub fn local(&self, name: Symbol) -> Option<&Value> {
        for frame in self.current.frames.iter().rev() {
            if let Some(value) = frame.locals.get(name) {
                return Some(value);
            }
            if frame.barrier {
                break;
            }
        }
        None
    }

    /// Like [`Vm::local`], but also looks past `privateAll` scopes.
    pub fn outer_local(&self, name: Symbol) -> Option<&Value> {
        self.current.frames.iter().rev().find_map(|f| f.locals.get(name))
    }

    /// `_name = value`: writes the visible local, else creates one here.
    pub fn assign_local(&mut self, name: Symbol, value: Value) {
        for frame in self.current.frames.iter_mut().rev() {
            if let Some(slot) = frame.locals.get_mut(name) {
                if !is_final(slot) {
                    *slot = value;
                }
                return;
            }
            if frame.barrier {
                break;
            }
        }
        self.frame().locals.set(name, value);
    }

    pub fn namespace(&self) -> Namespace {
        self.current.frames.iter().rev().find_map(|f| f.namespace).unwrap_or(Namespace::Mission)
    }

    /// The namespace called `name`, created on first use.
    pub fn custom_namespace(&mut self, name: &str) -> Result<Namespace> {
        let lower = name.to_ascii_lowercase();
        let at = match self.custom_names.iter().position(|n| *n == lower) {
            Some(at) => at,
            None if self.custom_names.len() < 1024 => {
                self.custom_names.push(lower);
                self.namespaces.push(HashMap::new());
                self.custom_names.len() - 1
            }
            None => return Err(Error::new("too many namespaces")),
        };
        Ok(Namespace::Custom(at as u16))
    }

    pub fn variables(&mut self, namespace: Namespace) -> &mut HashMap<Symbol, Value> {
        let at = slot(namespace);
        &mut self.namespaces[at]
    }

    pub fn global(&self, name: Symbol) -> Option<&Value> {
        self.namespaces[slot(self.namespace())].get(&name)
    }

    pub fn set_global(&mut self, namespace: Namespace, name: Symbol, value: Value) {
        let variables = self.variables(namespace);
        match variables.get_mut(&name) {
            Some(slot) if is_final(slot) => {}
            Some(slot) => *slot = value,
            None => {
                variables.insert(name, value);
            }
        }
    }

    fn check_runtime(&self) -> Result<()> {
        match self.options.max_runtime {
            Some(limit) if self.started.elapsed() > limit => Err(Error::new("maximum runtime exceeded")),
            _ => Ok(()),
        }
    }

    fn execute(&mut self, mut budget: u32) -> Result<Pause> {
        loop {
            if self.exit_code.is_some() {
                return Ok(Pause::Finished(Value::Nil));
            }
            let Some(frame) = self.current.frames.last_mut() else {
                return Ok(Pause::Finished(self.current.stack.pop().unwrap_or_default()));
            };
            let outcome = if frame.ip >= frame.code.instructions.len() {
                let value = self.take_result();
                self.complete(value)
            } else {
                let at = frame.ip;
                frame.ip += 1;
                self.step(at)
            };
            match outcome {
                Ok(false) => {}
                Ok(true) => return Ok(Pause::Yielded),
                Err(error) => self.raise(error)?,
            }
            self.executed += 1;
            budget -= 1;
            if budget == 0 {
                self.check_runtime()?;
                return Ok(Pause::Yielded);
            }
        }
    }

    /// Pops the innermost frame's result, leaving the stack at its base.
    fn take_result(&mut self) -> Value {
        let base = self.current.frames.last().map_or(0, |f| f.base);
        let value =
            if self.current.stack.len() > base { self.current.stack.pop().unwrap_or_default() } else { Value::Nil };
        self.current.stack.truncate(base);
        value
    }

    fn pop(&mut self) -> Value {
        self.current.stack.pop().unwrap_or_default()
    }

    /// Runs one instruction. `Ok(true)` means the script wants to yield.
    #[inline]
    fn step(&mut self, at: usize) -> Result<bool> {
        let frame = self.current.frames.last().expect("step needs a frame");
        match &frame.code.instructions[at] {
            Instr::Push(value) => {
                let value = value.clone();
                self.current.stack.push(value);
            }
            Instr::Local(name) => {
                let value = self.local(*name).cloned().unwrap_or_default();
                self.current.stack.push(value);
            }
            Instr::Global(name) => {
                let value = self.global(*name).cloned().unwrap_or_default();
                self.current.stack.push(value);
            }
            &Instr::Assign(name) => {
                let value = self.pop();
                self.assign_local(name, value);
            }
            &Instr::AssignLocal(name) => {
                let value = self.pop();
                self.frame().locals.set(name, value);
            }
            &Instr::AssignGlobal(name) => {
                let value = self.pop();
                let namespace = self.namespace();
                self.set_global(namespace, name, value);
            }
            &Instr::MakeArray(count) => {
                let from = self.current.stack.len().saturating_sub(count as usize);
                let items = self.current.stack.split_off(from);
                self.current.stack.push(Value::array(items));
            }
            Instr::Clear => {
                let base = frame.base;
                self.current.stack.truncate(base);
            }
            &Instr::Nular(id) => return self.nular(id),
            &Instr::Unary(id) => return self.unary(id),
            &Instr::Binary(id) => return self.binary(id),
        }
        Ok(false)
    }

    fn nular(&mut self, id: CmdId) -> Result<bool> {
        let command = &self.registry.commands[id as usize];
        match command.nular {
            Some(NularFn::Pure(f)) => {
                let value = f(self)?;
                self.current.stack.push(value);
                Ok(false)
            }
            Some(NularFn::Flow(f)) => {
                let flow = f(self)?;
                self.apply(flow)
            }
            None => Err(Error::new(format!("command not implemented: {}", command.name))),
        }
    }

    fn unary(&mut self, id: CmdId) -> Result<bool> {
        let right = self.pop();
        let command = &self.registry.commands[id as usize];
        match command.find_unary(right.value_type()) {
            Some(UnaryFn::Pure(f)) => {
                let value = f(self, right)?;
                self.current.stack.push(value);
                Ok(false)
            }
            Some(UnaryFn::Flow(f)) => {
                let flow = f(self, right)?;
                self.apply(flow)
            }
            None if command.unary.is_empty() => Err(Error::new(format!("command not implemented: {}", command.name))),
            None if right.is_nil() => {
                self.current.stack.push(Value::Nil);
                Ok(false)
            }
            None => Err(Error::new(format!("{}: wrong argument type {}", command.name, right.value_type().name()))),
        }
    }

    fn binary(&mut self, id: CmdId) -> Result<bool> {
        let right = self.pop();
        let left = self.pop();
        let command = &self.registry.commands[id as usize];
        match command.find_binary(left.value_type(), right.value_type()) {
            Some(BinaryFn::Pure(f)) => {
                let value = f(self, left, right)?;
                self.current.stack.push(value);
                Ok(false)
            }
            Some(BinaryFn::Flow(f)) => {
                let flow = f(self, left, right)?;
                self.apply(flow)
            }
            None if command.binary.is_empty() => Err(Error::new(format!("command not implemented: {}", command.name))),
            None if left.is_nil() || right.is_nil() => {
                self.current.stack.push(Value::Nil);
                Ok(false)
            }
            None => Err(Error::new(format!(
                "{}: wrong argument types {} and {}",
                command.name,
                left.value_type().name(),
                right.value_type().name()
            ))),
        }
    }

    fn apply(&mut self, flow: Flow) -> Result<bool> {
        match flow {
            Flow::Value(value) => self.current.stack.push(value),
            Flow::Call(frame) => {
                if self.current.frames.len() >= MAX_FRAMES {
                    return Err(Error::new("call stack overflow"));
                }
                let mut frame = *frame;
                frame.base = self.current.stack.len();
                self.current.frames.push(frame);
            }
            Flow::Sleep(seconds) => {
                self.current.stack.push(Value::Nil);
                let seconds = if seconds.is_finite() { f64::from(seconds.clamp(0.0, 1.0e7)) } else { 0.0 };
                self.current.wake_at = Some(Instant::now() + Duration::from_secs_f64(seconds));
                return Ok(true);
            }
            Flow::Unwind(unwind) => return self.unwind(unwind),
        }
        Ok(false)
    }

    /// The innermost frame finished with `value`.
    fn complete(&mut self, value: Value) -> Result<bool> {
        let Some(mut frame) = self.current.frames.pop() else { return Ok(false) };
        let mut value = value;
        if let Some(mut continuation) = frame.continuation.take() {
            // The frame is off the stack while its continuation runs.
            let step = continuation.resume(self, &mut frame.locals, value)?;
            match step {
                Step::Done(result) => value = result,
                Step::Run(code) | Step::Yield(code) if self.exit_code.is_none() => {
                    if let Some(code) = code {
                        frame.code = code;
                    }
                    frame.ip = 0;
                    frame.continuation = Some(continuation);
                    self.current.frames.push(frame);
                    return Ok(false);
                }
                _ => value = Value::Nil,
            }
        }
        self.leave(frame.exits_parent, value)
    }

    /// Delivers the value of a finished scope to the scope below.
    fn leave(&mut self, mut exits_parent: bool, value: Value) -> Result<bool> {
        while exits_parent {
            let Some(parent) = self.current.frames.pop() else { break };
            self.current.stack.truncate(parent.base);
            exits_parent = parent.exits_parent;
        }
        self.current.stack.push(value);
        Ok(false)
    }

    /// Removes the frame at `index` and everything above it.
    fn leave_from(&mut self, index: usize, value: Value) -> Result<bool> {
        let frame = &self.current.frames[index];
        let (base, exits_parent) = (frame.base, frame.exits_parent);
        self.current.frames.truncate(index);
        self.current.stack.truncate(base);
        self.leave(exits_parent, value)
    }

    fn unwind(&mut self, unwind: Unwind) -> Result<bool> {
        let frames = &self.current.frames;
        let is_loop = |f: &Frame| f.continuation.as_ref().is_some_and(|c| c.is_loop());
        let named =
            |name: &str| frames.iter().rposition(|f| f.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(name)));
        match unwind {
            Unwind::Scope(value) => {
                let base = self.frame().base;
                self.current.stack.truncate(base);
                self.complete(value)
            }
            Unwind::Break(value) => match frames.iter().rposition(is_loop) {
                Some(index) => self.leave_from(index, value),
                None => Err(Error::new("break outside of a loop")),
            },
            Unwind::Continue(value) => match frames.iter().rposition(is_loop) {
                Some(index) => {
                    let base = frames[index].base;
                    self.current.frames.truncate(index + 1);
                    self.current.stack.truncate(base);
                    self.complete(value)
                }
                None => Err(Error::new("continue outside of a loop")),
            },
            Unwind::Named(name, value) => {
                let index = if name.is_empty() { frames.len().checked_sub(1) } else { named(&name) };
                match index {
                    Some(index) => self.leave_from(index, value),
                    None => Err(Error::new(format!("no scope named {name}"))),
                }
            }
            Unwind::To(name) => match named(&name) {
                Some(index) => {
                    let base = frames[index].base;
                    let above = frames.get(index + 1).map_or(self.current.stack.len(), |f| f.base);
                    self.current.frames.truncate(index + 1);
                    self.current.stack.truncate(above.max(base));
                    self.current.stack.push(Value::Nil);
                    Ok(false)
                }
                None => Err(Error::new(format!("no scope named {name}"))),
            },
            Unwind::Script => {
                self.current.frames.clear();
                self.current.stack.clear();
                Ok(false)
            }
        }
    }

    /// Hands an error to the innermost matching handler, or ends the script.
    fn raise(&mut self, error: Error) -> Result<()> {
        while let Some(frame) = self.current.frames.last_mut() {
            let thrown = matches!(error, Error::Throw(_));
            if frame.on_error.as_ref().is_some_and(|h| thrown || h.catches_errors) {
                let handler = frame.on_error.take().expect("checked above");
                frame.code = handler.code;
                frame.ip = 0;
                frame.continuation = None;
                frame.locals.set(Symbol::new("_exception"), error.value());
                let base = frame.base;
                self.current.stack.truncate(base);
                return Ok(());
            }
            self.current.stack.truncate(frame.base);
            self.current.frames.pop();
        }
        Err(error)
    }
}

fn slot(namespace: Namespace) -> usize {
    match namespace {
        Namespace::Mission => 0,
        Namespace::Ui => 1,
        Namespace::Parsing => 2,
        Namespace::Profile => 3,
        Namespace::MissionProfile => 4,
        Namespace::Local => 5,
        Namespace::Custom(n) => NAMESPACES + usize::from(n),
    }
}

fn is_final(value: &Value) -> bool {
    matches!(value, Value::Code(c) if c.is_final)
}
