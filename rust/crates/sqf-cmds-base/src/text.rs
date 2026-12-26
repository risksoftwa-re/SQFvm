//! Structured text and sides: values that only carry data.

use std::any::Any;

use sqf_vm::args::{items, string};
use sqf_vm::{Extension, Registry, Result, Type, TypeMask, Value};

#[derive(Debug)]
struct Text(String);

impl Extension for Text {
    fn value_type(&self) -> Type {
        Type::Text
    }
    fn format(&self) -> String {
        self.0.clone()
    }
    fn equals(&self, other: &dyn Extension) -> bool {
        other.as_any().downcast_ref::<Text>().is_some_and(|o| o.0 == self.0)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Side(&'static str);

impl Extension for Side {
    fn value_type(&self) -> Type {
        Type::Side
    }
    fn format(&self) -> String {
        self.0.into()
    }
    fn equals(&self, other: &dyn Extension) -> bool {
        other.as_any().downcast_ref::<Side>().is_some_and(|o| o == self)
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
}

/// Longest text a script may build.
const MAX_LEN: usize = 16 * 1024 * 1024;

fn plain(v: &Value) -> String {
    match v {
        Value::String(s) => s.to_string(),
        other => other.to_string(),
    }
}

fn text(content: String) -> Result<Value> {
    if content.len() > MAX_LEN {
        Err(sqf_vm::Error::new("text size limit reached"))
    } else {
        Ok(Value::object(Text(content)))
    }
}

/// As `format`, giving structured text.
fn format_text(spec: &Value) -> Result<Value> {
    let list = items(spec)?;
    let mut out = String::new();
    let mut rest = list.first().and_then(Value::as_str).unwrap_or_default();
    while let Some((before, after)) = rest.split_once('%') {
        out.push_str(before);
        let digits = after.len() - after.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if let Some(value) = after[..digits].parse::<usize>().ok().and_then(|n| list.get(n)) {
            out.push_str(&plain(value));
        }
        let skip = if digits == 0 { after.chars().next().map_or(0, char::len_utf8) } else { digits };
        rest = &after[skip..];
        if out.len() > MAX_LEN {
            break;
        }
    }
    out.push_str(rest);
    text(out)
}

pub(crate) fn register(r: &mut Registry) {
    for name in ["text", "parseText"] {
        r.unary(name, TypeMask::STRING, |_, s| text(string(&s)?.to_string()));
    }
    r.nular("lineBreak", |_| text("\r\n".into()));
    r.unary("composeText", TypeMask::ARRAY, |_, a| text(items(&a)?.iter().map(plain).collect()));
    r.unary("formatText", TypeMask::ARRAY, |_, a| format_text(&a));

    r.nular("west", |_| Ok(Value::object(Side("WEST"))));
    r.nular("blufor", |_| Ok(Value::object(Side("WEST"))));
    r.nular("east", |_| Ok(Value::object(Side("EAST"))));
    r.nular("opfor", |_| Ok(Value::object(Side("EAST"))));
    r.nular("resistance", |_| Ok(Value::object(Side("GUER"))));
    r.nular("independent", |_| Ok(Value::object(Side("GUER"))));
    r.nular("civilian", |_| Ok(Value::object(Side("CIV"))));
    r.nular("sideUnknown", |_| Ok(Value::object(Side("UNKNOWN"))));
}
