//! The SQF / config preprocessor. No dependencies: file access and `__EVAL`
//! come from the caller through [`Host`].
//!
//! Output keeps one line per input line, so later line numbers stay right. The
//! exception is a backslash continuation outside a directive, which joins the
//! lines as the game does.

mod condition;
mod expand;

use std::collections::HashMap;

pub use expand::Macro;

/// Limits that keep hostile input from exhausting memory or the stack.
const MAX_INCLUDE_DEPTH: usize = 64;
const MAX_OUTPUT: usize = 64 * 1024 * 1024;

pub trait Host {
    /// Resolves `#include` / `__has_include`. `from` is the including file.
    /// Returns the resolved path and its content.
    fn include(&mut self, path: &str, from: &str) -> Option<(String, String)>;

    /// Runs `__EVAL(...)` (`exec_only` false) or `__EXEC(...)`. `None` leaves
    /// the text as it is.
    fn evaluate(&mut self, _source: &str, _exec_only: bool) -> Option<String> {
        None
    }
}

/// A host without files.
pub struct NoFiles;

impl Host for NoFiles {
    fn include(&mut self, _path: &str, _from: &str) -> Option<(String, String)> {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub file: String,
    pub line: u32,
    pub message: String,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}: {}", self.file, self.line, self.message)
    }
}

impl std::error::Error for Error {}

pub fn preprocess(source: &str, path: &str, host: &mut dyn Host) -> Result<String, Error> {
    let mut state = State { macros: HashMap::new(), host, counter: 0, files: Vec::new(), out: String::new() };
    state.out.push_str(&format!("#line 0 \"{path}\"\n"));
    state.file(source, path)?;
    Ok(state.out)
}

struct State<'a> {
    macros: HashMap<String, Macro>,
    host: &'a mut dyn Host,
    counter: u32,
    files: Vec<String>,
    out: String,
}

struct Condition {
    /// The enclosing block is active.
    parent: bool,
    taken: bool,
    seen_else: bool,
}

impl Condition {
    fn active(&self) -> bool {
        self.parent && (self.taken != self.seen_else)
    }
}

/// A physical line after comment removal.
struct Line {
    text: String,
    number: u32,
}

/// Removes comments and carriage returns. Block comments keep their newlines.
fn strip_comments(source: &str) -> Result<String, ()> {
    let mut out = String::with_capacity(source.len());
    let mut chars = source.chars().filter(|c| *c != '\r').peekable();
    let mut quote = None;
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            out.push(c);
            // An unterminated string does not swallow the following lines.
            if c == q || c == '\n' {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => {
                quote = Some(c);
                out.push(c);
            }
            '/' if chars.peek() == Some(&'/') => {
                while chars.peek().is_some_and(|c| *c != '\n') {
                    chars.next();
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut star = false;
                loop {
                    let Some(c) = chars.next() else { return Err(()) };
                    if star && c == '/' {
                        break;
                    }
                    star = c == '*';
                    if c == '\n' {
                        out.push('\n');
                    }
                }
            }
            _ => out.push(c),
        }
    }
    Ok(out)
}

fn directive(line: &str) -> Option<(&str, &str)> {
    let rest = line.trim_start().strip_prefix('#')?.trim_start();
    let end = rest.find(|c: char| !c.is_ascii_alphabetic()).unwrap_or(rest.len());
    (end > 0).then(|| (&rest[..end], rest[end..].trim()))
}

impl State<'_> {
    fn path(&self) -> &str {
        self.files.last().map_or("", String::as_str)
    }

    fn error(&self, line: u32, message: impl Into<String>) -> Error {
        Error { file: self.path().to_string(), line, message: message.into() }
    }

    fn file(&mut self, source: &str, path: &str) -> Result<(), Error> {
        if self.files.len() >= MAX_INCLUDE_DEPTH {
            return Err(self.error(0, "include depth limit reached"));
        }
        if !path.is_empty() && self.files.iter().any(|f| f.eq_ignore_ascii_case(path)) {
            return Err(self.error(0, format!("recursive include of {path}")));
        }
        self.files.push(path.to_string());
        let source = source.strip_prefix('\u{feff}').unwrap_or(source);
        let clean = strip_comments(source).map_err(|()| self.error(0, "unterminated block comment"))?;

        let mut conditions: Vec<Condition> = Vec::new();
        // Consecutive text lines are expanded together, since macro calls may
        // span lines.
        let mut text = String::new();
        let mut text_line = 1;
        let mut lines =
            clean.split_inclusive('\n').enumerate().map(|(i, l)| Line { text: l.to_string(), number: i as u32 + 1 });

        while let Some(line) = lines.next() {
            let active = conditions.last().is_none_or(Condition::active);
            if directive(&line.text).is_some() {
                self.flush(&mut text, text_line)?;
                let mut logical = line.text.trim_end_matches('\n').to_string();
                let mut consumed = usize::from(line.text.ends_with('\n'));
                while logical.ends_with('\\') {
                    logical.pop();
                    let Some(next) = lines.next() else { break };
                    consumed += usize::from(next.text.ends_with('\n'));
                    logical.push('\n');
                    logical.push_str(next.text.trim_end_matches('\n'));
                }
                let (name, rest) = directive(&logical).expect("checked above");
                let included = self.directive(&name.to_ascii_lowercase(), rest, line.number, &mut conditions)?;
                if !included {
                    self.out.extend(std::iter::repeat_n('\n', consumed));
                }
            } else {
                if text.is_empty() {
                    text_line = line.number;
                }
                if !active {
                    self.flush(&mut text, text_line)?;
                    if line.text.ends_with('\n') {
                        self.out.push('\n');
                    }
                } else if let Some(joined) = line.text.strip_suffix("\\\n") {
                    text.push_str(joined);
                } else {
                    text.push_str(&line.text);
                }
            }
            if self.out.len() + text.len() > MAX_OUTPUT {
                return Err(self.error(line.number, "output size limit reached"));
            }
        }
        self.flush(&mut text, text_line)?;
        if !conditions.is_empty() {
            return Err(self.error(0, "missing #endif"));
        }
        self.files.pop();
        Ok(())
    }

    fn flush(&mut self, text: &mut String, line: u32) -> Result<(), Error> {
        if !text.is_empty() {
            let expanded = self.expand_text(text, line)?;
            self.out.push_str(&expanded);
            text.clear();
        }
        Ok(())
    }

    /// Returns true when the directive wrote its own output (an include).
    fn directive(&mut self, name: &str, rest: &str, line: u32, conditions: &mut Vec<Condition>) -> Result<bool, Error> {
        let active = conditions.last().is_none_or(Condition::active);
        match name {
            "ifdef" | "ifndef" | "if" => {
                let value = active
                    && match name {
                        "ifdef" => self.macros.contains_key(rest),
                        "ifndef" => !self.macros.contains_key(rest),
                        _ => {
                            let expanded = self.expand_condition(rest, line)?;
                            condition::evaluate(&expanded)
                        }
                    };
                conditions.push(Condition { parent: active, taken: value, seen_else: false });
            }
            "else" => match conditions.last_mut() {
                Some(c) if !c.seen_else => c.seen_else = true,
                _ => return Err(self.error(line, "unexpected #else")),
            },
            "endif" => {
                if conditions.pop().is_none() {
                    return Err(self.error(line, "unexpected #endif"));
                }
            }
            _ if !active => {}
            "define" => match Macro::parse(rest) {
                Some((macro_name, definition)) => {
                    self.macros.insert(macro_name, definition);
                }
                None => return Err(self.error(line, "invalid #define")),
            },
            "undef" => {
                self.macros.remove(rest);
            }
            "include" => {
                let target = rest
                    .strip_prefix('"')
                    .and_then(|r| r.split_once('"'))
                    .or_else(|| rest.strip_prefix('<').and_then(|r| r.split_once('>')))
                    .map(|(target, _)| target)
                    .ok_or_else(|| self.error(line, "#include needs a quoted path"))?;
                let from = self.path().to_string();
                let Some((resolved, content)) = self.host.include(target, &from) else {
                    return Err(self.error(line, format!("cannot include {target}")));
                };
                self.out.push_str(&format!("#line 1 \"{resolved}\"\n"));
                self.file(&content, &resolved)?;
                if !self.out.ends_with('\n') {
                    self.out.push('\n');
                }
                self.out.push_str(&format!("#line {} \"{from}\"\n", line + 1));
                return Ok(true);
            }
            "pragma" => {}
            "line" if rest.starts_with(|c: char| c.is_ascii_digit()) => {}
            _ => return Err(self.error(line, format!("unknown directive #{name}"))),
        }
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> String {
        preprocess(source, "", &mut NoFiles).unwrap().split_once('\n').unwrap().1.to_string()
    }

    #[test]
    fn expands_macros_and_keeps_line_count() {
        assert_eq!(run("#define A(x) (x + x)\nA(1)\n"), "\n(1 + 1)\n");
    }

    #[test]
    fn strings_are_not_expanded() {
        assert_eq!(run("#define A 1\n\"A\" A"), "\n\"A\" 1");
    }

    #[test]
    fn recursive_macros_stop() {
        assert_eq!(run("#define A A + 1\nA"), "\nA + 1");
    }

    #[test]
    fn exponential_macros_hit_the_size_limit() {
        let mut source = String::from("#define M0 aaaaaaaaaaaaaaaa\n");
        for i in 1..12 {
            source += &format!("#define M{i} M{p} M{p} M{p} M{p} M{p} M{p} M{p} M{p}\n", p = i - 1);
        }
        source += "M11\n";
        assert!(preprocess(&source, "", &mut NoFiles).is_err());
    }

    #[test]
    fn unterminated_comment_is_an_error() {
        assert!(preprocess("/* x", "", &mut NoFiles).is_err());
    }
}
