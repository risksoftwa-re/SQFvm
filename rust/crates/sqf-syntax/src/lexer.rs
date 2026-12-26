#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Number,
    /// Quoted, including the quotes (the closing one may be missing).
    String,
    Ident,
    /// Punctuation and symbolic operators.
    Symbol,
    Invalid,
    End,
}

#[derive(Debug, Clone, Copy)]
pub struct Token<'a> {
    pub kind: TokenKind,
    pub text: &'a str,
    pub start: usize,
    pub line: u32,
}

/// Splits source into tokens. Comments and `#line` directives are skipped.
/// The last token is always [`TokenKind::End`].
pub fn lex(source: &str) -> Vec<Token<'_>> {
    let bytes = source.as_bytes();
    let at = |i: usize| bytes.get(i).copied().unwrap_or(0);
    let mut tokens = Vec::with_capacity(bytes.len() / 4 + 1);
    let mut i = 0;
    let mut line = 1u32;
    let mut line_start = true;

    while i < bytes.len() {
        let c = bytes[i];
        match c {
            b'\n' => {
                line += 1;
                line_start = true;
                i += 1;
                continue;
            }
            b' ' | b'\t' | b'\r' => {
                i += 1;
                continue;
            }
            b'/' if at(i + 1) == b'/' => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    i += 1;
                }
                continue;
            }
            b'/' if at(i + 1) == b'*' => {
                i += 2;
                while i < bytes.len() && !(bytes[i] == b'*' && at(i + 1) == b'/') {
                    line += u32::from(bytes[i] == b'\n');
                    i += 1;
                }
                i = (i + 2).min(bytes.len());
                continue;
            }
            b'#' if line_start && bytes[i..].starts_with(b"#line ") => {
                let end = source[i..].find('\n').map_or(bytes.len(), |n| i + n);
                if let Some(n) = source[i + 6..end].split_whitespace().next().and_then(|n| n.parse::<u32>().ok()) {
                    // The newline that ends the directive adds one again.
                    line = n;
                }
                i = end;
                continue;
            }
            _ => {}
        }
        line_start = false;
        let start = i;
        let start_line = line;
        let kind = if c == b'"' || c == b'\'' {
            i += 1;
            while i < bytes.len() {
                if bytes[i] == c {
                    i += 1;
                    if at(i) != c {
                        break;
                    }
                }
                line += u32::from(at(i) == b'\n');
                i += 1;
            }
            i = i.min(bytes.len());
            TokenKind::String
        } else if c.is_ascii_digit() || (c == b'.' && at(i + 1).is_ascii_digit()) {
            if c == b'0' && matches!(at(i + 1), b'x' | b'X') && at(i + 2).is_ascii_hexdigit() {
                i += 2;
                while at(i).is_ascii_hexdigit() {
                    i += 1;
                }
            } else {
                while at(i).is_ascii_digit() {
                    i += 1;
                }
                if at(i) == b'.' {
                    i += 1;
                    while at(i).is_ascii_digit() {
                        i += 1;
                    }
                }
                if matches!(at(i), b'e' | b'E') {
                    let digits = if matches!(at(i + 1), b'+' | b'-') { i + 2 } else { i + 1 };
                    if at(digits).is_ascii_digit() {
                        i = digits;
                        while at(i).is_ascii_digit() {
                            i += 1;
                        }
                    }
                }
            }
            TokenKind::Number
        } else if c == b'$' && at(i + 1).is_ascii_hexdigit() {
            i += 1;
            while at(i).is_ascii_hexdigit() {
                i += 1;
            }
            TokenKind::Number
        } else if c.is_ascii_alphabetic() || c == b'_' {
            while at(i).is_ascii_alphanumeric() || at(i) == b'_' {
                i += 1;
            }
            TokenKind::Ident
        } else {
            let two = (c, at(i + 1));
            if matches!(
                two,
                (b'=', b'=') | (b'!', b'=') | (b'<', b'=') | (b'>', b'=') | (b'>', b'>') | (b'&', b'&') | (b'|', b'|')
            ) {
                i += 2;
                TokenKind::Symbol
            } else if b"()[]{};,=<>+-*/%^!:#".contains(&c) {
                i += 1;
                TokenKind::Symbol
            } else {
                i += source[i..].chars().next().map_or(1, char::len_utf8);
                TokenKind::Invalid
            }
        };
        tokens.push(Token { kind, text: &source[start..i], start, line: start_line });
    }
    tokens.push(Token { kind: TokenKind::End, text: "", start: bytes.len(), line });
    tokens
}
