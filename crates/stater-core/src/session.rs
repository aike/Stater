//! エディタ連携のための文書モデル（入出力なし）。
//!
//! - `analyze`：文書をトップレベル項目（ブロック）に分け、ブロックごとに解析する。
//!   構文エラーのあるブロックがあっても、ほかのブロックは解析できる。
//! - `Session`：最後に評価した各ブロックの定義を覚えておき、一部のブロックだけを
//!   評価するときに、エンジンへ渡すプログラム全体を組み立てる。
//!
//! 位置はすべて UTF-8 のバイト単位。

use std::collections::{HashMap, HashSet};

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
    Let(LetDecl),
    Fn(FnDecl),
    Bus(BusDecl),
    State(StateDecl),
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
}

impl Block {
    pub fn role(&self) -> BlockRole {
        match self.kind {
            ItemKind::State | ItemKind::Bus => BlockRole::Player,
            ItemKind::Fn | ItemKind::Let => BlockRole::Definition,
            ItemKind::Tempo | ItemKind::Entry => BlockRole::Setup,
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
            message: "unexpected text outside of a top-level item (expected tempo, entry, let, fn, bus or state)".into(),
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
        let decl = match parse_source_spanned(slice) {
            Ok(p) => extract(item.kind, p),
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
        blocks.push(Block { id, name: item.name.clone(), kind: item.kind, start: item.start, end: item.end, decl });
    }

    Analysis { blocks, diagnostics }
}

fn extract(kind: ItemKind, p: Program) -> Option<ItemDecl> {
    Some(match kind {
        ItemKind::Tempo => ItemDecl::Tempo(p.tempo),
        ItemKind::Entry => ItemDecl::Entry(p.entry?),
        ItemKind::Let => ItemDecl::Let(p.lets.into_iter().next()?),
        ItemKind::Fn => ItemDecl::Fn(p.fns.into_iter().next()?),
        ItemKind::Bus => ItemDecl::Bus(p.buses.into_iter().next()?),
        ItemKind::State => ItemDecl::State(p.states.into_iter().next()?),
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

        let mut program = Program { tempo: 120.0, entry: None, lets: vec![], fns: vec![], buses: vec![], states: vec![] };
        for (_, d) in items {
            match d {
                ItemDecl::Tempo(t) => program.tempo = t,
                ItemDecl::Entry(e) => program.entry = Some(e),
                ItemDecl::Let(l) => program.lets.push(l),
                ItemDecl::Fn(f) => program.fns.push(f),
                ItemDecl::Bus(b) => program.buses.push(b),
                ItemDecl::State(s) => program.states.push(s),
            }
        }

        let start_candidates = analysis
            .blocks
            .iter()
            .filter(|b| target_set.contains(b.id.as_str()) && b.kind == ItemKind::State)
            .filter_map(|b| b.name.clone())
            .collect();

        Ok(Prepared { program, commits, start_candidates, targets: targets.to_vec() })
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
