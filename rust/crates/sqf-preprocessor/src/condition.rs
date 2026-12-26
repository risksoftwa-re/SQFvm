//! `#if` expressions: comparisons, `&&`, `||`, `!` and parentheses. Anything
//! else makes the condition false. Macros are already expanded.

#[derive(Default)]
struct Operand {
    text: String,
    number: Option<f64>,
    quoted: bool,
}

impl Operand {
    fn boolean(value: bool) -> Operand {
        Operand { text: u8::from(value).to_string(), number: Some(f64::from(u8::from(value))), quoted: false }
    }

    fn truthy(&self) -> bool {
        match self.number {
            Some(n) => n != 0.0,
            None => self.quoted && !self.text.is_empty(),
        }
    }
}

struct Parser<'a> {
    rest: &'a str,
    valid: bool,
    depth: u32,
}

impl Parser<'_> {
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

    fn invalid(&mut self) -> Operand {
        self.valid = false;
        self.rest = "";
        Operand::default()
    }

    fn primary(&mut self) -> Operand {
        self.depth += 1;
        if self.depth > 100 {
            return self.invalid();
        }
        if self.eat("!") {
            let value = !self.primary().truthy();
            return Operand::boolean(value);
        }
        if self.eat("(") {
            let value = self.or();
            if !self.eat(")") {
                return self.invalid();
            }
            return Operand::boolean(value);
        }
        if let Some(quote) = self.rest.chars().next().filter(|c| matches!(c, '"' | '\'')) {
            let Some((text, rest)) = self.rest[1..].split_once(quote) else { return self.invalid() };
            self.rest = rest;
            return Operand { text: text.to_string(), number: None, quoted: true };
        }
        let end = self.rest.find(|c: char| c.is_whitespace() || "()!<>=&|".contains(c)).unwrap_or(self.rest.len());
        if end == 0 {
            return self.invalid();
        }
        let (text, rest) = self.rest.split_at(end);
        self.rest = rest;
        Operand { text: text.to_string(), number: text.parse().ok(), quoted: false }
    }

    fn comparison(&mut self) -> bool {
        let left = self.primary();
        let Some(op) = ["<=", ">=", "==", "!=", "<", ">"].into_iter().find(|op| self.eat(op)) else {
            return left.truthy();
        };
        let right = self.primary();
        let order = match (left.number, right.number) {
            (Some(a), Some(b)) => a.partial_cmp(&b),
            _ => Some(left.text.cmp(&right.text)),
        };
        order.is_some_and(|order| match op {
            "<=" => order.is_le(),
            ">=" => order.is_ge(),
            "==" => order.is_eq(),
            "!=" => order.is_ne(),
            "<" => order.is_lt(),
            _ => order.is_gt(),
        })
    }

    fn and(&mut self) -> bool {
        let mut value = self.comparison();
        while self.eat("&&") {
            value &= self.comparison();
        }
        value
    }

    fn or(&mut self) -> bool {
        let mut value = self.and();
        while self.eat("||") {
            value |= self.and();
        }
        value
    }
}

pub fn evaluate(source: &str) -> bool {
    let mut parser = Parser { rest: source, valid: true, depth: 0 };
    let value = parser.or();
    parser.valid && parser.rest.trim().is_empty() && value
}
