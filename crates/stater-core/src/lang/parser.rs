use std::fmt;

use crate::lang::ast::*;
use crate::lang::lexer::{pitch_to_midi, Lexer, SpannedToken, TimeUnit, Token};

#[derive(Debug, Clone)]
pub struct ParseError {
    pub message: String,
    pub line: usize,
    /// エラー位置（バイト、半開区間）
    pub start: usize,
    pub end: usize,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.message)
    }
}
impl std::error::Error for ParseError {}

type PResult<T> = Result<T, ParseError>;

/// ファイル全体を解析し、`def lane` を展開する（ファイルをそのまま鳴らすとき）
/// `rate:` を省略したときの既定（16 分音符）
pub const DEFAULT_RATE: (u32, u32) = (1, 16);

/// `voice` を省略したときの既定：`osc.sine(freq: note.hz) |> eg.perc(decay: 0.2) |> gain(0.3) |> out`。
/// 音名のないステップは A4（440Hz）で鳴る（`VoiceOpts::hit_note`）
fn default_voice(span: Span) -> Pipeline {
    let node = |ns: Option<&str>, name: &str, args: Vec<Arg>| NodeExpr {
        namespace: ns.map(str::to_string),
        name: name.to_string(),
        args,
        line: 0,
        span,
        tag: String::new(),
    };
    let hz = Expr::Member(Box::new(Expr::Ident("note".into())), "hz".into());
    Pipeline(vec![
        node(Some("osc"), "sine", vec![Arg::Named("freq".into(), hz)]),
        node(Some("eg"), "perc", vec![Arg::Named("decay".into(), Expr::Num(0.2))]),
        node(None, "gain", vec![Arg::Positional(Expr::Num(0.3))]),
        node(None, "out", vec![]),
    ])
}

pub fn parse_source(src: &str) -> Result<Program, String> {
    let mut p = parse_source_spanned(src).map_err(|e| e.to_string())?;
    crate::lang::expand::expand_program(&mut p)?;
    Ok(p)
}

/// エラー位置（バイト範囲）付きで解析する。
pub fn parse_source_spanned(src: &str) -> Result<Program, ParseError> {
    let toks = Lexer::new(src).tokenize().map_err(lex_to_parse_error)?;
    let mut p = Parser::new(toks);
    p.parse_program()
}

/// ライブコマンド（`goto(...)` / `fadeto(...)`）を 1 つ解析する。
pub fn parse_command(src: &str) -> Result<TransitionCall, ParseError> {
    let toks = Lexer::new(src).tokenize().map_err(lex_to_parse_error)?;
    let mut p = Parser::new(toks);
    let call = p.parse_transition_call()?;
    if !matches!(p.peek(), Token::Eof) {
        return Err(p.err(format!("unexpected {:?} after command", p.peek())));
    }
    Ok(call)
}

fn lex_to_parse_error(e: crate::lang::lexer::LexError) -> ParseError {
    ParseError { message: e.message, line: e.line, start: e.pos, end: e.pos + 1 }
}

pub struct Parser {
    toks: Vec<SpannedToken>,
    pos: usize,
    /// `def lane` の本体を読んでいる間：引数の名前と、設定に書いた引数の記録
    def_params: Option<Vec<String>>,
    bound_settings: Vec<(String, String)>,
}

impl Parser {
    pub fn new(toks: Vec<SpannedToken>) -> Self {
        Parser { toks, pos: 0, def_params: None, bound_settings: Vec::new() }
    }

    fn peek(&self) -> &Token {
        &self.toks[self.pos].tok
    }

    fn peek_at(&self, off: usize) -> &Token {
        self.toks
            .get(self.pos + off)
            .map(|t| &t.tok)
            .unwrap_or(&Token::Eof)
    }

    fn line(&self) -> usize {
        self.toks[self.pos].line
    }

    fn advance(&mut self) -> Token {
        let t = self.toks[self.pos].tok.clone();
        if self.pos + 1 < self.toks.len() {
            self.pos += 1;
        }
        t
    }

    fn err(&self, msg: impl Into<String>) -> ParseError {
        let t = &self.toks[self.pos];
        ParseError { message: msg.into(), line: t.line, start: t.start, end: t.end.max(t.start + 1) }
    }

    fn check_ident(&self, s: &str) -> bool {
        matches!(self.peek(), Token::Ident(n) if n == s)
    }

    fn expect(&mut self, tok: Token) -> PResult<()> {
        if std::mem::discriminant(self.peek()) == std::mem::discriminant(&tok) {
            self.advance();
            Ok(())
        } else {
            Err(self.err(format!("expected {:?}, found {:?}", tok, self.peek())))
        }
    }

    fn expect_ident(&mut self) -> PResult<String> {
        if let Token::Ident(s) = self.peek().clone() {
            self.advance();
            Ok(s)
        } else {
            Err(self.err(format!("expected identifier, found {:?}", self.peek())))
        }
    }

    fn parse_number(&mut self) -> PResult<f64> {
        match self.peek().clone() {
            Token::Int(n) => {
                self.advance();
                Ok(n as f64)
            }
            Token::Float(n) => {
                self.advance();
                Ok(n)
            }
            Token::Minus => {
                self.advance();
                Ok(-self.parse_number()?)
            }
            other => Err(self.err(format!("expected number, found {:?}", other))),
        }
    }

    fn parse_int(&mut self) -> PResult<i64> {
        match self.peek().clone() {
            Token::Int(n) => {
                self.advance();
                Ok(n)
            }
            other => Err(self.err(format!("expected integer, found {:?}", other))),
        }
    }

    pub fn parse_program(&mut self) -> PResult<Program> {
        let mut tempo = 120.0;
        let mut entry = None;
        let mut sample_dirs = vec![];
        let mut lets = vec![];
        let mut fns = vec![];
        let mut buses = vec![];
        let mut states = vec![];
        let mut def_lanes = vec![];

        loop {
            match self.peek().clone() {
                Token::Eof => break,
                Token::Ident(name) => match name.as_str() {
                    "tempo" => {
                        self.advance();
                        self.expect(Token::Colon)?;
                        tempo = self.parse_number()?;
                    }
                    "entry" => {
                        self.advance();
                        self.expect(Token::Colon)?;
                        entry = Some(self.expect_ident()?);
                    }
                    "samples" => {
                        self.advance();
                        self.expect(Token::Colon)?;
                        loop {
                            match self.peek().clone() {
                                Token::Str(s) => {
                                    self.advance();
                                    sample_dirs.push(s);
                                }
                                other => return Err(self.err(format!("samples: expects folder names in quotes, got {:?}", other))),
                            }
                            if matches!(self.peek(), Token::Comma) {
                                self.advance();
                            } else {
                                break;
                            }
                        }
                    }
                    "let" => {
                        self.advance();
                        let n = self.expect_ident()?;
                        self.expect(Token::Eq)?;
                        let v = self.parse_expr()?;
                        lets.push(LetDecl { name: n, value: v });
                    }
                    "fn" => fns.push(self.parse_fn_decl()?),
                    "bus" => buses.push(self.parse_bus_decl()?),
                    "state" => states.push(self.parse_state_decl()?),
                    "def" => def_lanes.push(self.parse_def_decl()?),
                    other => return Err(self.err(format!("unexpected top-level item '{}'", other))),
                },
                other => return Err(self.err(format!("unexpected token {:?} at top level", other))),
            }
        }

        Ok(Program { tempo, entry, sample_dirs, lets, fns, buses, states, def_lanes })
    }

    /// `def lane 名前(引数 = 既定値, ...) { レーンの本体 }`
    fn parse_def_decl(&mut self) -> PResult<DefLaneDecl> {
        let start = self.toks[self.pos].start;
        self.advance(); // def
        if !self.check_ident("lane") {
            return Err(self.err("expected 'lane' after 'def' (only 'def lane' is supported)"));
        }
        self.advance();
        let name = self.expect_ident()?;
        let mut params: Vec<DefParam> = vec![];
        if matches!(self.peek(), Token::LParen) {
            self.advance();
            while !matches!(self.peek(), Token::RParen) {
                let pname = self.expect_ident()?;
                if params.iter().any(|p| p.name == pname) {
                    return Err(self.err(format!("duplicate parameter '{}'", pname)));
                }
                let default = if matches!(self.peek(), Token::Eq) {
                    self.advance();
                    Some(self.parse_def_arg()?)
                } else {
                    None
                };
                params.push(DefParam { name: pname, default });
                if matches!(self.peek(), Token::Comma) {
                    self.advance();
                } else {
                    break;
                }
            }
            self.expect(Token::RParen)?;
        }
        self.expect(Token::LBrace)?;
        self.def_params = Some(params.iter().map(|p| p.name.clone()).collect());
        self.bound_settings.clear();
        let body = self.parse_lane_body();
        self.def_params = None;
        let body = body?;
        self.expect(Token::RBrace)?;
        let bound_settings = std::mem::take(&mut self.bound_settings);
        Ok(DefLaneDecl { name, params, body, bound_settings, span: self.span_from(start) })
    }

    /// `|> meter.keys(range: c2..c5, name: x)`（パターンの後ろ）
    fn parse_keys_meter(&mut self) -> PResult<NodeExpr> {
        self.advance(); // |>
        let start = self.toks[self.pos].start;
        let line = self.toks[self.pos].line;
        let ns = self.expect_ident()?;
        self.expect(Token::Dot)?;
        let name = self.expect_ident()?;
        if ns != "meter" || name != "keys" {
            return Err(self.err(format!("only '|> meter.keys()' can follow a pattern (found {}.{})", ns, name)));
        }
        self.expect(Token::LParen)?;
        let mut args = vec![];
        while !matches!(self.peek(), Token::RParen) {
            let key = self.expect_ident()?;
            self.expect(Token::Colon)?;
            match key.as_str() {
                "range" => {
                    let lo = self.expect_pitch()?;
                    self.expect(Token::Dot)?;
                    self.expect(Token::Dot)?;
                    let hi = self.expect_pitch()?;
                    if hi.midi < lo.midi {
                        return Err(self.err("meter.keys range: the second note must be higher"));
                    }
                    args.push(Arg::Named(key, Expr::List(vec![Expr::Pitch(lo), Expr::Pitch(hi)])));
                }
                "name" => args.push(Arg::Named(key, Expr::Ident(self.expect_ident()?))),
                other => return Err(self.err(format!("meter.keys has no parameter '{}' (range, name)", other))),
            }
            if matches!(self.peek(), Token::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect(Token::RParen)?;
        Ok(NodeExpr { namespace: Some(ns), name, args, line, span: self.span_from(start), tag: String::new() })
    }

    fn expect_pitch(&mut self) -> PResult<Pitch> {
        match self.peek().clone() {
            Token::Pitch { letter, accidental, octave } => {
                self.advance();
                Ok(Pitch { midi: pitch_to_midi(letter, accidental, octave) })
            }
            Token::MidiNote(n) => {
                self.advance();
                Ok(Pitch { midi: n as i32 })
            }
            other => Err(self.err(format!("expected a note like c2, found {:?}", other))),
        }
    }

    /// マクロの引数の値：パターン関数（`seq(...)` など）ならパターン、それ以外は式
    fn parse_def_arg(&mut self) -> PResult<DefArg> {
        let is_pattern = matches!(self.peek(), Token::Ident(n) if matches!(n.as_str(), "seq" | "choice" | "euclidean" | "prob" | "beat" | "chords"))
            && matches!(self.toks.get(self.pos + 1).map(|t| &t.tok), Some(Token::LParen));
        if is_pattern {
            Ok(DefArg::Pattern(self.parse_pattern_expr()?))
        } else {
            Ok(DefArg::Expr(self.parse_expr()?))
        }
    }

    /// `def lane` の本体で、設定の値に引数の名前が書いてあれば記録して true
    fn bind_setting(&mut self, setting: &str) -> bool {
        let Some(params) = &self.def_params else { return false };
        let Token::Ident(n) = self.peek() else { return false };
        if !params.contains(n) || matches!(self.toks.get(self.pos + 1).map(|t| &t.tok), Some(Token::LParen)) {
            return false;
        }
        let n = n.clone();
        self.advance();
        self.bound_settings.push((setting.to_string(), n));
        true
    }

    fn parse_fn_decl(&mut self) -> PResult<FnDecl> {
        self.advance(); // fn
        let name = self.expect_ident()?;
        self.expect(Token::LParen)?;
        let mut params = vec![];
        while !matches!(self.peek(), Token::RParen) {
            params.push(self.expect_ident()?);
            if matches!(self.peek(), Token::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect(Token::RParen)?;
        self.expect(Token::LBrace)?;
        let body = self.parse_pipeline()?;
        self.expect(Token::RBrace)?;
        Ok(FnDecl { name, params, body })
    }

    fn parse_bus_decl(&mut self) -> PResult<BusDecl> {
        self.advance(); // bus
        let name = self.expect_ident()?;
        self.expect(Token::LBrace)?;
        let body = self.parse_pipeline()?;
        self.expect(Token::RBrace)?;
        Ok(BusDecl { name, body })
    }

    fn parse_state_decl(&mut self) -> PResult<StateDecl> {
        self.advance(); // state
        if self.check_ident(VOID) {
            return Err(self.err("'void' is the nameless silent state and cannot be used as a state name"));
        }
        let name = self.expect_ident()?;
        self.expect(Token::LBrace)?;
        let mut tempo = None;
        let mut loop_bars = 4u32;
        let mut lanes = vec![];
        let mut on_clauses = vec![];
        loop {
            match self.peek().clone() {
                Token::RBrace => break,
                Token::Ident(id) => match id.as_str() {
                    "tempo" => {
                        self.advance();
                        self.expect(Token::Colon)?;
                        tempo = Some(self.parse_number()?);
                    }
                    "loop_bars" => {
                        self.advance();
                        self.expect(Token::Colon)?;
                        loop_bars = self.parse_int()? as u32;
                    }
                    "lane" => lanes.push(self.parse_lane_decl()?),
                    "on" => on_clauses.push(self.parse_on_clause()?),
                    other => return Err(self.err(format!("unexpected token in state body: '{}'", other))),
                },
                other => return Err(self.err(format!("unexpected token in state body: {:?}", other))),
            }
        }
        self.expect(Token::RBrace)?;
        Ok(StateDecl { name, tempo, loop_bars, lanes, on_clauses })
    }

    /// 位置を指定したエラー
    fn err_at(&self, span: Span, message: String) -> ParseError {
        let line = self.toks.iter().find(|t| t.start >= span.start).map(|t| t.line).unwrap_or_else(|| self.toks[self.pos].line);
        ParseError { message, line, start: span.start, end: span.end.max(span.start + 1) }
    }

    /// let の値を一度計算してみる（名前を含むものは使うときに）
    fn check_notes(&self, item: &PatItem, start: usize) -> PResult<()> {
        use crate::lang::lists::{eval_items, has_names, SeedRng};
        if has_names(std::slice::from_ref(item)) {
            return Ok(());
        }
        eval_items(std::slice::from_ref(item), &mut SeedRng::new(0)).map(|_| ()).map_err(|(sp, m)| self.err_at(if sp == Span::default() { Span { start, end: start + 1 } } else { sp }, m))
    }

    fn span_from(&self, start: usize) -> Span {
        let prev = &self.toks[self.pos.saturating_sub(1)];
        Span { start, end: prev.end }
    }

    fn parse_lane_decl(&mut self) -> PResult<LaneDecl> {
        let start = self.toks[self.pos].start;
        self.advance(); // lane
        let name = self.expect_ident()?;
        // `def lane` の呼び出し：`lane 名前` / `lane 名前(...)` / `lane レーン名 = 名前(...)`
        if !matches!(self.peek(), Token::LBrace) {
            let def = if matches!(self.peek(), Token::Eq) {
                self.advance();
                self.expect_ident()?
            } else {
                name.clone()
            };
            let mut args: Vec<(String, DefArg)> = vec![];
            if matches!(self.peek(), Token::LParen) {
                self.advance();
                while !matches!(self.peek(), Token::RParen) {
                    let k = self.expect_ident()?;
                    self.expect(Token::Colon)?;
                    if args.iter().any(|(a, _)| *a == k) {
                        return Err(self.err(format!("argument '{}' is given twice", k)));
                    }
                    args.push((k, self.parse_def_arg()?));
                    if matches!(self.peek(), Token::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(Token::RParen)?;
            }
            return Ok(LaneDecl { name, kind: LaneKind::Use(DefUse { def, args }), from_def: None, span: self.span_from(start) });
        }
        self.expect(Token::LBrace)?;
        let kind = self.parse_lane_body()?;
        self.expect(Token::RBrace)?;
        Ok(LaneDecl { name, kind, from_def: None, span: self.span_from(start) })
    }

    /// レーンの本体（`{` と `}` の間）。
    /// `pattern:` `rate:` `voice { }` とボイスの設定（`poly:` など）があればトリガーモード（順不同、すべて省略可）。
    /// 空の本体もトリガーモード。それ以外はパイプライン（連続モード）
    fn parse_lane_body(&mut self) -> PResult<LaneKind> {
        let is_setting = |t0: &Token, t1: &Token| match t0 {
            Token::Ident(n) if n == "voice" => matches!(t1, Token::LBrace),
            Token::Ident(n) => matches!(n.as_str(), "pattern" | "rate" | "poly" | "mono" | "glide" | "gate" | "seed") && matches!(t1, Token::Colon),
            _ => false,
        };
        if !matches!(self.peek(), Token::RBrace) && !is_setting(self.peek(), self.peek_at(1)) {
            return Ok(LaneKind::Continuous(self.parse_pipeline()?));
        }
        let lane_start = self.toks[self.pos].start;
        let mut pattern: Option<PatternExpr> = None;
        let mut rate: Option<(u32, u32)> = None;
        let mut voice: Option<Pipeline> = None;
        let mut keys = None;
        let mut opts = VoiceOpts::default();
        let mut seed = None;
        loop {
            let key = match self.peek() {
                Token::RBrace => break,
                Token::Ident(k) if is_setting(self.peek(), self.peek_at(1)) => k.clone(),
                other => {
                    return Err(self.err(format!(
                        "expected 'pattern:', 'rate:', 'voice {{ ... }}' or a voice setting (poly, mono, glide, gate, seed) in lane, found {:?}",
                        other
                    )))
                }
            };
            let given = match key.as_str() {
                "pattern" => pattern.is_some(),
                "rate" => rate.is_some(),
                "voice" => voice.is_some(),
                _ => false,
            };
            if given {
                return Err(self.err(format!("'{}' is given twice in lane", key)));
            }
            match key.as_str() {
                "pattern" => {
                    self.advance();
                    self.expect(Token::Colon)?;
                    pattern = Some(if self.bind_setting("pattern") { PatternExpr::Seq(vec![]) } else { self.parse_pattern_expr()? });
                    if matches!(self.peek(), Token::Pipe) {
                        keys = Some(self.parse_keys_meter()?);
                    }
                }
                "rate" => {
                    self.advance();
                    self.expect(Token::Colon)?;
                    rate = Some(if self.bind_setting("rate") { (1, 4) } else { self.parse_rate_literal()? });
                }
                "voice" => {
                    self.advance();
                    self.expect(Token::LBrace)?;
                    voice = Some(self.parse_pipeline()?);
                    self.expect(Token::RBrace)?;
                }
                _ => self.parse_voice_opts(&mut opts, &mut seed)?,
            }
        }
        let voice = match voice {
            Some(v) => v,
            None => {
                // 音名のないステップ（x など）は A4（440Hz）で鳴らす
                opts.hit_note = Some(69);
                default_voice(self.span_from(lane_start))
            }
        };
        Ok(LaneKind::Triggered {
            // 省略時：小節の頭で 1 回
            pattern: pattern.unwrap_or(PatternExpr::Downbeat),
            rate: rate.unwrap_or(DEFAULT_RATE),
            opts,
            voice,
            keys,
            seed,
        })
    }

    /// ボイスの設定（`poly:` `mono:` `glide:` `gate:` `seed:`。続けて書いたものをまとめて読む）
    fn parse_voice_opts(&mut self, o: &mut VoiceOpts, seed: &mut Option<Box<Expr>>) -> PResult<()> {
        loop {
            let key = match self.peek() {
                Token::Ident(k) if matches!(k.as_str(), "poly" | "mono" | "glide" | "gate" | "seed") => k.clone(),
                _ => break,
            };
            self.advance();
            self.expect(Token::Colon)?;
            if self.bind_setting(&key) {
                continue;
            }
            match key.as_str() {
                // 乱数の種：数・loop_count を使った式・knob()
                "seed" => *seed = Some(Box::new(self.parse_expr()?)),
                "poly" => {
                    let n = self.parse_int()?;
                    if !(1..=64).contains(&n) {
                        return Err(self.err("poly: must be between 1 and 64"));
                    }
                    o.poly = n as u32;
                }
                "mono" => {
                    o.mono = match self.peek() {
                        Token::True => true,
                        Token::False => false,
                        other => return Err(self.err(format!("mono: expects true or false, got {:?}", other))),
                    };
                    self.advance();
                }
                "glide" => {
                    o.glide = match self.peek().clone() {
                        Token::Time(v, TimeUnit::Seconds) => {
                            self.advance();
                            v
                        }
                        Token::Time(v, TimeUnit::Ms) => {
                            self.advance();
                            v / 1000.0
                        }
                        Token::Int(_) | Token::Float(_) => self.parse_number()?,
                        other => return Err(self.err(format!("glide: expects seconds (e.g. 0.08 or 80ms), got {:?}", other))),
                    };
                    if o.glide < 0.0 {
                        return Err(self.err("glide: must not be negative"));
                    }
                }
                "gate" => {
                    o.gate = self.parse_number()?;
                    if !(o.gate > 0.0 && o.gate <= 16.0) {
                        return Err(self.err("gate: must be greater than 0 (1.0 = the whole step)"));
                    }
                }
                _ => unreachable!(),
            }
        }
        Ok(())
    }

    fn parse_rate_literal(&mut self) -> PResult<(u32, u32)> {
        match self.peek().clone() {
            Token::Rate(n, d) => {
                self.advance();
                Ok((n, d))
            }
            other => Err(self.err(format!("expected rate literal like 1/16, found {:?}", other))),
        }
    }

    fn parse_pattern_expr(&mut self) -> PResult<PatternExpr> {
        if matches!(self.peek(), Token::Ident(n) if n == "beat") {
            return self.parse_beat();
        }
        let name = self.expect_ident()?;
        self.expect(Token::LParen)?;
        let result = match name.as_str() {
            "seq" => self.parse_pattern_items(false)?,
            "choice" => self.parse_pattern_items(true)?,
            "euclidean" => {
                let hits = self.parse_int()? as u32;
                self.expect(Token::Comma)?;
                let steps = self.parse_int()? as u32;
                let rotate = if matches!(self.peek(), Token::Comma) {
                    self.advance();
                    self.parse_int()? as u32
                } else {
                    0
                };
                PatternExpr::Euclidean { hits, steps, rotate }
            }
            "chords" => self.parse_chords()?,
            "prob" => {
                let p = self.parse_number()?;
                self.expect(Token::Comma)?;
                let inner = self.parse_pattern_expr()?;
                PatternExpr::Prob(p, Box::new(inner))
            }
            other => return Err(self.err(format!("unknown pattern function '{}'", other))),
        };
        self.expect(Token::RParen)?;
        Ok(result)
    }

    fn parse_beat(&mut self) -> PResult<PatternExpr> {
        let start = self.toks[self.pos].start;
        self.advance(); // beat
        self.expect(Token::LParen)?;
        let (text, lit) = match self.peek().clone() {
            Token::Str(s) => {
                let t = &self.toks[self.pos];
                let lit = Span { start: t.start, end: t.end };
                (s, lit)
            }
            _ => return Err(self.err("beat() needs a string of steps, e.g. beat(\"x.x. x.xX\")")),
        };
        let (steps, groups) = parse_beat_steps(&text).map_err(|m| self.err(m))?;
        self.advance();
        let mut name = None;
        while matches!(self.peek(), Token::Comma) {
            self.advance();
            if matches!(self.peek(), Token::RParen) {
                break;
            }
            match (self.peek().clone(), self.peek_at(1).clone()) {
                (Token::Ident(key), Token::Colon) if key == "name" => {
                    self.advance();
                    self.advance();
                    name = Some(self.expect_ident()?);
                }
                _ => return Err(self.err("unknown beat argument (expected name: id)")),
            }
        }
        self.expect(Token::RParen)?;
        // 文字列の中身（引用符の内側）
        let value_span = Span { start: lit.start + 1, end: lit.end.saturating_sub(1).max(lit.start + 1) };
        Ok(PatternExpr::Beat(Box::new(BeatExpr { id: String::new(), steps, groups, name, span: self.span_from(start), value_span })))
    }

    /// seq / choice の中身。`let` の名前があれば置き換えを後に（Pending）、乱数を使う関数があれば loop ごとに計算（Dynamic）
    fn parse_pattern_items(&mut self, choice: bool) -> PResult<PatternExpr> {
        let start = self.toks[self.pos].start;
        let mut items = vec![];
        while !matches!(self.peek(), Token::RParen) {
            items.push(self.parse_pattern_item(Ctx::Seq)?);
            if matches!(self.peek(), Token::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.finish_items(choice, items, start)
    }

    fn finish_items(&self, choice: bool, items: Vec<PatItem>, start: usize) -> PResult<PatternExpr> {
        use crate::lang::lists::{eval_items, has_names, has_random, SeedRng};
        if has_names(&items) {
            return Ok(PatternExpr::Pending { choice, items });
        }
        // 書き間違いはここで（乱数を使うものも、一度計算してみる）
        let toks = eval_items(&items, &mut SeedRng::new(0)).map_err(|(sp, m)| self.err_at(if sp == Span::default() { Span { start, end: start + 1 } } else { sp }, m))?;
        Ok(if has_random(&items) {
            PatternExpr::Dynamic { choice, items }
        } else if choice {
            PatternExpr::Choice(toks)
        } else {
            PatternExpr::Seq(toks)
        })
    }

    /// パターンの要素を 1 つ読む
    fn parse_pattern_item(&mut self, ctx: Ctx) -> PResult<PatItem> {
        if let Some(notes) = self.parse_note_list()? {
            // c4'm7 と scale(...) は音のリスト
            return Ok(PatItem::Notes(notes));
        }
        match self.peek().clone() {
            Token::Lt if ctx == Ctx::Chord => Err(self.err("a chord <...> cannot hold another <...>; list the notes instead")),
            Token::Lt => self.parse_chord_pack(),
            Token::LBracket => {
                // [e4, ~, c4'm7, <f3'maj>]：リスト
                self.advance();
                let mut items = vec![];
                while !matches!(self.peek(), Token::RBracket) {
                    items.push(self.parse_pattern_item(if ctx == Ctx::Chord { Ctx::Chord } else { Ctx::Seq })?);
                    if matches!(self.peek(), Token::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect(Token::RBracket)?;
                Ok(PatItem::List(items))
            }
            Token::Ident(n) if crate::lang::lists::ListFn::from_name(&n).is_some() && matches!(self.peek_at(1), Token::LParen) => self.parse_list_fn(ctx),
            Token::Ident(n) if n != "x" => {
                let t = &self.toks[self.pos];
                let span = Span { start: t.start, end: t.end };
                self.advance();
                Ok(PatItem::Name(n, span))
            }
            Token::Pitch { .. } | Token::MidiNote(_) => Ok(PatItem::Notes(vec![self.expect_pitch()?.midi])),
            _ if ctx == Ctx::Chord => Err(self.err("a chord <...> holds notes, chord names (c4'm7), scale(...), lists [...], list functions or let names, separated by commas")),
            _ => Ok(PatItem::Tok(self.parse_pattern_token()?)),
        }
    }

    /// `pick(list, 4)`、`interleave(a, b)`、`shuffle(list)`
    fn parse_list_fn(&mut self, ctx: Ctx) -> PResult<PatItem> {
        use crate::lang::lists::{ListFn, Shape};
        let start = self.toks[self.pos].start;
        let Token::Ident(name) = self.peek().clone() else { unreachable!() };
        let f = ListFn::from_name(&name).unwrap();
        self.advance();
        self.expect(Token::LParen)?;
        let inner = if ctx == Ctx::Chord { Ctx::Chord } else { Ctx::Seq };
        let usage = |p: &Self| p.err(format!("usage: {}", f.usage()));
        if matches!(self.peek(), Token::RParen) {
            return Err(usage(self));
        }
        let mut args = vec![self.parse_pattern_item(inner)?];
        let mut num = 0;
        match f.shape() {
            Shape::List => {}
            Shape::ListList => {
                if !matches!(self.peek(), Token::Comma) {
                    return Err(usage(self));
                }
                self.advance();
                args.push(self.parse_pattern_item(inner)?);
            }
            Shape::ListInt => {
                if !matches!(self.peek(), Token::Comma) {
                    return Err(usage(self));
                }
                self.advance();
                let neg = matches!(self.peek(), Token::Minus);
                if neg {
                    self.advance();
                }
                let Token::Int(n) = self.peek().clone() else { return Err(usage(self)) };
                self.advance();
                num = if neg { -n } else { n };
            }
        }
        if !matches!(self.peek(), Token::RParen) {
            return Err(usage(self));
        }
        self.advance();
        Ok(PatItem::Func { f, args, num, span: self.span_from(start) })
    }

    /// `<c4'm7>`、`<a2, a3'm7>`、`<[e4, g#4]>`、`<pick(scale(a3, minor), 3)>`：同時に鳴らす 1 つの和音
    fn parse_chord_pack(&mut self) -> PResult<PatItem> {
        let start = self.toks[self.pos].start;
        self.expect(Token::Lt)?;
        let mut items = vec![];
        loop {
            items.push(self.parse_pattern_item(Ctx::Chord)?);
            match self.peek() {
                Token::Comma => self.advance(),
                Token::Gt => {
                    self.advance();
                    break;
                }
                _ => return Err(self.err("expected ',' or '>' to close the chord")),
            };
        }
        Ok(PatItem::Pack(items, self.span_from(start)))
    }

    /// 音のリストになるもの：`c4'm7` か `scale(a3, minor, octaves: 2)`。それ以外なら None（読み進めない）
    fn parse_note_list(&mut self) -> PResult<Option<Vec<i32>>> {
        match self.peek().clone() {
            Token::ChordSym { letter, accidental, octave, quality } => {
                let notes = crate::lang::harmony::chord_notes(pitch_to_midi(letter, accidental, octave), &quality).map_err(|m| self.err(m))?;
                self.advance();
                Ok(Some(notes))
            }
            Token::Ident(n) if n == "scale" && matches!(self.peek_at(1), Token::LParen) => {
                self.advance();
                self.advance();
                let root_err = self.err("scale() starts with the root note, e.g. scale(a3, minor)");
                let root = self.expect_pitch().map_err(|_| root_err)?.midi;
                self.expect(Token::Comma)?;
                let name_err = self.err("scale() needs a scale name, e.g. scale(a3, minor)");
                let name = self.expect_ident().map_err(|_| name_err)?;
                let s = crate::lang::harmony::scale(&name).map_err(|m| ParseError { message: m, ..self.err("") });
                let mut octaves = 1;
                while matches!(self.peek(), Token::Comma) {
                    self.advance();
                    match (self.peek().clone(), self.peek_at(1).clone()) {
                        (Token::Ident(k), Token::Colon) if k == "octaves" => {
                            self.advance();
                            self.advance();
                            let n = self.parse_int()?;
                            if !(1..=8).contains(&n) {
                                return Err(self.err("octaves: must be 1 to 8"));
                            }
                            octaves = n as u32;
                        }
                        (Token::RParen, _) => break,
                        _ => return Err(self.err("unknown scale() argument (expected octaves: n)")),
                    }
                }
                self.expect(Token::RParen)?;
                // 名前の誤りは、引数を読み終えてから（位置は名前の後ろ）
                s?;
                Ok(Some(crate::lang::harmony::scale_notes(root, &name, octaves).unwrap()))
            }
            _ => Ok(None),
        }
    }

    /// `chords("Am7 D7 | Gmaj7 ~", octave: 3)`：1 和音で 1 ステップ（`~` は休み、`|` は読み飛ばす）
    fn parse_chords(&mut self) -> PResult<PatternExpr> {
        let Token::Str(text) = self.peek().clone() else {
            return Err(self.err("chords() needs a string of chord names, e.g. chords(\"Am7 D7 Gmaj7\")"));
        };
        let str_err = self.err("");
        self.advance();
        let mut octave = 3;
        while matches!(self.peek(), Token::Comma) {
            self.advance();
            match (self.peek().clone(), self.peek_at(1).clone()) {
                (Token::Ident(k), Token::Colon) if k == "octave" => {
                    self.advance();
                    self.advance();
                    let neg = matches!(self.peek(), Token::Minus);
                    if neg {
                        self.advance();
                    }
                    let n = self.parse_int()? as i32;
                    octave = if neg { -n } else { n };
                }
                (Token::RParen, _) => break,
                _ => return Err(self.err("unknown chords() argument (expected octave: n)")),
            }
        }
        let mut steps = vec![];
        for w in text.split_whitespace().filter(|w| *w != "|") {
            let notes = crate::lang::harmony::parse_chord_word(w, octave).map_err(|m| ParseError { message: m, ..str_err.clone() })?;
            steps.push(match notes {
                None => PatternToken::Rest,
                Some(n) => PatternToken::Chord(Chord::new(&n).unwrap()),
            });
        }
        if steps.is_empty() {
            return Err(ParseError { message: "chords() is empty".into(), ..str_err });
        }
        Ok(PatternExpr::Seq(steps))
    }

    fn parse_pattern_token(&mut self) -> PResult<PatternToken> {
        match self.peek().clone() {
            Token::Tilde => {
                self.advance();
                Ok(PatternToken::Rest)
            }
            Token::Ident(s) if s == "x" => {
                self.advance();
                Ok(PatternToken::Hit)
            }
            Token::Pitch { letter, accidental, octave } => {
                self.advance();
                Ok(PatternToken::Pitch(Pitch { midi: pitch_to_midi(letter, accidental, octave) }))
            }
            Token::MidiNote(n) => {
                self.advance();
                Ok(PatternToken::Pitch(Pitch { midi: n as i32 }))
            }
            Token::Int(n) => {
                self.advance();
                Ok(PatternToken::Num(n as f64))
            }
            Token::Float(n) => {
                self.advance();
                Ok(PatternToken::Num(n))
            }
            other => Err(self.err(format!(
                "invalid pattern item {:?}: use notes (c4, g#4), ~ (rest), x (hit), numbers, chords <...>, lists [...] or list functions",
                other
            ))),
        }
    }

    fn parse_on_clause(&mut self) -> PResult<OnClause> {
        let line = self.line();
        self.advance(); // on
        let condition = self.parse_expr()?;
        self.expect(Token::FatArrow)?;
        let action = self.parse_transition_call()?;
        Ok(OnClause { condition, action, line })
    }

    fn parse_transition_call(&mut self) -> PResult<TransitionCall> {
        let name = self.expect_ident()?;
        self.expect(Token::LParen)?;
        if name == "fadeto" {
            // fadeto() / fadeto(8bars)：無名のステート（無音）へフェードアウトする。fadeto(void[, 8bars]) も同じ
            let named = matches!(self.peek(), Token::Ident(_));
            let state = if named { Some(self.expect_ident()?).filter(|s| s != VOID) } else { None };
            let time = if !named && matches!(self.peek(), Token::Time(..)) {
                self.parse_time_literal()?
            } else if named && matches!(self.peek(), Token::Comma) {
                self.advance();
                self.parse_time_literal()?
            } else {
                TimeLit::default()
            };
            self.expect(Token::RParen)?;
            return Ok(TransitionCall::Fadeto { state, time });
        }
        let result = match name.as_str() {
            "goto" => {
                // goto() / goto(void[, bar])：無名のステート（無音）へ。goto(bar) はステート bar への遷移なので、
                // 行き先を書かないときはタイミングも書けない
                let named = !matches!(self.peek(), Token::RParen);
                let state = if named { Some(self.expect_ident()?).filter(|s| s != VOID) } else { None };
                let timing = if named && matches!(self.peek(), Token::Comma) {
                    self.advance();
                    self.parse_timing_literal()?
                } else {
                    Timing::LoopEnd
                };
                TransitionCall::Goto { state, timing }
            }
            other => return Err(self.err(format!("unknown transition '{}', expected goto or fadeto", other))),
        };
        self.expect(Token::RParen)?;
        Ok(result)
    }

    fn parse_timing_literal(&mut self) -> PResult<Timing> {
        let name = self.expect_ident()?;
        match name.as_str() {
            "loop_end" => Ok(Timing::LoopEnd),
            "bar" => Ok(Timing::Bar),
            "immediate" => Ok(Timing::Immediate),
            other => Err(self.err(format!("unknown timing '{}', expected loop_end/bar/immediate", other))),
        }
    }

    fn parse_time_literal(&mut self) -> PResult<TimeLit> {
        match self.peek().clone() {
            Token::Time(v, u) => {
                self.advance();
                Ok(TimeLit { value: v, unit: u })
            }
            other => Err(self.err(format!("expected time literal (e.g. 4bars), found {:?}", other))),
        }
    }

    fn parse_pipeline(&mut self) -> PResult<Pipeline> {
        let mut nodes = vec![self.parse_node_expr()?];
        while matches!(self.peek(), Token::Pipe) {
            self.advance();
            nodes.push(self.parse_node_expr()?);
        }
        Ok(Pipeline(nodes))
    }

    fn parse_node_expr(&mut self) -> PResult<NodeExpr> {
        let line = self.line();
        let start = self.toks[self.pos].start;
        let name1 = self.expect_ident()?;
        let (namespace, name) = if matches!(self.peek(), Token::Dot) {
            self.advance();
            let name2 = self.expect_ident()?;
            (Some(name1), name2)
        } else {
            (None, name1)
        };
        let args = if matches!(self.peek(), Token::LParen) {
            self.advance();
            let a = self.parse_arg_list()?;
            self.expect(Token::RParen)?;
            a
        } else {
            vec![]
        };
        Ok(NodeExpr { namespace, name, args, line, span: self.span_from(start), tag: String::new() })
    }

    /// 符号付きの数値リテラル。値と位置を返す
    fn parse_signed_number(&mut self) -> PResult<(f64, Span)> {
        let start = self.toks[self.pos].start;
        let v = self.parse_number()?;
        Ok((v, self.span_from(start)))
    }

    /// `knob(value[, min..max][, lin|exp][, step: n][, name: id][, curve: lin|exp])`
    fn parse_knob(&mut self) -> PResult<Expr> {
        let start = self.toks[self.pos].start;
        self.advance(); // knob
        self.expect(Token::LParen)?;
        if !matches!(self.peek(), Token::Int(_) | Token::Float(_) | Token::Minus) {
            return Err(self.err("knob() needs a number literal as its first argument (the value the knob writes back)"));
        }
        let (value, value_span) = self.parse_signed_number()?;
        let mut range: Option<(f64, f64)> = None;
        let mut curve = KnobCurve::Lin;
        let mut step = None;
        let mut name = None;
        let mut positional = 1;
        while matches!(self.peek(), Token::Comma) {
            self.advance();
            if matches!(self.peek(), Token::RParen) {
                break; // 末尾のカンマ
            }
            if let (Token::Ident(key), Token::Colon) = (self.peek().clone(), self.peek_at(1).clone()) {
                self.advance();
                self.advance();
                match key.as_str() {
                    "curve" => curve = self.parse_knob_curve()?,
                    "step" => {
                        let (s, _) = self.parse_signed_number()?;
                        if s <= 0.0 {
                            return Err(self.err("knob step must be positive"));
                        }
                        step = Some(s);
                    }
                    "name" => name = Some(self.expect_ident()?),
                    other => return Err(self.err(format!("unknown knob argument '{}' (expected curve, step or name)", other))),
                }
                continue;
            }
            match positional {
                1 if !matches!(self.peek(), Token::Ident(_)) => {
                    let (lo, _) = self.parse_signed_number()?;
                    if !(matches!(self.peek(), Token::Dot) && matches!(self.peek_at(1), Token::Dot)) {
                        return Err(self.err("expected a range like 100..5000"));
                    }
                    self.advance();
                    self.advance();
                    let (hi, _) = self.parse_signed_number()?;
                    range = Some((lo, hi));
                    positional = 2;
                }
                1 | 2 => {
                    curve = self.parse_knob_curve()?;
                    positional = 3;
                }
                _ => return Err(self.err("too many arguments to knob()")),
            }
        }
        self.expect(Token::RParen)?;
        let span = self.span_from(start);
        let (min, max) = match range {
            Some(r) => r,
            None if (0.0..=1.0).contains(&value) => (0.0, 1.0),
            None => {
                return Err(ParseError {
                    message: "knob() needs a range (e.g. knob(800, 100..5000)) when the value is outside 0..1".into(),
                    line: self.toks[self.pos.saturating_sub(1)].line,
                    start: span.start,
                    end: span.end,
                })
            }
        };
        let fail = |msg: &str| ParseError { message: msg.into(), line: 0, start: value_span.start, end: value_span.end };
        if min >= max {
            return Err(ParseError { message: "knob range must be ascending (min < max)".into(), line: 0, start: span.start, end: span.end });
        }
        if curve == KnobCurve::Exp && min <= 0.0 {
            return Err(ParseError { message: "an exp knob needs a range above 0".into(), line: 0, start: span.start, end: span.end });
        }
        if value < min || value > max {
            return Err(fail(&format!("knob value {} is outside its range {}..{}", value, min, max)));
        }
        Ok(Expr::Knob(Box::new(KnobExpr { id: String::new(), value, min, max, curve, step, name, span, value_span })))
    }

    fn parse_knob_curve(&mut self) -> PResult<KnobCurve> {
        match self.peek().clone() {
            Token::Ident(c) if c == "lin" => {
                self.advance();
                Ok(KnobCurve::Lin)
            }
            Token::Ident(c) if c == "exp" => {
                self.advance();
                Ok(KnobCurve::Exp)
            }
            other => Err(self.err(format!("expected lin or exp, found {:?}", other))),
        }
    }

    fn parse_arg_list(&mut self) -> PResult<Vec<Arg>> {
        let mut out = vec![];
        while !matches!(self.peek(), Token::RParen) {
            if let Token::Ident(name) = self.peek().clone() {
                if matches!(self.peek_at(1), Token::Colon) {
                    self.advance(); // ident
                    self.advance(); // colon
                    let val = self.parse_expr()?;
                    out.push(Arg::Named(name, val));
                    if matches!(self.peek(), Token::Comma) {
                        self.advance();
                        continue;
                    } else {
                        break;
                    }
                }
            }
            let val = self.parse_expr()?;
            out.push(Arg::Positional(val));
            if matches!(self.peek(), Token::Comma) {
                self.advance();
                continue;
            } else {
                break;
            }
        }
        Ok(out)
    }

    // expr precedence: or > and > not > comparison > additive > multiplicative > unary > postfix > primary
    fn parse_expr(&mut self) -> PResult<Expr> {
        self.parse_or()
    }

    fn parse_or(&mut self) -> PResult<Expr> {
        let mut lhs = self.parse_and()?;
        while matches!(self.peek(), Token::Or) {
            self.advance();
            let rhs = self.parse_and()?;
            lhs = Expr::BinOp(Box::new(lhs), BinOp::Or, Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> PResult<Expr> {
        let mut lhs = self.parse_not()?;
        while matches!(self.peek(), Token::And) {
            self.advance();
            let rhs = self.parse_not()?;
            lhs = Expr::BinOp(Box::new(lhs), BinOp::And, Box::new(rhs));
        }
        Ok(lhs)
    }

    fn parse_not(&mut self) -> PResult<Expr> {
        if matches!(self.peek(), Token::Not) {
            self.advance();
            let e = self.parse_not()?;
            return Ok(Expr::UnaryNot(Box::new(e)));
        }
        self.parse_cmp()
    }

    fn parse_cmp(&mut self) -> PResult<Expr> {
        let lhs = self.parse_additive()?;
        let op = match self.peek() {
            Token::EqEq => Some(BinOp::Eq),
            Token::NotEq => Some(BinOp::Neq),
            Token::Gt => Some(BinOp::Gt),
            Token::Lt => Some(BinOp::Lt),
            Token::Ge => Some(BinOp::Ge),
            Token::Le => Some(BinOp::Le),
            _ => None,
        };
        if let Some(op) = op {
            self.advance();
            let rhs = self.parse_additive()?;
            return Ok(Expr::BinOp(Box::new(lhs), op, Box::new(rhs)));
        }
        Ok(lhs)
    }

    fn parse_additive(&mut self) -> PResult<Expr> {
        let mut lhs = self.parse_mul()?;
        loop {
            let op = match self.peek() {
                Token::Plus => Some(BinOp::Add),
                Token::Minus => Some(BinOp::Sub),
                _ => None,
            };
            if let Some(op) = op {
                self.advance();
                let rhs = self.parse_mul()?;
                lhs = Expr::BinOp(Box::new(lhs), op, Box::new(rhs));
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> PResult<Expr> {
        let mut lhs = self.parse_unary()?;
        loop {
            let op = match self.peek() {
                Token::Star => Some(BinOp::Mul),
                Token::Slash => Some(BinOp::Div),
                Token::Percent => Some(BinOp::Mod),
                _ => None,
            };
            if let Some(op) = op {
                self.advance();
                let rhs = self.parse_unary()?;
                lhs = Expr::BinOp(Box::new(lhs), op, Box::new(rhs));
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> PResult<Expr> {
        if matches!(self.peek(), Token::Minus) {
            self.advance();
            let e = self.parse_unary()?;
            return Ok(Expr::Neg(Box::new(e)));
        }
        self.parse_postfix()
    }

    fn parse_postfix(&mut self) -> PResult<Expr> {
        let mut e = self.parse_primary()?;
        while matches!(self.peek(), Token::Dot) {
            self.advance();
            let member = self.expect_ident()?;
            e = Expr::Member(Box::new(e), member);
        }
        Ok(e)
    }

    fn parse_primary(&mut self) -> PResult<Expr> {
        match self.peek().clone() {
            Token::Int(n) => {
                self.advance();
                Ok(Expr::Num(n as f64))
            }
            Token::Float(n) => {
                self.advance();
                Ok(Expr::Num(n))
            }
            Token::Str(s) => {
                self.advance();
                Ok(Expr::Str(s))
            }
            Token::True => {
                self.advance();
                Ok(Expr::Bool(true))
            }
            Token::False => {
                self.advance();
                Ok(Expr::Bool(false))
            }
            Token::Pitch { letter, accidental, octave } => {
                self.advance();
                Ok(Expr::Pitch(Pitch { midi: pitch_to_midi(letter, accidental, octave) }))
            }
            Token::MidiNote(n) => {
                self.advance();
                Ok(Expr::Pitch(Pitch { midi: n as i32 }))
            }
            Token::Time(v, u) => {
                self.advance();
                Ok(Expr::Time(TimeLit { value: v, unit: u }))
            }
            Token::Rate(n, d) => {
                self.advance();
                Ok(Expr::Rate(n, d))
            }
            // 音のリスト・和音・リストの関数（let の値に。§5.2.2）
            Token::ChordSym { .. } | Token::Lt | Token::LBracket => {
                let start = self.toks[self.pos].start;
                let item = self.parse_pattern_item(Ctx::Seq)?;
                self.check_notes(&item, start)?;
                Ok(Expr::Notes(vec![item]))
            }
            Token::Ident(n)
                if (n == "scale" || crate::lang::lists::ListFn::from_name(&n).is_some()) && matches!(self.peek_at(1), Token::LParen) =>
            {
                let start = self.toks[self.pos].start;
                let item = self.parse_pattern_item(Ctx::Seq)?;
                self.check_notes(&item, start)?;
                Ok(Expr::Notes(vec![item]))
            }
            Token::LParen => {
                self.advance();
                let e = self.parse_expr()?;
                self.expect(Token::RParen)?;
                Ok(e)
            }
            Token::Ident(name) if name == "knob" && matches!(self.peek_at(1), Token::LParen) => self.parse_knob(),
            Token::Ident(name) => {
                let line = self.line();
                let start = self.toks[self.pos].start;
                self.advance();
                if matches!(self.peek(), Token::Dot) {
                    // Ident '.' Ident ['(' args ')']  => namespaced node call, or plain member access
                    self.advance(); // dot
                    let member = self.expect_ident()?;
                    if matches!(self.peek(), Token::LParen) {
                        self.advance();
                        let args = self.parse_arg_list()?;
                        self.expect(Token::RParen)?;
                        return Ok(Expr::Node(NodeExpr { namespace: Some(name), name: member, args, line, span: self.span_from(start), tag: String::new() }));
                    } else {
                        return Ok(Expr::Member(Box::new(Expr::Ident(name)), member));
                    }
                }
                if matches!(self.peek(), Token::LParen) {
                    self.advance();
                    let args = self.parse_arg_list()?;
                    self.expect(Token::RParen)?;
                    return Ok(Expr::Node(NodeExpr { namespace: None, name, args, line, span: self.span_from(start), tag: String::new() }));
                }
                Ok(Expr::Ident(name))
            }
            other => Err(self.err(format!("unexpected token {:?} in expression", other))),
        }
    }
}


/// パターンの要素を読む場所
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ctx {
    /// seq / choice / [...] の中：休み・ヒット・数も書ける
    Seq,
    /// <...> の中：音だけ
    Chord,
}
