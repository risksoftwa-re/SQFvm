use std::rc::Rc;
use std::time::Instant;

use sqf_vm::args::{code, index, items, string};
use sqf_vm::{Code, Continuation, Error, Flow, Frame, Locals, Registry, Result, Step, Symbol, TypeMask, Value, Vm};

fn log(vm: &mut Vm, v: Value) -> Result<Value> {
    match &v {
        Value::String(s) => vm.log(s),
        other => vm.log(&other.to_string()),
    }
    Ok(Value::Nil)
}

/// Set by `isServer__ false`.
#[derive(Default)]
struct NotServer(bool);

/// Most iterations `diag_codePerformance` runs.
const MAX_CYCLES: i64 = 1_000_000;

struct Performance {
    cycles: i64,
    done: i64,
    started: Instant,
    this: Value,
}

impl Continuation for Performance {
    fn resume(&mut self, _: &mut Vm, locals: &mut Locals, _: Value) -> Result<Step> {
        self.done += 1;
        if self.done < self.cycles {
            locals.clear();
            locals.set(Symbol::new("_this"), self.this.clone());
            return Ok(Step::Run(None));
        }
        let milliseconds = self.started.elapsed().as_secs_f64() * 1000.0 / self.cycles as f64;
        Ok(Step::Done(Value::array(vec![(milliseconds as f32).into(), (self.cycles as f32).into()])))
    }
}

fn code_performance(_: &mut Vm, spec: Value) -> Result<Flow> {
    let parts = items(&spec)?;
    let block: Rc<Code> = code(parts.first().ok_or_else(|| Error::new("diag_codePerformance: missing code"))?)?;
    let this = parts.get(1).cloned().unwrap_or_default();
    let cycles = parts.get(2).map(index).transpose()?.unwrap_or(10_000).clamp(1, MAX_CYCLES);
    let mut frame = Frame::new(block).with_local(Symbol::new("_this"), this.clone());
    frame.unscheduled = true;
    Ok(Flow::call(frame.with_continuation(Performance { cycles, done: 0, started: Instant::now(), this })))
}

fn product_version() -> Value {
    let number = |s: &str| Value::Number(s.parse().unwrap_or(0.0));
    Value::array(vec![
        "SQF-VM".into(),
        "sqfvm".into(),
        number(env!("CARGO_PKG_VERSION_MAJOR")),
        number(env!("CARGO_PKG_VERSION_MINOR")),
        number(env!("CARGO_PKG_VERSION_PATCH")),
        "rust".into(),
        false.into(),
        if cfg!(windows) { "Windows" } else { "Linux" }.into(),
        if cfg!(target_pointer_width = "64") { "x64" } else { "x86" }.into(),
    ])
}

pub(crate) fn register(r: &mut Registry) {
    let any = TypeMask::ANY | TypeMask::NOTHING;
    r.unary("diag_log", any, log);
    r.unary("systemChat", TypeMask::STRING, log);
    r.unary("hint", TypeMask::STRING, log);
    r.unary("exitCode__", TypeMask::NUMBER, |vm, v| {
        vm.exit_code = Some(index(&v)?.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32);
        Ok(Value::Nil)
    });
    r.nular("diag_tickTime", |vm| Ok(vm.elapsed().as_secs_f32().into()));
    r.nular("time", |vm| Ok(vm.elapsed().as_secs_f32().into()));
    r.nular("endl", |_| Ok("\r\n".into()));
    r.nular("productVersion", |_| Ok(product_version()));
    r.nular("isServer", |vm| Ok((!vm.state::<NotServer>().0).into()));
    r.unary("isServer__", TypeMask::BOOL, |vm, v| {
        vm.state::<NotServer>().0 = v.as_bool() == Some(false);
        Ok(Value::Nil)
    });
    r.nular("uiTime", |vm| Ok(vm.elapsed().as_secs_f32().into()));
    r.nular("isDedicated", |_| Ok(false.into()));
    r.nular("isUIContext", |_| Ok(false.into()));
    r.nular("diag_fps", |_| Ok(60.0.into()));
    r.unary("publicVariable", TypeMask::STRING, |_, _| Ok(Value::Nil));
    r.unary("trim__", TypeMask::STRING, |_, s| Ok(string(&s)?.trim().into()));
    r.unary_flow("diag_codePerformance", TypeMask::ARRAY, code_performance);
}
