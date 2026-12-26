use std::cell::Cell;
use std::fmt::Write;

use crate::Value;

thread_local! {
    static DECIMALS: Cell<Option<u8>> = const { Cell::new(None) };
}

/// `toFixed n`: print numbers with `n` decimals, or the default when `None`.
pub fn set_fixed_decimals(decimals: Option<u8>) {
    DECIMALS.set(decimals);
}

/// Numbers print like C's `%g`: six significant digits.
pub fn format_number(n: f32) -> String {
    if let Some(decimals) = DECIMALS.get() {
        return format!("{:.*}", usize::from(decimals), f64::from(n));
    }
    if n.is_nan() {
        return "-nan".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if n == 0.0 {
        return if n.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    let scientific = format!("{:.5e}", f64::from(n));
    let (mantissa, exponent) = scientific.split_once('e').expect("exponent format");
    let exponent: i32 = exponent.parse().expect("exponent");
    let trim = |s: String| {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            s
        }
    };
    if (-4..6).contains(&exponent) {
        trim(format!("{:.*}", (5 - exponent) as usize, f64::from(n)))
    } else {
        let sign = if exponent < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", trim(mantissa.to_string()), exponent.abs())
    }
}

/// Arrays can contain themselves, so printing stops at this depth.
const MAX_DEPTH: u32 = 32;

/// An array that holds the same array twice, many levels down, would otherwise
/// print without end.
const MAX_PRINTED: usize = 16 * 1024 * 1024;

fn write_value(out: &mut String, value: &Value, depth: u32) {
    if out.len() >= MAX_PRINTED {
        return;
    }
    match value {
        Value::Nil => out.push_str("any"),
        Value::Number(n) => out.push_str(&format_number(*n)),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::String(s) => {
            out.push('"');
            for c in s.chars() {
                out.push(c);
                if c == '"' {
                    out.push('"');
                }
            }
            out.push('"');
        }
        Value::Array(a) => {
            if depth >= MAX_DEPTH {
                out.push_str("[...]");
                return;
            }
            out.push('[');
            for (i, v) in a.borrow().iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_value(out, v, depth + 1);
            }
            out.push(']');
        }
        Value::HashMap(m) => {
            if depth >= MAX_DEPTH {
                out.push_str("[...]");
                return;
            }
            out.push('[');
            for (i, (k, v)) in m.borrow().iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push('[');
                write_value(out, &k.to_value(), depth + 1);
                out.push(',');
                write_value(out, v, depth + 1);
                out.push(']');
            }
            out.push(']');
        }
        Value::Code(c) => {
            let _ = write!(out, "{{{}}}", c.source);
        }
        Value::Object(o) => out.push_str(&o.format()),
    }
}

/// `Display` is what `str` returns: strings keep their quotes.
impl std::fmt::Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut out = String::new();
        write_value(&mut out, self, 0);
        f.write_str(&out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_print_like_printf_g() {
        for (n, text) in [
            (0.0, "0"),
            (1.0, "1"),
            (0.5, "0.5"),
            (-125.0, "-125"),
            (1_000_000.0, "1e+06"),
            (123456.0, "123456"),
            (0.00001, "1e-05"),
            (1.0 / 3.0, "0.333333"),
        ] {
            assert_eq!(format_number(n), text);
        }
    }

    #[test]
    fn shared_arrays_cannot_print_without_end() {
        let mut value = Value::from("x".repeat(1024));
        for _ in 0..24 {
            value = Value::from(vec![value.clone(), value]);
        }
        assert!(value.to_string().len() < MAX_PRINTED + 4096);
    }

    #[test]
    fn strings_double_their_quotes() {
        assert_eq!(Value::from("a\"b").to_string(), "\"a\"\"b\"");
    }
}
