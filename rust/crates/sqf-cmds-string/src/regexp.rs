//! `regexMatch`, `regexFind` and `regexReplace`. Patterns are
//! `expression/flags`; without flags they are `gi`. The engine is linear time,
//! so a script cannot stall it with a backtracking pattern, and backreferences
//! are not supported.

use regex::{Captures, Regex, RegexBuilder};
use sqf_vm::args::{index, items, string};
use sqf_vm::{Error, Registry, Result, TypeMask, Value};

struct Pattern {
    regex: Regex,
    global: bool,
}

fn build(expression: &str, ignore_case: bool) -> Result<Regex> {
    RegexBuilder::new(expression)
        .case_insensitive(ignore_case)
        .multi_line(true)
        .size_limit(1 << 20)
        .build()
        .map_err(|e| Error::new(format!("invalid regular expression: {e}")))
}

fn split_flags(pattern: &str) -> (&str, bool, bool) {
    match pattern.rsplit_once('/') {
        Some((expression, flags)) if flags.chars().all(|c| c.is_ascii_lowercase()) => {
            (expression, flags.contains('g'), flags.contains('i'))
        }
        _ => (pattern, true, true),
    }
}

fn compile(pattern: &str) -> Result<Pattern> {
    let (expression, global, ignore_case) = split_flags(pattern);
    Ok(Pattern { regex: build(expression, ignore_case)?, global })
}

/// Case conversion switched on by `\L` and `\U`.
#[derive(Clone, Copy)]
enum Case {
    Keep,
    Lower,
    Upper,
}

fn push(out: &mut String, text: &str, case: Case) {
    match case {
        Case::Keep => out.push_str(text),
        Case::Lower => out.push_str(&text.to_lowercase()),
        Case::Upper => out.push_str(&text.to_uppercase()),
    }
}

/// Perl replacement format: `$&`, `` $` ``, `$'`, `$1`, `$+{name}`, `\L`, `\U`, `\E`.
fn expand(template: &str, captures: &Captures, text: &str, out: &mut String) {
    let whole = captures.get(0).expect("a match has group 0");
    let group = |n: usize| captures.get(n).map_or("", |g| g.as_str());
    let mut case = Case::Keep;
    let mut rest = template;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        let next = rest.chars().next();
        match (c, next) {
            ('\\', Some(n @ ('L' | 'U' | 'E'))) => {
                case = match n {
                    'L' => Case::Lower,
                    'U' => Case::Upper,
                    _ => Case::Keep,
                };
                rest = &rest[1..];
            }
            ('$', Some(n @ ('&' | '`' | '\''))) => {
                let part = match n {
                    '&' => whole.as_str(),
                    '`' => &text[..whole.start()],
                    _ => &text[whole.end()..],
                };
                push(out, part, case);
                rest = &rest[1..];
            }
            ('$', Some('+')) if rest.starts_with("+{") && rest.contains('}') => {
                let (name, after) = rest[2..].split_once('}').expect("checked above");
                push(out, captures.name(name).map_or("", |g| g.as_str()), case);
                rest = after;
            }
            ('$', Some(d)) if d.is_ascii_digit() => {
                let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
                push(out, group(rest[..digits].parse().unwrap_or(usize::MAX)), case);
                rest = &rest[digits..];
            }
            _ => push(out, c.encode_utf8(&mut [0; 4]), case),
        }
    }
}

/// Longest result a replacement may build.
const MAX_LEN: usize = 16 * 1024 * 1024;

fn replace(text: &str, pattern: &Pattern, template: &str) -> Result<String> {
    let mut out = String::new();
    let mut copied = 0;
    let limit = if pattern.global { usize::MAX } else { 1 };
    for captures in pattern.regex.captures_iter(text).take(limit) {
        let whole = captures.get(0).expect("a match has group 0");
        out.push_str(&text[copied..whole.start()]);
        expand(template, &captures, text, &mut out);
        copied = whole.end();
        if out.len() > MAX_LEN {
            return Err(Error::new("string size limit reached"));
        }
    }
    out.push_str(&text[copied..]);
    Ok(out)
}

fn find(text: &str, query: &Value) -> Result<Value> {
    let parts = items(query)?;
    let pattern = compile(string(parts.first().ok_or_else(|| Error::new("regexFind: missing pattern"))?)?)?;
    let from = parts.get(1).map(index).transpose()?.unwrap_or(0);
    let start = usize::try_from(from).ok().and_then(|n| text.char_indices().map(|(i, _)| i).chain([text.len()]).nth(n));
    let Some(start) = start else { return Ok(Value::array(Vec::new())) };
    let limit = if pattern.global { usize::MAX } else { 1 };
    let matches = pattern.regex.captures_iter(&text[start..]).take(limit).map(|captures| {
        let groups = captures.iter().map(|group| match group {
            Some(g) => {
                let position = text[..start + g.start()].chars().count() as f32;
                Value::array(vec![g.as_str().into(), position.into()])
            }
            None => Value::array(vec!["".into(), (-1.0).into()]),
        });
        Value::array(groups.collect())
    });
    Ok(Value::array(matches.collect()))
}

pub(crate) fn register(r: &mut Registry) {
    let (s, a) = (TypeMask::STRING, TypeMask::ARRAY);
    r.binary("regexMatch", s, s, |_, text, pattern| {
        let (expression, _, ignore_case) = split_flags(string(&pattern)?);
        let whole = build(&format!(r"\A(?:{expression})\z"), ignore_case)?;
        Ok(whole.is_match(string(&text)?).into())
    });
    r.binary("regexFind", s, a, |_, text, query| find(string(&text)?, &query));
    r.binary("regexReplace", s, a, |_, text, query| {
        let parts = items(&query)?;
        let [pattern, template] = parts.as_slice() else {
            return Err(Error::new("regexReplace expects [pattern, text]"));
        };
        let pattern = compile(string(pattern)?)?;
        Ok(replace(string(&text)?, &pattern, string(template)?)?.into())
    });
}
