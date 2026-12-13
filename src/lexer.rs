use crate::diagnostics::{Diagnostic, DiagnosticBag};
use crate::source::{FileId, Span, StringInterner, Symbol};

#[derive(Clone, Debug, PartialEq)]
pub enum TokenKind {
    // Identifiers & Literals
    Ident(Symbol),
    IntLit(i64),
    FloatLit(f64),
    CharLit(char),
    StringLit(String),
    StringStart(String),
    StringMid(String),
    StringEnd(String),

    // Keywords
    Mut,
    Own,
    Fn,
    If,
    Else,
    Match,
    While,
    For,
    In,
    Loop,
    Return,
    Break,
    Continue,
    True,
    False,
    Struct,
    Enum,
    Trait,
    Impl,
    Pub,
    Import,
    As,
    Let,
    Unsafe,
    Async,
    Await,

    // Operators
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    EqEq,
    BangEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    AndAnd,
    OrOr,
    Bang,
    ColonEq,
    Eq,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    DotDot,
    DotDotEq,
    Arrow,    // ->
    FatArrow, // =>
    PipeGt,   // |>
    Question,
    Amp, // &

    // Delimiters
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Colon,
    Semi,
    Dot,
    Hash,

    // Statement termination & EOF
    Newline,
    Eof,
}

impl TokenKind {
    /// Returns true if a newline immediately following this token should be elided.
    fn suppresses_following_newline(&self) -> bool {
        matches!(
            self,
            TokenKind::Plus
                | TokenKind::Minus
                | TokenKind::Star
                | TokenKind::Slash
                | TokenKind::Percent
                | TokenKind::EqEq
                | TokenKind::BangEq
                | TokenKind::Lt
                | TokenKind::LtEq
                | TokenKind::Gt
                | TokenKind::GtEq
                | TokenKind::AndAnd
                | TokenKind::OrOr
                | TokenKind::Bang
                | TokenKind::Amp
                | TokenKind::ColonEq
                | TokenKind::Eq
                | TokenKind::PlusEq
                | TokenKind::MinusEq
                | TokenKind::StarEq
                | TokenKind::SlashEq
                | TokenKind::PercentEq
                | TokenKind::DotDot
                | TokenKind::DotDotEq
                | TokenKind::Arrow
                | TokenKind::FatArrow
                | TokenKind::PipeGt
                | TokenKind::LParen
                | TokenKind::LBrace
                | TokenKind::LBracket
                | TokenKind::Comma
                | TokenKind::Colon
                | TokenKind::Semi
                | TokenKind::Dot
                | TokenKind::Newline
                | TokenKind::If
                | TokenKind::Else
                | TokenKind::While
                | TokenKind::For
                | TokenKind::In
                | TokenKind::Loop
                | TokenKind::Match
        )
    }

    /// Returns true if a newline immediately preceding this token should be elided.
    fn suppresses_preceding_newline(&self) -> bool {
        matches!(self, TokenKind::Dot | TokenKind::PipeGt)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum LexMode {
    Normal { paren_depth: usize },
    Interpolation { paren_depth: usize },
}

pub fn lex(
    file: FileId,
    source: &str,
    interner: &mut StringInterner,
    diags: &mut DiagnosticBag,
) -> Vec<Token> {
    let mut lexer = Lexer::new(file, source, interner, diags);
    lexer.lex_all()
}

struct Lexer<'a> {
    file: FileId,
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
    interner: &'a mut StringInterner,
    diags: &'a mut DiagnosticBag,
    tokens: Vec<Token>,
    modes: Vec<LexMode>,
}

impl<'a> Lexer<'a> {
    fn new(
        file: FileId,
        src: &'a str,
        interner: &'a mut StringInterner,
        diags: &'a mut DiagnosticBag,
    ) -> Self {
        let mut pos = 0;
        if src.starts_with('\u{FEFF}') {
            pos = '\u{FEFF}'.len_utf8();
        }
        Self {
            file,
            src,
            bytes: src.as_bytes(),
            pos,
            interner,
            diags,
            tokens: Vec::new(),
            modes: vec![LexMode::Normal { paren_depth: 0 }],
        }
    }

    fn span(&self, start: usize, end: usize) -> Span {
        Span::new(self.file, start as u32, end as u32)
    }

    fn peek_byte(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn peek_byte_at(&self, offset: usize) -> Option<u8> {
        self.bytes.get(self.pos + offset).copied()
    }

    fn peek_char(&self) -> Option<char> {
        self.src[self.pos..].chars().next()
    }

    fn bump_char(&mut self) -> Option<char> {
        let ch = self.peek_char()?;
        self.pos += ch.len_utf8();
        Some(ch)
    }

    fn in_paren_or_bracket(&self) -> bool {
        match self.modes.last() {
            Some(LexMode::Normal { paren_depth }) => *paren_depth > 0,
            Some(LexMode::Interpolation { .. }) => true,
            None => false,
        }
    }

    fn inc_paren_depth(&mut self) {
        if let Some(LexMode::Normal { paren_depth } | LexMode::Interpolation { paren_depth }) =
            self.modes.last_mut()
        {
            *paren_depth += 1;
        }
    }

    /// Returns true if this `)` closes an active string interpolation `\(...)`.
    fn dec_paren_depth(&mut self) -> bool {
        match self.modes.last_mut() {
            Some(LexMode::Normal { paren_depth }) => {
                *paren_depth = paren_depth.saturating_sub(1);
                false
            }
            Some(LexMode::Interpolation { paren_depth }) => {
                if *paren_depth == 0 {
                    true
                } else {
                    *paren_depth -= 1;
                    false
                }
            }
            None => false,
        }
    }

    fn push_token(&mut self, kind: TokenKind, start: usize, end: usize) {
        if kind.suppresses_preceding_newline()
            && let Some(last) = self.tokens.last()
            && last.kind == TokenKind::Newline
        {
            self.tokens.pop();
        }
        self.tokens.push(Token {
            kind,
            span: self.span(start, end),
        });
    }

    fn lex_all(&mut self) -> Vec<Token> {
        while self.pos < self.bytes.len() {
            let start = self.pos;
            let b = self.bytes[self.pos];

            match b {
                b' ' | b'\t' | b'\r' => {
                    self.pos += 1;
                }
                b'\n' => {
                    self.pos += 1;
                    let suppress = self.in_paren_or_bracket()
                        || self
                            .tokens
                            .last()
                            .is_none_or(|t| t.kind.suppresses_following_newline());
                    if !suppress {
                        self.push_token(TokenKind::Newline, start, self.pos);
                    }
                }
                b'/' if self.peek_byte_at(1) == Some(b'/') => {
                    self.pos += 2;
                    while let Some(nb) = self.peek_byte() {
                        if nb == b'\n' {
                            break;
                        }
                        self.pos += 1;
                    }
                }
                b'/' if self.peek_byte_at(1) == Some(b'*') => {
                    self.lex_block_comment(start);
                }
                b'"' => {
                    self.lex_string(start, false);
                }
                b'\'' => {
                    self.lex_char(start);
                }
                b'0'..=b'9' => {
                    self.lex_number(start);
                }
                b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                    self.lex_ident_or_keyword(start);
                }
                b'(' => {
                    self.pos += 1;
                    self.inc_paren_depth();
                    self.push_token(TokenKind::LParen, start, self.pos);
                }
                b')' => {
                    self.pos += 1;
                    if self.dec_paren_depth() {
                        // Closes `\(...)` interpolation and resumes string literal.
                        self.modes.pop();
                        self.lex_string(start, true);
                    } else {
                        self.push_token(TokenKind::RParen, start, self.pos);
                    }
                }
                b'[' => {
                    self.pos += 1;
                    self.inc_paren_depth();
                    self.push_token(TokenKind::LBracket, start, self.pos);
                }
                b']' => {
                    self.pos += 1;
                    self.dec_paren_depth();
                    self.push_token(TokenKind::RBracket, start, self.pos);
                }
                b'{' => {
                    self.pos += 1;
                    self.push_token(TokenKind::LBrace, start, self.pos);
                }
                b'}' => {
                    self.pos += 1;
                    self.push_token(TokenKind::RBrace, start, self.pos);
                }
                b',' => {
                    self.pos += 1;
                    self.push_token(TokenKind::Comma, start, self.pos);
                }
                b';' => {
                    self.pos += 1;
                    self.push_token(TokenKind::Semi, start, self.pos);
                }
                b'#' => {
                    self.pos += 1;
                    self.push_token(TokenKind::Hash, start, self.pos);
                }
                b'?' => {
                    self.pos += 1;
                    self.push_token(TokenKind::Question, start, self.pos);
                }
                b'+' => {
                    self.pos += 1;
                    if self.peek_byte() == Some(b'=') {
                        self.pos += 1;
                        self.push_token(TokenKind::PlusEq, start, self.pos);
                    } else {
                        self.push_token(TokenKind::Plus, start, self.pos);
                    }
                }
                b'-' => {
                    self.pos += 1;
                    match self.peek_byte() {
                        Some(b'=') => {
                            self.pos += 1;
                            self.push_token(TokenKind::MinusEq, start, self.pos);
                        }
                        Some(b'>') => {
                            self.pos += 1;
                            self.push_token(TokenKind::Arrow, start, self.pos);
                        }
                        _ => self.push_token(TokenKind::Minus, start, self.pos),
                    }
                }
                b'*' => {
                    self.pos += 1;
                    if self.peek_byte() == Some(b'=') {
                        self.pos += 1;
                        self.push_token(TokenKind::StarEq, start, self.pos);
                    } else {
                        self.push_token(TokenKind::Star, start, self.pos);
                    }
                }
                b'/' => {
                    self.pos += 1;
                    if self.peek_byte() == Some(b'=') {
                        self.pos += 1;
                        self.push_token(TokenKind::SlashEq, start, self.pos);
                    } else {
                        self.push_token(TokenKind::Slash, start, self.pos);
                    }
                }
                b'%' => {
                    self.pos += 1;
                    if self.peek_byte() == Some(b'=') {
                        self.pos += 1;
                        self.push_token(TokenKind::PercentEq, start, self.pos);
                    } else {
                        self.push_token(TokenKind::Percent, start, self.pos);
                    }
                }
                b':' => {
                    self.pos += 1;
                    if self.peek_byte() == Some(b'=') {
                        self.pos += 1;
                        self.push_token(TokenKind::ColonEq, start, self.pos);
                    } else {
                        self.push_token(TokenKind::Colon, start, self.pos);
                    }
                }
                b'=' => {
                    self.pos += 1;
                    match self.peek_byte() {
                        Some(b'=') => {
                            self.pos += 1;
                            self.push_token(TokenKind::EqEq, start, self.pos);
                        }
                        Some(b'>') => {
                            self.pos += 1;
                            self.push_token(TokenKind::FatArrow, start, self.pos);
                        }
                        _ => self.push_token(TokenKind::Eq, start, self.pos),
                    }
                }
                b'!' => {
                    self.pos += 1;
                    if self.peek_byte() == Some(b'=') {
                        self.pos += 1;
                        self.push_token(TokenKind::BangEq, start, self.pos);
                    } else {
                        self.push_token(TokenKind::Bang, start, self.pos);
                    }
                }
                b'<' => {
                    self.pos += 1;
                    if self.peek_byte() == Some(b'=') {
                        self.pos += 1;
                        self.push_token(TokenKind::LtEq, start, self.pos);
                    } else {
                        self.push_token(TokenKind::Lt, start, self.pos);
                    }
                }
                b'>' => {
                    self.pos += 1;
                    if self.peek_byte() == Some(b'=') {
                        self.pos += 1;
                        self.push_token(TokenKind::GtEq, start, self.pos);
                    } else {
                        self.push_token(TokenKind::Gt, start, self.pos);
                    }
                }
                b'&' => {
                    self.pos += 1;
                    if self.peek_byte() == Some(b'&') {
                        self.pos += 1;
                        self.push_token(TokenKind::AndAnd, start, self.pos);
                    } else {
                        self.push_token(TokenKind::Amp, start, self.pos);
                    }
                }
                b'|' => {
                    self.pos += 1;
                    match self.peek_byte() {
                        Some(b'|') => {
                            self.pos += 1;
                            self.push_token(TokenKind::OrOr, start, self.pos);
                        }
                        Some(b'>') => {
                            self.pos += 1;
                            self.push_token(TokenKind::PipeGt, start, self.pos);
                        }
                        _ => {
                            self.diags.push(Diagnostic::error(
                                "E0001",
                                "unexpected character `|`",
                                self.span(start, self.pos),
                            ));
                        }
                    }
                }
                b'.' => {
                    self.pos += 1;
                    if self.peek_byte() == Some(b'.') {
                        self.pos += 1;
                        if self.peek_byte() == Some(b'=') {
                            self.pos += 1;
                            self.push_token(TokenKind::DotDotEq, start, self.pos);
                        } else {
                            self.push_token(TokenKind::DotDot, start, self.pos);
                        }
                    } else {
                        self.push_token(TokenKind::Dot, start, self.pos);
                    }
                }
                _ => {
                    let ch = self.bump_char().unwrap_or('\0');
                    self.diags.push(Diagnostic::error(
                        "E0001",
                        format!("unexpected character `{}`", ch),
                        self.span(start, self.pos),
                    ));
                }
            }
        }

        if let Some(LexMode::Interpolation { .. }) = self.modes.last() {
            self.diags.push(Diagnostic::error(
                "E0002",
                "unclosed string interpolation `\\(...)`",
                self.span(self.pos, self.pos),
            ));
        }

        let eof_pos = self.pos;
        self.push_token(TokenKind::Eof, eof_pos, eof_pos);
        std::mem::take(&mut self.tokens)
    }

    fn lex_block_comment(&mut self, start: usize) {
        self.pos += 2; // skip /*
        let mut depth = 1usize;
        while self.pos < self.bytes.len() && depth > 0 {
            if self.peek_byte() == Some(b'/') && self.peek_byte_at(1) == Some(b'*') {
                depth += 1;
                self.pos += 2;
            } else if self.peek_byte() == Some(b'*') && self.peek_byte_at(1) == Some(b'/') {
                depth -= 1;
                self.pos += 2;
            } else {
                self.bump_char();
            }
        }
        if depth > 0 {
            self.diags.push(Diagnostic::error(
                "E0003",
                "unterminated block comment",
                self.span(start, self.pos),
            ));
        }
    }

    fn lex_ident_or_keyword(&mut self, start: usize) {
        while let Some(b) = self.peek_byte() {
            if b.is_ascii_alphanumeric() || b == b'_' {
                self.pos += 1;
            } else {
                break;
            }
        }
        let text = &self.src[start..self.pos];
        let kind = match text {
            "mut" => TokenKind::Mut,
            "own" => TokenKind::Own,
            "fn" => TokenKind::Fn,
            "if" => TokenKind::If,
            "else" => TokenKind::Else,
            "match" => TokenKind::Match,
            "while" => TokenKind::While,
            "for" => TokenKind::For,
            "in" => TokenKind::In,
            "loop" => TokenKind::Loop,
            "return" => TokenKind::Return,
            "break" => TokenKind::Break,
            "continue" => TokenKind::Continue,
            "true" => TokenKind::True,
            "false" => TokenKind::False,
            "struct" => TokenKind::Struct,
            "enum" => TokenKind::Enum,
            "trait" => TokenKind::Trait,
            "impl" => TokenKind::Impl,
            "pub" => TokenKind::Pub,
            "import" => TokenKind::Import,
            "as" => TokenKind::As,
            "let" => TokenKind::Let,
            "unsafe" => TokenKind::Unsafe,
            "async" => TokenKind::Async,
            "await" => TokenKind::Await,
            _ => TokenKind::Ident(self.interner.intern(text)),
        };
        self.push_token(kind, start, self.pos);
    }

    fn lex_number(&mut self, start: usize) {
        if self.peek_byte() == Some(b'0') {
            match self.peek_byte_at(1) {
                Some(b'x' | b'X') => {
                    self.pos += 2;
                    self.lex_radix_int(start, 16, |b| b.is_ascii_hexdigit());
                    return;
                }
                Some(b'b' | b'B') => {
                    self.pos += 2;
                    self.lex_radix_int(start, 2, |b| b == b'0' || b == b'1');
                    return;
                }
                Some(b'o' | b'O') => {
                    self.pos += 2;
                    self.lex_radix_int(start, 8, |b| (b'0'..=b'7').contains(&b));
                    return;
                }
                _ => {}
            }
        }

        while let Some(b) = self.peek_byte() {
            if b.is_ascii_digit() || b == b'_' {
                self.pos += 1;
            } else {
                break;
            }
        }

        let mut is_float = false;
        if self.peek_byte() == Some(b'.')
            && self.peek_byte_at(1).is_some_and(|b| b.is_ascii_digit())
        {
            is_float = true;
            self.pos += 1; // consume '.'
            while let Some(b) = self.peek_byte() {
                if b.is_ascii_digit() || b == b'_' {
                    self.pos += 1;
                } else {
                    break;
                }
            }
        }

        if matches!(self.peek_byte(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek_byte(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            let exp_start = self.pos;
            while let Some(b) = self.peek_byte() {
                if b.is_ascii_digit() || b == b'_' {
                    self.pos += 1;
                } else {
                    break;
                }
            }
            if self.pos == exp_start {
                self.diags.push(Diagnostic::error(
                    "E0004",
                    "expected digits in floating-point exponent",
                    self.span(start, self.pos),
                ));
                self.push_token(TokenKind::FloatLit(0.0), start, self.pos);
                return;
            }
        }

        let cleaned: String = self.src[start..self.pos]
            .chars()
            .filter(|&c| c != '_')
            .collect();
        if is_float {
            match cleaned.parse::<f64>() {
                Ok(val) => self.push_token(TokenKind::FloatLit(val), start, self.pos),
                Err(_) => {
                    self.diags.push(Diagnostic::error(
                        "E0004",
                        "invalid floating-point literal",
                        self.span(start, self.pos),
                    ));
                    self.push_token(TokenKind::FloatLit(0.0), start, self.pos);
                }
            }
        } else {
            match cleaned.parse::<i64>() {
                Ok(val) => self.push_token(TokenKind::IntLit(val), start, self.pos),
                Err(_) => {
                    self.diags.push(Diagnostic::error(
                        "E0004",
                        "integer literal overflows 64-bit signed `Int`",
                        self.span(start, self.pos),
                    ));
                    self.push_token(TokenKind::IntLit(0), start, self.pos);
                }
            }
        }
    }

    fn lex_radix_int(&mut self, start: usize, radix: u32, is_digit: fn(u8) -> bool) {
        let digits_start = self.pos;
        while let Some(b) = self.peek_byte() {
            if is_digit(b) || b == b'_' {
                self.pos += 1;
            } else {
                break;
            }
        }
        let cleaned: String = self.src[digits_start..self.pos]
            .chars()
            .filter(|&c| c != '_')
            .collect();
        if cleaned.is_empty() {
            self.diags.push(Diagnostic::error(
                "E0004",
                "expected digits after integer base prefix",
                self.span(start, self.pos),
            ));
            self.push_token(TokenKind::IntLit(0), start, self.pos);
            return;
        }
        match i64::from_str_radix(&cleaned, radix) {
            Ok(val) => self.push_token(TokenKind::IntLit(val), start, self.pos),
            Err(_) => {
                self.diags.push(Diagnostic::error(
                    "E0004",
                    "integer literal overflows 64-bit signed `Int`",
                    self.span(start, self.pos),
                ));
                self.push_token(TokenKind::IntLit(0), start, self.pos);
            }
        }
    }

    fn lex_escape(&mut self, esc_start: usize) -> Option<char> {
        let ch = self.bump_char()?;
        match ch {
            'n' => Some('\n'),
            'r' => Some('\r'),
            't' => Some('\t'),
            '\\' => Some('\\'),
            '"' => Some('"'),
            '\'' => Some('\''),
            '0' => Some('\0'),
            'u' => {
                if self.peek_byte() != Some(b'{') {
                    self.diags.push(Diagnostic::error(
                        "E0005",
                        "expected `{` after `\\u`",
                        self.span(esc_start, self.pos),
                    ));
                    return None;
                }
                self.pos += 1;
                let hex_start = self.pos;
                while let Some(b) = self.peek_byte() {
                    if b == b'}' {
                        break;
                    }
                    self.pos += 1;
                }
                let hex = &self.src[hex_start..self.pos];
                if self.peek_byte() == Some(b'}') {
                    self.pos += 1;
                }
                let code = u32::from_str_radix(hex, 16).ok().and_then(char::from_u32);
                if code.is_none() {
                    self.diags.push(Diagnostic::error(
                        "E0005",
                        "invalid unicode escape sequence",
                        self.span(esc_start, self.pos),
                    ));
                }
                code
            }
            other => {
                self.diags.push(Diagnostic::error(
                    "E0005",
                    format!("unknown escape sequence `\\{}`", other),
                    self.span(esc_start, self.pos),
                ));
                Some(other)
            }
        }
    }

    fn lex_char(&mut self, start: usize) {
        self.pos += 1; // opening '
        if self.peek_byte() == Some(b'\'') {
            self.pos += 1;
            self.diags.push(Diagnostic::error(
                "E0006",
                "empty character literal",
                self.span(start, self.pos),
            ));
            self.push_token(TokenKind::CharLit('\0'), start, self.pos);
            return;
        }
        let ch = match self.peek_byte() {
            Some(b'\\') => {
                let esc_start = self.pos;
                self.pos += 1;
                self.lex_escape(esc_start).unwrap_or('\0')
            }
            Some(_) => self.bump_char().unwrap_or('\0'),
            None => {
                self.diags.push(Diagnostic::error(
                    "E0006",
                    "unterminated character literal",
                    self.span(start, self.pos),
                ));
                self.push_token(TokenKind::CharLit('\0'), start, self.pos);
                return;
            }
        };

        if self.peek_byte() == Some(b'\'') {
            self.pos += 1;
            self.push_token(TokenKind::CharLit(ch), start, self.pos);
        } else {
            while let Some(b) = self.peek_byte() {
                if b == b'\'' || b == b'\n' {
                    break;
                }
                self.bump_char();
            }
            if self.peek_byte() == Some(b'\'') {
                self.pos += 1;
            }
            self.diags.push(Diagnostic::error(
                "E0006",
                "unterminated or multi-character literal",
                self.span(start, self.pos),
            ));
            self.push_token(TokenKind::CharLit(ch), start, self.pos);
        }
    }

    fn lex_string(&mut self, start: usize, continuing_interp: bool) {
        if !continuing_interp {
            self.pos += 1; // opening "
        }
        let mut buf = String::new();
        while self.pos < self.bytes.len() {
            match self.peek_byte() {
                Some(b'"') => {
                    self.pos += 1;
                    let kind = if continuing_interp {
                        TokenKind::StringEnd(buf)
                    } else {
                        TokenKind::StringLit(buf)
                    };
                    self.push_token(kind, start, self.pos);
                    return;
                }
                Some(b'\\') => {
                    let esc_start = self.pos;
                    self.pos += 1;
                    if self.peek_byte() == Some(b'(') {
                        self.pos += 1;
                        let kind = if continuing_interp {
                            TokenKind::StringMid(buf)
                        } else {
                            TokenKind::StringStart(buf)
                        };
                        self.push_token(kind, start, self.pos);
                        self.modes.push(LexMode::Interpolation { paren_depth: 0 });
                        return;
                    } else if let Some(ch) = self.lex_escape(esc_start) {
                        buf.push(ch);
                    }
                }
                Some(b'\n') => {
                    self.diags.push(Diagnostic::error(
                        "E0007",
                        "unterminated string literal",
                        self.span(start, self.pos),
                    ));
                    let kind = if continuing_interp {
                        TokenKind::StringEnd(buf)
                    } else {
                        TokenKind::StringLit(buf)
                    };
                    self.push_token(kind, start, self.pos);
                    return;
                }
                Some(_) => {
                    if let Some(ch) = self.bump_char() {
                        buf.push(ch);
                    }
                }
                None => break,
            }
        }

        self.diags.push(Diagnostic::error(
            "E0007",
            "unterminated string literal",
            self.span(start, self.pos),
        ));
        let kind = if continuing_interp {
            TokenKind::StringEnd(buf)
        } else {
            TokenKind::StringLit(buf)
        };
        self.push_token(kind, start, self.pos);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::SourceMap;

    fn lex_kinds(src: &str) -> (Vec<TokenKind>, DiagnosticBag) {
        let mut sm = SourceMap::new();
        let fid = sm.add_file("test.swan", src);
        let mut interner = StringInterner::new();
        let mut diags = DiagnosticBag::new();
        let tokens = lex(fid, src, &mut interner, &mut diags);
        (tokens.into_iter().map(|t| t.kind).collect(), diags)
    }

    #[test]
    fn lexes_factorial_and_elides_newlines() {
        let src = "factorial(n: Int) -> Int {\n    if n <= 1 {\n        return 1\n    }\n    n * factorial(n - 1)\n}\n";
        let (kinds, diags) = lex_kinds(src);
        assert!(!diags.has_errors());
        assert!(kinds.contains(&TokenKind::Arrow));
        assert!(kinds.contains(&TokenKind::Return));
        assert!(kinds.contains(&TokenKind::Newline));
    }

    #[test]
    fn lexes_string_interpolation_with_nested_parens() {
        let src = r#""Hello, \(name)! Sum: \(add(1, 2))""#;
        let (kinds, diags) = lex_kinds(src);
        assert!(!diags.has_errors());
        assert_eq!(kinds[0], TokenKind::StringStart("Hello, ".into()));
        assert_eq!(kinds[2], TokenKind::StringMid("! Sum: ".into()));
        assert_eq!(kinds[9], TokenKind::StringEnd("".into()));
    }

    #[test]
    fn lexes_nested_block_comments() {
        let src = "/* outer /* inner */ still comment */ x := 1";
        let (kinds, diags) = lex_kinds(src);
        assert!(!diags.has_errors());
        assert!(matches!(kinds[0], TokenKind::Ident(_)));
        assert_eq!(kinds[1], TokenKind::ColonEq);
        assert_eq!(kinds[2], TokenKind::IntLit(1));
    }

    #[test]
    fn reports_unterminated_string() {
        let (_kinds, diags) = lex_kinds("\"hello");
        assert!(diags.has_errors());
    }
}
