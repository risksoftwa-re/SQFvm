//! SQF lexer and parser. Knows nothing about values or execution: the caller
//! says which names are commands through [`Operators`].

mod known;
mod lexer;
mod parser;

pub use known::KNOWN_COMMANDS;
pub use lexer::{lex, Token, TokenKind};
pub use parser::{parse, ParseError};

/// Which forms a command name has. SQF cannot be parsed without this.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Arity {
    pub nular: bool,
    pub unary: bool,
    /// Binary precedence (1 = `||` ... 9 = `#`), 0 when there is no binary form.
    pub binary: u8,
}

impl Arity {
    pub fn is_command(self) -> bool {
        self.nular || self.unary || self.binary != 0
    }
}

pub trait Operators {
    /// `name` is lower case. Return the default arity for unknown names.
    fn arity(&self, name: &str) -> Arity;
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block {
    pub statements: Vec<Statement>,
    /// Source between the braces, used by `str`.
    pub source: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Statement {
    pub line: u32,
    pub kind: StatementKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StatementKind {
    Assign { name: String, private: bool, value: Expr },
    Expr(Expr),
}

/// Command and variable names are lower case.
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Number(f32),
    String(String),
    Array(Vec<Expr>),
    Code(Box<Block>),
    Variable(String),
    Nular(String),
    Unary(String, Box<Expr>),
    Binary(String, Box<Expr>, Box<Expr>),
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Ops;
    impl Operators for Ops {
        fn arity(&self, name: &str) -> Arity {
            KNOWN_COMMANDS
                .binary_search_by_key(&name, |c| c.0)
                .map(|i| {
                    let (_, nular, unary, binary) = KNOWN_COMMANDS[i];
                    Arity { nular, unary, binary }
                })
                .unwrap_or_default()
        }
    }

    fn expr(source: &str) -> Expr {
        match parse(source, &Ops).unwrap().statements.pop().unwrap().kind {
            StatementKind::Expr(e) => e,
            other => panic!("not an expression: {other:?}"),
        }
    }

    #[test]
    fn precedence_and_associativity() {
        let Expr::Binary(op, lhs, _) = expr("1 + 2 * 3 - 4") else { panic!() };
        assert_eq!(op, "-");
        let Expr::Binary(op, _, rhs) = *lhs else { panic!() };
        assert_eq!(op, "+");
        assert!(matches!(*rhs, Expr::Binary(ref o, ..) if o == "*"));
    }

    #[test]
    fn unary_binds_tighter_than_binary() {
        assert!(matches!(expr("count _a + 1"), Expr::Binary(ref o, ..) if o == "+"));
        assert!(matches!(expr("- 1 + 2"), Expr::Binary(..)));
    }

    #[test]
    fn rejects_broken_input() {
        for source in [".", "[1,2,3", "!", "+", "-", "(1", "{"] {
            assert!(parse(source, &Ops).is_err(), "{source} should not parse");
        }
    }

    #[test]
    fn accepts_edge_input() {
        for source in ["", ";", "1E-7", "0x1", "$1", "\"unclosed", ".1", "private _t = 1+1, _t == 2"] {
            assert!(parse(source, &Ops).is_ok(), "{source} should parse");
        }
    }

    #[test]
    fn deep_nesting_is_an_error_not_a_crash() {
        let source = "(".repeat(100_000);
        assert!(parse(&source, &Ops).is_err());
    }

    #[test]
    fn known_table_is_sorted() {
        assert!(KNOWN_COMMANDS.windows(2).all(|w| w[0].0 < w[1].0));
    }
}
