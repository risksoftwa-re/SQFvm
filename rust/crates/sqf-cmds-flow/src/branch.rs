//! `if`, `switch`, lazy boolean operators and exceptions.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use sqf_vm::args::{self, code};
use sqf_vm::{
    Code, Continuation, Error, ErrorHandler, Extension, Flow, Frame, Locals, Registry, Result, Step, Symbol, Type,
    TypeMask, Unwind, Value, Vm,
};

/// The value of `if condition`.
#[derive(Debug)]
struct If(bool);

impl Extension for If {
    fn value_type(&self) -> Type {
        Type::If
    }
    fn format(&self) -> String {
        self.0.to_string()
    }
    fn equals(&self, other: &dyn Extension) -> bool {
        other.as_any().downcast_ref::<If>().is_some_and(|o| o.0 == self.0)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn condition(v: &Value) -> bool {
    v.downcast::<If>().is_some_and(|i| i.0)
}

fn run(code: Rc<Code>) -> Flow {
    Flow::call(Frame::new(code))
}

#[derive(Debug, Default)]
struct SwitchState {
    subject: Value,
    /// A `case` matched; the next block given with `:` wins.
    matched: bool,
    found: Option<Rc<Code>>,
    default: Option<Rc<Code>>,
}

/// The value of `switch x`, also kept in the `do` scope so `case` can find it.
#[derive(Debug, Clone)]
struct Switch(Rc<RefCell<SwitchState>>);

impl Extension for Switch {
    fn value_type(&self) -> Type {
        Type::Switch
    }
    fn format(&self) -> String {
        self.0.borrow().subject.to_string()
    }
    fn equals(&self, other: &dyn Extension) -> bool {
        other.as_any().downcast_ref::<Switch>().is_some_and(|o| Rc::ptr_eq(&o.0, &self.0))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn switch_name() -> Symbol {
    Symbol::new("___switch")
}

fn current_switch(vm: &Vm) -> Result<Switch> {
    vm.local(switch_name())
        .and_then(|v| v.downcast::<Switch>())
        .cloned()
        .ok_or_else(|| Error::new("case or default outside of switch"))
}

/// Runs the chosen case once the `do` block is through.
struct RunCase {
    state: Switch,
    ran: bool,
}

impl Continuation for RunCase {
    fn resume(&mut self, _: &mut Vm, locals: &mut Locals, result: Value) -> Result<Step> {
        if self.ran {
            return Ok(Step::Done(result));
        }
        self.ran = true;
        let state = self.state.0.borrow();
        Ok(match state.found.clone().or_else(|| state.default.clone()) {
            Some(code) => {
                locals.clear();
                Step::Run(Some(code))
            }
            // Nothing matched and there is no default.
            None => Step::Done(if state.matched { result } else { Value::Bool(true) }),
        })
    }
}

fn case(vm: &mut Vm, v: Value) -> Result<Value> {
    let switch = current_switch(vm)?;
    let mut state = switch.0.borrow_mut();
    if state.subject.equals(&v) {
        state.matched = true;
    }
    drop(state);
    Ok(Value::object(switch))
}

fn case_block(vm: &mut Vm, _: Value, block: Value) -> Result<Flow> {
    let switch = current_switch(vm)?;
    let mut state = switch.0.borrow_mut();
    if state.matched && state.found.is_none() {
        state.found = Some(code(&block)?);
        // The first match ends the current scope.
        return Ok(Flow::Unwind(Unwind::Scope(Value::Nil)));
    }
    Ok(Flow::Value(Value::Nil))
}

/// Returns the value of the second operand of `&&` / `||`.
struct Boolean;

impl Continuation for Boolean {
    fn resume(&mut self, _: &mut Vm, _: &mut Locals, result: Value) -> Result<Step> {
        match result {
            Value::Bool(_) | Value::Nil => Ok(Step::Done(result)),
            other => Err(Error::new(format!("expected BOOL, got {}", other.value_type().name()))),
        }
    }
}

fn and_code(_: &mut Vm, left: Value, right: Value) -> Result<Flow> {
    Ok(match left.as_bool() {
        Some(false) => Flow::Value(false.into()),
        _ => Flow::call(Frame::new(code(&right)?).with_continuation(Boolean)),
    })
}

fn or_code(_: &mut Vm, left: Value, right: Value) -> Result<Flow> {
    Ok(match left.as_bool() {
        Some(true) => Flow::Value(true.into()),
        _ => Flow::call(Frame::new(code(&right)?).with_continuation(Boolean)),
    })
}

/// `try {..}` waiting for its `catch`.
#[derive(Debug)]
struct Try(Rc<Code>);

impl Extension for Try {
    fn value_type(&self) -> Type {
        Type::Exception
    }
    fn format(&self) -> String {
        "try".into()
    }
    fn equals(&self, other: &dyn Extension) -> bool {
        other.as_any().downcast_ref::<Try>().is_some_and(|o| Rc::ptr_eq(&o.0, &self.0))
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn guarded(body: Rc<Code>, handler: Rc<Code>, catches_errors: bool) -> Frame {
    let mut frame = Frame::new(body);
    frame.on_error = Some(ErrorHandler { code: handler, catches_errors });
    frame
}

pub(crate) fn register(r: &mut Registry) {
    r.unary("if", TypeMask::BOOL, |_, v| Ok(Value::object(If(args::boolean(&v)?))));
    r.binary_flow("then", TypeMask::IF, TypeMask::CODE, |_, i, block| {
        Ok(if condition(&i) { run(code(&block)?) } else { Flow::Value(Value::Nil) })
    });
    r.binary_flow("then", TypeMask::IF, TypeMask::ARRAY, |_, i, blocks| {
        let blocks = args::items(&blocks)?;
        Ok(match blocks.get(usize::from(!condition(&i))) {
            Some(block) => run(code(block)?),
            None => Flow::Value(Value::Nil),
        })
    });
    r.binary("else", TypeMask::CODE, TypeMask::CODE, |_, a, b| Ok(Value::array(vec![a, b])));
    r.binary_flow("exitWith", TypeMask::IF, TypeMask::CODE, |_, i, block| {
        Ok(if condition(&i) {
            let mut frame = Frame::new(code(&block)?);
            frame.exits_parent = true;
            Flow::call(frame)
        } else {
            Flow::Value(Value::Nil)
        })
    });

    for name in ["&&", "and"] {
        r.binary(name, TypeMask::BOOL, TypeMask::BOOL, |_, a, b| Ok((args::boolean(&a)? && args::boolean(&b)?).into()));
        r.binary_flow(name, TypeMask::BOOL, TypeMask::CODE, and_code);
    }
    for name in ["||", "or"] {
        r.binary(name, TypeMask::BOOL, TypeMask::BOOL, |_, a, b| Ok((args::boolean(&a)? || args::boolean(&b)?).into()));
        r.binary_flow(name, TypeMask::BOOL, TypeMask::CODE, or_code);
    }
    for name in ["!", "not"] {
        r.unary(name, TypeMask::BOOL, |_, v| Ok((!args::boolean(&v)?).into()));
    }

    r.unary("switch", TypeMask::ANY | TypeMask::NOTHING, |_, subject| {
        Ok(Value::object(Switch(Rc::new(RefCell::new(SwitchState { subject, ..Default::default() })))))
    });
    r.binary_flow("do", TypeMask::SWITCH, TypeMask::CODE, |_, switch, block| {
        let state = switch.downcast::<Switch>().cloned().ok_or_else(|| Error::new("expected SWITCH"))?;
        let frame = Frame::new(code(&block)?)
            .with_local(switch_name(), switch)
            .with_continuation(RunCase { state, ran: false });
        Ok(Flow::call(frame))
    });
    r.unary("case", TypeMask::ANY, case);
    r.binary_flow(":", TypeMask::SWITCH, TypeMask::CODE, case_block);
    r.unary("default", TypeMask::CODE, |vm, block| {
        current_switch(vm)?.0.borrow_mut().default = Some(code(&block)?);
        Ok(Value::Nil)
    });

    r.unary("assert", TypeMask::BOOL, |_, v| {
        if args::boolean(&v)? {
            Ok(true.into())
        } else {
            Err(Error::new("assertion failed"))
        }
    });

    r.unary_flow("throw", TypeMask::ANY, |_, v| Err(Error::Throw(v)));
    r.binary_flow("throw", TypeMask::IF, TypeMask::ANY, |_, i, v| {
        if condition(&i) {
            Err(Error::Throw(v))
        } else {
            Ok(Flow::Value(Value::Nil))
        }
    });
    r.unary("try", TypeMask::CODE, |_, block| Ok(Value::object(Try(code(&block)?))));
    r.binary_flow("catch", TypeMask::EXCEPTION, TypeMask::CODE, |_, attempt, handler| {
        let body = attempt.downcast::<Try>().map(|t| t.0.clone()).ok_or_else(|| Error::new("expected try"))?;
        Ok(Flow::call(guarded(body, code(&handler)?, false)))
    });
    r.binary_flow("except__", TypeMask::CODE, TypeMask::CODE, |_, body, handler| {
        Ok(Flow::call(guarded(code(&body)?, code(&handler)?, true)))
    });
}
