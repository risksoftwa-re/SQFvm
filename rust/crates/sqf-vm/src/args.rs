//! Checked argument access for command handlers. Dispatch already filtered by
//! type, so these only fail for elements inside arrays.

use std::rc::Rc;

use sqf_core::{Array, Code, Error, Result, Value};

fn wrong(expected: &str, got: &Value) -> Error {
    Error::new(format!("expected {expected}, got {}", got.value_type().name()))
}

pub fn number(v: &Value) -> Result<f32> {
    v.as_number().ok_or_else(|| wrong("SCALAR", v))
}

/// A number rounded as the game rounds indexes.
pub fn index(v: &Value) -> Result<i64> {
    number(v).map(|n| n.round() as i64)
}

pub fn boolean(v: &Value) -> Result<bool> {
    v.as_bool().ok_or_else(|| wrong("BOOL", v))
}

pub fn string(v: &Value) -> Result<&str> {
    v.as_str().ok_or_else(|| wrong("STRING", v))
}

pub fn array(v: &Value) -> Result<&Array> {
    v.as_array().ok_or_else(|| wrong("ARRAY", v))
}

pub fn code(v: &Value) -> Result<Rc<Code>> {
    v.as_code().cloned().ok_or_else(|| wrong("CODE", v))
}

/// A copy of an array's items, so the array is not borrowed while used.
pub fn items(v: &Value) -> Result<Vec<Value>> {
    array(v).map(|a| a.borrow().to_vec())
}
