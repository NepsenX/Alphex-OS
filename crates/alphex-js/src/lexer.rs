//! Tokenizer for the Alphex JavaScript subset.

use crate::JsError;

/// Reserved words recognized by the lexer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Keyword {
    /// `var`
    Var,
    /// `let`
    Let,
    /// `const`
    Const,
    /// `function`
    Function,
    /// `return`
    Return,
    /// `if`
    If,
    /// `else`
    Else,
    /// `while`
    While,
    /// `do`
    Do,
    /// `for`
    For,
    /// `break`
    Break,
    /// `continue`
    Continue,
    /// `true`
    True,
    /// `false`
    False,
    /// `null`
    Null,
    /// `undefined`
    Undefined,
    /// `typeof`
    Typeof,
    /// `void`
    Void,
    /// `throw`
    Throw,
    /// `try`
    Try,
    /// `catch`
    Catch,
    /// `finally`
    Finally,
    /// `this`
    This,
    /// `new`
    New,
}

impl Keyword {
    /// Maps an identifier text to its keyword, if any.
    fn from_str(text: &str) -> Option<Self> {
        Some(match text {
            "var" => Self::Var,
            "let" => Self::Let,
            "const" => Self::Const,
            "function" => Self::Function,
            "return" => Self::Return,
            "if" => Self::If,
            "else" => Self::Else,
            "while" => Self::While,
            "do" => Self::Do,
            "for" => Self::For,
            "break" => Self::Break,
            "continue" => Self::Continue,
            "true" => Self::True,
            "false" => Self::False,
            "null" => Self::Null,
            "undefined" => Self::Undefined,
            "typeof" => Self::Typeof,
            "void" => Self::Void,
            "throw" => Self::Throw,
            "try" => Self::Try,
            "catch" => Self::Catch,
            "finally" => Self::Finally,
            "this" => Self::This,
            "new" => Self::New,
            _ => return None,
        })
    }

    /// Returns the source spelling of this keyword.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Var => "var",
            Self::Let => "let",
            Self::Const => "const",
            Self::Function => "function",
            Self::Return => "return",
            Self::If => "if",
            Self::Else => "else",
            Self::While => "while",
            Self::Do => "do",
            Self::For => "for",
            Self::Break => "break",
            Self::Continue => "continue",
            Self::True => "true",
            Self::False => "false",
            Self::Null => "null",
            Self::Undefined => "undefined",
            Self::Typeof => "typeof",
            Self::Void => "void",
            Self::Throw => "throw",
            Self::Try => "try",
            Self::Catch => "catch",
            Self::Finally => "finally",
            Self::This => "this",
            Self::New => "new",
        }
    }
}

/// Punctuation and operator tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Punct {
    /// `(`
    LParen,
    /// `)`
    RParen,
    /// `{`
    LBrace,
    /// `}`
    RBrace,
    /// `[`
    LBracket,
    /// `]`
    RBracket,
    /// `;`
    Semicolon,
    /// `,`
    Comma,
    /// `.`
    Dot,
    /// `:`
    Colon,
    /// `?`
    Question,
    /// `+`
    Plus,
    /// `-`
    Minus,
    /// `*`
    Star,
    /// `/`
    Slash,
    /// `%`
    Percent,
    /// `**`
    StarStar,
    /// `!`
    Bang,
    /// `~`
    Tilde,
    /// `=`
    Eq,
    /// `==`
    EqEq,
    /// `===`
    EqEqEq,
    /// `!=`
    BangEq,
    /// `!==`
    BangEqEq,
    /// `<`
    Lt,
    /// `<=`
    LtEq,
    /// `>`
    Gt,
    /// `>=`
    GtEq,
    /// `&&`
    AndAnd,
    /// `||`
    OrOr,
    /// `??`
    QuestionQuestion,
    /// `&`
    Amp,
    /// `|`
    Pipe,
    /// `^`
    Caret,
    /// `<<`
    Shl,
    /// `>>`
    Shr,
    /// `>>>`
    UShr,
    /// `+=`
    PlusEq,
    /// `-=`
    MinusEq,
    /// `*=`
    StarEq,
    /// `/=`
    SlashEq,
    /// `%=`
    PercentEq,
    /// `++`
    PlusPlus,
    /// `--`
    MinusMinus,
    /// `=>`
    Arrow,
}

/// A token kind.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum TokenKind {
    /// Numeric literal.
    Number(f64),
    /// String literal (escapes already decoded).
    String(String),
    /// Identifier that is not a keyword.
    Ident(String),
    /// Reserved word.
    Keyword(Keyword),
    /// Punctuation or operator.
    Punct(Punct),
    /// End of input.
    Eof,
}

/// A token with its 1-based source line.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Token {
    /// Token payload.
    pub(crate) kind: TokenKind,
    /// 1-based line on which the token starts.
    pub(crate) line: usize,
}

/// Tokenizes `source` into a vector ending with [`TokenKind::Eof`].
pub(crate) fn lex(source: &str) -> Result<Vec<Token>, JsError> {
    let mut lexer = Lexer {
        chars: source.chars().collect(),
        pos: 0,
        line: 1,
        tokens: Vec::new(),
    };
    lexer.run()?;
    Ok(lexer.tokens)
}

struct Lexer {
    chars: Vec<char>,
    pos: usize,
    line: usize,
    tokens: Vec<Token>,
}

fn syntax_error(line: usize, message: impl Into<String>) -> JsError {
    JsError::Syntax {
        line,
        message: message.into(),
    }
}

impl Lexer {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += 1;
        if ch == '\n' {
            self.line += 1;
        }
        Some(ch)
    }

    fn push(&mut self, kind: TokenKind, line: usize) {
        self.tokens.push(Token { kind, line });
    }

    fn run(&mut self) -> Result<(), JsError> {
        loop {
            self.skip_trivia()?;
            let line = self.line;
            let Some(ch) = self.peek() else {
                self.push(TokenKind::Eof, line);
                return Ok(());
            };
            if ch.is_ascii_digit() || (ch == '.' && self.peek_at(1).is_some_and(|c| c.is_ascii_digit()))
            {
                let number = self.lex_number()?;
                self.push(TokenKind::Number(number), line);
                continue;
            }
            if ch == '"' || ch == '\'' {
                let text = self.lex_string()?;
                self.push(TokenKind::String(text), line);
                continue;
            }
            if ch == '`' {
                return Err(syntax_error(
                    line,
                    "template literals are not supported by this JavaScript subset",
                ));
            }
            if is_ident_start(ch) {
                let ident = self.lex_ident();
                let kind = match Keyword::from_str(&ident) {
                    Some(keyword) => TokenKind::Keyword(keyword),
                    None => TokenKind::Ident(ident),
                };
                self.push(kind, line);
                continue;
            }
            if let Some(punct) = self.lex_punct() {
                self.push(TokenKind::Punct(punct), line);
                continue;
            }
            return Err(syntax_error(line, format!("unexpected character `{ch}`")));
        }
    }

    fn skip_trivia(&mut self) -> Result<(), JsError> {
        loop {
            match self.peek() {
                Some(c) if c.is_whitespace() => {
                    self.bump();
                }
                Some('/') if self.peek_at(1) == Some('/') => {
                    while let Some(c) = self.peek() {
                        if c == '\n' {
                            break;
                        }
                        self.bump();
                    }
                }
                Some('/') if self.peek_at(1) == Some('*') => {
                    let start_line = self.line;
                    self.bump();
                    self.bump();
                    let mut closed = false;
                    while let Some(c) = self.bump() {
                        if c == '*' && self.peek() == Some('/') {
                            self.bump();
                            closed = true;
                            break;
                        }
                    }
                    if !closed {
                        return Err(syntax_error(start_line, "unterminated block comment"));
                    }
                }
                _ => return Ok(()),
            }
        }
    }

    fn lex_ident(&mut self) -> String {
        let mut out = String::new();
        while let Some(c) = self.peek() {
            if is_ident_continue(c) {
                out.push(c);
                self.bump();
            } else {
                break;
            }
        }
        out
    }

    fn lex_number(&mut self) -> Result<f64, JsError> {
        let line = self.line;
        let start = self.pos;
        if self.peek() == Some('0') && matches!(self.peek_at(1), Some('x' | 'X')) {
            self.bump();
            self.bump();
            let hex_start = self.pos;
            while self.peek().is_some_and(|c| c.is_ascii_hexdigit()) {
                self.bump();
            }
            if self.pos == hex_start {
                return Err(syntax_error(line, "invalid hexadecimal literal"));
            }
            let text: String = self.chars[hex_start..self.pos].iter().collect();
            let value = u64::from_str_radix(&text, 16)
                .map_err(|_| syntax_error(line, "invalid hexadecimal literal"))?;
            return Ok(value as f64);
        }
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.bump();
        }
        if self.peek() == Some('.') {
            self.bump();
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.bump();
            }
        }
        if matches!(self.peek(), Some('e' | 'E')) {
            self.bump();
            if matches!(self.peek(), Some('+' | '-')) {
                self.bump();
            }
            let exp_start = self.pos;
            while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                self.bump();
            }
            if self.pos == exp_start {
                return Err(syntax_error(line, "invalid numeric exponent"));
            }
        }
        if self.peek().is_some_and(is_ident_start) {
            return Err(syntax_error(line, "identifier directly after number"));
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        text.parse::<f64>()
            .map_err(|_| syntax_error(line, format!("invalid numeric literal `{text}`")))
    }

    fn lex_escape(&mut self, line: usize) -> Result<char, JsError> {
        let Some(c) = self.bump() else {
            return Err(syntax_error(line, "unterminated string escape"));
        };
        Ok(match c {
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'b' => '\u{0008}',
            'f' => '\u{000C}',
            'v' => '\u{000B}',
            '0' => '\0',
            '\\' => '\\',
            '\'' => '\'',
            '"' => '"',
            '`' => '`',
            '\n' => '\n',
            'x' => {
                let mut value = 0u32;
                for _ in 0..2 {
                    let Some(d) = self.bump().and_then(|c| c.to_digit(16)) else {
                        return Err(syntax_error(line, "invalid \\x escape"));
                    };
                    value = value * 16 + d;
                }
                char::from_u32(value).unwrap_or('\u{FFFD}')
            }
            'u' => {
                if self.peek() == Some('{') {
                    self.bump();
                    let mut value = 0u32;
                    let mut digits = 0;
                    while let Some(d) = self.peek().and_then(|c| c.to_digit(16)) {
                        if digits >= 6 {
                            return Err(syntax_error(line, "invalid \\u{} escape"));
                        }
                        value = value.saturating_mul(16).saturating_add(d);
                        digits += 1;
                        self.bump();
                    }
                    if digits == 0 || self.peek() != Some('}') {
                        return Err(syntax_error(line, "invalid \\u{} escape"));
                    }
                    self.bump();
                    char::from_u32(value).ok_or_else(|| syntax_error(line, "invalid \\u{} escape"))?
                } else {
                    let mut value = 0u32;
                    for _ in 0..4 {
                        let Some(d) = self.bump().and_then(|c| c.to_digit(16)) else {
                            return Err(syntax_error(line, "invalid \\u escape"));
                        };
                        value = value * 16 + d;
                    }
                    char::from_u32(value).unwrap_or('\u{FFFD}')
                }
            }
            other => other,
        })
    }

    fn lex_string(&mut self) -> Result<String, JsError> {
        let line = self.line;
        let quote = self.bump().expect("caller checked quote");
        let mut out = String::new();
        loop {
            let Some(c) = self.bump() else {
                return Err(syntax_error(line, "unterminated string literal"));
            };
            if c == quote {
                return Ok(out);
            }
            if c == '\n' {
                return Err(syntax_error(line, "unterminated string literal"));
            }
            if c == '\\' {
                out.push(self.lex_escape(line)?);
            } else {
                out.push(c);
            }
        }
    }

    fn lex_punct(&mut self) -> Option<Punct> {
        let rest = &self.chars[self.pos..];
        let three: String = rest.iter().take(3).collect();
        let two: String = rest.iter().take(2).collect();
        let (punct, len) = match three.as_str() {
            "===" => (Punct::EqEqEq, 3),
            "!==" => (Punct::BangEqEq, 3),
            ">>>" => (Punct::UShr, 3),
            _ => match two.as_str() {
                "**" => (Punct::StarStar, 2),
                "==" => (Punct::EqEq, 2),
                "!=" => (Punct::BangEq, 2),
                "<=" => (Punct::LtEq, 2),
                ">=" => (Punct::GtEq, 2),
                "&&" => (Punct::AndAnd, 2),
                "||" => (Punct::OrOr, 2),
                "??" => (Punct::QuestionQuestion, 2),
                "+=" => (Punct::PlusEq, 2),
                "-=" => (Punct::MinusEq, 2),
                "*=" => (Punct::StarEq, 2),
                "/=" => (Punct::SlashEq, 2),
                "%=" => (Punct::PercentEq, 2),
                "++" => (Punct::PlusPlus, 2),
                "--" => (Punct::MinusMinus, 2),
                "=>" => (Punct::Arrow, 2),
                "<<" => (Punct::Shl, 2),
                ">>" => (Punct::Shr, 2),
                _ => match rest.first().copied()? {
                    '(' => (Punct::LParen, 1),
                    ')' => (Punct::RParen, 1),
                    '{' => (Punct::LBrace, 1),
                    '}' => (Punct::RBrace, 1),
                    '[' => (Punct::LBracket, 1),
                    ']' => (Punct::RBracket, 1),
                    ';' => (Punct::Semicolon, 1),
                    ',' => (Punct::Comma, 1),
                    '.' => (Punct::Dot, 1),
                    ':' => (Punct::Colon, 1),
                    '?' => (Punct::Question, 1),
                    '+' => (Punct::Plus, 1),
                    '-' => (Punct::Minus, 1),
                    '*' => (Punct::Star, 1),
                    '/' => (Punct::Slash, 1),
                    '%' => (Punct::Percent, 1),
                    '!' => (Punct::Bang, 1),
                    '~' => (Punct::Tilde, 1),
                    '=' => (Punct::Eq, 1),
                    '<' => (Punct::Lt, 1),
                    '>' => (Punct::Gt, 1),
                    '&' => (Punct::Amp, 1),
                    '|' => (Punct::Pipe, 1),
                    '^' => (Punct::Caret, 1),
                    _ => return None,
                },
            },
        };
        for _ in 0..len {
            self.bump();
        }
        Some(punct)
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == '$'
}

fn is_ident_continue(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}
