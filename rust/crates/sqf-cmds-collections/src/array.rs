use std::cmp::Ordering;
use std::collections::HashSet;
use std::rc::Rc;

use sqf_vm::args::{array, index, items, number};
use sqf_vm::{Array, Error, Key, Registry, Result, TypeMask, Value};

const A: TypeMask = TypeMask::ARRAY;
const N: TypeMask = TypeMask::NUMBER;

/// Longest array a script may build.
const MAX_LEN: usize = 9_999_999;

fn any() -> TypeMask {
    TypeMask::ANY | TypeMask::NOTHING
}

fn check_len(len: usize) -> Result<usize> {
    if len > MAX_LEN {
        Err(Error::new("array size limit reached"))
    } else {
        Ok(len)
    }
}

/// `select [start, count]` bounds within `len`. `None` selects nothing.
pub fn slice_bounds(spec: &Value, len: usize) -> Result<Option<(usize, usize)>> {
    let parts = items(spec)?;
    let start = index(parts.first().ok_or_else(|| Error::new("select: empty range"))?)?;
    let count = parts.get(1).map(index).transpose()?;
    Ok(usize::try_from(start).ok().filter(|s| *s <= len).map(|start| {
        let count = count.map_or(len - start, |c| usize::try_from(c).unwrap_or(0));
        (start, start.saturating_add(count).min(len))
    }))
}

/// Negative indexes count from the end.
fn from_end(at: i64, len: usize) -> Option<usize> {
    usize::try_from(if at < 0 { len as i64 + at } else { at }).ok()
}

/// `deleteAt [indexes]`: the removed elements, in the order asked for.
fn delete_many(target: &Value, at: &Value) -> Result<Value> {
    let wanted = items(at)?.iter().map(index).collect::<Result<Vec<_>>>()?;
    let mut target = array(target)?.borrow_mut();
    let wanted: Vec<usize> =
        wanted.into_iter().filter_map(|i| from_end(i, target.len())).filter(|&i| i < target.len()).collect();
    let removed = wanted.iter().map(|&i| target[i].clone()).collect();
    let gone: HashSet<usize> = wanted.into_iter().collect();
    let mut position = 0;
    target.retain(|_| {
        position += 1;
        !gone.contains(&(position - 1))
    });
    Ok(Value::array(removed))
}

fn resize_fill(target: &Value, spec: &Value) -> Result<Value> {
    let parts = items(spec)?;
    let [len, fill] = parts.as_slice() else { return Err(Error::new("resize expects [size, value]")) };
    let len = check_len(usize::try_from(index(len)?).map_err(|_| Error::new("resize: negative size"))?)?;
    let mut target = array(target)?.borrow_mut();
    if len <= target.len() {
        target.truncate(len);
    }
    while target.len() < len {
        target.push(fill.deep_copy());
    }
    Ok(Value::Nil)
}

fn contains(list: &[Value], value: &Value) -> bool {
    list.iter().any(|v| v.equals(value))
}

fn set(target: &Array, spec: &Value) -> Result<()> {
    let parts = items(spec)?;
    let [at, value] = parts.as_slice() else { return Err(Error::new("set expects [index, value]")) };
    let at = from_end(index(at)?, target.borrow().len()).ok_or_else(|| Error::new("set: index out of range"))?;
    check_len(at + 1)?;
    let mut target = target.borrow_mut();
    if at >= target.len() {
        target.resize(at + 1, Value::Nil);
    }
    target[at] = value.clone();
    Ok(())
}

/// Adding an array to itself would make a reference cycle that never frees.
fn check_cycle(target: &Array, value: &Value) -> Result<()> {
    match value {
        Value::Array(a) if Rc::ptr_eq(a, target) => Err(Error::new("an array cannot contain itself")),
        _ => Ok(()),
    }
}

fn compare(a: &Value, b: &Value, depth: u32) -> Result<Ordering> {
    Ok(match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.total_cmp(b),
        (Value::String(a), Value::String(b)) => a.cmp(b),
        (Value::Bool(a), Value::Bool(b)) => a.cmp(b),
        (Value::Array(a), Value::Array(b)) if depth > 0 => {
            let (a, b) = (a.borrow(), b.borrow());
            for (x, y) in a.iter().zip(b.iter()) {
                let order = compare(x, y, depth - 1)?;
                if order != Ordering::Equal {
                    return Ok(order);
                }
            }
            a.len().cmp(&b.len())
        }
        _ => return Err(Error::new("sort: elements cannot be compared")),
    })
}

fn sort(target: &Value, ascending: &Value) -> Result<Value> {
    let ascending = ascending.as_bool().unwrap_or(true);
    let target = array(target)?;
    let mut sorted = target.borrow().clone();
    let first = sorted.first();
    // Arrays must have the same shape, so mismatches are reported up front.
    let same = sorted.iter().all(|v| {
        first.is_some_and(|f| {
            f.value_type() == v.value_type()
                && f.as_array().map(|a| a.borrow().len()) == v.as_array().map(|a| a.borrow().len())
        })
    });
    if !sorted.is_empty() && !same {
        return Err(Error::new("sort: elements differ in type or size"));
    }
    let mut failure = None;
    sorted.sort_by(|a, b| {
        compare(a, b, 8).unwrap_or_else(|e| {
            failure = Some(e);
            Ordering::Equal
        })
    });
    if let Some(error) = failure {
        return Err(error);
    }
    if !ascending {
        sorted.reverse();
    }
    *target.borrow_mut() = sorted;
    Ok(Value::Nil)
}

fn flatten(list: &[Value], out: &mut Vec<Value>, depth: u32) -> Result<()> {
    for value in list {
        match value {
            Value::Array(a) if depth > 0 => flatten(&a.borrow(), out, depth - 1)?,
            Value::Array(_) => return Err(Error::new("flatten: nesting too deep")),
            other => out.push(other.clone()),
        }
        check_len(out.len())?;
    }
    Ok(())
}

fn extreme(list: &Value, pick: fn(f32, f32) -> f32) -> Result<Value> {
    let numbers = items(list)?;
    // Booleans count as 0 and 1.
    let values = numbers.iter().map(|v| v.as_bool().map_or_else(|| number(v), |b| Ok(f32::from(u8::from(b)))));
    values.reduce(|a, b| Ok(pick(a?, b?))).transpose().map(Option::unwrap_or_default).map(|n: f32| n.into())
}

fn delete_range(target: &Value, range: &Value) -> Result<Value> {
    let parts = items(range)?;
    let [start, count] = parts.as_slice() else { return Err(Error::new("deleteRange expects [start, count]")) };
    let (start, count) = (index(start)?, index(count)?);
    let mut target = array(target)?.borrow_mut();
    if let Ok(start) = usize::try_from(start) {
        if start < target.len() {
            let end = start.saturating_add(usize::try_from(count).unwrap_or(0)).min(target.len());
            target.drain(start..end);
        }
    }
    Ok(Value::Nil)
}

pub(crate) fn register(r: &mut Registry) {
    r.unary("count", A, |_, a| Ok((array(&a)?.borrow().len() as f32).into()));
    r.binary("#", A, N, |_, a, i| select_index(&a, &i));
    r.binary("select", A, N, |_, a, i| select_index(&a, &i));
    r.binary("select", A, TypeMask::BOOL, |_, a, b| {
        let at = usize::from(b.as_bool().unwrap_or(false));
        Ok(array(&a)?.borrow().get(at).cloned().unwrap_or_default())
    });
    r.binary("select", A, A, |_, a, range| {
        let list = array(&a)?.borrow();
        let bounds = slice_bounds(&range, list.len())?;
        Ok(Value::array(bounds.map_or_else(Vec::new, |(from, to)| list[from..to].to_vec())))
    });

    r.binary("set", A, A, |_, a, spec| {
        let target = array(&a)?;
        if let Some(value) = spec.as_array().and_then(|s| s.borrow().get(1).cloned()) {
            check_cycle(target, &value)?;
        }
        set(target, &spec)?;
        Ok(Value::Nil)
    });
    r.binary("resize", A, N, |_, a, n| {
        let len = check_len(usize::try_from(index(&n)?).map_err(|_| Error::new("resize: negative size"))?)?;
        array(&a)?.borrow_mut().resize(len, Value::Nil);
        Ok(Value::Nil)
    });
    r.binary("pushBack", A, any(), |_, a, v| {
        let target = array(&a)?;
        check_cycle(target, &v)?;
        let mut target = target.borrow_mut();
        check_len(target.len() + 1)?;
        target.push(v);
        Ok(((target.len() - 1) as f32).into())
    });
    r.binary("pushBackUnique", A, any(), |_, a, v| {
        let target = array(&a)?;
        check_cycle(target, &v)?;
        let mut target = target.borrow_mut();
        if contains(&target, &v) {
            return Ok((-1.0).into());
        }
        check_len(target.len() + 1)?;
        target.push(v);
        Ok(((target.len() - 1) as f32).into())
    });
    r.binary("append", A, A, |_, a, b| {
        let extra = items(&b)?;
        let target = array(&a)?;
        for value in &extra {
            check_cycle(target, value)?;
        }
        let mut target = target.borrow_mut();
        check_len(target.len() + extra.len())?;
        target.extend(extra);
        Ok(Value::Nil)
    });
    r.binary("insert", A, A, |_, a, spec| {
        let parts = items(&spec)?;
        let (Some(at), Some(values)) = (parts.first(), parts.get(1)) else {
            return Err(Error::new("insert expects [index, values]"));
        };
        let unique = parts.get(2).and_then(Value::as_bool).unwrap_or(false);
        let target = array(&a)?;
        let mut values = items(values)?;
        for value in &values {
            check_cycle(target, value)?;
        }
        let mut target = target.borrow_mut();
        if unique {
            values.retain(|v| !contains(&target, v));
        }
        let at = index(at)?;
        let at = if at < 0 { target.len() as i64 + at + 1 } else { at };
        let at = usize::try_from(at).map_err(|_| Error::new("insert: index out of range"))?.min(target.len());
        check_len(target.len() + values.len())?;
        target.splice(at..at, values);
        Ok(Value::Nil)
    });
    r.binary("deleteAt", A, N, |_, a, i| {
        let at = index(&i)?;
        let mut target = array(&a)?.borrow_mut();
        Ok(match usize::try_from(at) {
            Ok(at) if at < target.len() => target.remove(at),
            _ => Value::Nil,
        })
    });
    r.binary("deleteAt", A, A, |_, a, at| delete_many(&a, &at));
    r.binary("resize", A, A, |_, a, spec| resize_fill(&a, &spec));
    r.binary("deleteRange", A, A, |_, a, range| delete_range(&a, &range));
    r.unary("reverse", A, |_, a| {
        array(&a)?.borrow_mut().reverse();
        Ok(Value::Nil)
    });
    r.binary("sort", A, TypeMask::BOOL, |_, a, ascending| sort(&a, &ascending));

    r.binary("find", A, any(), |_, a, v| {
        let at = array(&a)?.borrow().iter().position(|x| x.equals(&v));
        Ok(at.map_or(-1.0, |i| i as f32).into())
    });
    r.binary("findAny", A, A, |_, a, b| {
        let wanted = items(&b)?;
        let at = array(&a)?.borrow().iter().position(|x| contains(&wanted, x));
        Ok(at.map_or(-1.0, |i| i as f32).into())
    });
    r.binary("in", any(), A, |_, v, a| Ok(contains(&array(&a)?.borrow(), &v).into()));
    r.binary("arrayIntersect", A, A, |_, a, b| {
        let other: HashSet<Key> = items(&b)?.iter().filter_map(Key::from_value).collect();
        let mut seen = HashSet::new();
        let list = items(&a)?;
        let kept =
            list.into_iter().filter(|v| Key::from_value(v).is_some_and(|k| other.contains(&k) && seen.insert(k)));
        Ok(Value::array(kept.collect()))
    });
    r.binary("+", A, A, |_, a, b| {
        let mut out = items(&a)?;
        out.extend(items(&b)?);
        check_len(out.len())?;
        Ok(Value::array(out))
    });
    r.binary("-", A, A, |_, a, b| {
        let remove = items(&b)?;
        // Hash what can be hashed so large differences stay linear.
        let keys: HashSet<Key> = remove.iter().filter_map(Key::from_value).collect();
        let mut out = items(&a)?;
        out.retain(|v| match Key::from_value(v) {
            Some(key) => !keys.contains(&key),
            None => !contains(&remove, v),
        });
        Ok(Value::array(out))
    });
    r.unary("+", A, |_, v| Ok(v.deep_copy()));
    r.unary("selectMax", A, |_, a| extreme(&a, f32::max));
    r.unary("selectMin", A, |_, a| extreme(&a, f32::min));
    r.unary("flatten", A, |_, a| {
        let mut out = Vec::new();
        flatten(&array(&a)?.borrow(), &mut out, 64)?;
        Ok(Value::array(out))
    });
}

fn select_index(list: &Value, at: &Value) -> Result<Value> {
    let at = index(at)?;
    let list = array(list)?.borrow();
    match usize::try_from(at) {
        Ok(at) if at < list.len() => Ok(list[at].clone()),
        // One past the end is nil, further out is an error.
        Ok(at) if at == list.len() => Ok(Value::Nil),
        _ => Err(Error::new(format!("index {at} is out of range"))),
    }
}
