//! Calls, scope names, local declarations, parameters and namespaces.

use std::any::Any;

use sqf_vm::args::{self, code, string};
use sqf_vm::{
    Continuation, Error, Extension, Flow, Frame, Locals, Namespace, Registry, Result, Step, Symbol, Type, TypeMask,
    Unwind, Value, Vm,
};

#[derive(Debug, Clone, Copy)]
struct NamespaceValue(Namespace);

impl NamespaceValue {
    fn name(self) -> &'static str {
        match self.0 {
            Namespace::Mission => "missionNamespace",
            Namespace::Ui => "uiNamespace",
            Namespace::Parsing => "parsingNamespace",
            Namespace::Profile => "profileNamespace",
            Namespace::MissionProfile => "missionProfileNamespace",
            Namespace::Local => "localNamespace",
            Namespace::Custom(_) => "customNamespace",
        }
    }
}

impl Extension for NamespaceValue {
    fn value_type(&self) -> Type {
        Type::Namespace
    }
    fn format(&self) -> String {
        self.name().into()
    }
    fn equals(&self, other: &dyn Extension) -> bool {
        other.as_any().downcast_ref::<NamespaceValue>().is_some_and(|o| o.0 == self.0)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[derive(Debug)]
struct With(Namespace);

impl Extension for With {
    fn value_type(&self) -> Type {
        Type::With
    }
    fn format(&self) -> String {
        "with".into()
    }
    fn equals(&self, other: &dyn Extension) -> bool {
        other.as_any().downcast_ref::<With>().is_some_and(|o| o.0 == self.0)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn namespace(v: &Value) -> Result<Namespace> {
    v.downcast::<NamespaceValue>().map(|n| n.0).ok_or_else(|| Error::new("expected a namespace"))
}

fn this() -> Symbol {
    Symbol::new("_this")
}

fn declare(vm: &mut Vm, name: &str) {
    let name = Symbol::new(name);
    let locals = &mut vm.frame().locals;
    if locals.get(name).is_none() {
        locals.set(name, Value::Nil);
    }
}

fn private(vm: &mut Vm, names: Value) -> Result<Value> {
    match &names {
        Value::String(name) => declare(vm, name),
        _ => {
            for name in args::items(&names)? {
                declare(vm, string(&name)?);
            }
        }
    }
    Ok(Value::Nil)
}

fn import(vm: &mut Vm, names: Value) -> Result<Value> {
    let names = match &names {
        Value::String(_) => vec![names.clone()],
        _ => args::items(&names)?,
    };
    for name in names {
        let symbol = Symbol::new(string(&name)?);
        // Look past `privateAll` barriers.
        let value = vm.outer_local(symbol).cloned().unwrap_or_default();
        vm.frame().locals.set(symbol, value);
    }
    Ok(Value::Nil)
}

/// Whether `value` has the type of one of the examples in `expected`.
fn type_allowed(value: &Value, expected: &Value) -> bool {
    match expected.as_array() {
        Some(list) => {
            let list = list.borrow();
            list.is_empty() || list.iter().any(|e| e.value_type() == value.value_type())
        }
        None => true,
    }
}

/// `params` over `source`. Returns false when a default replaced a wrong value.
fn params(vm: &mut Vm, source: &Value, specs: &Value) -> Result<Value> {
    let values = match source {
        Value::Array(a) => a.borrow().to_vec(),
        Value::Nil => Vec::new(),
        other => vec![other.clone()],
    };
    let mut valid = true;
    for (at, spec) in args::items(specs)?.iter().enumerate() {
        let (name, default, types, counts) = match spec {
            Value::String(name) => (name.clone(), Value::Nil, Value::Nil, Value::Nil),
            _ => {
                let parts = args::items(spec)?;
                let name = string(parts.first().ok_or_else(|| Error::new("params: empty entry"))?)?.into();
                let part = |i: usize| parts.get(i).cloned().unwrap_or_default();
                (name, part(1), part(2), part(3))
            }
        };
        let given = values.get(at).cloned().unwrap_or_default();
        let value = if given.is_nil() {
            default.deep_copy()
        } else if !type_allowed(&given, &types) || !count_allowed(&given, &counts) {
            valid = false;
            vm.warn(&format!("params: element {at} has the wrong type or size"));
            default.deep_copy()
        } else {
            given
        };
        if !name.is_empty() {
            vm.frame().locals.set(Symbol::new(&name), value);
        }
    }
    Ok(valid.into())
}

fn count_allowed(value: &Value, counts: &Value) -> bool {
    let Some(array) = value.as_array() else { return true };
    let len = array.borrow().len() as f32;
    match counts {
        Value::Number(n) => len == *n,
        Value::Array(list) => {
            let list = list.borrow();
            list.is_empty() || list.iter().any(|n| n.as_number() == Some(len))
        }
        _ => true,
    }
}

fn param(source: &Value, spec: &Value) -> Result<Value> {
    let parts = match spec {
        Value::Number(_) => vec![spec.clone()],
        _ => args::items(spec)?,
    };
    let at = args::index(parts.first().ok_or_else(|| Error::new("param: missing index"))?)?;
    let part = |i: usize| parts.get(i).cloned().unwrap_or_default();
    let values = match source {
        Value::Array(a) => a.borrow().to_vec(),
        Value::Nil => Vec::new(),
        other => vec![other.clone()],
    };
    let given = usize::try_from(at).ok().and_then(|i| values.get(i).cloned()).unwrap_or_default();
    Ok(if given.is_nil() || !type_allowed(&given, &part(2)) || !count_allowed(&given, &part(3)) {
        part(1)
    } else {
        given
    })
}

fn this_value(vm: &Vm) -> Value {
    vm.local(this()).cloned().unwrap_or_default()
}

/// `isNil {code}`.
struct IsNil;

impl Continuation for IsNil {
    fn resume(&mut self, _: &mut Vm, _: &mut Locals, result: Value) -> Result<Step> {
        Ok(Step::Done(result.is_nil().into()))
    }
}

fn set_variable(vm: &mut Vm, ns: Value, pair: Value) -> Result<Value> {
    let ns = namespace(&ns)?;
    let parts = args::items(&pair)?;
    let name = Symbol::new(string(parts.first().ok_or_else(|| Error::new("setVariable: missing name"))?)?);
    vm.set_global(ns, name, parts.get(1).cloned().unwrap_or_default());
    Ok(Value::Nil)
}

fn get_variable(vm: &mut Vm, ns: Value, query: Value) -> Result<Value> {
    let ns = namespace(&ns)?;
    let (name, default) = match &query {
        Value::String(name) => (name.clone(), Value::Nil),
        _ => {
            let parts = args::items(&query)?;
            let name = string(parts.first().ok_or_else(|| Error::new("getVariable: missing name"))?)?.into();
            (name, parts.get(1).cloned().unwrap_or_default())
        }
    };
    Ok(match vm.variables(ns).get(&Symbol::new(&name)) {
        Some(value) if !value.is_nil() => value.clone(),
        _ => default,
    })
}

fn is_nil_variable(vm: &mut Vm, ns: Namespace, name: &str) -> bool {
    vm.variables(ns).get(&Symbol::new(name)).is_none_or(Value::is_nil)
}

pub(crate) fn register(r: &mut Registry) {
    r.unary_flow("call", TypeMask::CODE, |_, c| Ok(Flow::call(Frame::new(code(&c)?))));
    r.binary_flow("call", TypeMask::ANY | TypeMask::NOTHING, TypeMask::CODE, |_, v, c| {
        Ok(Flow::call(Frame::new(code(&c)?).with_local(this(), v)))
    });

    r.unary("scopeName", TypeMask::STRING, |vm, name| {
        vm.frame().name = Some(string(&name)?.into());
        Ok(Value::Nil)
    });
    r.unary_flow("breakOut", TypeMask::STRING, |_, name| {
        Ok(Flow::Unwind(Unwind::Named(string(&name)?.to_string(), Value::Nil)))
    });
    r.binary_flow("breakOut", TypeMask::ANY | TypeMask::NOTHING, TypeMask::STRING, |_, v, name| {
        Ok(Flow::Unwind(Unwind::Named(string(&name)?.to_string(), v)))
    });
    r.unary_flow("breakTo", TypeMask::STRING, |_, name| Ok(Flow::Unwind(Unwind::To(string(&name)?.to_string()))));

    r.unary("private", TypeMask::STRING | TypeMask::ARRAY, private);
    r.nular("privateAll", |vm| {
        vm.frame().barrier = true;
        Ok(Value::Nil)
    });
    r.unary("import", TypeMask::STRING | TypeMask::ARRAY, import);

    r.unary("params", TypeMask::ARRAY, |vm, specs| {
        let source = this_value(vm);
        params(vm, &source, &specs)
    });
    r.binary("params", TypeMask::ANY, TypeMask::ARRAY, |vm, source, specs| params(vm, &source, &specs));
    r.unary("param", TypeMask::ARRAY | TypeMask::NUMBER, |vm, spec| param(&this_value(vm), &spec));
    r.binary("param", TypeMask::ANY, TypeMask::ARRAY, |_, source, spec| param(&source, &spec));

    r.unary("isNil", TypeMask::STRING, |vm, name| {
        let name = string(&name)?;
        Ok(if name.starts_with('_') {
            vm.local(Symbol::new(name)).is_none_or(Value::is_nil)
        } else {
            let ns = vm.namespace();
            is_nil_variable(vm, ns, name)
        }
        .into())
    });
    r.unary_flow("isNil", TypeMask::CODE, |_, c| {
        let mut frame = Frame::new(code(&c)?).with_continuation(IsNil);
        frame.unscheduled = true;
        Ok(Flow::call(frame))
    });
    r.binary("isNil", TypeMask::NAMESPACE, TypeMask::STRING, |vm, ns, name| {
        let ns = namespace(&ns)?;
        Ok(is_nil_variable(vm, ns, string(&name)?).into())
    });

    r.nular("missionNamespace", |_| Ok(Value::object(NamespaceValue(Namespace::Mission))));
    r.nular("uiNamespace", |_| Ok(Value::object(NamespaceValue(Namespace::Ui))));
    r.nular("parsingNamespace", |_| Ok(Value::object(NamespaceValue(Namespace::Parsing))));
    r.nular("profileNamespace", |_| Ok(Value::object(NamespaceValue(Namespace::Profile))));
    r.nular("missionProfileNamespace", |_| Ok(Value::object(NamespaceValue(Namespace::MissionProfile))));
    r.nular("localNamespace", |_| Ok(Value::object(NamespaceValue(Namespace::Local))));
    r.unary("customNamespace__", TypeMask::STRING, |vm, name| {
        Ok(Value::object(NamespaceValue(vm.custom_namespace(string(&name)?)?)))
    });
    r.nular("currentNamespace", |vm| Ok(Value::object(NamespaceValue(vm.namespace()))));
    r.nular("isMissionProfileNamespaceLoaded", |_| Ok(true.into()));
    r.unary("with", TypeMask::NAMESPACE, |_, ns| Ok(Value::object(With(namespace(&ns)?))));
    r.binary_flow("do", TypeMask::WITH, TypeMask::CODE, |_, w, c| {
        let mut frame = Frame::new(code(&c)?);
        frame.namespace = w.downcast::<With>().map(|w| w.0);
        Ok(Flow::call(frame))
    });
    r.binary("setVariable", TypeMask::NAMESPACE, TypeMask::ARRAY, set_variable);
    r.binary("getVariable", TypeMask::NAMESPACE, TypeMask::STRING | TypeMask::ARRAY, get_variable);
    r.unary("allVariables", TypeMask::NAMESPACE, |vm, ns| {
        let ns = namespace(&ns)?;
        let mut names: Vec<_> = vm.variables(ns).iter().filter(|(_, v)| !v.is_nil()).map(|(k, _)| k.name()).collect();
        names.sort();
        Ok(Value::array(names.into_iter().map(Value::String).collect()))
    });
}
