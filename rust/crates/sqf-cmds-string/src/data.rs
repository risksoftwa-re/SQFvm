//! Data in text form: JSON, `parseSimpleArray` and `hashValue`.

use sqf_vm::args::string;
use sqf_vm::{Error, Instr, Key, Map, Registry, Result, TypeMask, Value, Vm};

const MAX_DEPTH: u32 = 64;
const MAX_LEN: usize = 16 * 1024 * 1024;

fn quote(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write(value: &Value, out: &mut String, depth: u32) -> Result<()> {
    if depth > MAX_DEPTH || out.len() > MAX_LEN {
        return Err(Error::new("toJSON: the value is too large or too deep"));
    }
    match value {
        Value::Nil => out.push_str("null"),
        Value::Number(n) if !n.is_finite() => out.push_str("null"),
        Value::Number(_) | Value::Bool(_) => out.push_str(&value.to_string()),
        Value::String(s) => quote(s, out),
        Value::Array(a) => {
            out.push('[');
            for (i, item) in a.borrow().iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write(item, out, depth + 1)?;
            }
            out.push(']');
        }
        Value::HashMap(m) => {
            out.push('{');
            for (i, (k, v)) in m.borrow().iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                match k {
                    Key::String(s) => quote(s, out),
                    other => quote(&other.to_value().to_string(), out),
                }
                out.push(':');
                write(v, out, depth + 1)?;
            }
            out.push('}');
        }
        other => quote(&other.to_string(), out),
    }
    Ok(())
}

struct Json<'a> {
    rest: &'a str,
    depth: u32,
}

fn invalid() -> Error {
    Error::new("fromJSON: invalid JSON")
}

impl Json<'_> {
    fn eat(&mut self, token: &str) -> bool {
        self.rest = self.rest.trim_start();
        match self.rest.strip_prefix(token) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    fn take(&mut self) -> Result<char> {
        let c = self.rest.chars().next().ok_or_else(invalid)?;
        self.rest = &self.rest[c.len_utf8()..];
        Ok(c)
    }

    fn hex(&mut self) -> Result<u32> {
        let digits = self.rest.get(..4).ok_or_else(invalid)?;
        self.rest = &self.rest[4..];
        u32::from_str_radix(digits, 16).map_err(|_| invalid())
    }

    /// The rest of a string after its opening quote.
    fn string(&mut self) -> Result<String> {
        let mut out = String::new();
        loop {
            match self.take()? {
                '"' => return Ok(out),
                '\\' => out.push(match self.take()? {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    'b' => '\u{8}',
                    'f' => '\u{c}',
                    'u' => {
                        let mut code = self.hex()?;
                        if (0xd800..0xdc00).contains(&code) && self.rest.starts_with("\\u") {
                            self.rest = &self.rest[2..];
                            code = 0x10000 + ((code - 0xd800) << 10) + (self.hex()?.wrapping_sub(0xdc00) & 0x3ff);
                        }
                        char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER)
                    }
                    c @ ('"' | '\\' | '/') => c,
                    _ => return Err(invalid()),
                }),
                c => out.push(c),
            }
        }
    }

    fn value(&mut self) -> Result<Value> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(invalid());
        }
        let value = if self.eat("null") {
            Value::Nil
        } else if self.eat("true") {
            true.into()
        } else if self.eat("false") {
            false.into()
        } else if self.eat("\"") {
            self.string()?.into()
        } else if self.eat("[") {
            let mut items = Vec::new();
            if !self.eat("]") {
                loop {
                    items.push(self.value()?);
                    if self.eat("]") {
                        break;
                    }
                    if !self.eat(",") {
                        return Err(invalid());
                    }
                }
            }
            Value::array(items)
        } else if self.eat("{") {
            let mut map = Map::default();
            if !self.eat("}") {
                loop {
                    if !self.eat("\"") {
                        return Err(invalid());
                    }
                    let key = Key::String(self.string()?.into());
                    if !self.eat(":") {
                        return Err(invalid());
                    }
                    map.insert(key, self.value()?);
                    if self.eat("}") {
                        break;
                    }
                    if !self.eat(",") {
                        return Err(invalid());
                    }
                }
            }
            Value::hashmap(map)
        } else {
            let end = self.rest.find(|c: char| !(c.is_ascii_digit() || "+-.eE".contains(c))).unwrap_or(self.rest.len());
            let number = self.rest[..end].parse::<f32>().map_err(|_| invalid())?;
            self.rest = &self.rest[end..];
            number.into()
        };
        self.depth -= 1;
        Ok(value)
    }
}

fn from_json(source: &str) -> Result<Value> {
    let mut parser = Json { rest: source, depth: 0 };
    let value = parser.value()?;
    if parser.rest.trim().is_empty() {
        Ok(value)
    } else {
        Err(invalid())
    }
}

/// Reads an array literal. It is compiled, but only literals are accepted and
/// nothing is run.
fn simple_array(vm: &mut Vm, source: &str) -> Result<Value> {
    let bad = || Error::new("parseSimpleArray: only literal values are allowed");
    let code = vm.compile(source)?;
    let mut stack = Vec::new();
    for instruction in &code.instructions {
        match instruction {
            Instr::Push(v @ (Value::Number(_) | Value::String(_))) => stack.push(v.clone()),
            Instr::Nular(id) => match vm.registry.name(*id).to_ascii_lowercase().as_str() {
                "true" => stack.push(true.into()),
                "false" => stack.push(false.into()),
                _ => return Err(bad()),
            },
            Instr::Unary(id) if vm.registry.name(*id) == "-" => match stack.pop() {
                Some(Value::Number(n)) => stack.push((-n).into()),
                _ => return Err(bad()),
            },
            Instr::MakeArray(count) => {
                let from = stack.len().checked_sub(*count as usize).ok_or_else(bad)?;
                let items = stack.split_off(from);
                stack.push(Value::array(items));
            }
            _ => return Err(bad()),
        }
    }
    match stack.pop() {
        Some(array @ Value::Array(_)) if stack.is_empty() => Ok(array),
        _ => Err(bad()),
    }
}

/// FNV-1a over the printed value, in Base64.
fn hash(value: &Value) -> String {
    let hash = value
        .to_string()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in hash.to_be_bytes().chunks(3) {
        let bits = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { char::from(ALPHABET[(bits >> (18 - 6 * i)) as usize & 63]) } else { '=' });
        }
    }
    out
}

pub(crate) fn register(r: &mut Registry) {
    let any = TypeMask::ANY | TypeMask::NOTHING;
    r.unary("toJSON", any, |_, v| {
        let mut out = String::new();
        write(&v, &mut out, 0)?;
        Ok(out.into())
    });
    r.unary("fromJSON", TypeMask::STRING, |_, s| from_json(string(&s)?));
    r.unary("parseSimpleArray", TypeMask::STRING, |vm, s| simple_array(vm, string(&s)?));
    r.unary("hashValue", TypeMask::ANY, |_, v| Ok(hash(&v).into()));
}
