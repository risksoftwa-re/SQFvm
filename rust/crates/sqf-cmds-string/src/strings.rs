use sqf_vm::args::{array, index, items, string};
use sqf_vm::{Error, Registry, Result, TypeMask, Value};

const S: TypeMask = TypeMask::STRING;
const A: TypeMask = TypeMask::ARRAY;

/// Longest string a script may build.
const MAX_LEN: usize = 16 * 1024 * 1024;

const WHITESPACE: [char; 4] = [' ', '\t', '\r', '\n'];

fn check(text: String) -> Result<Value> {
    if text.len() > MAX_LEN {
        Err(Error::new("string size limit reached"))
    } else {
        Ok(text.into())
    }
}

/// As `format` shows a value: strings without quotes.
fn plain(v: &Value) -> String {
    match v {
        Value::String(s) => s.to_string(),
        other => other.to_string(),
    }
}

/// Replaces `%1`, `%2`, ... with the following elements. `%%` and a lone `%`
/// disappear.
pub fn format(spec: &Value) -> Result<String> {
    let list = array(spec)?.borrow();
    let Some(Value::String(template)) = list.first() else { return Ok(String::new()) };
    let mut out = String::new();
    let mut rest: &str = template;
    while let Some((before, after)) = rest.split_once('%') {
        out.push_str(before);
        let digits = after.len() - after.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        if digits == 0 {
            // The character after the `%` is dropped with it.
            let skip = after.chars().next().map_or(0, char::len_utf8);
            rest = &after[skip..];
            continue;
        }
        if let Some(value) = after[..digits].parse::<usize>().ok().and_then(|n| list.get(n)) {
            out.push_str(&plain(value));
        }
        rest = &after[digits..];
        if out.len() > MAX_LEN {
            return Err(Error::new("string size limit reached"));
        }
    }
    out.push_str(rest);
    Ok(out)
}

fn select(text: &str, range: &Value) -> Result<Value> {
    let parts = items(range)?;
    let start = index(parts.first().ok_or_else(|| Error::new("select: empty range"))?)?;
    let count = parts.get(1).map(index).transpose()?;
    let Ok(start) = usize::try_from(start) else { return Ok("".into()) };
    let count = count.map_or(usize::MAX, |c| usize::try_from(c).unwrap_or(0));
    Ok(text.chars().skip(start).take(count).collect::<String>().into())
}

/// Character position of `needle` at or after character `from`, or -1.
fn find(text: &str, needle: &str, from: i64) -> Value {
    let from = usize::try_from(from).unwrap_or(0);
    let start = text.char_indices().nth(from).map_or(text.len(), |(i, _)| i);
    let found = text[start..].find(needle).map(|at| text[..start + at].chars().count() as f32);
    found.filter(|_| !needle.is_empty()).unwrap_or(-1.0).into()
}

fn trim(text: &str, spec: &Value) -> Result<Value> {
    let parts = items(spec)?;
    let set: Vec<char> =
        string(parts.first().ok_or_else(|| Error::new("trim: missing characters"))?)?.chars().collect();
    let mode = parts.get(1).map(index).transpose()?.unwrap_or(0);
    let matches = |c: char| set.contains(&c);
    Ok(match mode {
        1 => text.trim_start_matches(matches),
        2 => text.trim_end_matches(matches),
        _ => text.trim_matches(matches),
    }
    .into())
}

fn insert(text: &str, spec: &Value) -> Result<Value> {
    let parts = items(spec)?;
    let [at, extra] = parts.as_slice() else { return Err(Error::new("insert expects [index, text]")) };
    let length = text.chars().count() as i64;
    let at = index(at)?;
    let at = if at < 0 { length + at + 1 } else { at }.clamp(0, length) as usize;
    let byte = text.char_indices().nth(at).map_or(text.len(), |(i, _)| i);
    check([&text[..byte], string(extra)?, &text[byte..]].concat())
}

/// Latin-1 case mapping, as the `ANSI` commands do.
fn latin1_upper(c: char) -> char {
    match c {
        'a'..='z' | '\u{e0}'..='\u{f6}' | '\u{f8}'..='\u{fe}' => char::from(c as u8 - 32),
        other => other,
    }
}

fn latin1_lower(c: char) -> char {
    match c {
        'A'..='Z' | '\u{c0}'..='\u{d6}' | '\u{d8}'..='\u{de}' => char::from(c as u8 + 32),
        other => other,
    }
}

fn split(text: &str, separators: &str) -> Value {
    let parts: Vec<Value> = if separators.is_empty() {
        text.chars().map(|c| c.to_string().into()).collect()
    } else {
        text.split(|c| separators.contains(c)).filter(|p| !p.is_empty()).map(Value::from).collect()
    };
    Value::array(parts)
}

fn join(list: &Value, separator: &str) -> Result<Value> {
    let mut out = String::new();
    for (i, value) in array(list)?.borrow().iter().enumerate() {
        if i > 0 {
            out.push_str(separator);
        }
        out.push_str(&plain(value));
        if out.len() > MAX_LEN {
            return Err(Error::new("string size limit reached"));
        }
    }
    Ok(out.into())
}

pub(crate) fn register(r: &mut Registry) {
    r.binary("+", S, S, |_, a, b| check([string(&a)?, string(&b)?].concat()));
    r.unary("count", S, |_, s| Ok((string(&s)?.chars().count() as f32).into()));
    r.unary("format", A, |_, spec| Ok(format(&spec)?.into()));
    r.unary("toLower", S, |_, s| Ok(string(&s)?.to_ascii_lowercase().into()));
    r.unary("toUpper", S, |_, s| Ok(string(&s)?.to_ascii_uppercase().into()));
    r.unary("toLowerANSI", S, |_, s| Ok(string(&s)?.chars().map(latin1_lower).collect::<String>().into()));
    r.unary("toUpperANSI", S, |_, s| Ok(string(&s)?.chars().map(latin1_upper).collect::<String>().into()));
    r.unary("toArray", S, |_, s| {
        Ok(Value::array(string(&s)?.chars().map(|c| Value::Number(u32::from(c) as f32)).collect()))
    });
    r.unary("toString", TypeMask::CODE, |_, c| {
        Ok(c.as_code().map(|c| c.source.trim().to_string()).unwrap_or_default().into())
    });
    r.binary("insert", S, A, |_, s, spec| insert(string(&s)?, &spec));
    r.unary("toString", A, |_, a| {
        let chars = items(&a)?
            .iter()
            .map(|v| {
                let code = index(v)?;
                u32::try_from(code).ok().and_then(char::from_u32).ok_or_else(|| Error::new("toString: bad character"))
            })
            .collect::<Result<String>>()?;
        check(chars)
    });
    r.unary("trim", S, |_, s| Ok(string(&s)?.trim_matches(WHITESPACE).into()));
    r.binary("trim", S, A, |_, s, spec| trim(string(&s)?, &spec));
    r.binary("select", S, A, |_, s, range| select(string(&s)?, &range));
    r.binary("find", S, S, |_, s, needle| Ok(find(string(&s)?, string(&needle)?, 0)));
    r.binary("find", S, A, |_, s, query| {
        let parts = items(&query)?;
        let needle = string(parts.first().ok_or_else(|| Error::new("find: missing text"))?)?;
        let from = parts.get(1).map(index).transpose()?.unwrap_or(0);
        Ok(find(string(&s)?, needle, from))
    });
    r.binary("in", S, S, |_, needle, text| Ok(string(&text)?.contains(string(&needle)?).into()));
    r.binary("splitString", S, S, |_, s, separators| Ok(split(string(&s)?, string(&separators)?)));
    r.binary("joinString", A, S, |_, a, separator| join(&a, string(&separator)?));
    r.unary("reverse", S, |_, s| Ok(string(&s)?.chars().rev().collect::<String>().into()));
    r.unary("parseNumber", S, |_, s| {
        let text = string(&s)?.trim_start();
        // The longest leading part that is a number, as C's `strtod` reads it.
        let end = text.find(|c: char| !(c.is_ascii_digit() || "+-.eE".contains(c))).unwrap_or(text.len());
        let parsed = (1..=end).rev().find_map(|n| text[..n].parse::<f32>().ok());
        Ok(parsed.unwrap_or(0.0).into())
    });
    r.unary("parseNumber", TypeMask::BOOL, |_, b| Ok(f32::from(u8::from(b.as_bool() == Some(true))).into()));
    r.unary("comment", S, |_, _| Ok(Value::Nil));
}
