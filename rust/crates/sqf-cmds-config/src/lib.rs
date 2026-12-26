//! Commands over the loaded config tree.

use std::any::Any;
use std::cell::RefCell;
use std::rc::Rc;

use sqf_config::{Config, ConfigValue, NodeId, ROOT};
use sqf_vm::args::{code, index, items, string};
use sqf_vm::{
    Continuation, Error, Extension, Flow, Frame, Locals, Registry, Result, Step, Symbol, Type, TypeMask, Value, Vm,
};

/// The config tree shared by all scripts of a VM.
#[derive(Default, Clone)]
pub struct ConfigState(pub Rc<RefCell<Config>>);

/// A config path. `node` is `None` for `configNull`.
#[derive(Clone)]
struct ConfigRef {
    node: Option<NodeId>,
    config: Rc<RefCell<Config>>,
}

impl std::fmt::Debug for ConfigRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ConfigRef({:?})", self.node)
    }
}

impl Extension for ConfigRef {
    fn value_type(&self) -> Type {
        Type::Config
    }
    fn format(&self) -> String {
        let Some(node) = self.node else { return String::new() };
        let config = self.config.borrow();
        let mut names = Vec::new();
        let mut at = node;
        while at != ROOT {
            names.push(config.name(at).to_string());
            at = config.parent(at);
        }
        names.push("bin\\config.bin".into());
        names.reverse();
        names.join("/")
    }
    fn equals(&self, other: &dyn Extension) -> bool {
        other.as_any().downcast_ref::<ConfigRef>().is_some_and(|o| o.node == self.node)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

fn state(vm: &mut Vm) -> Rc<RefCell<Config>> {
    vm.state::<ConfigState>().0.clone()
}

fn config_ref(v: &Value) -> Result<ConfigRef> {
    v.downcast::<ConfigRef>().cloned().ok_or_else(|| Error::new("expected CONFIG"))
}

impl ConfigRef {
    fn at(&self, node: Option<NodeId>) -> Value {
        Value::object(ConfigRef { node, config: self.config.clone() })
    }

    fn is_class(&self) -> bool {
        self.node.is_some_and(|n| self.config.borrow().is_class(n))
    }

    fn value(&self) -> Option<ConfigValue> {
        self.node.and_then(|n| self.config.borrow().value(n).cloned())
    }
}

fn child(_: &mut Vm, parent: Value, name: Value) -> Result<Value> {
    let parent = config_ref(&parent)?;
    let name = string(&name)?;
    let found = parent.node.and_then(|n| parent.config.borrow().child(n, name));
    Ok(parent.at(found))
}

fn to_value(v: &ConfigValue) -> Value {
    match v {
        ConfigValue::Number(n) => (*n).into(),
        ConfigValue::Text(t) => t.as_str().into(),
        ConfigValue::Array(a) => Value::array(a.iter().map(to_value).collect()),
    }
}

/// Own and inherited entries of a class, the class's own first.
fn entries(c: &ConfigRef, inherited: bool) -> Vec<NodeId> {
    let Some(node) = c.node else { return Vec::new() };
    let config = c.config.borrow();
    let mut seen = std::collections::HashSet::new();
    config
        .bases(node)
        .take(if inherited { usize::MAX } else { 1 })
        .flat_map(|class| config.own_children(class).to_vec())
        .filter(|&id| seen.insert(config.name(id).to_ascii_lowercase()))
        .collect()
}

/// `condition configClasses parent`.
struct FilterClasses {
    candidates: Vec<Value>,
    at: usize,
    kept: Vec<Value>,
}

fn x() -> Symbol {
    Symbol::new("_x")
}

impl Continuation for FilterClasses {
    fn resume(&mut self, _: &mut Vm, locals: &mut Locals, result: Value) -> Result<Step> {
        if result.as_bool() == Some(true) {
            self.kept.push(self.candidates[self.at].clone());
        }
        self.at += 1;
        Ok(match self.candidates.get(self.at) {
            Some(next) => {
                locals.clear();
                locals.set(x(), next.clone());
                Step::Run(None)
            }
            None => Step::Done(Value::array(std::mem::take(&mut self.kept))),
        })
    }
}

fn config_classes(_: &mut Vm, condition: Value, parent: Value) -> Result<Flow> {
    let condition = code(&condition)?;
    let parent = config_ref(&parent)?;
    let classes: Vec<NodeId> = {
        let config = parent.config.borrow();
        entries(&parent, false).into_iter().filter(|&id| config.is_class(id)).collect()
    };
    let candidates: Vec<Value> = classes.into_iter().map(|id| parent.at(Some(id))).collect();
    let Some(first) = candidates.first().cloned() else { return Ok(Flow::Value(Value::array(Vec::new()))) };
    let frame = Frame::new(condition).with_local(x(), first);
    Ok(Flow::call(frame.with_continuation(FilterClasses { candidates, at: 0, kept: Vec::new() })))
}

fn hierarchy(c: &ConfigRef) -> Value {
    let mut out = Vec::new();
    let mut at = c.node;
    while let Some(node) = at {
        out.push(c.at(Some(node)));
        at = (node != ROOT).then(|| c.config.borrow().parent(node));
    }
    out.reverse();
    Value::array(out)
}

/// Trailing BOOL options of the array forms.
fn flag(parts: &[Value], at: usize) -> bool {
    parts.get(at).and_then(Value::as_bool).unwrap_or(false)
}

fn named(found: Vec<Value>, names: bool) -> Value {
    let found = found.into_iter().map(|v| match config_ref(&v) {
        Ok(c) if names => c.node.map(|n| c.config.borrow().name(n).to_string()).unwrap_or_default().into(),
        _ => v,
    });
    Value::array(found.collect())
}

/// `configHierarchy [config, classesOnly, includeBases, reversed, names]`.
fn hierarchy_array(_: &mut Vm, spec: Value) -> Result<Value> {
    let parts = items(&spec)?;
    let c = config_ref(parts.first().ok_or_else(|| Error::new("configHierarchy: missing config"))?)?;
    let mut found: Vec<NodeId> = Vec::new();
    if let Some(node) = c.node {
        let config = c.config.borrow();
        if flag(&parts, 2) {
            found.extend(config.bases(node));
            found.reverse();
        } else {
            let mut at = node;
            found.push(at);
            while at != ROOT {
                at = config.parent(at);
                found.push(at);
            }
            found.reverse();
        }
        if flag(&parts, 1) {
            found.retain(|&n| config.is_class(n));
        }
    }
    if flag(&parts, 3) {
        found.reverse();
    }
    let found = found.into_iter().map(|n| c.at(Some(n))).collect();
    Ok(named(found, flag(&parts, 4)))
}

/// `configClasses [config, depth, inherited, allTiers, names]`.
fn classes_array(_: &mut Vm, spec: Value) -> Result<Value> {
    let parts = items(&spec)?;
    let c = config_ref(parts.first().ok_or_else(|| Error::new("configClasses: missing config"))?)?;
    let depth = parts.get(1).map(index).transpose()?.unwrap_or(0).clamp(0, 64);
    let mut tier = vec![c.clone()];
    let mut found = Vec::new();
    for level in 0..=depth {
        let mut next = Vec::new();
        for class in &tier {
            for id in entries(class, flag(&parts, 2)) {
                if c.config.borrow().is_class(id) {
                    next.push(ConfigRef { node: Some(id), config: c.config.clone() });
                }
            }
        }
        if flag(&parts, 3) || level == depth {
            found.extend(next.iter().map(|x| c.at(x.node)));
        }
        if next.len() > 100_000 {
            return Err(Error::new("configClasses: too many classes"));
        }
        tier = next;
    }
    Ok(named(found, flag(&parts, 4)))
}

/// `configparse__ "class ..."`: merges config text into the loaded tree.
fn parse_text(vm: &mut Vm, source: Value) -> Result<Value> {
    let config = state(vm);
    let parsed = sqf_config::parse_into(&mut config.borrow_mut(), string(&source)?);
    parsed.map_err(|e| Error::new(e.to_string()))?;
    Ok(Value::Nil)
}

pub fn register(r: &mut Registry) {
    r.unary("configparse__", TypeMask::STRING, parse_text);
    let (c, s, n) = (TypeMask::CONFIG, TypeMask::STRING, TypeMask::NUMBER);
    r.nular("configFile", |vm| Ok(Value::object(ConfigRef { node: Some(ROOT), config: state(vm) })));
    r.nular("missionConfigFile", |vm| Ok(Value::object(ConfigRef { node: None, config: state(vm) })));
    r.nular("campaignConfigFile", |vm| Ok(Value::object(ConfigRef { node: None, config: state(vm) })));
    r.nular("configNull", |vm| Ok(Value::object(ConfigRef { node: None, config: state(vm) })));
    r.binary(">>", c, s, child);
    r.binary("/", c, s, child);
    r.unary("isNull", c, |_, v| Ok(config_ref(&v)?.node.is_none().into()));
    r.unary("isClass", c, |_, v| Ok(config_ref(&v)?.is_class().into()));
    r.unary("isNumber", c, |_, v| Ok(matches!(config_ref(&v)?.value(), Some(ConfigValue::Number(_))).into()));
    r.unary("isText", c, |_, v| Ok(matches!(config_ref(&v)?.value(), Some(ConfigValue::Text(_))).into()));
    r.unary("isArray", c, |_, v| Ok(matches!(config_ref(&v)?.value(), Some(ConfigValue::Array(_))).into()));
    r.unary("getNumber", c, |_, v| {
        Ok(match config_ref(&v)?.value() {
            Some(ConfigValue::Number(n)) => n.into(),
            _ => 0.0.into(),
        })
    });
    for name in ["getText", "getTextRaw"] {
        r.unary(name, c, |_, v| {
            Ok(match config_ref(&v)?.value() {
                Some(ConfigValue::Text(t)) => t.into(),
                _ => "".into(),
            })
        });
    }
    r.unary("getArray", c, |_, v| {
        Ok(match config_ref(&v)?.value() {
            Some(array @ ConfigValue::Array(_)) => to_value(&array),
            _ => Value::array(Vec::new()),
        })
    });
    r.unary("configName", c, |_, v| {
        let v = config_ref(&v)?;
        Ok(v.node.map(|n| v.config.borrow().name(n).to_string()).unwrap_or_default().into())
    });
    r.unary("inheritsFrom", c, |_, v| {
        let v = config_ref(&v)?;
        let base = v.node.and_then(|n| v.config.borrow().base(n));
        Ok(v.at(base))
    });
    r.unary("configHierarchy", c, |_, v| Ok(hierarchy(&config_ref(&v)?)));
    r.unary("count", c, |_, v| Ok((entries(&config_ref(&v)?, false).len() as f32).into()));
    r.binary("select", c, n, |_, v, i| {
        let v = config_ref(&v)?;
        let found = usize::try_from(index(&i)?).ok().and_then(|i| entries(&v, false).get(i).copied());
        Ok(v.at(found))
    });
    r.unary("configHierarchy", TypeMask::ARRAY, hierarchy_array);
    r.unary("configClasses", TypeMask::ARRAY, classes_array);
    r.unary("getMissionConfigValue", TypeMask::STRING, |_, _| Ok(Value::Nil));
    r.unary("getMissionConfigValue", TypeMask::ARRAY, |_, a| Ok(items(&a)?.get(1).cloned().unwrap_or_default()));
    r.binary_flow("configClasses", TypeMask::STRING, c, |vm, condition, parent| {
        let compiled = vm.compile(string(&condition)?)?;
        config_classes(vm, Value::Code(Rc::new(compiled)), parent)
    });
}
