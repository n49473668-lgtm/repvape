//! Luau lexer with exact line/column tracking and backtick string interpolation.

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LuauError {
    pub message: String,
    pub line: usize,
    pub col: usize,
}

impl LuauError {
    pub fn new(message: impl Into<String>, line: usize, col: usize) -> Self {
        Self {
            message: message.into(),
            line,
            col,
        }
    }
}

impl fmt::Display for LuauError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "LuauSyntaxError at line {}, column {}: {}",
            self.line, self.col, self.message
        )
    }
}

impl std::error::Error for LuauError {}

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    Name(String),
    Number(f64),
    Str(Vec<u8>),
    Kw(String),
    Op(String),
    InterpSimple(Vec<u8>),
    InterpBegin(Vec<u8>),
    InterpMid(Vec<u8>),
    InterpEnd(Vec<u8>),
    Eof,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub kind: TokenKind,
    pub line: usize,
    pub col: usize,
}

fn is_keyword(s: &str) -> bool {
    matches!(
        s,
        "and"
            | "break"
            | "do"
            | "else"
            | "elseif"
            | "end"
            | "false"
            | "for"
            | "function"
            | "if"
            | "in"
            | "local"
            | "nil"
            | "not"
            | "or"
            | "repeat"
            | "return"
            | "then"
            | "true"
            | "until"
            | "while"
    )
}

const MULTI_OPS: &[&str] = &[
    "...", "//=", "..=", "==", "~=", "<=", ">=", "..", "//", "::", "->", "+=", "-=", "*=", "/=",
    "%=", "^=",
];

fn is_single_op(b: u8) -> bool {
    matches!(
        b,
        b'+' | b'-'
            | b'*'
            | b'/'
            | b'%'
            | b'^'
            | b'#'
            | b'='
            | b'<'
            | b'>'
            | b'('
            | b')'
            | b'{'
            | b'}'
            | b'['
            | b']'
            | b';'
            | b':'
            | b','
            | b'.'
            | b'?'
            | b'&'
            | b'|'
    )
}

pub struct Lexer<'a> {
    src: &'a [u8],
    pos: usize,
    line: usize,
    col: usize,
    interp_stack: Vec<usize>,
}

impl<'a> Lexer<'a> {
    pub fn new(source: &'a str) -> Self {
        Self {
            src: source.as_bytes(),
            pos: 0,
            line: 1,
            col: 1,
            interp_stack: Vec::new(),
        }
    }

    fn peek(&self, offset: usize) -> Option<u8> {
        self.src.get(self.pos + offset).copied()
    }

    fn advance_byte(&mut self) -> Option<u8> {
        let b = self.src.get(self.pos).copied()?;
        self.pos += 1;
        if b == b'\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(b)
    }

    fn advance_n(&mut self, n: usize) {
        for _ in 0..n {
            if self.advance_byte().is_none() {
                break;
            }
        }
    }

    fn match_long_bracket(&self) -> Option<usize> {
        if self.peek(0) != Some(b'[') {
            return None;
        }
        let mut i = 1;
        while self.peek(i) == Some(b'=') {
            i += 1;
        }
        if self.peek(i) == Some(b'[') {
            Some(i - 1)
        } else {
            None
        }
    }

    fn read_long_string(
        &mut self,
        eq_count: usize,
        start_line: usize,
        start_col: usize,
    ) -> Result<Vec<u8>, LuauError> {
        self.advance_n(eq_count + 2);
        if self.peek(0) == Some(b'\r') {
            self.advance_byte();
            if self.peek(0) == Some(b'\n') {
                self.advance_byte();
            }
        } else if self.peek(0) == Some(b'\n') {
            self.advance_byte();
        }

        let mut closing = Vec::with_capacity(eq_count + 2);
        closing.push(b']');
        closing.resize(eq_count + 1, b'=');
        closing.push(b']');

        let mut out = Vec::new();
        while self.pos < self.src.len() {
            if self.src[self.pos..].starts_with(&closing) {
                self.advance_n(closing.len());
                return Ok(out);
            }
            let b = self.advance_byte().unwrap();
            if b == b'\r' {
                if self.peek(0) == Some(b'\n') {
                    self.advance_byte();
                }
                out.push(b'\n');
            } else {
                out.push(b);
            }
        }
        Err(LuauError::new(
            "unfinished long string or comment",
            start_line,
            start_col,
        ))
    }

    fn skip_ws_and_comments(&mut self) -> Result<(), LuauError> {
        while self.pos < self.src.len() {
            let b = self.src[self.pos];
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n' | 0x0C | 0x0B) {
                self.advance_byte();
                continue;
            }
            if b == b'-' && self.peek(1) == Some(b'-') {
                let sl = self.line;
                let sc = self.col;
                self.advance_n(2);
                if let Some(eq) = self.match_long_bracket() {
                    self.read_long_string(eq, sl, sc)?;
                } else {
                    while let Some(c) = self.peek(0) {
                        if c == b'\n' {
                            break;
                        }
                        self.advance_byte();
                    }
                }
                continue;
            }
            break;
        }
        Ok(())
    }

    fn read_escape(&mut self, start_line: usize, start_col: usize) -> Result<Vec<u8>, LuauError> {
        let ch = self
            .advance_byte()
            .ok_or_else(|| LuauError::new("unfinished escape sequence", start_line, start_col))?;
        let simple = match ch {
            b'a' => Some(0x07u8),
            b'b' => Some(0x08),
            b'f' => Some(0x0C),
            b'n' => Some(b'\n'),
            b'r' => Some(b'\r'),
            b't' => Some(b'\t'),
            b'v' => Some(0x0B),
            b'\\' => Some(b'\\'),
            b'"' => Some(b'"'),
            b'\'' => Some(b'\''),
            b'`' => Some(b'`'),
            b'{' => Some(b'{'),
            _ => None,
        };
        if let Some(b) = simple {
            return Ok(vec![b]);
        }
        if ch == b'\n' {
            return Ok(vec![b'\n']);
        }
        if ch == b'\r' {
            if self.peek(0) == Some(b'\n') {
                self.advance_byte();
            }
            return Ok(vec![b'\n']);
        }
        if ch == b'z' {
            while let Some(c) = self.peek(0) {
                if matches!(c, b' ' | b'\t' | b'\r' | b'\n' | 0x0C | 0x0B) {
                    self.advance_byte();
                } else {
                    break;
                }
            }
            return Ok(Vec::new());
        }
        if ch == b'x' {
            let h1 = self
                .advance_byte()
                .ok_or_else(|| LuauError::new("invalid hex escape", self.line, self.col))?;
            let h2 = self
                .advance_byte()
                .ok_or_else(|| LuauError::new("invalid hex escape", self.line, self.col))?;
            let s = [h1, h2];
            let hs = std::str::from_utf8(&s)
                .map_err(|_| LuauError::new("invalid hex escape", self.line, self.col))?;
            let val = u8::from_str_radix(hs, 16)
                .map_err(|_| LuauError::new("invalid hex escape", self.line, self.col))?;
            return Ok(vec![val]);
        }
        if ch == b'u' {
            if self.peek(0) != Some(b'{') {
                return Err(LuauError::new(
                    "missing '{' in unicode escape",
                    self.line,
                    self.col,
                ));
            }
            self.advance_byte();
            let mut hex = Vec::new();
            while let Some(c) = self.peek(0) {
                if c == b'}' {
                    break;
                }
                hex.push(self.advance_byte().unwrap());
            }
            if self.peek(0) != Some(b'}') {
                return Err(LuauError::new(
                    "unfinished unicode escape",
                    self.line,
                    self.col,
                ));
            }
            self.advance_byte();
            let hs = std::str::from_utf8(&hex)
                .map_err(|_| LuauError::new("invalid unicode escape", self.line, self.col))?;
            let cp = u32::from_str_radix(hs, 16)
                .map_err(|_| LuauError::new("invalid unicode escape", self.line, self.col))?;
            let c = char::from_u32(cp)
                .ok_or_else(|| LuauError::new("invalid unicode codepoint", self.line, self.col))?;
            let mut buf = [0u8; 4];
            return Ok(c.encode_utf8(&mut buf).as_bytes().to_vec());
        }
        if ch.is_ascii_digit() {
            let mut val: u32 = (ch - b'0') as u32;
            for _ in 0..2 {
                if let Some(d) = self.peek(0) {
                    if d.is_ascii_digit() {
                        self.advance_byte();
                        val = val * 10 + (d - b'0') as u32;
                    } else {
                        break;
                    }
                }
            }
            if val > 255 {
                return Err(LuauError::new(
                    "decimal escape too large",
                    self.line,
                    self.col,
                ));
            }
            return Ok(vec![val as u8]);
        }
        Err(LuauError::new(
            format!("invalid escape sequence '\\{}'", ch as char),
            self.line,
            self.col,
        ))
    }

    fn read_quoted_string(&mut self) -> Result<Token, LuauError> {
        let sl = self.line;
        let sc = self.col;
        let quote = self.advance_byte().unwrap();
        let mut buf = Vec::new();
        while let Some(b) = self.peek(0) {
            if b == quote {
                self.advance_byte();
                return Ok(Token {
                    kind: TokenKind::Str(buf),
                    line: sl,
                    col: sc,
                });
            }
            if b == b'\n' || b == b'\r' {
                return Err(LuauError::new("unfinished string", sl, sc));
            }
            if b == b'\\' {
                self.advance_byte();
                let esc = self.read_escape(sl, sc)?;
                buf.extend_from_slice(&esc);
            } else {
                self.advance_byte();
                buf.push(b);
            }
        }
        Err(LuauError::new("unfinished string", sl, sc))
    }

    fn read_interp_segment(&mut self, is_begin: bool) -> Result<Token, LuauError> {
        let sl = self.line;
        let sc = self.col;
        let mut buf = Vec::new();
        while let Some(b) = self.peek(0) {
            if b == b'`' {
                self.advance_byte();
                let kind = if is_begin {
                    TokenKind::InterpSimple(buf)
                } else {
                    TokenKind::InterpEnd(buf)
                };
                return Ok(Token {
                    kind,
                    line: sl,
                    col: sc,
                });
            }
            if b == b'{' {
                self.advance_byte();
                self.interp_stack.push(0);
                let kind = if is_begin {
                    TokenKind::InterpBegin(buf)
                } else {
                    TokenKind::InterpMid(buf)
                };
                return Ok(Token {
                    kind,
                    line: sl,
                    col: sc,
                });
            }
            if b == b'\n' || b == b'\r' {
                return Err(LuauError::new("unfinished interpolated string", sl, sc));
            }
            if b == b'\\' {
                self.advance_byte();
                let esc = self.read_escape(sl, sc)?;
                buf.extend_from_slice(&esc);
            } else {
                self.advance_byte();
                buf.push(b);
            }
        }
        Err(LuauError::new("unfinished interpolated string", sl, sc))
    }

    fn read_number(&mut self) -> Result<Token, LuauError> {
        let sl = self.line;
        let sc = self.col;
        let start = self.pos;

        if self.peek(0) == Some(b'0') && matches!(self.peek(1), Some(b'x' | b'X')) {
            self.advance_n(2);
            while let Some(c) = self.peek(0) {
                if c.is_ascii_hexdigit() || c == b'_' {
                    self.advance_byte();
                } else {
                    break;
                }
            }
            let raw = std::str::from_utf8(&self.src[start + 2..self.pos])
                .unwrap_or("")
                .replace('_', "");
            let val = u64::from_str_radix(&raw, 16)
                .map(|v| v as f64)
                .map_err(|_| LuauError::new(format!("malformed hex number '0x{raw}'"), sl, sc))?;
            return Ok(Token {
                kind: TokenKind::Number(val),
                line: sl,
                col: sc,
            });
        }

        if self.peek(0) == Some(b'0') && matches!(self.peek(1), Some(b'b' | b'B')) {
            self.advance_n(2);
            while let Some(c) = self.peek(0) {
                if matches!(c, b'0' | b'1' | b'_') {
                    self.advance_byte();
                } else {
                    break;
                }
            }
            let raw = std::str::from_utf8(&self.src[start + 2..self.pos])
                .unwrap_or("")
                .replace('_', "");
            let val = u64::from_str_radix(&raw, 2)
                .map(|v| v as f64)
                .map_err(|_| LuauError::new(format!("malformed binary number '0b{raw}'"), sl, sc))?;
            return Ok(Token {
                kind: TokenKind::Number(val),
                line: sl,
                col: sc,
            });
        }

        while let Some(c) = self.peek(0) {
            if c.is_ascii_digit() || c == b'_' {
                self.advance_byte();
            } else {
                break;
            }
        }
        if self.peek(0) == Some(b'.') && self.peek(1) != Some(b'.') {
            self.advance_byte();
            while let Some(c) = self.peek(0) {
                if c.is_ascii_digit() || c == b'_' {
                    self.advance_byte();
                } else {
                    break;
                }
            }
        }
        if matches!(self.peek(0), Some(b'e' | b'E')) {
            self.advance_byte();
            if matches!(self.peek(0), Some(b'+' | b'-')) {
                self.advance_byte();
            }
            if !self.peek(0).is_some_and(|c| c.is_ascii_digit()) {
                return Err(LuauError::new("malformed exponent in number", sl, sc));
            }
            while let Some(c) = self.peek(0) {
                if c.is_ascii_digit() || c == b'_' {
                    self.advance_byte();
                } else {
                    break;
                }
            }
        }

        let raw = std::str::from_utf8(&self.src[start..self.pos])
            .unwrap_or("")
            .replace('_', "");
        let val: f64 = raw
            .parse()
            .map_err(|_| LuauError::new(format!("malformed number '{raw}'"), sl, sc))?;
        Ok(Token {
            kind: TokenKind::Number(val),
            line: sl,
            col: sc,
        })
    }

    pub fn tokenize(&mut self) -> Result<Vec<Token>, LuauError> {
        let mut tokens = Vec::new();
        // Skip UTF-8 BOM
        if self.src.starts_with(&[0xEF, 0xBB, 0xBF]) {
            self.advance_n(3);
        }
        // Skip shebang
        if self.src[self.pos..].starts_with(b"#!") {
            while let Some(c) = self.peek(0) {
                if c == b'\n' {
                    break;
                }
                self.advance_byte();
            }
        }

        loop {
            self.skip_ws_and_comments()?;
            if self.pos >= self.src.len() {
                tokens.push(Token {
                    kind: TokenKind::Eof,
                    line: self.line,
                    col: self.col,
                });
                return Ok(tokens);
            }

            let sl = self.line;
            let sc = self.col;
            let b = self.src[self.pos];

            // Identifiers / keywords
            if b.is_ascii_alphabetic() || b == b'_' {
                let start = self.pos;
                while let Some(c) = self.peek(0) {
                    if c.is_ascii_alphanumeric() || c == b'_' {
                        self.advance_byte();
                    } else {
                        break;
                    }
                }
                let word = std::str::from_utf8(&self.src[start..self.pos])
                    .unwrap_or("")
                    .to_string();
                let kind = if is_keyword(&word) {
                    TokenKind::Kw(word)
                } else {
                    TokenKind::Name(word)
                };
                tokens.push(Token {
                    kind,
                    line: sl,
                    col: sc,
                });
                continue;
            }

            // Numbers
            if b.is_ascii_digit()
                || (b == b'.' && self.peek(1).is_some_and(|c| c.is_ascii_digit()))
            {
                tokens.push(self.read_number()?);
                continue;
            }

            // Quoted strings
            if b == b'"' || b == b'\'' {
                tokens.push(self.read_quoted_string()?);
                continue;
            }

            // Backtick interpolated strings
            if b == b'`' {
                self.advance_byte();
                tokens.push(self.read_interp_segment(true)?);
                continue;
            }

            // Long bracket strings
            if b == b'[' {
                if let Some(eq) = self.match_long_bracket() {
                    let bytes = self.read_long_string(eq, sl, sc)?;
                    tokens.push(Token {
                        kind: TokenKind::Str(bytes),
                        line: sl,
                        col: sc,
                    });
                    continue;
                }
            }

            // Braces inside interpolated strings
            if !self.interp_stack.is_empty() {
                if b == b'{' {
                    *self.interp_stack.last_mut().unwrap() += 1;
                    self.advance_byte();
                    tokens.push(Token {
                        kind: TokenKind::Op("{".to_string()),
                        line: sl,
                        col: sc,
                    });
                    continue;
                }
                if b == b'}' {
                    if *self.interp_stack.last().unwrap() == 0 {
                        self.interp_stack.pop();
                        self.advance_byte();
                        tokens.push(self.read_interp_segment(false)?);
                        continue;
                    } else {
                        *self.interp_stack.last_mut().unwrap() -= 1;
                        self.advance_byte();
                        tokens.push(Token {
                            kind: TokenKind::Op("}".to_string()),
                            line: sl,
                            col: sc,
                        });
                        continue;
                    }
                }
            }

            // Multi-char operators
            let mut matched = false;
            for &op in MULTI_OPS {
                if self.src[self.pos..].starts_with(op.as_bytes()) {
                    self.advance_n(op.len());
                    tokens.push(Token {
                        kind: TokenKind::Op(op.to_string()),
                        line: sl,
                        col: sc,
                    });
                    matched = true;
                    break;
                }
            }
            if matched {
                continue;
            }

            // Single-char operators
            if is_single_op(b) {
                self.advance_byte();
                tokens.push(Token {
                    kind: TokenKind::Op((b as char).to_string()),
                    line: sl,
                    col: sc,
                });
                continue;
            }

            return Err(LuauError::new(
                format!("unexpected character '{}'", b as char),
                sl,
                sc,
            ));
        }
    }
}
