//! Loops: `while`, both `for` forms, `forEach` and friends, and the array
//! commands that run a block per element.

use std::any::Any;
use std::rc::Rc;

use sqf_vm::args::{self, code};
use sqf_vm::{
    Array, Code, Continuation, Error, Extension, Flow, Frame, Locals, Registry, Result, Step, Symbol, Type, TypeMask,
    Unwind, Value, Vm,
};

#[derive(Debug)]
struct While(Rc<Code>);

#[derive(Debug, Clone)]
struct ForRange {
    name: Symbol,
    from: f32,
    to: f32,
    step: f32,
}

#[derive(Debug)]
struct For(ForRange);

#[derive(Debug)]
struct ForClassic {
    init: Rc<Code>,
    condition: Rc<Code>,
    step: Rc<Code>,
}

macro_rules! extension {
    ($t:ty, $kind:expr, $text:expr) => {
        impl Extension for $t {
            fn value_type(&self) -> Type {
                $kind
            }
            fn format(&self) -> String {
                $text.into()
            }
            fn equals(&self, other: &dyn Extension) -> bool {
                other.as_any().downcast_ref::<$t>().is_some_and(|o| std::ptr::eq(o, self))
            }
            fn as_any(&self) -> &dyn Any {
                self
            }
        }
    };
}

extension!(While, Type::While, "while");
extension!(For, Type::For, "for");
extension!(ForClassic, Type::For, "for");

/// Most iterations of `while` where a script may not suspend, as in the game.
const UNSCHEDULED_LIMIT: u32 = 10_000;

struct WhileLoop {
    iterations: u32,
    condition: Rc<Code>,
    body: Rc<Code>,
    in_body: bool,
    last: Value,
}

impl Continuation for WhileLoop {
    fn resume(&mut self, vm: &mut Vm, locals: &mut Locals, result: Value) -> Result<Step> {
        locals.clear();
        self.in_body = !self.in_body;
        if self.in_body {
            // The condition just finished.
            return match result {
                Value::Bool(true) if self.iterations >= UNSCHEDULED_LIMIT && !vm.can_suspend() => {
                    Ok(Step::Done(std::mem::take(&mut self.last)))
                }
                Value::Bool(true) => {
                    self.iterations = self.iterations.saturating_add(1);
                    Ok(Step::Run(Some(self.body.clone())))
                }
                Value::Bool(false) | Value::Nil => Ok(Step::Done(std::mem::take(&mut self.last))),
                other => Err(Error::new(format!("while condition is {}", other.value_type().name()))),
            };
        }
        self.last = result;
        Ok(Step::Run(Some(self.condition.clone())))
    }

    fn is_loop(&self) -> bool {
        true
    }
}

struct RangeLoop {
    range: ForRange,
    current: f32,
}

impl ForRange {
    fn contains(&self, i: f32) -> bool {
        if self.step >= 0.0 {
            i <= self.to
        } else {
            i >= self.to
        }
    }
}

impl Continuation for RangeLoop {
    fn resume(&mut self, _: &mut Vm, locals: &mut Locals, result: Value) -> Result<Step> {
        self.current += self.range.step;
        if !self.range.contains(self.current) {
            return Ok(Step::Done(result));
        }
        locals.clear();
        locals.set(self.range.name, self.current.into());
        Ok(Step::Run(None))
    }

    fn is_loop(&self) -> bool {
        true
    }
}

enum Phase {
    Init,
    Condition,
    Body,
    Advance,
}

/// `for [{init}, {condition}, {step}] do`: all four share one scope.
struct ClassicLoop {
    parts: Rc<ForClassic>,
    body: Rc<Code>,
    phase: Phase,
    last: Value,
}

impl Continuation for ClassicLoop {
    fn resume(&mut self, _: &mut Vm, _: &mut Locals, result: Value) -> Result<Step> {
        let (next, code) = match self.phase {
            Phase::Init | Phase::Advance => (Phase::Condition, self.parts.condition.clone()),
            Phase::Condition => match result {
                Value::Bool(true) => (Phase::Body, self.body.clone()),
                _ => return Ok(Step::Done(std::mem::take(&mut self.last))),
            },
            Phase::Body => {
                self.last = result;
                (Phase::Advance, self.parts.step.clone())
            }
        };
        self.phase = next;
        Ok(Step::Run(Some(code)))
    }

    fn is_loop(&self) -> bool {
        matches!(self.phase, Phase::Body)
    }
}

/// What a per-element command does with each block result.
#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Each,
    EachReversed,
    Apply,
    Select,
    Count,
    FindIf,
}

enum Source {
    /// Read live, so the block may change the array.
    Array(Array),
    Pairs(Vec<(Value, Value)>),
}

struct EachLoop {
    mode: Mode,
    source: Source,
    at: usize,
    collected: Vec<Value>,
    /// Length when the loop started, for reversed iteration.
    initial: usize,
    count: u32,
    /// Keeps `break` from seeing commands that are not loops.
    breakable: bool,
}

struct Names {
    x: Symbol,
    y: Symbol,
    index: Symbol,
}

thread_local! {
    static NAMES: Names = Names { x: Symbol::new("_x"), y: Symbol::new("_y"), index: Symbol::new("_forEachIndex") };
}

impl EachLoop {
    fn len(&self) -> usize {
        match &self.source {
            Source::Array(a) => a.borrow().len(),
            Source::Pairs(p) => p.len(),
        }
    }

    fn element(&self, at: usize) -> Value {
        match &self.source {
            Source::Array(a) => a.borrow().get(at).cloned().unwrap_or_default(),
            Source::Pairs(p) => p[at].0.clone(),
        }
    }

    /// Sets `_x` and friends for element `at`. False when there is none.
    fn prepare(&self, locals: &mut Locals) -> bool {
        let len = self.len();
        if self.at >= len && self.mode != Mode::EachReversed {
            return false;
        }
        let at = match self.mode {
            Mode::EachReversed => match self.initial.checked_sub(self.at + 1) {
                Some(at) if at < len => at,
                _ => return false,
            },
            _ => self.at,
        };
        locals.clear();
        NAMES.with(|n| {
            locals.set(n.x, self.element(at));
            if let Source::Pairs(p) = &self.source {
                locals.set(n.y, p[at].1.clone());
            }
            if matches!(self.mode, Mode::Each | Mode::EachReversed) {
                locals.set(n.index, Value::Number(at as f32));
            }
        });
        true
    }

    fn finish(&mut self, last: Value) -> Value {
        match self.mode {
            Mode::Each | Mode::EachReversed => last,
            Mode::Apply | Mode::Select => Value::array(std::mem::take(&mut self.collected)),
            Mode::Count => Value::Number(self.count as f32),
            Mode::FindIf => Value::Number(-1.0),
        }
    }
}

impl Continuation for EachLoop {
    fn resume(&mut self, _: &mut Vm, locals: &mut Locals, result: Value) -> Result<Step> {
        let wants_bool = |v: &Value| match v {
            Value::Bool(b) => Ok(*b),
            Value::Nil => Ok(false),
            other => Err(Error::new(format!("condition is {}, expected BOOL", other.value_type().name()))),
        };
        match self.mode {
            Mode::Apply => self.collected.push(result.clone()),
            Mode::Select => {
                if wants_bool(&result)? {
                    let element = self.element(self.at);
                    self.collected.push(element);
                }
            }
            Mode::Count => self.count += u32::from(wants_bool(&result)?),
            Mode::FindIf => {
                if wants_bool(&result)? {
                    return Ok(Step::Done(Value::Number(self.at as f32)));
                }
            }
            Mode::Each | Mode::EachReversed => {}
        }
        self.at += 1;
        Ok(if self.prepare(locals) { Step::Run(None) } else { Step::Done(self.finish(result)) })
    }

    fn is_loop(&self) -> bool {
        self.breakable
    }
}

fn each(mode: Mode, block: &Value, over: &Value) -> Result<Flow> {
    let block = code(block)?;
    let source = match over {
        Value::Array(a) => Source::Array(a.clone()),
        Value::HashMap(m) => Source::Pairs(m.borrow().iter().map(|(k, v)| (k.to_value(), v.clone())).collect()),
        other => return Err(Error::new(format!("cannot iterate {}", other.value_type().name()))),
    };
    let breakable = matches!(mode, Mode::Each | Mode::EachReversed | Mode::Apply);
    let mut state = EachLoop { mode, source, at: 0, collected: Vec::new(), initial: 0, count: 0, breakable };
    state.initial = state.len();
    let mut frame = Frame::new(block);
    if !state.prepare(&mut frame.locals) {
        return Ok(Flow::Value(state.finish(Value::Nil)));
    }
    Ok(Flow::call(frame.with_continuation(state)))
}

fn range(v: &Value) -> Result<ForRange> {
    v.downcast::<For>().map(|f| f.0.clone()).ok_or_else(|| Error::new("expected for"))
}

fn do_range(_: &mut Vm, v: Value, body: Value) -> Result<Flow> {
    if let Some(classic) = v.downcast::<ForClassic>() {
        let parts = Rc::new(ForClassic {
            init: classic.init.clone(),
            condition: classic.condition.clone(),
            step: classic.step.clone(),
        });
        let state = ClassicLoop { parts: parts.clone(), body: code(&body)?, phase: Phase::Init, last: Value::Nil };
        return Ok(Flow::call(Frame::new(parts.init.clone()).with_continuation(state)));
    }
    let range = range(&v)?;
    let body = code(&body)?;
    if !range.contains(range.from) {
        return Ok(Flow::Value(Value::Nil));
    }
    let current = range.from;
    let frame = Frame::new(body).with_local(range.name, current.into());
    Ok(Flow::call(frame.with_continuation(RangeLoop { range, current })))
}

pub(crate) fn register(r: &mut Registry) {
    r.unary("while", TypeMask::CODE, |_, c| Ok(Value::object(While(code(&c)?))));
    r.binary_flow("do", TypeMask::WHILE, TypeMask::CODE, |_, w, body| {
        let condition = w.downcast::<While>().map(|w| w.0.clone()).ok_or_else(|| Error::new("expected while"))?;
        if condition.instructions.is_empty() {
            return Err(Error::new("while: empty condition"));
        }
        let state = WhileLoop {
            condition: condition.clone(),
            body: code(&body)?,
            in_body: false,
            last: Value::Nil,
            iterations: 0,
        };
        Ok(Flow::call(Frame::new(condition).with_continuation(state)))
    });

    r.unary("for", TypeMask::STRING, |_, name| {
        let name = Symbol::new(args::string(&name)?);
        Ok(Value::object(For(ForRange { name, from: 0.0, to: 0.0, step: 1.0 })))
    });
    r.unary("for", TypeMask::ARRAY, |_, parts| {
        let parts = args::items(&parts)?;
        let [init, condition, step] = parts.as_slice() else {
            return Err(Error::new("for expects [init, condition, step]"));
        };
        Ok(Value::object(ForClassic { init: code(init)?, condition: code(condition)?, step: code(step)? }))
    });
    r.binary("from", TypeMask::FOR, TypeMask::NUMBER, |_, f, n| {
        Ok(Value::object(For(ForRange { from: args::number(&n)?, ..range(&f)? })))
    });
    r.binary("to", TypeMask::FOR, TypeMask::NUMBER, |_, f, n| {
        Ok(Value::object(For(ForRange { to: args::number(&n)?, ..range(&f)? })))
    });
    r.binary("step", TypeMask::FOR, TypeMask::NUMBER, |_, f, n| {
        Ok(Value::object(For(ForRange { step: args::number(&n)?, ..range(&f)? })))
    });
    r.binary_flow("do", TypeMask::FOR, TypeMask::CODE, do_range);

    let collection = TypeMask::ARRAY | TypeMask::HASHMAP;
    r.binary_flow("forEach", TypeMask::CODE, collection, |_, c, a| each(Mode::Each, &c, &a));
    r.binary_flow("forEachReversed", TypeMask::CODE, TypeMask::ARRAY, |_, c, a| each(Mode::EachReversed, &c, &a));
    r.binary_flow("apply", collection, TypeMask::CODE, |_, a, c| each(Mode::Apply, &c, &a));
    r.binary_flow("select", TypeMask::ARRAY, TypeMask::CODE, |_, a, c| each(Mode::Select, &c, &a));
    r.binary_flow("count", TypeMask::CODE, collection, |_, c, a| each(Mode::Count, &c, &a));
    r.binary_flow("findIf", TypeMask::ARRAY, TypeMask::CODE, |_, a, c| each(Mode::FindIf, &c, &a));

    r.nular_flow("break", |_| Ok(Flow::Unwind(Unwind::Break(Value::Nil))));
    r.unary_flow("breakWith", TypeMask::ANY | TypeMask::NOTHING, |_, v| Ok(Flow::Unwind(Unwind::Break(v))));
    r.nular_flow("continue", |_| Ok(Flow::Unwind(Unwind::Continue(Value::Nil))));
    r.unary_flow("continueWith", TypeMask::ANY | TypeMask::NOTHING, |_, v| Ok(Flow::Unwind(Unwind::Continue(v))));
}
