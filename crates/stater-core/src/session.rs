//! エディタ連携のための文書モデル（入出力なし）。
//!
//! - `analyze`：文書をトップレベル項目（ブロック）に分け、ブロックごとに解析する。
//!   構文エラーのあるブロックがあっても、ほかのブロックは解析できる。
//! - `Session`：最後に評価した各ブロックの定義を覚えておき、一部のブロックだけを
//!   評価するときに、エンジンへ渡すプログラム全体を組み立てる。
//!
//! 位置はすべて UTF-8 のバイト単位。

use std::collections::{HashMap, HashSet};

use crate::dsp::util_nodes::ControlValue;
use crate::lang::ast::*;
use crate::lang::outline::{outline, ItemKind};
use crate::lang::parser::parse_source_spanned;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockRole {
    /// 鳴るもの（state, bus）
    Player,
    /// 関数・定数（fn, let）
    Definition,
    /// 全体の設定（tempo, entry）
    Setup,
}

#[derive(Debug, Clone)]
pub enum ItemDecl {
    Tempo(f64),
    Entry(String),
    Samples(Vec<String>),
    Let(LetDecl),
    Fn(FnDecl),
    Bus(BusDecl),
    State(StateDecl),
    DefLane(DefLaneDecl),
}

#[derive(Debug, Clone)]
pub struct Block {
    pub id: String,
    pub name: Option<String>,
    pub kind: ItemKind,
    pub start: usize,
    pub end: usize,
    /// 解析できなければ None（エラーは `Analysis::diagnostics` にある）
    pub decl: Option<ItemDecl>,
    /// ステートのレーン（ミュート・ソロの単位。ID は `ステート.レーン`）
    pub lanes: Vec<LaneInfo>,
    /// ブロック内のノブ
    pub controls: Vec<ControlInfo>,
    /// ブロック内の `sample("...")` のパス（ファイルがあるかの確認用）
    pub samples: Vec<SampleRef>,
    /// ブロック内のメーター（`meter.level()` など）
    pub meters: Vec<MeterInfo>,
    /// ステートが使っている `def lane` のブロック ID（def を書き換えたら「評価後に変更あり」にする）
    pub uses: Vec<String>,
}

/// protocol.md §11.1 の Meter（本文中に書いたもの）
#[derive(Debug, Clone)]
pub struct MeterInfo {
    pub id: String,
    pub block_id: String,
    /// "level" | "scope" | "spectrum"
    pub kind: String,
    /// `meter.level()` 全体
    pub start: usize,
    pub end: usize,
}

/// `sample("パス", ...)` の第 1 引数。位置は文字列リテラル（引用符を含む）
#[derive(Debug, Clone)]
pub struct SampleRef {
    pub path: String,
    pub start: usize,
    pub end: usize,
}

/// `sample` `(` `"..."` の並びを探す（構文木の文字列には位置がないので、字句から探す）
fn find_samples(slice: &str, offset: usize) -> Vec<SampleRef> {
    use crate::lang::lexer::{Lexer, Token};
    let (toks, _) = Lexer::new(slice).tokenize_partial();
    toks.windows(3)
        .filter_map(|w| match (&w[0].tok, &w[1].tok, &w[2].tok) {
            (Token::Ident(f), Token::LParen, Token::Str(p)) if f == "sample" => {
                Some(SampleRef { path: p.clone(), start: offset + w[2].start, end: offset + w[2].end })
            }
            _ => None,
        })
        .collect()
}

#[derive(Debug, Clone)]
pub struct LaneInfo {
    pub id: String,
    pub name: String,
    pub start: usize,
    pub end: usize,
}

/// protocol.md §8.1 の Control に対応する
#[derive(Debug, Clone)]
pub struct ControlInfo {
    pub id: String,
    pub block_id: String,
    pub start: usize,
    pub end: usize,
    pub value_start: usize,
    pub value_end: usize,
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub curve: KnobCurve,
    pub step: Option<f64>,
    /// 書き戻すときの小数桁数
    pub precision: u32,
    pub label: String,
    /// beat のとき（このときノブの欄は使わない）
    pub beat: Option<BeatInfo>,
}

#[derive(Debug, Clone)]
pub struct BeatInfo {
    /// 区切りなしのステップ列（`x` `X` `.`）
    pub steps: String,
    pub groups: Vec<usize>,
}

impl ControlInfo {
    pub fn value(&self) -> ControlValue {
        match &self.beat {
            Some(b) => ControlValue::Steps(parse_beat_steps(&b.steps).map(|r| r.0).unwrap_or_default()),
            None => ControlValue::Num(self.value),
        }
    }
}

impl Block {
    pub fn role(&self) -> BlockRole {
        match self.kind {
            ItemKind::State | ItemKind::Bus => BlockRole::Player,
            ItemKind::Fn | ItemKind::Let | ItemKind::Def => BlockRole::Definition,
            ItemKind::Tempo | ItemKind::Entry | ItemKind::Samples => BlockRole::Setup,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone)]
pub struct Diag {
    pub severity: Severity,
    pub start: usize,
    pub end: usize,
    pub message: String,
    pub block_id: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Analysis {
    pub blocks: Vec<Block>,
    pub diagnostics: Vec<Diag>,
}

impl Analysis {
    pub fn block(&self, id: &str) -> Option<&Block> {
        self.blocks.iter().find(|b| b.id == id)
    }

    /// 範囲に重なるブロック。`from == to`（カーソル位置）なら、その位置を含むブロック。
    pub fn blocks_in_range(&self, from: usize, to: usize) -> Vec<String> {
        self.blocks
            .iter()
            .filter(|b| if from == to { b.start <= from && from <= b.end } else { b.start < to && from < b.end })
            .map(|b| b.id.clone())
            .collect()
    }

    /// ブロックの見出し（先頭行）の範囲。ブロック全体ではなく見出しに波線を引くために使う。
    pub fn header_range(&self, src: &str, id: &str) -> Option<(usize, usize)> {
        let b = self.block(id)?;
        let end = src[b.start..b.end].find('\n').map(|i| b.start + i).unwrap_or(b.end);
        Some((b.start, end.max(b.start + 1).min(src.len().max(b.start + 1))))
    }
}

pub fn analyze(src: &str) -> Analysis {
    let ol = outline(src);
    let mut blocks = Vec::with_capacity(ol.items.len());
    let mut diagnostics = Vec::new();
    let mut used: HashSet<String> = HashSet::new();

    if let Some(s) = &ol.stray {
        diagnostics.push(Diag {
            severity: Severity::Error,
            start: s.start,
            end: s.end,
            message: "unexpected text outside of a top-level item (expected tempo, entry, samples, let, fn, def, bus or state)".into(),
            block_id: None,
        });
    }
    if let Some(e) = &ol.lex_error {
        let inside = ol.items.iter().any(|i| i.start <= e.pos && e.pos < i.end);
        if !inside {
            diagnostics.push(Diag { severity: Severity::Error, start: e.pos, end: e.pos + 1, message: e.message.clone(), block_id: None });
        }
    }

    let mut seen_names: HashMap<(&'static str, String), usize> = HashMap::new();
    for item in &ol.items {
        let base = match &item.name {
            Some(n) => n.clone(),
            None => item.kind.keyword().to_string(),
        };
        let mut id = base.clone();
        if used.contains(&id) {
            id = format!("{}:{}", item.kind.keyword(), base);
            let mut n = 2;
            while used.contains(&id) {
                id = format!("{}:{}~{}", item.kind.keyword(), base, n);
                n += 1;
            }
        }
        used.insert(id.clone());

        if let Some(name) = &item.name {
            let key = (item.kind.keyword(), name.clone());
            if seen_names.insert(key, item.start).is_some() {
                diagnostics.push(Diag {
                    severity: Severity::Warning,
                    start: item.start,
                    end: item.end.min(item.start + item.kind.keyword().len() + 1 + name.len()),
                    message: format!("duplicate {} '{}' (the later one wins)", item.kind.keyword(), name),
                    block_id: Some(id.clone()),
                });
            }
        }

        let slice = &src[item.start..item.end];
        let mut lanes = Vec::new();
        let mut controls = Vec::new();
        let mut meters = Vec::new();
        let decl = match parse_source_spanned(slice) {
            Ok(p) => match extract(item.kind, p) {
                Some(mut d) => {
                    let mut ctx = KnobCtx { block_id: &id, offset: item.start, controls: &mut controls, meters: Vec::new(), errors: Vec::new(), warnings: Vec::new() };
                    ctx.visit(&mut d, &mut lanes);
                    meters = std::mem::take(&mut ctx.meters);
                    for (span, message) in std::mem::take(&mut ctx.warnings) {
                        diagnostics.push(Diag { severity: Severity::Warning, start: span.start, end: span.end, message, block_id: Some(id.clone()) });
                    }
                    if ctx.errors.is_empty() {
                        Some(d)
                    } else {
                        let errors = std::mem::take(&mut ctx.errors);
                        for (span, message) in errors {
                            diagnostics.push(Diag { severity: Severity::Error, start: span.start, end: span.end, message, block_id: Some(id.clone()) });
                        }
                        None
                    }
                }
                None => None,
            },
            Err(e) => {
                diagnostics.push(Diag {
                    severity: Severity::Error,
                    start: item.start + e.start.min(slice.len()),
                    end: item.start + e.end.min(slice.len()).max(e.start.min(slice.len())),
                    message: e.message,
                    block_id: Some(id.clone()),
                });
                None
            }
        };
        let samples = find_samples(slice, item.start);
        blocks.push(Block { id, name: item.name.clone(), kind: item.kind, start: item.start, end: item.end, decl, lanes, controls, samples, meters, uses: vec![] });
    }

    expand_defs(&mut blocks, &mut diagnostics);
    Analysis { blocks, diagnostics }
}

/// ステートの `lane 名前(...)` を、今の文書の `def lane` で展開する（language.md §4.5）
fn expand_defs(blocks: &mut [Block], diagnostics: &mut Vec<Diag>) {
    let mut defs: HashMap<String, DefLaneDecl> = HashMap::new();
    let mut def_ids: HashMap<String, String> = HashMap::new();
    // パターンで使える let（音・リスト・和音）
    let mut lets: HashMap<String, Expr> = HashMap::new();
    let mut let_ids: HashMap<String, String> = HashMap::new();
    for b in blocks.iter() {
        if let Some(ItemDecl::Let(l)) = &b.decl {
            lets.insert(l.name.clone(), l.value.clone());
            let_ids.insert(l.name.clone(), b.id.clone());
        } else if let (ItemKind::Let, Some(n)) = (b.kind, &b.name) {
            let_ids.entry(n.clone()).or_insert_with(|| b.id.clone());
        }
        if let Some(ItemDecl::DefLane(d)) = &b.decl {
            defs.insert(d.name.clone(), d.clone());
            def_ids.insert(d.name.clone(), b.id.clone());
        } else if let (ItemKind::Def, Some(n)) = (b.kind, &b.name) {
            // 構文エラーのある def も、どのステートが使っているかは分かるようにする
            def_ids.entry(n.clone()).or_insert_with(|| b.id.clone());
        }
    }
    for b in blocks.iter_mut() {
        let Some(ItemDecl::State(st)) = &mut b.decl else { continue };
        let used = crate::lang::expand::used_defs(st);
        b.uses = used.iter().filter_map(|n| def_ids.get(n).cloned()).collect();
        if let Some(broken) = used.iter().find(|n| def_ids.contains_key(*n) && !defs.contains_key(*n)) {
            let span = st.lanes.iter().find(|l| matches!(&l.kind, LaneKind::Use(u) if &u.def == broken)).map(|l| l.span).unwrap_or_default();
            diagnostics.push(Diag {
                severity: Severity::Error,
                start: span.start,
                end: span.end,
                message: format!("def lane '{}' has errors; fix it first", broken),
                block_id: Some(b.id.clone()),
            });
            b.decl = None;
            continue;
        }
        if let Err((span, message)) = crate::lang::expand::expand_state(st, &defs) {
            diagnostics.push(Diag { severity: Severity::Error, start: span.start, end: span.end, message, block_id: Some(b.id.clone()) });
            b.decl = None;
            continue;
        }
        // パターンの中の let の名前：使っている let も評価の対象にし、その時点の値で置き換える
        for n in crate::lang::expand::used_names(st, &lets) {
            if let Some(id) = let_ids.get(&n) {
                if !b.uses.contains(id) {
                    b.uses.push(id.clone());
                }
            }
        }
        if let Err((span, message)) = crate::lang::expand::resolve_names(st, &lets) {
            diagnostics.push(Diag { severity: Severity::Error, start: span.start, end: span.end, message, block_id: Some(b.id.clone()) });
            b.decl = None;
        }
    }
}

/// ノブに ID を付け、位置を文書全体の位置に直し、一覧を作る。
///
/// ID は `<ブロック>.<レーン>.<ノード>.<引数>` のように構文上の位置から決める
/// （例：`intro.pad.filter.lowpass.cutoff`）。`name:` があれば `<ブロック>.<名前>`。
/// 通し番号を使わないので、ほかのノブを書き足しても ID は変わらない（protocol.md §8.3）。
struct KnobCtx<'a> {
    block_id: &'a str,
    offset: usize,
    controls: &'a mut Vec<ControlInfo>,
    meters: Vec<MeterInfo>,
    errors: Vec<(Span, String)>,
    warnings: Vec<(Span, String)>,
}

impl KnobCtx<'_> {
    fn visit(&mut self, decl: &mut ItemDecl, lanes: &mut Vec<LaneInfo>) {
        match decl {
            ItemDecl::State(st) => {
                for lane in &mut st.lanes {
                    lane.span = lane.span.shifted(self.offset);
                    let prefix = format!("{}.{}", st.name, lane.name);
                    lanes.push(LaneInfo { id: prefix.clone(), name: lane.name.clone(), start: lane.span.start, end: lane.span.end });
                    match &mut lane.kind {
                        LaneKind::Continuous(p) => self.pipeline(p, &prefix),
                        LaneKind::Triggered { pattern, voice, keys, opts, seed, .. } => {
                            if let Some(e) = seed {
                                self.expr(e, &format!("{prefix}.seed"), "seed");
                            }
                            self.pattern(pattern, &prefix, &lane.name);
                            self.keys(pattern, keys, &prefix);
                            if opts.mono && has_chord(pattern) {
                                // 「lane 名前」の部分に出す
                                let head = Span { start: lane.span.start, end: lane.span.start + 5 + lane.name.len() };
                                self.warnings.push((head, "mono lane plays only the highest note of each chord <...>".into()));
                            }
                            self.pipeline(voice, &prefix);
                        }
                        // 呼び出し側の引数のノブは、このステートのもの（ID は `ステート.レーン.引数`）
                        LaneKind::Use(u) => {
                            for (k, v) in &mut u.args {
                                self.def_arg(v, &prefix, k, &lane.name);
                            }
                        }
                    }
                }
                for oc in &mut st.on_clauses {
                    self.forbid(&mut oc.condition, "knob() cannot be used in an on condition");
                }
            }
            ItemDecl::Bus(b) => {
                let prefix = b.name.clone();
                self.pipeline(&mut b.body, &prefix);
            }
            ItemDecl::Fn(f) => {
                let prefix = f.name.clone();
                self.pipeline(&mut f.body, &prefix);
            }
            // def の中のノブは、展開した全部のステートで共有する 1 つのノブ（ID は `def名.…`）
            ItemDecl::DefLane(d) => {
                d.span = d.span.shifted(self.offset);
                let prefix = d.name.clone();
                for p in &mut d.params {
                    if let Some(v) = &mut p.default {
                        self.def_arg(v, &prefix, &p.name, &d.name);
                    }
                }
                match &mut d.body {
                    LaneKind::Continuous(p) => self.pipeline(p, &prefix),
                    LaneKind::Triggered { pattern, voice, keys, seed, .. } => {
                        if let Some(e) = seed {
                            self.expr(e, &format!("{prefix}.seed"), "seed");
                        }
                        self.pattern(pattern, &prefix, &d.name);
                        self.keys(pattern, keys, &prefix);
                        self.pipeline(voice, &prefix);
                    }
                    LaneKind::Use(_) => {}
                }
            }
            ItemDecl::Let(l) => self.forbid(&mut l.value, "knob() cannot be used in let; write it where the value is used"),
            ItemDecl::Tempo(_) | ItemDecl::Entry(_) | ItemDecl::Samples(_) => {}
        }
    }

    /// `pattern: ... |> meter.keys()`：メーターとして ID を付ける。音の高さのないパターンなら警告
    fn keys(&mut self, pattern: &PatternExpr, keys: &mut Option<NodeExpr>, prefix: &str) {
        let Some(n) = keys else { return };
        self.node(n, prefix);
        fn pitched(p: &PatternExpr) -> Option<bool> {
            match p {
                // def の引数で渡すパターン（仮の空の seq）は分からない
                PatternExpr::Seq(t) if t.is_empty() => None,
                PatternExpr::Seq(t) | PatternExpr::Choice(t) => Some(t.iter().any(|t| matches!(t, PatternToken::Pitch(_) | PatternToken::Chord(_)))),
                PatternExpr::Prob(_, inner) => pitched(inner),
                PatternExpr::Euclidean { .. } | PatternExpr::Beat(_) | PatternExpr::Downbeat => Some(false),
                PatternExpr::Pending { .. } => None,
                PatternExpr::Dynamic { items, .. } => Some(!crate::lang::lists::possible_notes(items).is_empty()),
            }
        }
        if pitched(pattern) == Some(false) {
            self.warnings.push((n.span, "meter.keys(): this pattern has no notes (pitches), so the keyboard stays empty".into()));
        }
    }

    fn def_arg(&mut self, v: &mut DefArg, prefix: &str, param: &str, lane: &str) {
        match v {
            DefArg::Expr(e) => self.expr(e, &format!("{}.{}", prefix, param), param),
            DefArg::Pattern(p) => self.pattern(p, prefix, lane),
        }
    }

    fn unique_id(&self, base: String) -> String {
        let mut id = base.clone();
        let mut n = 2;
        while self.controls.iter().any(|c| c.id == id) {
            id = format!("{}~{}", base, n);
            n += 1;
        }
        id
    }

    fn pattern(&mut self, p: &mut PatternExpr, prefix: &str, lane: &str) {
        match p {
            PatternExpr::Beat(b) => {
                let id = self.unique_id(match &b.name {
                    Some(n) => format!("{}.{}", self.block_id, n),
                    None => format!("{}.pattern", prefix),
                });
                b.id = id.clone();
                b.span = b.span.shifted(self.offset);
                b.value_span = b.value_span.shifted(self.offset);
                self.controls.push(ControlInfo {
                    id,
                    block_id: self.block_id.to_string(),
                    start: b.span.start,
                    end: b.span.end,
                    value_start: b.value_span.start,
                    value_end: b.value_span.end,
                    value: 0.0,
                    min: 0.0,
                    max: 1.0,
                    curve: KnobCurve::Lin,
                    step: None,
                    precision: 0,
                    label: b.name.clone().unwrap_or_else(|| lane.to_string()),
                    beat: Some(BeatInfo { steps: format_beat_steps(&b.steps), groups: b.groups.clone() }),
                });
            }
            PatternExpr::Prob(_, inner) => self.pattern(inner, prefix, lane),
            PatternExpr::Pending { items, .. } => shift_items(items, self.offset),
            _ => {}
        }
    }

    fn pipeline(&mut self, p: &mut Pipeline, prefix: &str) {
        for node in &mut p.0 {
            self.node(node, prefix);
        }
    }

    fn node(&mut self, n: &mut NodeExpr, prefix: &str) {
        let node_name = match &n.namespace {
            Some(ns) => format!("{}.{}", ns, n.name),
            None => n.name.clone(),
        };
        n.span = n.span.shifted(self.offset);
        if n.namespace.as_deref() == Some("meter") {
            // ID：`name: x` があれば `<ブロック>.x`、なければ `<ステート>.<レーン>.meter.<種類>`
            let named = n.args.iter().find_map(|a| match a {
                Arg::Named(k, Expr::Ident(v)) if k == "name" => Some(v.clone()),
                _ => None,
            });
            let base = match named {
                Some(v) => format!("{}.{}", self.block_id, v),
                None => format!("{}.{}", prefix, node_name),
            };
            let mut id = base.clone();
            let mut k = 2;
            while self.meters.iter().any(|m| m.id == id) {
                id = format!("{}~{}", base, k);
                k += 1;
            }
            n.tag = id.clone();
            self.meters.push(MeterInfo { id, block_id: self.block_id.to_string(), kind: n.name.clone(), start: n.span.start, end: n.span.end });
            return;
        }
        let mut pos = 0;
        for a in &mut n.args {
            let (arg_name, e) = match a {
                Arg::Named(name, e) => (name.clone(), e),
                Arg::Positional(e) => {
                    pos += 1;
                    ((pos - 1).to_string(), e)
                }
            };
            let label = if arg_name.chars().all(|c| c.is_ascii_digit()) { n.name.clone() } else { arg_name.clone() };
            self.expr(e, &format!("{}.{}.{}", prefix, node_name, arg_name), &label);
        }
    }

    fn expr(&mut self, e: &mut Expr, path: &str, label: &str) {
        match e {
            Expr::Knob(k) => {
                let base = match &k.name {
                    Some(n) => format!("{}.{}", self.block_id, n),
                    None => path.to_string(),
                };
                let id = self.unique_id(base);
                k.id = id.clone();
                k.span = k.span.shifted(self.offset);
                k.value_span = k.value_span.shifted(self.offset);
                self.controls.push(ControlInfo {
                    id,
                    block_id: self.block_id.to_string(),
                    start: k.span.start,
                    end: k.span.end,
                    value_start: k.value_span.start,
                    value_end: k.value_span.end,
                    value: k.value,
                    min: k.min,
                    max: k.max,
                    curve: k.curve,
                    step: k.step,
                    precision: precision(k.min, k.max, k.step),
                    label: k.name.clone().unwrap_or_else(|| label.to_string()),
                    beat: None,
                });
            }
            Expr::Node(n) => self.node(n, path),
            Expr::BinOp(l, _, r) => {
                self.expr(l, path, label);
                self.expr(r, path, label);
            }
            Expr::Neg(x) | Expr::UnaryNot(x) | Expr::Member(x, _) => self.expr(x, path, label),
            Expr::List(items) => {
                for (i, x) in items.iter_mut().enumerate() {
                    self.expr(x, &format!("{}.{}", path, i), label);
                }
            }
            _ => {}
        }
    }

    fn forbid(&mut self, e: &mut Expr, message: &str) {
        let mut spans = Vec::new();
        collect_knob_spans(e, &mut spans);
        for sp in spans {
            self.errors.push((sp.shifted(self.offset), message.to_string()));
        }
    }
}

fn collect_knob_spans(e: &Expr, out: &mut Vec<Span>) {
    match e {
        Expr::Knob(k) => out.push(k.span),
        Expr::Node(n) => {
            for a in &n.args {
                match a {
                    Arg::Named(_, x) | Arg::Positional(x) => collect_knob_spans(x, out),
                }
            }
        }
        Expr::BinOp(l, _, r) => {
            collect_knob_spans(l, out);
            collect_knob_spans(r, out);
        }
        Expr::Neg(x) | Expr::UnaryNot(x) | Expr::Member(x, _) => collect_knob_spans(x, out),
        Expr::List(items) => items.iter().for_each(|x| collect_knob_spans(x, out)),
        _ => {}
    }
}

/// 書き戻すときの小数桁数。step があればその桁、なければ範囲の幅から決める
fn precision(min: f64, max: f64, step: Option<f64>) -> u32 {
    if let Some(s) = step {
        let text = format!("{}", s);
        return text.split('.').nth(1).map(|d| d.len() as u32).unwrap_or(0);
    }
    let span = (max - min).abs();
    if span >= 100.0 {
        0
    } else if span >= 10.0 {
        1
    } else if span > 1.0 {
        2
    } else {
        3
    }
}

fn extract(kind: ItemKind, p: Program) -> Option<ItemDecl> {
    Some(match kind {
        ItemKind::Tempo => ItemDecl::Tempo(p.tempo),
        ItemKind::Entry => ItemDecl::Entry(p.entry?),
        ItemKind::Samples => ItemDecl::Samples(p.sample_dirs),
        ItemKind::Let => ItemDecl::Let(p.lets.into_iter().next()?),
        ItemKind::Fn => ItemDecl::Fn(p.fns.into_iter().next()?),
        ItemKind::Bus => ItemDecl::Bus(p.buses.into_iter().next()?),
        ItemKind::State => ItemDecl::State(p.states.into_iter().next()?),
        ItemKind::Def => ItemDecl::DefLane(p.def_lanes.into_iter().next()?),
    })
}

/// 評価の準備結果
#[derive(Debug, Clone)]
pub struct Prepared {
    pub program: Program,
    /// 評価に成功したら確定する定義（対象ブロックと、初めて使われる定義ブロック）
    pub commits: Vec<(String, ItemDecl)>,
    /// 停止中だった場合に再生を始めるステートの候補（対象に含まれるステート）
    pub start_candidates: Vec<String>,
    pub targets: Vec<String>,
    /// 対象ブロックのノブの値（テキストが正なので、評価したらこの値にそろえる）
    pub control_values: Vec<(String, ControlValue)>,
}

/// 評価済みの定義を覚えておく。
#[derive(Debug, Default)]
pub struct Session {
    committed: HashMap<String, ItemDecl>,
    order: Vec<String>,
}

impl Session {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_committed(&self, id: &str) -> bool {
        self.committed.contains_key(id)
    }

    /// 評価済みの定義が、今の文書のブロックと同じか（ブロックの「変更あり」判定用）
    pub fn committed_matches(&self, block: &Block) -> bool {
        match (self.committed.get(&block.id), &block.decl) {
            (Some(a), Some(b)) => format!("{:?}", a) == format!("{:?}", b),
            _ => false,
        }
    }

    /// `targets` のブロックだけを今の文書の内容で評価するための、プログラム全体を組み立てる。
    ///
    /// - 対象のブロックは、文書の内容を使う（解析エラーがあれば全体を失敗にする）。
    /// - 対象外のブロックは、評価済みならその版を使う。
    /// - 対象外で未評価の fn / let / bus / tempo / entry は、参照できるよう文書の内容を使う。
    ///   未評価のステートは含めない（鳴らすのは評価したものだけ）。
    pub fn prepare(&self, analysis: &Analysis, targets: &[String]) -> Result<Prepared, Vec<Diag>> {
        let target_set: HashSet<&str> = targets.iter().map(|s| s.as_str()).collect();
        let mut errors = Vec::new();
        let mut items: Vec<(String, ItemDecl)> = Vec::new();
        let mut commits = Vec::new();
        let mut included: HashSet<String> = HashSet::new();

        for b in &analysis.blocks {
            if target_set.contains(b.id.as_str()) {
                match &b.decl {
                    Some(d) => {
                        items.push((b.id.clone(), d.clone()));
                        commits.push((b.id.clone(), d.clone()));
                        included.insert(b.id.clone());
                    }
                    None => errors.extend(analysis.diagnostics.iter().filter(|d| d.block_id.as_deref() == Some(b.id.as_str())).cloned()),
                }
            } else if let Some(d) = self.committed.get(&b.id) {
                items.push((b.id.clone(), d.clone()));
                included.insert(b.id.clone());
            } else if b.kind != ItemKind::State {
                if let Some(d) = &b.decl {
                    items.push((b.id.clone(), d.clone()));
                    commits.push((b.id.clone(), d.clone()));
                    included.insert(b.id.clone());
                }
            }
        }
        if !errors.is_empty() {
            return Err(errors);
        }
        // 文書から消えたが、評価済みのもの（エンジンには定義が残っている）
        for id in &self.order {
            if !included.contains(id) {
                if let Some(d) = self.committed.get(id) {
                    items.insert(0, (id.clone(), d.clone()));
                }
            }
        }

        let mut program = Program { tempo: 120.0, entry: None, sample_dirs: vec![], lets: vec![], fns: vec![], buses: vec![], states: vec![], def_lanes: vec![] };
        for (_, d) in items {
            match d {
                ItemDecl::Tempo(t) => program.tempo = t,
                ItemDecl::Entry(e) => program.entry = Some(e),
                ItemDecl::Samples(d) => program.sample_dirs.extend(d),
                ItemDecl::Let(l) => program.lets.push(l),
                ItemDecl::Fn(f) => program.fns.push(f),
                ItemDecl::Bus(b) => program.buses.push(b),
                ItemDecl::State(s) => program.states.push(s),
                // def lane はステートの中で展開済み。エンジンには渡さない
                ItemDecl::DefLane(_) => {}
            }
        }

        let start_candidates = analysis
            .blocks
            .iter()
            .filter(|b| target_set.contains(b.id.as_str()) && b.kind == ItemKind::State)
            .filter_map(|b| b.name.clone())
            .collect();

        let control_values = analysis
            .blocks
            .iter()
            .filter(|b| target_set.contains(b.id.as_str()))
            .flat_map(|b| b.controls.iter().map(|c| (c.id.clone(), c.value())))
            .collect();

        Ok(Prepared { program, commits, start_candidates, targets: targets.to_vec(), control_values })
    }

    pub fn commit(&mut self, commits: Vec<(String, ItemDecl)>) {
        for (id, d) in commits {
            if !self.committed.contains_key(&id) {
                self.order.push(id.clone());
            }
            self.committed.insert(id, d);
        }
    }

    /// エンジンの検証エラー（"state 'x' lane 'y': ..." など）が、どのブロックのものかを推定する。
    pub fn attribute_error<'a>(analysis: &'a Analysis, message: &str, fallback: &'a [String]) -> Option<&'a Block> {
        for kw in ["state", "bus"] {
            let prefix = format!("{} '", kw);
            if let Some(rest) = message.strip_prefix(&prefix) {
                if let Some(name) = rest.split('\'').next() {
                    if let Some(b) = analysis.blocks.iter().find(|b| b.kind.keyword() == kw && b.name.as_deref() == Some(name)) {
                        return Some(b);
                    }
                }
            }
        }
        fallback.first().and_then(|id| analysis.block(id))
    }
}

fn has_chord(p: &PatternExpr) -> bool {
    match p {
        PatternExpr::Seq(t) | PatternExpr::Choice(t) => t.iter().any(|t| matches!(t, PatternToken::Chord(_))),
        PatternExpr::Prob(_, inner) => has_chord(inner),
        PatternExpr::Dynamic { items, .. } | PatternExpr::Pending { items, .. } => has_pack(items),
        _ => false,
    }
}

fn has_pack(items: &[PatItem]) -> bool {
    items.iter().any(|i| match i {
        PatItem::Pack(..) => true,
        PatItem::List(x) | PatItem::Func { args: x, .. } => has_pack(x),
        _ => false,
    })
}

fn shift_items(items: &mut [PatItem], offset: usize) {
    for i in items {
        match i {
            PatItem::Name(_, span) => *span = span.shifted(offset),
            PatItem::Pack(inner, span) | PatItem::Func { args: inner, span, .. } => {
                *span = span.shifted(offset);
                shift_items(inner, offset);
            }
            PatItem::List(inner) => shift_items(inner, offset),
            _ => {}
        }
    }
}
