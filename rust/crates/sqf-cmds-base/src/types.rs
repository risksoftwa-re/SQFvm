//! `typeName`, `str`, equality and the `isEqualType` family.

use sqf_vm::args::items;
use sqf_vm::{set_fixed_decimals, Error, Registry, Result, Type, TypeMask, Value};

fn same_type(a: &Value, b: &Value) -> bool {
    !a.is_nil() && !b.is_nil() && a.value_type() == b.value_type()
}

/// `isEqualTypeArray`: element by element, `nil` in the template accepts anything.
fn same_shape(a: &Value, b: &Value, depth: u32) -> Result<bool> {
    let (a, b) = (items(a)?, items(b)?);
    Ok(a.len() == b.len()
        && a.iter().zip(&b).all(|(x, y)| {
            x.value_type() == y.value_type()
                && (depth == 0 || x.value_type() != Type::Array || same_shape(x, y, depth - 1).unwrap_or(false))
        }))
}

/// `isEqualTypeParams`: at least as many elements as the template, each of the
/// matching type.
fn matches_params(value: &Value, template: &Value, depth: u32) -> bool {
    let (Ok(value), Ok(template)) = (items(value), items(template)) else { return false };
    value.len() >= template.len()
        && value.iter().zip(&template).all(|(v, t)| match t {
            Value::Nil => true,
            Value::Array(inner) if !inner.borrow().is_empty() => depth > 0 && matches_params(v, t, depth - 1),
            _ => v.value_type() == t.value_type(),
        })
}

pub(crate) fn register(r: &mut Registry) {
    let any = TypeMask::ANY | TypeMask::NOTHING;
    r.unary("typeName", any, |_, v| Ok(if v.is_nil() { Value::Nil } else { v.value_type().name().into() }));
    r.unary("str", any, |_, v| Ok(v.to_string().into()));
    r.binary("isEqualTo", any, any, |_, a, b| Ok(a.equals(&b).into()));
    r.binary("isNotEqualTo", any, any, |_, a, b| Ok((!a.equals(&b)).into()));
    r.binary("isEqualRef", any, any, |_, a, b| {
        Ok(match (&a, &b) {
            (Value::Array(x), Value::Array(y)) => std::rc::Rc::ptr_eq(x, y),
            (Value::HashMap(x), Value::HashMap(y)) => std::rc::Rc::ptr_eq(x, y),
            _ => a.equals(&b),
        }
        .into())
    });
    r.binary("isNotEqualRef", any, any, |_, a, b| {
        Ok(match (&a, &b) {
            (Value::Array(x), Value::Array(y)) => !std::rc::Rc::ptr_eq(x, y),
            (Value::HashMap(x), Value::HashMap(y)) => !std::rc::Rc::ptr_eq(x, y),
            _ => !a.equals(&b),
        }
        .into())
    });

    r.binary("isEqualType", any, any, |_, a, b| Ok(same_type(&a, &b).into()));
    r.binary("isEqualTypeAll", TypeMask::ARRAY, any, |_, a, b| {
        let a = items(&a)?;
        Ok((!a.is_empty() && a.iter().all(|x| same_type(x, &b))).into())
    });
    r.binary("isEqualTypeAny", any, TypeMask::ARRAY, |_, a, b| Ok(items(&b)?.iter().any(|x| same_type(&a, x)).into()));
    r.binary("isEqualTypeArray", TypeMask::ARRAY, TypeMask::ARRAY, |_, a, b| Ok(same_shape(&a, &b, 16)?.into()));
    r.binary("isEqualTypeParams", any, TypeMask::ARRAY, |_, a, b| Ok(matches_params(&a, &b, 16).into()));

    r.unary("toFixed", TypeMask::NUMBER, |_, v| {
        let decimals = v.as_number().ok_or_else(|| Error::new("toFixed expects a number"))?;
        set_fixed_decimals((decimals >= 0.0).then_some(decimals.min(20.0) as u8));
        Ok(Value::Nil)
    });
    r.binary("toFixed", TypeMask::NUMBER, TypeMask::NUMBER, |_, v, decimals| {
        let decimals = decimals.as_number().unwrap_or(0.0).clamp(0.0, 20.0) as usize;
        Ok(format!("{:.*}", decimals, v.as_number().unwrap_or(0.0)).into())
    });
}
