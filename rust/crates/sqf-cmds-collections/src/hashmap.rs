use std::cell::RefCell;
use std::rc::Rc;

use sqf_vm::args::{boolean, code, items};
use sqf_vm::{
    Code, Continuation, Error, Flow, Frame, Key, Locals, Map, Registry, Result, Step, Symbol, TypeMask, Value, Vm,
};

const A: TypeMask = TypeMask::ARRAY;
const H: TypeMask = TypeMask::HASHMAP;

fn any() -> TypeMask {
    TypeMask::ANY | TypeMask::NOTHING
}

fn map(v: &Value) -> Result<&Rc<RefCell<Map>>> {
    match v {
        Value::HashMap(m) => Ok(m),
        _ => Err(Error::new("expected HASHMAP")),
    }
}

fn key(v: &Value) -> Result<Key> {
    Key::from_value(v).ok_or_else(|| Error::new(format!("{} cannot be a HashMap key", v.value_type().name())))
}

/// Stores a value, refusing to put a map inside itself.
/// Fails when `compileFinal` or the `sealed` flag forbids the change.
fn writable(map: &Map, k: Option<&Key>) -> Result<()> {
    if map.frozen {
        return Err(Error::new("the HashMap is final"));
    }
    if map.sealed && k.is_some_and(|k| !map.contains_key(k)) {
        return Err(Error::new("the HashMap is sealed"));
    }
    Ok(())
}

fn store(target: &Rc<RefCell<Map>>, k: Key, v: Value) -> Result<()> {
    writable(&target.borrow(), Some(&k))?;
    if matches!(&v, Value::HashMap(m) if Rc::ptr_eq(m, target)) {
        return Err(Error::new("a HashMap cannot contain itself"));
    }
    target.borrow_mut().insert(k, v);
    Ok(())
}

fn pair(v: &Value) -> Result<(Key, Value)> {
    let parts = items(v)?;
    let [k, value] = parts.as_slice() else { return Err(Error::new("expected [key, value]")) };
    Ok((key(k)?, value.clone()))
}

fn from_keys_values(keys: &Value, values: &Value) -> Result<Vec<(Key, Value)>> {
    let values = items(values)?;
    items(keys)?.iter().enumerate().map(|(i, k)| Ok((key(k)?, values.get(i).cloned().unwrap_or_default()))).collect()
}

struct StoreResult {
    map: Rc<RefCell<Map>>,
    key: Option<Key>,
}

impl Continuation for StoreResult {
    fn resume(&mut self, _: &mut Vm, _: &mut Locals, result: Value) -> Result<Step> {
        if let Some(k) = self.key.take() {
            store(&self.map, k, result.clone())?;
        }
        Ok(Step::Done(result))
    }
}

fn get_or_default(m: &Value, query: &Value) -> Result<Value> {
    let parts = items(query)?;
    let target = map(m)?;
    let k = key(parts.first().ok_or_else(|| Error::new("getOrDefault: missing key"))?)?;
    if let Some(found) = target.borrow().get(&k) {
        return Ok(found.clone());
    }
    let default = parts.get(1).cloned().unwrap_or_default();
    if parts.get(2).map(boolean).transpose()?.unwrap_or(false) {
        store(target, k, default.clone())?;
    }
    Ok(default)
}

fn get_or_default_call(_: &mut Vm, m: Value, query: Value) -> Result<Flow> {
    let parts = items(&query)?;
    let target = map(&m)?;
    let k = key(parts.first().ok_or_else(|| Error::new("getOrDefaultCall: missing key"))?)?;
    if let Some(found) = target.borrow().get(&k) {
        return Ok(Flow::Value(found.clone()));
    }
    let block = code(parts.get(1).ok_or_else(|| Error::new("getOrDefaultCall: missing code"))?)?;
    let keep = parts.get(2).map(boolean).transpose()?.unwrap_or(false);
    let state = StoreResult { map: target.clone(), key: keep.then_some(k) };
    Ok(Flow::call(Frame::new(block).with_continuation(state)))
}

fn insert(m: &Value, what: &Value) -> Result<Value> {
    let target = map(m)?;
    let parts = items(what)?;
    // `[overwrite, pairs]` or `[overwrite, [keys, values]]`, else just pairs.
    let pairs = match parts.first() {
        Some(Value::Bool(split)) => {
            let body = items(parts.get(1).ok_or_else(|| Error::new("insert: missing data"))?)?;
            if *split {
                let [keys, values] = body.as_slice() else { return Err(Error::new("insert: expected [keys, values]")) };
                from_keys_values(keys, values)?
            } else {
                body.iter().map(pair).collect::<Result<_>>()?
            }
        }
        _ => parts.iter().map(pair).collect::<Result<_>>()?,
    };
    for (k, v) in pairs {
        store(target, k, v)?;
    }
    Ok(Value::Nil)
}

fn merge(m: &Value, other: &Value, overwrite: bool) -> Result<Value> {
    let target = map(m)?;
    let source = map(other)?.borrow().clone();
    for (k, v) in source.iter().map(|(k, v)| (k.clone(), v.clone())) {
        if overwrite || !target.borrow().contains_key(&k) {
            store(target, k, v)?;
        }
    }
    Ok(Value::Nil)
}

/// The `#create` functions of a HashMap object, run base first.
struct Construct {
    object: Value,
    pending: std::vec::IntoIter<Rc<Code>>,
    arguments: Value,
}

fn method_frame(block: Rc<Code>, object: &Value, arguments: &Value) -> Frame {
    Frame::new(block)
        .with_local(Symbol::new("_self"), object.clone())
        .with_local(Symbol::new("_this"), arguments.clone())
}

impl Continuation for Construct {
    fn resume(&mut self, _: &mut Vm, locals: &mut Locals, _: Value) -> Result<Step> {
        Ok(match self.pending.next() {
            Some(block) => {
                locals.clear();
                locals.set(Symbol::new("_self"), self.object.clone());
                locals.set(Symbol::new("_this"), self.arguments.clone());
                Step::Run(Some(block))
            }
            None => Step::Done(self.object.clone()),
        })
    }
}

/// Merges a class declaration and its `#base` classes into `object`.
fn declare(
    object: &mut Map,
    declaration: &Value,
    constructors: &mut Vec<Rc<Code>>,
    types: &mut Vec<Value>,
    depth: u32,
) -> Result<()> {
    if depth > 32 {
        return Err(Error::new("createHashMapObject: too many base classes"));
    }
    let pairs: Vec<(Key, Value)> = match declaration {
        Value::HashMap(m) => m.borrow().iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        other => items(other)?.iter().map(pair).collect::<Result<_>>()?,
    };
    let named = |name: &str| {
        pairs.iter().find(|(k, _)| matches!(k, Key::String(s) if s.eq_ignore_ascii_case(name))).map(|p| &p.1)
    };
    if let Some(base) = named("#base") {
        declare(object, base, constructors, types, depth + 1)?;
    }
    if let Some(Value::Code(create)) = named("#create") {
        constructors.push(create.clone());
    }
    match named("#type") {
        Some(Value::Array(list)) => types.extend(list.borrow().iter().cloned()),
        Some(name) => types.push(name.clone()),
        None => {}
    }
    if let Some(flags) = named("#flags") {
        for flag in items(flags)? {
            match flag.as_str().map(str::to_ascii_lowercase).as_deref() {
                Some("sealed") => object.sealed = true,
                Some("nocopy") => object.no_copy = true,
                _ => {}
            }
        }
    }
    for (k, v) in pairs {
        object.insert(k, v);
    }
    Ok(())
}

fn create_object(_: &mut Vm, spec: Value) -> Result<Flow> {
    let parts = items(&spec)?;
    // `[declaration]`, `[declaration, arguments]` or the declaration itself.
    let wrapped = parts
        .first()
        .and_then(Value::as_array)
        .is_some_and(|first| first.borrow().first().is_some_and(|v| v.as_array().is_some()));
    let (declaration, arguments) = if wrapped || matches!(parts.first(), Some(Value::HashMap(_))) {
        (parts[0].clone(), parts.get(1).cloned().unwrap_or_default())
    } else {
        (spec.clone(), Value::Nil)
    };
    let mut object = Map::default();
    let (mut constructors, mut types) = (Vec::new(), Vec::new());
    declare(&mut object, &declaration, &mut constructors, &mut types, 0)?;
    if !types.is_empty() {
        object.insert(Key::String("#type".into()), Value::array(types));
    }
    let object = Value::hashmap(object);
    let mut pending = constructors.into_iter();
    let Some(first) = pending.next() else { return Ok(Flow::Value(object)) };
    let frame = method_frame(first, &object, &arguments);
    Ok(Flow::call(frame.with_continuation(Construct { object, pending, arguments })))
}

fn call_method(_: &mut Vm, object: Value, spec: Value) -> Result<Flow> {
    let parts = items(&spec)?;
    let name = key(parts.first().ok_or_else(|| Error::new("call: missing method name"))?)?;
    let method = map(&object)?.borrow().get(&name).cloned();
    let block = code(&method.ok_or_else(|| Error::new("call: no such method"))?)?;
    let arguments = parts.get(1).cloned().unwrap_or_default();
    Ok(Flow::call(method_frame(block, &object, &arguments)))
}

/// Unary `+`: a deep copy, running `#clone` on the copy of an object.
fn copy_map(_: &mut Vm, original: Value) -> Result<Flow> {
    let source = map(&original)?.borrow();
    if source.no_copy {
        return Err(Error::new("this HashMap cannot be copied"));
    }
    let mut copy: Map = source.clone();
    for value in copy.values_mut() {
        *value = value.deep_copy();
    }
    copy.frozen = false;
    let clone = copy.get(&Key::String("#clone".into())).and_then(|v| v.as_code().cloned());
    let copy = Value::hashmap(copy);
    let Some(clone) = clone else { return Ok(Flow::Value(copy)) };
    let frame = method_frame(clone, &copy, &Value::Nil);
    let finish = Construct { object: copy, pending: Vec::new().into_iter(), arguments: Value::Nil };
    Ok(Flow::call(frame.with_continuation(finish)))
}

pub(crate) fn register(r: &mut Registry) {
    r.unary_flow("createHashMapObject", A, create_object);
    r.binary_flow("call", H, A, call_method);
    r.unary_flow("+", H, copy_map);
    r.unary("compileFinal", H, |_, m| {
        map(&m)?.borrow_mut().frozen = true;
        Ok(m)
    });
    r.unary("isFinal", H, |_, m| Ok(map(&m)?.borrow().frozen.into()));
    r.nular("createHashMap", |_| Ok(Value::hashmap(Map::default())));
    r.unary("createHashMapFromArray", A, |_, a| {
        let pairs: Map = items(&a)?.iter().map(pair).collect::<Result<_>>()?;
        Ok(Value::hashmap(pairs))
    });
    r.binary("createHashMapFromArray", A, A, |_, keys, values| {
        Ok(Value::hashmap(from_keys_values(&keys, &values)?.into_iter().collect()))
    });
    r.unary("count", H, |_, m| Ok((map(&m)?.borrow().len() as f32).into()));
    r.binary("get", H, any(), |_, m, k| Ok(map(&m)?.borrow().get(&key(&k)?).cloned().unwrap_or_default()));
    r.binary("set", H, A, |_, m, spec| {
        let parts = items(&spec)?;
        let (Some(k), Some(v)) = (parts.first(), parts.get(1)) else {
            return Err(Error::new("set expects [key, value]"));
        };
        let insert_only = parts.get(2).map(boolean).transpose()?.unwrap_or(false);
        let target = map(&m)?;
        let k = key(k)?;
        let existed = target.borrow().contains_key(&k);
        if !(insert_only && existed) {
            store(target, k, v.clone())?;
        }
        Ok(existed.into())
    });
    r.binary("getOrDefault", H, A, |_, m, query| get_or_default(&m, &query));
    r.binary_flow("getOrDefaultCall", H, A, get_or_default_call);
    r.binary("deleteAt", H, any(), |_, m, k| {
        let k = key(&k)?;
        let mut target = map(&m)?.borrow_mut();
        if target.frozen || target.sealed {
            return Err(Error::new("keys cannot be removed from this HashMap"));
        }
        Ok(target.shift_remove(&k).unwrap_or_default())
    });
    r.binary("in", any(), H, |_, k, m| {
        Ok(Key::from_value(&k).is_some_and(|k| map(&m).is_ok_and(|m| m.borrow().contains_key(&k))).into())
    });
    r.unary("keys", H, |_, m| Ok(Value::array(map(&m)?.borrow().keys().map(Key::to_value).collect())));
    r.unary("values", H, |_, m| Ok(Value::array(map(&m)?.borrow().values().cloned().collect())));
    r.unary("toArray", H, |_, m| {
        let m = map(&m)?.borrow();
        Ok(Value::array(vec![
            Value::array(m.keys().map(Key::to_value).collect()),
            Value::array(m.values().cloned().collect()),
        ]))
    });
    r.binary("toArray", H, TypeMask::BOOL, |_, m, split| {
        let m = map(&m)?.borrow();
        Ok(if boolean(&split)? {
            Value::array(vec![
                Value::array(m.keys().map(Key::to_value).collect()),
                Value::array(m.values().cloned().collect()),
            ])
        } else {
            Value::array(m.iter().map(|(k, v)| Value::array(vec![k.to_value(), v.clone()])).collect())
        })
    });
    r.binary("insert", H, A, |_, m, what| insert(&m, &what));
    r.binary("merge", H, H, |_, m, other| merge(&m, &other, false));
    r.binary("merge", H, A, |_, m, spec| {
        let parts = items(&spec)?;
        let other = parts.first().ok_or_else(|| Error::new("merge: missing HashMap"))?;
        merge(&m, other, parts.get(1).map(boolean).transpose()?.unwrap_or(false))
    });
}
