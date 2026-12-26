//! Macro definition and expansion.

use crate::{Error, State, MAX_OUTPUT};

const MAX_EXPANSION_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Macro {
    /// `None` for object-like macros.
    params: Option<Vec<String>>,
    variadic: bool,
    body: String,
}

pub(crate) fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn word_len(text: &str) -> usize {
    text.find(|c| !is_word(c)).unwrap_or(text.len())
}

/// Length of the string literal starting `text`, closing quote included.
fn string_len(text: &str) -> usize {
    let quote = text.as_bytes()[0];
    text.bytes().skip(1).position(|b| b == quote).map_or(text.len(), |p| p + 2)
}

impl Macro {
    /// Parses what follows `#define`.
    pub fn parse(definition: &str) -> Option<(String, Macro)> {
        let end = word_len(definition);
        let (name, rest) = definition.split_at(end);
        if name.is_empty() {
            return None;
        }
        let mut variadic = false;
        let (params, body) = match rest.strip_prefix('(') {
            Some(rest) => {
                let (list, body) = rest.split_once(')')?;
                let mut params: Vec<String> =
                    list.split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
                if let Some(last) = params.last_mut() {
                    if let Some(named) = last.strip_suffix("...") {
                        variadic = true;
                        *last = if named.trim().is_empty() { "__VA_ARGS__".into() } else { named.trim().into() };
                    }
                }
                (Some(params), body)
            }
            None => (None, rest),
        };
        Some((name.to_string(), Macro { params, variadic, body: body.trim().to_string() }))
    }
}

/// Splits the arguments after `(`. Returns them and the length consumed,
/// including the closing parenthesis.
fn arguments(text: &str) -> Option<(Vec<&str>, usize)> {
    let mut depth = 0u32;
    let mut start = 0;
    let mut at = 0;
    let mut args = Vec::new();
    let bytes = text.as_bytes();
    while at < bytes.len() {
        match bytes[at] {
            b'"' | b'\'' => {
                at += string_len(&text[at..]);
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' if depth == 0 => {
                args.push(&text[start..at]);
                return Some((args, at + 1));
            }
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                args.push(&text[start..at]);
                start = at + 1;
            }
            _ => {}
        }
        at += 1;
    }
    None
}

impl State<'_> {
    pub(crate) fn expand_text(&mut self, text: &str, line: u32) -> Result<String, Error> {
        let mut active = Vec::new();
        self.expand(text, line, &mut active, &mut 0)
    }

    /// As [`Self::expand_text`], but leaves the operand of `defined` alone and
    /// replaces it by 1 or 0.
    pub(crate) fn expand_condition(&mut self, text: &str, line: u32) -> Result<String, Error> {
        let mut out = String::new();
        let mut rest = text;
        while let Some(at) = rest.find("defined") {
            let before = &rest[..at];
            let after = &rest[at + "defined".len()..];
            let boundary = !before.ends_with(is_word) && !after.starts_with(is_word);
            let trimmed = after.trim_start();
            let (paren, operand) = match trimmed.strip_prefix('(') {
                Some(inner) => (true, inner.trim_start()),
                None => (false, trimmed),
            };
            let end = word_len(operand);
            let mut tail = &operand[end..];
            if paren {
                tail = match tail.trim_start().strip_prefix(')') {
                    Some(tail) => tail,
                    None => return Ok("invalid(".into()),
                };
            }
            if !boundary || end == 0 {
                out.push_str(&rest[..at + "defined".len()]);
                rest = after;
                continue;
            }
            out.push_str(&self.expand_text(before, line)?);
            out.push(if self.macros.contains_key(&operand[..end]) { '1' } else { '0' });
            // `defined(X)text` is not an expression.
            if tail.starts_with(is_word) {
                out.push('(');
            }
            rest = tail;
        }
        out.push_str(&self.expand_text(rest, line)?);
        Ok(out)
    }

    /// Expands every macro in `text`. `active` holds the macros being expanded,
    /// which are not expanded again. `produced` bounds the total work.
    fn expand(
        &mut self,
        text: &str,
        line: u32,
        active: &mut Vec<String>,
        produced: &mut usize,
    ) -> Result<String, Error> {
        let mut out = String::with_capacity(text.len());
        let mut pending = std::borrow::Cow::Borrowed(text);
        let mut at = 0;
        let mut lines = 0;
        while at < pending.len() {
            let rest = &pending[at..];
            let first = rest.as_bytes()[0];
            if first == b'"' || first == b'\'' {
                let len = string_len(rest);
                lines += rest[..len].matches('\n').count() as u32;
                out.push_str(&rest[..len]);
                at += len;
                continue;
            }
            let len = word_len(rest);
            if len == 0 {
                let c = rest.chars().next().expect("not empty");
                lines += u32::from(c == '\n');
                out.push(c);
                at += c.len_utf8();
                continue;
            }
            let word = rest[..len].to_string();
            at += len;
            if let Some((value, used)) = self.builtin(&word, &pending[at..], line + lines, active, produced)? {
                out.push_str(&value);
                at += used;
                continue;
            }
            if active.contains(&word) {
                out.push_str(&word);
                continue;
            }
            let Some(definition) = self.macros.get(&word).cloned() else {
                out.push_str(&word);
                continue;
            };
            let expanded = match &definition.params {
                None => self.substitute(&definition, &[], line + lines, active, produced)?,
                Some(params) => {
                    let Some(inner) = pending[at..].strip_prefix('(') else {
                        out.push_str(&word);
                        continue;
                    };
                    let Some((mut args, used)) = arguments(inner) else {
                        return Err(self.error(line + lines, format!("unterminated call of macro {word}")));
                    };
                    if params.is_empty() && args.len() == 1 && args[0].trim().is_empty() {
                        args.clear();
                    }
                    lines += inner[..used].matches('\n').count() as u32;
                    let value = self.substitute(&definition, &args, line + lines, active, produced)?;
                    at += used + 1;
                    value
                }
            };
            active.push(word);
            let mut result = self.expand(&expanded, line + lines, active, produced)?;
            active.pop();
            // A result that names a function macro takes its arguments from the
            // text after the call.
            if pending[at..].starts_with('(') {
                let start = result.rfind(|c| !is_word(c)).map_or(0, |i| i + 1);
                let tail = &result[start..];
                if !active.iter().any(|a| a == tail) && self.macros.get(tail).is_some_and(|m| m.params.is_some()) {
                    let joined = format!("{tail}{}", &pending[at..]);
                    result.truncate(start);
                    out.push_str(&result);
                    pending = joined.into();
                    at = 0;
                    continue;
                }
            }
            *produced += result.len();
            if *produced > MAX_OUTPUT {
                return Err(self.error(line, "macro expansion limit reached"));
            }
            out.push_str(&result);
        }
        Ok(out)
    }

    /// Replaces parameters in a macro body and applies `#` and `##`.
    fn substitute(
        &mut self,
        definition: &Macro,
        args: &[&str],
        line: u32,
        active: &mut Vec<String>,
        produced: &mut usize,
    ) -> Result<String, Error> {
        if active.len() >= MAX_EXPANSION_DEPTH {
            return Err(self.error(line, "macro nesting limit reached"));
        }
        let params = definition.params.as_deref().unwrap_or_default();
        let fixed = params.len().saturating_sub(usize::from(definition.variadic));
        let variadic: Vec<&str> =
            if definition.variadic && args.len() > fixed { args[fixed..].to_vec() } else { Vec::new() };
        let value_of = |name: &str| -> Option<String> {
            let index = params.iter().position(|p| p == name)?;
            Some(if definition.variadic && index == fixed {
                variadic.join(",")
            } else {
                args.get(index).copied().unwrap_or_default().to_string()
            })
        };
        let is_variadic_name =
            |name: &str| definition.variadic && (name == "__VA_ARGS__" || params.get(fixed).is_some_and(|p| p == name));

        let mut out = String::new();
        let body = definition.body.as_str();
        let mut at = 0;
        while at < body.len() {
            let rest = &body[at..];
            let first = rest.as_bytes()[0];
            if first == b'"' || first == b'\'' {
                let len = string_len(rest);
                out.push_str(&rest[..len]);
                at += len;
                continue;
            }
            if rest.starts_with("##") {
                at += 2;
                continue;
            }
            if first == b'#' {
                let word = &rest[1..1 + word_len(&rest[1..])];
                if !word.is_empty() {
                    let value = match value_of(word) {
                        Some(value) => value,
                        None => self.expand(word, line, active, produced)?,
                    };
                    out.push('"');
                    out.push_str(&value);
                    out.push('"');
                    at += 1 + word.len();
                    continue;
                }
            }
            let len = word_len(rest);
            if len == 0 {
                let c = rest.chars().next().expect("not empty");
                out.push(c);
                at += c.len_utf8();
                continue;
            }
            let word = &rest[..len];
            at += len;
            let call = body[at..].strip_prefix('(').and_then(arguments);
            match (word, call) {
                ("__VA_OPT__" | "__VA_OPT_INV__", Some((inner, used))) if definition.variadic => {
                    let empty = variadic.iter().all(|v| v.trim().is_empty());
                    if empty == (word == "__VA_OPT_INV__") {
                        out.push_str(&inner.join(","));
                    }
                    at += used + 1;
                }
                ("__VA_SELECT__", Some((inner, used))) if definition.variadic => {
                    let index = inner.first().and_then(|i| i.trim().parse::<usize>().ok()).unwrap_or(0);
                    out.push_str(variadic.get(index).copied().unwrap_or_default());
                    at += used + 1;
                }
                ("__VA_APPLY__", Some((inner, used))) if definition.variadic => {
                    let name = inner.first().copied().unwrap_or_default().trim();
                    let calls: Vec<String> = variadic.iter().map(|v| format!("{name}({v})")).collect();
                    out.push_str(&self.expand(&calls.join(","), line, active, produced)?);
                    at += used + 1;
                }
                _ => match value_of(word) {
                    // Parameters next to `##` are pasted as written.
                    Some(value) if body[at..].starts_with("##") || body[..at - len].ends_with("##") => {
                        out.push_str(&value)
                    }
                    Some(value) if is_variadic_name(word) => {
                        out.push_str(&self.expand(&value, line, active, produced)?)
                    }
                    Some(value) => out.push_str(&self.expand(&value, line, active, produced)?),
                    None => out.push_str(word),
                },
            }
            if out.len() > MAX_OUTPUT {
                return Err(self.error(line, "macro expansion limit reached"));
            }
        }
        Ok(out)
    }

    /// Predefined names. Returns the text and how much of `after` was used.
    fn builtin(
        &mut self,
        word: &str,
        after: &str,
        line: u32,
        active: &mut Vec<String>,
        produced: &mut usize,
    ) -> Result<Option<(String, usize)>, Error> {
        if !word.starts_with("__") {
            return Ok(None);
        }
        let path = self.path();
        let file_name = path.rsplit(['/', '\\']).next().unwrap_or_default();
        let simple = |text: String| Ok(Some((text, 0)));
        match word {
            "__LINE__" => simple(line.to_string()),
            "__GAME_VER__" => simple("2.1.0".into()),
            "__GAME_VER_MAJ__" => simple("2".into()),
            "__GAME_VER_MIN__" => simple("1".into()),
            "__GAME_BUILD__" => simple("0".into()),
            "__FILE__" => simple(format!("\"{path}\"")),
            "__FILE_NAME__" => simple(format!("\"{file_name}\"")),
            "__FILE_SHORT__" => simple(format!("\"{}\"", file_name.rsplit_once('.').map_or(file_name, |p| p.0))),
            "__COUNTER__" => {
                self.counter += 1;
                simple((self.counter - 1).to_string())
            }
            "__COUNTER_RESET__" => {
                self.counter = 0;
                simple(String::new())
            }
            "__has_include" | "__EVAL" | "__EXEC" => {
                let Some(inner) = after.strip_prefix('(') else { return Ok(None) };
                let Some((args, used)) = arguments(inner) else {
                    return Err(self.error(line, format!("unterminated {word}")));
                };
                let source = args.join(",");
                let value = if word == "__has_include" {
                    let target = source.trim().trim_matches(['"', '<', '>']);
                    let from = self.path().to_string();
                    Some(u8::from(self.host.include(target, &from).is_some()).to_string())
                } else {
                    let expanded = self.expand(&source, line, active, produced)?;
                    self.host.evaluate(&expanded, word == "__EXEC")
                };
                Ok(value.map(|v| (v, used + 1)))
            }
            _ => Ok(None),
        }
    }
}
