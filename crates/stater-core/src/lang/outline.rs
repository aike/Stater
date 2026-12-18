//! トップレベル項目の切り出し。
//!
//! 構文エラーがあっても項目の境界を返せるよう、パーサとは独立に、トークン列の
//! 括弧の深さだけを見て分割する。深さ 0 にある `tempo` / `entry` / `samples` / `let` / `fn` /
//! `bus` / `state` / `def` を項目の先頭とみなし、次の項目の直前のトークンまでを 1 項目とする。

use crate::lang::lexer::{LexError, Lexer, Token};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemKind {
    Tempo,
    Entry,
    Samples,
    Let,
    Fn,
    Bus,
    State,
    /// `def lane`
    Def,
}

impl ItemKind {
    fn from_keyword(s: &str) -> Option<ItemKind> {
        Some(match s {
            "tempo" => ItemKind::Tempo,
            "entry" => ItemKind::Entry,
            "samples" => ItemKind::Samples,
            "let" => ItemKind::Let,
            "fn" => ItemKind::Fn,
            "bus" => ItemKind::Bus,
            "state" => ItemKind::State,
            "def" => ItemKind::Def,
            _ => return None,
        })
    }

    pub fn keyword(self) -> &'static str {
        match self {
            ItemKind::Tempo => "tempo",
            ItemKind::Entry => "entry",
            ItemKind::Samples => "samples",
            ItemKind::Let => "let",
            ItemKind::Fn => "fn",
            ItemKind::Bus => "bus",
            ItemKind::State => "state",
            ItemKind::Def => "def",
        }
    }
}

#[derive(Debug, Clone)]
pub struct OutlineItem {
    pub kind: ItemKind,
    /// `let` / `fn` / `bus` / `state` の名前。`tempo` と `entry` は None
    pub name: Option<String>,
    /// バイト範囲（半開区間）。先頭のキーワードから最後のトークンの終わりまで
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone)]
pub struct Stray {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Default)]
pub struct Outline {
    pub items: Vec<OutlineItem>,
    /// 最初の項目より前にある、項目に属さないトークン
    pub stray: Option<Stray>,
    pub lex_error: Option<LexError>,
}

pub fn outline(src: &str) -> Outline {
    let (toks, lex_error) = Lexer::new(src).tokenize_partial();
    let mut items: Vec<OutlineItem> = Vec::new();
    let mut stray: Option<Stray> = None;
    let mut depth: i32 = 0;

    for (i, t) in toks.iter().enumerate() {
        if matches!(t.tok, Token::Eof) {
            break;
        }
        if depth == 0 {
            if let Token::Ident(word) = &t.tok {
                if let Some(kind) = ItemKind::from_keyword(word) {
                    let name = match kind {
                        ItemKind::Tempo | ItemKind::Entry | ItemKind::Samples => None,
                        // `def lane 名前`
                        ItemKind::Def => match (toks.get(i + 1).map(|n| &n.tok), toks.get(i + 2).map(|n| &n.tok)) {
                            (Some(Token::Ident(l)), Some(Token::Ident(n))) if l == "lane" => Some(n.clone()),
                            _ => None,
                        },
                        _ => match toks.get(i + 1).map(|n| &n.tok) {
                            Some(Token::Ident(n)) => Some(n.clone()),
                            _ => None,
                        },
                    };
                    items.push(OutlineItem { kind, name, start: t.start, end: t.end });
                    continue;
                }
            }
        }
        match t.tok {
            Token::LBrace | Token::LParen | Token::LBracket => depth += 1,
            Token::RBrace | Token::RParen | Token::RBracket => depth = (depth - 1).max(0),
            _ => {}
        }
        match items.last_mut() {
            Some(item) => item.end = t.end,
            None => {
                let s = stray.get_or_insert(Stray { start: t.start, end: t.end });
                s.end = t.end;
            }
        }
    }

    Outline { items, stray, lex_error }
}
