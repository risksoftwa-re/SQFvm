use crate::{Config, ConfigValue, NodeId, ROOT};

const MAX_DEPTH: u32 = 128;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub line: u32,
    pub message: String,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "config line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for Error {}

/// Merges `source` into `config`.
pub fn parse_into(config: &mut Config, source: &str) -> Result<(), Error> {
    let mut parser = Parser { rest: source, line: 1, config };
    parser.body(ROOT, 0)?;
    parser.skip()?;
    if !parser.rest.is_empty() {
        return Err(parser.error("unexpected '}'"));
    }
    Ok(())
}

struct Parser<'a> {
    rest: &'a str,
    line: u32,
    config: &'a mut Config,
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

impl<'a> Parser<'a> {
    fn error(&self, message: impl Into<String>) -> Error {
        Error { line: self.line, message: message.into() }
    }

    fn advance(&mut self, count: usize) -> &'a str {
        let (taken, rest) = self.rest.split_at(count);
        self.line += taken.matches('\n').count() as u32;
        self.rest = rest;
        taken
    }

    /// Skips white space and `#line` directives.
    fn skip(&mut self) -> Result<(), Error> {
        loop {
            let space = self.rest.len() - self.rest.trim_start().len();
            self.advance(space);
            let Some(directive) = self.rest.strip_prefix("#line ") else { return Ok(()) };
            let end = self.rest.find('\n').unwrap_or(self.rest.len());
            let number = directive.split_whitespace().next().and_then(|n| n.parse::<u32>().ok());
            let Some(number) = number else { return Err(self.error("malformed #line")) };
            self.advance(end);
            self.line = number;
        }
    }

    fn eat(&mut self, token: &str) -> Result<bool, Error> {
        self.skip()?;
        let found = self.rest.starts_with(token);
        if found {
            self.advance(token.len());
        }
        Ok(found)
    }

    fn expect(&mut self, token: &str) -> Result<(), Error> {
        if self.eat(token)? {
            Ok(())
        } else {
            Err(self.error(format!("expected '{token}'")))
        }
    }

    fn word(&mut self) -> Result<&'a str, Error> {
        self.skip()?;
        let end = self.rest.find(|c| !is_word(c)).unwrap_or(self.rest.len());
        if end == 0 {
            return Err(self.error("expected a name"));
        }
        Ok(self.advance(end))
    }

    /// Entries up to `}` or the end of input.
    fn body(&mut self, class: NodeId, depth: u32) -> Result<(), Error> {
        if depth > MAX_DEPTH {
            return Err(self.error("classes are nested too deeply"));
        }
        loop {
            self.skip()?;
            if self.rest.is_empty() || self.rest.starts_with('}') {
                return Ok(());
            }
            if self.eat(";")? {
                continue;
            }
            let word = self.word()?;
            match word {
                "class" => self.class(class, depth)?,
                "delete" => {
                    let name = self.word()?;
                    self.config.delete(class, name);
                    self.expect(";")?;
                }
                "enum" => self.enumeration()?,
                name => self.assignment(class, name)?,
            }
        }
    }

    fn class(&mut self, scope: NodeId, depth: u32) -> Result<(), Error> {
        let name = self.word()?;
        let node = self.config.declare(scope, name);
        self.config.make_class(node);
        let base = if self.eat(":")? { Some(self.word()?) } else { None };
        let found = base.and_then(|base| self.config.find_base(scope, base, node));
        let body = self.eat("{")?;
        // A full declaration replaces the base; `class X;` leaves it alone.
        if body || base.is_some() {
            self.config.set_base(node, found);
        }
        if body {
            self.body(node, depth + 1)?;
            self.expect("}")?;
        }
        self.expect(";")
    }

    /// `enum { A, B = 4, C };` The names are only used by the preprocessor of
    /// the game, so the block is checked and skipped.
    fn enumeration(&mut self) -> Result<(), Error> {
        self.skip()?;
        if !self.rest.starts_with('{') {
            self.word()?;
        }
        self.expect("{")?;
        let Some(end) = self.rest.find('}') else { return Err(self.error("unterminated enum")) };
        let body = self.advance(end + 1);
        let mut next = 0.0;
        for item in body.trim_end_matches('}').split(',').map(str::trim).filter(|i| !i.is_empty()) {
            let (name, value) = match item.split_once('=') {
                Some((name, value)) => {
                    (name.trim(), value.trim().parse::<f32>().map_err(|_| self.error("bad enum value"))?)
                }
                None => (item, next),
            };
            next = value + 1.0;
            self.config.declare_enum(name, value);
        }
        self.expect(";")
    }

    fn assignment(&mut self, class: NodeId, name: &str) -> Result<(), Error> {
        if name.eq_ignore_ascii_case("class") {
            return Err(self.error("'class' must be lower case"));
        }
        let mut array = self.eat("[")?;
        if array {
            self.expect("]")?;
        }
        // `name += {...}` appends even without the brackets.
        let append = self.eat("+=")?;
        array |= append;
        if !append {
            self.expect("=")?;
        }
        let value = if array {
            self.expect("{")?;
            self.array(0)?
        } else {
            self.scalar(";")?
        };
        self.expect(";")?;
        let value = if append {
            let inherited = self.config.child(class, name).and_then(|n| self.config.value(n));
            match (inherited, value) {
                (Some(ConfigValue::Array(old)), ConfigValue::Array(new)) => {
                    ConfigValue::Array(old.iter().cloned().chain(new).collect())
                }
                (_, value) => value,
            }
        } else {
            value
        };
        let node = self.config.declare(class, name);
        self.config.set_value(node, value);
        Ok(())
    }

    /// Items after `{`.
    fn array(&mut self, depth: u32) -> Result<ConfigValue, Error> {
        if depth > MAX_DEPTH {
            return Err(self.error("arrays are nested too deeply"));
        }
        let mut items = Vec::new();
        loop {
            if self.eat("}")? {
                return Ok(ConfigValue::Array(items));
            }
            if self.eat("{")? {
                items.push(self.array(depth + 1)?);
            } else {
                items.push(self.scalar(",}")?);
            }
            if !self.eat(",")? && !self.eat(";")? {
                self.expect("}")?;
                return Ok(ConfigValue::Array(items));
            }
        }
    }

    /// A string, a number or unquoted text ending before one of `ends`.
    fn scalar(&mut self, ends: &str) -> Result<ConfigValue, Error> {
        self.skip()?;
        if let Some(quote) = self.rest.chars().next().filter(|c| matches!(c, '"' | '\'')) {
            let mut text = String::new();
            self.advance(1);
            loop {
                let Some(end) = self.rest.find([quote, '\n']) else { return Err(self.error("unterminated string")) };
                if self.rest.as_bytes()[end] == b'\n' {
                    return Err(self.error("unterminated string"));
                }
                text.push_str(self.advance(end));
                self.advance(1);
                if !self.rest.starts_with(quote) {
                    return Ok(ConfigValue::Text(text));
                }
                text.push(quote);
                self.advance(1);
            }
        }
        let end = self.rest.find(|c| ends.contains(c) || c == '\n').unwrap_or(self.rest.len());
        let raw = self.advance(end).trim();
        match number(raw) {
            Some(Ok(n)) => Ok(ConfigValue::Number(n)),
            Some(Err(())) => Err(self.error(format!("malformed number {raw}"))),
            None => Ok(self.config.enum_value(raw).map_or_else(|| ConfigValue::Text(raw.into()), ConfigValue::Number)),
        }
    }
}

/// `None` when the text is not a number at all, `Err` when it is a broken one.
fn number(text: &str) -> Option<Result<f32, ()>> {
    let unsigned = text.strip_prefix(['-', '+']).unwrap_or(text);
    let sign = if text.starts_with('-') { -1.0 } else { 1.0 };
    let hex =
        unsigned.strip_prefix('$').or_else(|| unsigned.strip_prefix("0x")).or_else(|| unsigned.strip_prefix("0X"));
    if let Some(digits) = hex {
        return u64::from_str_radix(digits, 16).ok().map(|n| Ok(sign * n as f32));
    }
    let starts_numeric = unsigned.starts_with(|c: char| c.is_ascii_digit())
        || unsigned.strip_prefix('.').is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()));
    if !starts_numeric {
        return None;
    }
    if let Ok(n) = text.parse::<f32>() {
        return Some(Ok(n));
    }
    // A dangling exponent is an error, other text is a string.
    let dangling = unsigned.ends_with(['e', 'E', '+', '-'])
        && unsigned.trim_end_matches(['e', 'E', '+', '-']).parse::<f32>().is_ok();
    dangling.then_some(Err(()))
}
