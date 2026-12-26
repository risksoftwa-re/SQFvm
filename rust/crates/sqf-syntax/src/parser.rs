use crate::lexer::{lex, Token, TokenKind};
use crate::{Arity, Block, Expr, Operators, Statement, StatementKind};

/// Nesting limit, so hostile input cannot overflow the stack.
const MAX_DEPTH: u32 = 250;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub line: u32,
    pub message: String,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}

impl std::error::Error for ParseError {}

pub fn parse(source: &str, operators: &dyn Operators) -> Result<Block, ParseError> {
    let mut parser = Parser { source, tokens: lex(source), at: 0, depth: 0, operators };
    let statements = parser.statements()?;
    if parser.peek().kind != TokenKind::End {
        return Err(parser.error("unexpected input"));
    }
    Ok(Block { statements, source: source.to_string() })
}

struct Parser<'a> {
    source: &'a str,
    tokens: Vec<Token<'a>>,
    at: usize,
    depth: u32,
    operators: &'a dyn Operators,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Token<'a> {
        self.tokens[self.at]
    }

    fn peek_at(&self, offset: usize) -> Token<'a> {
        self.tokens[(self.at + offset).min(self.tokens.len() - 1)]
    }

    fn next(&mut self) -> Token<'a> {
        let token = self.peek();
        self.at = (self.at + 1).min(self.tokens.len() - 1);
        token
    }

    fn is(&self, symbol: &str) -> bool {
        let token = self.peek();
        token.kind == TokenKind::Symbol && token.text == symbol
    }

    fn eat(&mut self, symbol: &str) -> bool {
        let found = self.is(symbol);
        if found {
            self.next();
        }
        found
    }

    fn error(&self, message: &str) -> ParseError {
        let token = self.peek();
        let near = if token.kind == TokenKind::End { "end of input".to_string() } else { format!("'{}'", token.text) };
        ParseError { line: token.line, message: format!("{message} near {near}") }
    }

    fn statements(&mut self) -> Result<Vec<Statement>, ParseError> {
        let mut statements = Vec::new();
        loop {
            while self.eat(";") || self.eat(",") {}
            if self.peek().kind == TokenKind::End || self.is("}") {
                return Ok(statements);
            }
            statements.push(self.statement()?);
            if !(self.is(";") || self.is(",") || self.is("}") || self.peek().kind == TokenKind::End) {
                return Err(self.error("expected ';'"));
            }
        }
    }

    fn statement(&mut self) -> Result<Statement, ParseError> {
        let first = self.peek();
        let is_equals = |t: Token| t.kind == TokenKind::Symbol && t.text == "=";
        if first.kind == TokenKind::Ident {
            let private = first.text.eq_ignore_ascii_case("private")
                && self.peek_at(1).kind == TokenKind::Ident
                && is_equals(self.peek_at(2));
            if private || is_equals(self.peek_at(1)) {
                if private {
                    self.next();
                }
                let name = self.next().text.to_ascii_lowercase();
                if self.operators.arity(&name).is_command() {
                    return Err(self.error("cannot assign to a command"));
                }
                self.next();
                let value = self.expression(1)?;
                return Ok(Statement { line: first.line, kind: StatementKind::Assign { name, private, value } });
            }
        }
        let value = self.expression(1)?;
        Ok(Statement { line: first.line, kind: StatementKind::Expr(value) })
    }

    fn binary_name(&self) -> Option<(String, u8)> {
        let token = self.peek();
        if !matches!(token.kind, TokenKind::Symbol | TokenKind::Ident) {
            return None;
        }
        let name = token.text.to_ascii_lowercase();
        let precedence = self.operators.arity(&name).binary;
        (precedence != 0).then_some((name, precedence))
    }

    fn expression(&mut self, minimum: u8) -> Result<Expr, ParseError> {
        let mut left = self.operand()?;
        let mut chain = 0u32;
        while let Some((name, precedence)) = self.binary_name() {
            if precedence < minimum {
                break;
            }
            // Long operator chains build deep trees that later passes recurse over.
            chain += 1;
            if chain > MAX_DEPTH * 4 {
                return Err(self.error("expression is too long"));
            }
            self.next();
            let right = self.expression(precedence + 1)?;
            left = Expr::Binary(name, Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn starts_operand(&self, token: Token) -> bool {
        match token.kind {
            TokenKind::Number | TokenKind::String => true,
            TokenKind::Ident => {
                let arity = self.operators.arity(&token.text.to_ascii_lowercase());
                arity.binary == 0 || arity.unary || arity.nular
            }
            TokenKind::Symbol => matches!(token.text, "(" | "[" | "{" | "-" | "+" | "!"),
            _ => false,
        }
    }

    fn operand(&mut self) -> Result<Expr, ParseError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(self.error("nesting is too deep"));
        }
        let result = self.operand_inner();
        self.depth -= 1;
        result
    }

    fn operand_inner(&mut self) -> Result<Expr, ParseError> {
        let token = self.peek();
        match token.kind {
            TokenKind::Number => {
                self.next();
                parse_number(token.text).map(Expr::Number).ok_or_else(|| self.error("bad number"))
            }
            TokenKind::String => {
                self.next();
                Ok(Expr::String(unquote(token.text)))
            }
            TokenKind::Ident => {
                self.next();
                let name = token.text.to_ascii_lowercase();
                let arity: Arity = self.operators.arity(&name);
                if arity.unary && (!arity.nular || self.starts_operand(self.peek())) {
                    Ok(Expr::Unary(name, Box::new(self.operand()?)))
                } else if arity.nular {
                    Ok(Expr::Nular(name))
                } else if arity.binary != 0 {
                    Err(self.error("binary command is missing its left argument"))
                } else {
                    Ok(Expr::Variable(name))
                }
            }
            TokenKind::Symbol => match token.text {
                "(" => {
                    self.next();
                    let inner = self.expression(1)?;
                    if !self.eat(")") {
                        return Err(self.error("expected ')'"));
                    }
                    Ok(inner)
                }
                "[" => {
                    self.next();
                    let mut items = Vec::new();
                    if !self.eat("]") {
                        loop {
                            items.push(self.expression(1)?);
                            if self.eat("]") {
                                break;
                            }
                            if !self.eat(",") {
                                return Err(self.error("expected ',' or ']'"));
                            }
                        }
                    }
                    Ok(Expr::Array(items))
                }
                "{" => {
                    let open = self.next();
                    let statements = self.statements()?;
                    let close = self.peek();
                    if !self.eat("}") {
                        return Err(self.error("expected '}'"));
                    }
                    let source = self.source[open.start + 1..close.start].to_string();
                    Ok(Expr::Code(Box::new(Block { statements, source })))
                }
                name if self.operators.arity(name).unary => {
                    self.next();
                    Ok(Expr::Unary(name.to_string(), Box::new(self.operand()?)))
                }
                _ => Err(self.error("unexpected symbol")),
            },
            _ => Err(self.error("expected a value")),
        }
    }
}

fn parse_number(text: &str) -> Option<f32> {
    let hex = text.strip_prefix('$').or_else(|| text.strip_prefix("0x")).or_else(|| text.strip_prefix("0X"));
    match hex {
        Some(digits) => u64::from_str_radix(digits, 16).ok().map(|n| n as f32),
        None => text.parse::<f32>().ok(),
    }
}

fn unquote(text: &str) -> String {
    let quote = if text.starts_with('"') { '"' } else { '\'' };
    let mut inner = &text[1..];
    // A closing quote exists when the run of trailing quotes is odd.
    if inner.chars().rev().take_while(|c| *c == quote).count() % 2 == 1 {
        inner = &inner[..inner.len() - 1];
    }
    let doubled: String = [quote, quote].iter().collect();
    inner.replace(&doubled, &quote.to_string())
}
