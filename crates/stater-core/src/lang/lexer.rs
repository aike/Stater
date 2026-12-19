use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TimeUnit {
    Bars,
    Beats,
    Steps,
    Ms,
    Seconds,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Ident(String),
    Int(i64),
    Float(f64),
    Str(String),
    Time(f64, TimeUnit),
    Rate(u32, u32),
    Pitch { letter: char, accidental: i8, octave: i32 },
    /// `c4'm7`：音名＋オクターブ ' 和音の種類
    ChordSym { letter: char, accidental: i8, octave: i32, quality: String },
    MidiNote(u8),
    Tilde, // ~ rest

    True,
    False,
    And,
    Or,
    Not,

    Pipe,       // |>
    FatArrow,   // =>
    Colon,      // :
    Comma,      // ,
    Dot,        // .
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    EqEq,
    NotEq,
    Gt,
    Lt,
    Ge,
    Le,
    Eq, // = (used in let)
    Plus,
    Minus,
    Star,
    Slash,
    Percent,

    Eof,
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}", self)
    }
}

#[derive(Debug, Clone)]
pub struct SpannedToken {
    pub tok: Token,
    pub line: usize,
    /// ソース上のバイト位置（半開区間 [start, end)）
    pub start: usize,
    pub end: usize,
}

pub struct Lexer<'a> {
    src: &'a [u8],
    pos: usize,
    line: usize,
}

#[derive(Debug)]
pub struct LexError {
    pub message: String,
    pub line: usize,
    /// エラー位置（バイト）
    pub pos: usize,
}

impl fmt::Display for LexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}
impl std::error::Error for LexError {}

impl<'a> Lexer<'a> {
    pub fn new(src: &'a str) -> Self {
        Lexer { src: src.as_bytes(), pos: 0, line: 1 }
    }

    fn peek_ch(&self) -> Option<u8> {
        self.src.get(self.pos).copied()
    }

    fn peek_ch_at(&self, off: usize) -> Option<u8> {
        self.src.get(self.pos + off).copied()
    }

    fn advance(&mut self) -> Option<u8> {
        let c = self.peek_ch();
        if let Some(b) = c {
            self.pos += 1;
            if b == b'\n' {
                self.line += 1;
            }
        }
        c
    }

    fn skip_ws_and_comments(&mut self) {
        loop {
            match self.peek_ch() {
                Some(b) if b == b' ' || b == b'\t' || b == b'\r' || b == b'\n' => {
                    self.advance();
                }
                Some(b'/') if self.peek_ch_at(1) == Some(b'/') => {
                    while let Some(b) = self.peek_ch() {
                        if b == b'\n' {
                            break;
                        }
                        self.advance();
                    }
                }
                Some(b'/') if self.peek_ch_at(1) == Some(b'*') => {
                    self.advance();
                    self.advance();
                    loop {
                        match self.peek_ch() {
                            None => break,
                            Some(b'*') if self.peek_ch_at(1) == Some(b'/') => {
                                self.advance();
                                self.advance();
                                break;
                            }
                            _ => {
                                self.advance();
                            }
                        }
                    }
                }
                _ => break,
            }
        }
    }

    pub fn tokenize(self) -> Result<Vec<SpannedToken>, LexError> {
        let (toks, err) = self.tokenize_partial();
        match err {
            Some(e) => Err(e),
            None => Ok(toks),
        }
    }

    /// エラーがあっても読み飛ばして最後まで続け、トークン列と最初のエラーを返す（末尾は常に Eof）。
    pub fn tokenize_partial(mut self) -> (Vec<SpannedToken>, Option<LexError>) {
        let mut out = Vec::new();
        let mut first_err: Option<LexError> = None;
        loop {
            self.skip_ws_and_comments();
            let line = self.line;
            let start = self.pos;
            let Some(c) = self.peek_ch() else {
                out.push(SpannedToken { tok: Token::Eof, line, start, end: start });
                return (out, first_err);
            };
            match self.next_token(c, line) {
                Ok(tok) => out.push(SpannedToken { tok, line, start, end: self.pos }),
                Err(mut e) => {
                    // 最初のエラーを記録し、1 バイト以上読み飛ばして続ける
                    e.pos = start;
                    first_err.get_or_insert(e);
                    if self.pos == start {
                        self.advance();
                    }
                    // UTF-8 の途中で止まらないようにする
                    while self.pos < self.src.len() && (self.src[self.pos] & 0xC0) == 0x80 {
                        self.pos += 1;
                    }
                }
            }
        }
    }

    fn next_token(&mut self, c: u8, line: usize) -> Result<Token, LexError> {
        {
            let tok = match c {
                b'(' => { self.advance(); Token::LParen }
                b')' => { self.advance(); Token::RParen }
                b'{' => { self.advance(); Token::LBrace }
                b'}' => { self.advance(); Token::RBrace }
                b'[' => { self.advance(); Token::LBracket }
                b']' => { self.advance(); Token::RBracket }
                b',' => { self.advance(); Token::Comma }
                b':' => { self.advance(); Token::Colon }
                b'.' => {
                    // could be start of a float like .5 -- not supported; always a Dot
                    self.advance();
                    Token::Dot
                }
                b'~' => { self.advance(); Token::Tilde }
                b'+' => { self.advance(); Token::Plus }
                b'-' => { self.advance(); Token::Minus }
                b'*' => { self.advance(); Token::Star }
                b'%' => { self.advance(); Token::Percent }
                b'=' => {
                    self.advance();
                    if self.peek_ch() == Some(b'=') {
                        self.advance();
                        Token::EqEq
                    } else if self.peek_ch() == Some(b'>') {
                        self.advance();
                        Token::FatArrow
                    } else {
                        Token::Eq
                    }
                }
                b'>' => {
                    self.advance();
                    if self.peek_ch() == Some(b'=') {
                        self.advance();
                        Token::Ge
                    } else {
                        Token::Gt
                    }
                }
                b'<' => {
                    self.advance();
                    if self.peek_ch() == Some(b'=') {
                        self.advance();
                        Token::Le
                    } else {
                        Token::Lt
                    }
                }
                b'!' => {
                    self.advance();
                    if self.peek_ch() == Some(b'=') {
                        self.advance();
                        Token::NotEq
                    } else {
                        return Err(LexError { message: "expected '!='".into(), line, pos: 0 });
                    }
                }
                b'|' => {
                    self.advance();
                    if self.peek_ch() == Some(b'>') {
                        self.advance();
                        Token::Pipe
                    } else {
                        return Err(LexError { message: "expected '|>'".into(), line, pos: 0 });
                    }
                }
                b'"' => self.lex_string(line)?,
                b'0'..=b'9' => self.lex_number(line)?,
                b'a'..=b'z' | b'A'..=b'Z' | b'_' => self.lex_ident(line)?,
                b'/' => {
                    self.advance();
                    Token::Slash
                }
                other => {
                    return Err(LexError {
                        message: format!("unexpected character '{}'", other as char),
                        line,
                        pos: 0,
                    });
                }
            };
            Ok(tok)
        }
    }

    fn lex_string(&mut self, line: usize) -> Result<Token, LexError> {
        self.advance(); // consume opening quote
        let mut s = String::new();
        loop {
            match self.advance() {
                None => return Err(LexError { message: "unterminated string".into(), line, pos: 0 }),
                Some(b'"') => break,
                Some(b'\\') => {
                    if let Some(esc) = self.advance() {
                        s.push(match esc {
                            b'n' => '\n',
                            b't' => '\t',
                            b'"' => '"',
                            b'\\' => '\\',
                            other => other as char,
                        });
                    }
                }
                Some(b) => s.push(b as char),
            }
        }
        Ok(Token::Str(s))
    }

    fn lex_number(&mut self, line: usize) -> Result<Token, LexError> {
        let start = self.pos;
        while matches!(self.peek_ch(), Some(b'0'..=b'9')) {
            self.advance();
        }
        let mut is_float = false;
        if self.peek_ch() == Some(b'.') && matches!(self.peek_ch_at(1), Some(b'0'..=b'9')) {
            is_float = true;
            self.advance();
            while matches!(self.peek_ch(), Some(b'0'..=b'9')) {
                self.advance();
            }
        }
        let num_str = std::str::from_utf8(&self.src[start..self.pos]).unwrap();

        // rate literal: <int> "/" <int>  (no float numerator/denominator, no surrounding space)
        if !is_float && self.peek_ch() == Some(b'/') && matches!(self.peek_ch_at(1), Some(b'0'..=b'9')) {
            self.advance(); // consume '/'
            let den_start = self.pos;
            while matches!(self.peek_ch(), Some(b'0'..=b'9')) {
                self.advance();
            }
            let den_str = std::str::from_utf8(&self.src[den_start..self.pos]).unwrap();
            let num: u32 = num_str.parse().map_err(|_| LexError { message: "bad rate numerator".into(), line, pos: 0 })?;
            let den: u32 = den_str.parse().map_err(|_| LexError { message: "bad rate denominator".into(), line, pos: 0 })?;
            return Ok(Token::Rate(num, den));
        }

        // time literal: number immediately followed by a unit word
        if matches!(self.peek_ch(), Some(b'a'..=b'z') | Some(b'A'..=b'Z')) {
            let word_start = self.pos;
            while matches!(self.peek_ch(), Some(b'a'..=b'z') | Some(b'A'..=b'Z')) {
                self.advance();
            }
            let word = std::str::from_utf8(&self.src[word_start..self.pos]).unwrap();
            let unit = match word {
                "bars" | "bar" => TimeUnit::Bars,
                "beats" | "beat" => TimeUnit::Beats,
                "steps" | "step" => TimeUnit::Steps,
                "ms" => TimeUnit::Ms,
                "s" => TimeUnit::Seconds,
                _ => {
                    return Err(LexError {
                        message: format!("unknown time unit '{}'", word),
                        line,
                        pos: 0,
                    });
                }
            };
            let value: f64 = num_str.parse().map_err(|_| LexError { message: "bad number".into(), line, pos: 0 })?;
            return Ok(Token::Time(value, unit));
        }

        if is_float {
            let v: f64 = num_str.parse().map_err(|_| LexError { message: "bad float".into(), line, pos: 0 })?;
            Ok(Token::Float(v))
        } else {
            let v: i64 = num_str.parse().map_err(|_| LexError { message: "bad int".into(), line, pos: 0 })?;
            Ok(Token::Int(v))
        }
    }

    fn lex_ident(&mut self, line: usize) -> Result<Token, LexError> {
        let start = self.pos;
        while matches!(self.peek_ch(), Some(b'a'..=b'z') | Some(b'A'..=b'Z') | Some(b'0'..=b'9') | Some(b'_')) {
            self.advance();
        }
        let mut word = std::str::from_utf8(&self.src[start..self.pos]).unwrap().to_string();
        // g#4：# のシャープ（s と同じ）
        if word.len() == 1
            && matches!(word.as_bytes()[0].to_ascii_lowercase(), b'a'..=b'g')
            && self.peek_ch() == Some(b'#')
            && matches!(self.peek_ch_at(1), Some(b'0'..=b'9') | Some(b'-'))
        {
            self.advance();
            let o = self.pos;
            if self.peek_ch() == Some(b'-') {
                self.advance();
            }
            while matches!(self.peek_ch(), Some(b'0'..=b'9')) {
                self.advance();
            }
            word = format!("{}s{}", word, std::str::from_utf8(&self.src[o..self.pos]).unwrap());
        }

        match word.as_str() {
            "true" => return Ok(Token::True),
            "false" => return Ok(Token::False),
            "and" => return Ok(Token::And),
            "or" => return Ok(Token::Or),
            "not" => return Ok(Token::Not),
            _ => {}
        }

        if let Some(tok) = try_pitch(&word) {
            // c4'm7：和音の種類（英数字と #）
            if self.peek_ch() == Some(b'\'') {
                self.advance();
                let q = self.pos;
                while matches!(self.peek_ch(), Some(b'a'..=b'z') | Some(b'A'..=b'Z') | Some(b'0'..=b'9') | Some(b'#')) {
                    self.advance();
                }
                let quality = std::str::from_utf8(&self.src[q..self.pos]).unwrap().to_string();
                if quality.is_empty() {
                    return Err(LexError { message: format!("{word}': write the chord after ', e.g. {word}'maj or {word}'m7"), line, pos: 0 });
                }
                let Token::Pitch { letter, accidental, octave } = tok else { unreachable!() };
                return Ok(Token::ChordSym { letter, accidental, octave, quality });
            }
            return Ok(tok);
        }
        if let Some(tok) = try_midi(&word) {
            return Ok(tok);
        }

        let _ = line;
        Ok(Token::Ident(word))
    }
}

fn try_pitch(word: &str) -> Option<Token> {
    let bytes = word.as_bytes();
    if bytes.is_empty() {
        return None;
    }
    let letter = bytes[0].to_ascii_lowercase();
    if !(b'a'..=b'g').contains(&letter) {
        return None;
    }
    let mut idx = 1;
    let mut accidental: i8 = 0;
    if idx < bytes.len() {
        let c = bytes[idx].to_ascii_lowercase();
        if c == b's' {
            accidental = 1;
            idx += 1;
        } else if c == b'b' {
            accidental = -1;
            idx += 1;
        }
    }
    if idx >= bytes.len() {
        return None; // no octave digits -> not a pitch, treat as identifier
    }
    let oct_start = idx;
    let mut neg = false;
    if bytes.get(idx) == Some(&b'-') {
        neg = true;
        idx += 1;
    }
    let digits_start = idx;
    while idx < bytes.len() && bytes[idx].is_ascii_digit() {
        idx += 1;
    }
    if idx == digits_start || idx != bytes.len() {
        return None; // trailing garbage or no digits -> not a pitch
    }
    let oct_str = &word[oct_start + if neg { 1 } else { 0 }..idx];
    let octave: i32 = oct_str.parse().ok()?;
    let octave = if neg { -octave } else { octave };
    Some(Token::Pitch { letter: letter as char, accidental, octave })
}

fn try_midi(word: &str) -> Option<Token> {
    let bytes = word.as_bytes();
    if bytes.len() < 2 || bytes[0].to_ascii_lowercase() != b'n' {
        return None;
    }
    if !bytes[1..].iter().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u32 = word[1..].parse().ok()?;
    if n > 127 {
        return None;
    }
    Some(Token::MidiNote(n as u8))
}

pub fn pitch_to_midi(letter: char, accidental: i8, octave: i32) -> i32 {
    let base = match letter {
        'c' => 0,
        'd' => 2,
        'e' => 4,
        'f' => 5,
        'g' => 7,
        'a' => 9,
        'b' => 11,
        _ => 0,
    };
    (octave + 1) * 12 + base + accidental as i32
}

pub fn midi_to_hz(midi: i32) -> f64 {
    440.0 * 2f64.powf((midi as f64 - 69.0) / 12.0)
}
