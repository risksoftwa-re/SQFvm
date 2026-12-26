//! `compile`, `spawn`, `sleep`, `waitUntil` and script handles.

use std::rc::Rc;

use sqf_vm::args::{self, code, string};
use sqf_vm::{
    Code, Continuation, Error, Flow, Frame, Locals, Registry, Result, ScriptHandle, Step, Symbol, TypeMask, Value, Vm,
};

/// A timeout a `Duration` accepts: NaN and negatives are zero.
fn seconds(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 1.0e7)
    }
}

fn handle(v: &Value) -> Result<ScriptHandle> {
    v.downcast::<ScriptHandle>().cloned().ok_or_else(|| Error::new("expected SCRIPT"))
}

fn this() -> Symbol {
    Symbol::new("_this")
}

fn suspendable(vm: &Vm) -> Result<()> {
    if vm.can_suspend() {
        Ok(())
    } else {
        Err(Error::new("suspending is not allowed here"))
    }
}

fn compile(vm: &mut Vm, source: &Value, is_final: bool) -> Result<Value> {
    let mut compiled = vm.compile(string(source)?)?;
    compiled.is_final = is_final;
    Ok(Value::Code(Rc::new(compiled)))
}

struct WaitUntil {
    condition: Option<Rc<Code>>,
}

impl Continuation for WaitUntil {
    fn resume(&mut self, _: &mut Vm, locals: &mut Locals, result: Value) -> Result<Step> {
        match result {
            Value::Bool(true) | Value::Nil => Ok(Step::Done(Value::Nil)),
            Value::Bool(false) => {
                let this = locals.get(this()).cloned();
                locals.clear();
                if let Some(value) = this {
                    locals.set(self::this(), value);
                }
                Ok(Step::Yield(self.condition.clone()))
            }
            other => Err(Error::new(format!("waitUntil condition is {}", other.value_type().name()))),
        }
    }
}

/// Waits for a script handle, with an optional deadline.
struct WaitScript {
    handle: ScriptHandle,
    deadline: Option<std::time::Duration>,
}

impl Continuation for WaitScript {
    fn resume(&mut self, vm: &mut Vm, _: &mut Locals, _: Value) -> Result<Step> {
        let state = self.handle.0.borrow();
        if state.done {
            return Ok(Step::Done(state.result.clone()));
        }
        if self.deadline.is_some_and(|d| vm.elapsed() >= d) {
            return Ok(Step::Done(Value::Nil));
        }
        Ok(Step::Yield(None))
    }
}

fn wait_script(vm: &mut Vm, script: &Value, timeout: Option<f32>) -> Result<Flow> {
    suspendable(vm)?;
    let handle = handle(script)?;
    let deadline = timeout.map(|t| vm.elapsed() + std::time::Duration::from_secs_f32(seconds(t)));
    Ok(Flow::call(Frame::new(Rc::new(Code::empty())).with_continuation(WaitScript { handle, deadline })))
}

fn spawn(vm: &mut Vm, args: Value, block: Value) -> Result<Value> {
    let frame = Frame::new(code(&block)?).with_local(this(), args);
    Ok(Value::object(vm.spawn(frame)))
}

fn terminate(vm: &mut Vm, script: &Value, result: Option<Value>) -> Result<Value> {
    let handle = handle(script)?;
    let promise = {
        let mut state = handle.0.borrow_mut();
        if state.done {
            return Ok(Value::Nil);
        }
        state.terminate = true;
        if let Some(result) = result {
            state.result = result;
        }
        // A promise has no script of its own to finish it.
        !state.name.is_empty()
    };
    if promise {
        let (result, continuations) = {
            let mut state = handle.0.borrow_mut();
            state.done = true;
            (state.result.clone(), std::mem::take(&mut state.continuations))
        };
        for (code, args) in continuations {
            vm.spawn_continuation(code, result.clone(), args);
        }
    }
    Ok(Value::Nil)
}

fn continue_with(vm: &mut Vm, script: Value, then: Value) -> Result<Value> {
    let handle = handle(&script)?;
    let (block, args) = match &then {
        Value::Code(c) => (c.clone(), Value::Nil),
        _ => {
            let parts = args::items(&then)?;
            let block = code(parts.first().ok_or_else(|| Error::new("continueWith: missing code"))?)?;
            (block, parts.get(1).cloned().unwrap_or_default())
        }
    };
    let mut state = handle.0.borrow_mut();
    if state.done {
        let result = state.result.clone();
        drop(state);
        vm.spawn_continuation(block, result, args);
    } else {
        state.continuations.push((block, args));
    }
    Ok(script)
}

pub(crate) fn register(r: &mut Registry) {
    r.unary("compile", TypeMask::STRING, |vm, s| compile(vm, &s, false));
    r.unary("compileFinal", TypeMask::STRING, |vm, s| compile(vm, &s, true));
    r.unary("compileFinal", TypeMask::CODE, |_, c| {
        let c = code(&c)?;
        Ok(Value::Code(Rc::new(Code {
            instructions: c.instructions.clone(),
            lines: c.lines.clone(),
            source: c.source.clone(),
            is_final: true,
        })))
    });
    r.unary("isFinal", TypeMask::CODE, |_, c| Ok(code(&c)?.is_final.into()));
    r.unary("isFinal", TypeMask::STRING, |vm, name| {
        let ns = vm.namespace();
        let value = vm.variables(ns).get(&Symbol::new(string(&name)?));
        Ok(value.and_then(Value::as_code).is_some_and(|c| c.is_final).into())
    });

    r.binary("spawn", TypeMask::ANY | TypeMask::NOTHING, TypeMask::CODE, spawn);
    r.unary("spawn", TypeMask::CODE, |vm, c| spawn(vm, Value::Nil, c));
    r.unary("spawn", TypeMask::STRING, |_, name| {
        let handle = ScriptHandle::default();
        handle.0.borrow_mut().name = string(&name)?.to_string();
        Ok(Value::object(handle))
    });
    r.nular("canSuspend", |vm| Ok(vm.can_suspend().into()));
    for name in ["sleep", "uiSleep"] {
        r.unary_flow(name, TypeMask::NUMBER, |vm, seconds| {
            suspendable(vm)?;
            Ok(Flow::Sleep(args::number(&seconds)?))
        });
    }
    r.unary_flow("waitUntil", TypeMask::CODE, |vm, c| {
        suspendable(vm)?;
        let condition = code(&c)?;
        Ok(Flow::call(Frame::new(condition.clone()).with_continuation(WaitUntil { condition: Some(condition) })))
    });
    r.unary_flow("waitUntil", TypeMask::SCRIPT, |vm, s| wait_script(vm, &s, None));
    r.unary_flow("waitUntil", TypeMask::ARRAY, wait_array);
    r.unary("scriptDone", TypeMask::SCRIPT, |_, s| Ok(handle(&s)?.0.borrow().done.into()));
    r.nular("scriptNull", |_| {
        let handle = ScriptHandle::default();
        handle.0.borrow_mut().done = true;
        Ok(Value::object(handle))
    });
    r.unary("terminate", TypeMask::SCRIPT, |vm, s| terminate(vm, &s, None));
    r.binary("terminate", TypeMask::SCRIPT, TypeMask::ANY, |vm, s, result| terminate(vm, &s, Some(result)));
    r.binary("continueWith", TypeMask::SCRIPT, TypeMask::CODE | TypeMask::ARRAY, continue_with);
}

/// `waitUntil [condition, timeout, interval]`: the condition's value, or nil
/// after the timeout.
struct WaitTimeout {
    deadline: std::time::Duration,
    condition: Rc<Code>,
}

impl Continuation for WaitTimeout {
    fn resume(&mut self, vm: &mut Vm, locals: &mut Locals, result: Value) -> Result<Step> {
        Ok(match result {
            Value::Bool(true) => Step::Done(true.into()),
            _ if vm.elapsed() >= self.deadline => Step::Done(Value::Nil),
            _ => {
                locals.clear();
                Step::Yield(Some(self.condition.clone()))
            }
        })
    }
}

fn wait_array(vm: &mut Vm, query: Value) -> Result<Flow> {
    let parts = args::items(&query)?;
    let (Some(first), Some(timeout)) = (parts.first(), parts.get(1)) else {
        return Err(Error::new("waitUntil expects [script or code, timeout]"));
    };
    let timeout = args::number(timeout)?;
    let Value::Code(condition) = first else { return wait_script(vm, first, Some(timeout)) };
    suspendable(vm)?;
    let deadline = vm.elapsed() + std::time::Duration::from_secs_f32(seconds(timeout));
    let condition = condition.clone();
    Ok(Flow::call(Frame::new(condition.clone()).with_continuation(WaitTimeout { deadline, condition })))
}
