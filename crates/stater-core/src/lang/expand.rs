//! `def lane` の展開（language.md §4.5）。
//!
//! ステートの `lane 名前(...)`（`LaneKind::Use`）を、`def lane` の本体に引数を当てはめた
//! 普通のレーンに置き換える。展開は構文を読んだ後に行うので、引数の中の `,` や括弧で
//! 書き方が壊れることはない。
//!
//! エディタ連携（session.rs）では、ステートを評価するときに、その時点の文書の `def` で展開する。

use std::collections::HashMap;

use crate::lang::ast::*;
use crate::lang::lexer::TimeUnit;

/// プログラム全体の `def lane` を、すべてのステートで展開する（ファイルをそのまま鳴らすとき）
pub fn expand_program(p: &mut Program) -> Result<(), String> {
    let defs: HashMap<String, DefLaneDecl> = p.def_lanes.iter().map(|d| (d.name.clone(), d.clone())).collect();
    let lets: HashMap<String, Expr> = p.lets.iter().map(|l| (l.name.clone(), l.value.clone())).collect();
    for st in &mut p.states {
        expand_state(st, &defs).map_err(|(_, m)| m)?;
        resolve_names(st, &lets).map_err(|(_, m)| m)?;
    }
    Ok(())
}

// ---- パターンの中の let の名前（language.md §5.2.2） ----

/// ステートのパターンが使っている let の名前（let の中で使っている名前も）
pub fn used_names(st: &StateDecl, lets: &HashMap<String, Expr>) -> Vec<String> {
    fn items(it: &[PatItem], lets: &HashMap<String, Expr>, out: &mut Vec<String>, depth: u32) {
        for i in it {
            match i {
                PatItem::Name(n, _) if !out.contains(n) => {
                    out.push(n.clone());
                    if let (Some(Expr::Notes(inner)), true) = (lets.get(n), depth < 16) {
                        items(inner, lets, out, depth + 1);
                    }
                }
                PatItem::Pack(x, _) | PatItem::List(x) | PatItem::Func { args: x, .. } => items(x, lets, out, depth),
                _ => {}
            }
        }
    }
    fn pattern(p: &PatternExpr, lets: &HashMap<String, Expr>, out: &mut Vec<String>) {
        match p {
            PatternExpr::Pending { items: it, .. } => items(it, lets, out, 0),
            PatternExpr::Prob(_, inner) => pattern(inner, lets, out),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for l in &st.lanes {
        if let LaneKind::Triggered { pattern: p, .. } = &l.kind {
            pattern(p, lets, &mut out);
        }
    }
    out
}

/// パターンの中の let の名前を値に置き換える（乱数を使うものは Dynamic のまま残す）
pub fn resolve_names(st: &mut StateDecl, lets: &HashMap<String, Expr>) -> Result<(), (Span, String)> {
    fn pattern(p: &mut PatternExpr, lets: &HashMap<String, Expr>) -> Result<(), (Span, String)> {
        use crate::lang::lists::{eval_items, has_random, SeedRng};
        match p {
            PatternExpr::Pending { choice, items } => {
                let items = substitute(items, lets, 0)?;
                // 書き間違いはここで（乱数を使うものも、一度計算してみる）
                let toks = eval_items(&items, &mut SeedRng::new(0))?;
                let choice = *choice;
                *p = if has_random(&items) {
                    PatternExpr::Dynamic { choice, items }
                } else if choice {
                    PatternExpr::Choice(toks)
                } else {
                    PatternExpr::Seq(toks)
                };
                Ok(())
            }
            PatternExpr::Prob(_, inner) => pattern(inner, lets),
            _ => Ok(()),
        }
    }
    for l in &mut st.lanes {
        if let LaneKind::Triggered { pattern: p, .. } = &mut l.kind {
            pattern(p, lets)?;
        }
    }
    Ok(())
}

/// 名前を let の値に置き換えた要素の並び（let の中の名前も。循環は 16 段で止める）
fn substitute(items: &[PatItem], lets: &HashMap<String, Expr>, depth: u32) -> Result<Vec<PatItem>, (Span, String)> {
    items
        .iter()
        .map(|i| {
            Ok(match i {
                PatItem::Name(n, span) => {
                    if depth >= 16 {
                        return Err((*span, format!("'{n}' refers to itself (let names used in a circle)")));
                    }
                    match lets.get(n) {
                        None => return Err((*span, format!("unknown name '{n}' in a pattern (define it with let, e.g. let {n} = <c4'maj>)"))),
                        Some(Expr::Pitch(p)) => PatItem::Notes(vec![p.midi]),
                        Some(Expr::Notes(inner)) => PatItem::List(substitute(inner, lets, depth + 1).map_err(|(_, m)| (*span, m))?),
                        Some(_) => {
                            return Err((
                                *span,
                                format!("'{n}' is not notes or a chord; a let used in a pattern must be a note (c4), a list ([e4, ~, g#4], c4'm7, scale(...)), a chord (<...>) or a list function"),
                            ))
                        }
                    }
                }
                PatItem::Pack(x, span) => PatItem::Pack(substitute(x, lets, depth)?, *span),
                PatItem::List(x) => PatItem::List(substitute(x, lets, depth)?),
                PatItem::Func { f, args, num, span } => PatItem::Func { f: *f, args: substitute(args, lets, depth)?, num: *num, span: *span },
                other => other.clone(),
            })
        })
        .collect()
}

/// ステートの中の呼び出しを展開する。エラーは (レーンの位置, メッセージ)
pub fn expand_state(st: &mut StateDecl, defs: &HashMap<String, DefLaneDecl>) -> Result<(), (Span, String)> {
    for lane in &mut st.lanes {
        if let LaneKind::Use(u) = &lane.kind {
            let kind = expand_use(u, defs).map_err(|m| (lane.span, format!("state '{}' lane '{}': {}", st.name, lane.name, m)))?;
            lane.from_def = Some(u.def.clone());
            lane.kind = kind;
        }
    }
    Ok(())
}

/// ステートが使っている `def lane` の名前
pub fn used_defs(st: &StateDecl) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for l in &st.lanes {
        let name = match &l.kind {
            LaneKind::Use(u) => Some(&u.def),
            _ => l.from_def.as_ref(),
        };
        if let Some(n) = name {
            if !out.contains(n) {
                out.push(n.clone());
            }
        }
    }
    out
}

fn expand_use(u: &DefUse, defs: &HashMap<String, DefLaneDecl>) -> Result<LaneKind, String> {
    let Some(def) = defs.get(&u.def) else {
        let mut names: Vec<&str> = defs.keys().map(|s| s.as_str()).collect();
        names.sort();
        let known = if names.is_empty() { "none defined".to_string() } else { names.join(", ") };
        return Err(format!("no 'def lane {}' (lane needs a body '{{ ... }}' or a def lane name; def lanes: {})", u.def, known));
    };
    let mut bind: HashMap<&str, &DefArg> = HashMap::new();
    for (k, v) in &u.args {
        if !def.params.iter().any(|p| &p.name == k) {
            let names: Vec<&str> = def.params.iter().map(|p| p.name.as_str()).collect();
            return Err(format!("def lane '{}' has no parameter '{}' (parameters: {})", def.name, k, if names.is_empty() { "none".into() } else { names.join(", ") }));
        }
        bind.insert(k, v);
    }
    for p in &def.params {
        if !bind.contains_key(p.name.as_str()) {
            match &p.default {
                Some(d) => {
                    bind.insert(&p.name, d);
                }
                None => return Err(format!("def lane '{}' needs '{}:' (it has no default)", def.name, p.name)),
            }
        }
    }

    let mut kind = def.body.clone();
    // 設定に書いた引数
    for (setting, param) in &def.bound_settings {
        let v = bind[param.as_str()];
        let bad = |what: &str| format!("def lane '{}': '{}' is used as {} '{}', but got {}", def.name, param, setting, what, describe(v));
        match &mut kind {
            LaneKind::Triggered { pattern, rate, opts, seed, .. } => match setting.as_str() {
                "seed" => match v {
                    DefArg::Expr(e) => *seed = Some(Box::new(e.clone())),
                    _ => return Err(bad("a number or an expression;")),
                },
                "pattern" => match v {
                    DefArg::Pattern(p) => *pattern = p.clone(),
                    _ => return Err(bad("a pattern like seq(...);")),
                },
                "rate" => match v {
                    DefArg::Expr(Expr::Rate(n, d)) => *rate = (*n, *d),
                    _ => return Err(bad("a rate like 1/16;")),
                },
                "poly" => match num(v) {
                    Some(n) if n.fract() == 0.0 && (1.0..=64.0).contains(&n) => opts.poly = n as u32,
                    _ => return Err(bad("an integer 1..64;")),
                },
                "mono" => match v {
                    DefArg::Expr(Expr::Bool(b)) => opts.mono = *b,
                    _ => return Err(bad("true or false;")),
                },
                "glide" => match v {
                    DefArg::Expr(Expr::Time(t)) if matches!(t.unit, TimeUnit::Seconds | TimeUnit::Ms) => {
                        opts.glide = if t.unit == TimeUnit::Ms { t.value / 1000.0 } else { t.value }
                    }
                    _ => match num(v) {
                        Some(n) if n >= 0.0 => opts.glide = n,
                        _ => return Err(bad("seconds (e.g. 0.08 or 80ms);")),
                    },
                },
                "gate" => match num(v) {
                    Some(n) if n > 0.0 && n <= 16.0 => opts.gate = n,
                    _ => return Err(bad("a number greater than 0;")),
                },
                _ => {}
            },
            LaneKind::Continuous(_) | LaneKind::Use(_) => {}
        }
    }
    // 式の中の引数
    let exprs: HashMap<&str, &Expr> = bind
        .iter()
        .filter_map(|(k, v)| match v {
            DefArg::Expr(e) => Some((*k, e)),
            DefArg::Pattern(_) => None,
        })
        .collect();
    let patterns: Vec<&str> = bind.iter().filter(|(_, v)| matches!(v, DefArg::Pattern(_))).map(|(k, _)| *k).collect();
    let mut err = None;
    match &mut kind {
        LaneKind::Continuous(p) => subst_pipeline(p, &exprs, &patterns, &mut err),
        LaneKind::Triggered { voice, .. } => subst_pipeline(voice, &exprs, &patterns, &mut err),
        LaneKind::Use(_) => {}
    }
    if let Some(name) = err {
        return Err(format!("def lane '{}': '{}' is a pattern and cannot be used in an expression", def.name, name));
    }
    Ok(kind)
}

fn num(v: &DefArg) -> Option<f64> {
    match v {
        DefArg::Expr(Expr::Num(n)) => Some(*n),
        DefArg::Expr(Expr::Neg(x)) => match x.as_ref() {
            Expr::Num(n) => Some(-n),
            _ => None,
        },
        _ => None,
    }
}

fn describe(v: &DefArg) -> String {
    match v {
        DefArg::Pattern(_) => "a pattern".into(),
        DefArg::Expr(Expr::Rate(n, d)) => format!("{}/{}", n, d),
        DefArg::Expr(Expr::Num(n)) => format!("{}", n),
        DefArg::Expr(Expr::Bool(b)) => format!("{}", b),
        DefArg::Expr(_) => "an expression".into(),
    }
}

fn subst_pipeline(p: &mut Pipeline, exprs: &HashMap<&str, &Expr>, patterns: &[&str], err: &mut Option<String>) {
    for n in &mut p.0 {
        subst_node(n, exprs, patterns, err);
    }
}

fn subst_node(n: &mut NodeExpr, exprs: &HashMap<&str, &Expr>, patterns: &[&str], err: &mut Option<String>) {
    for a in &mut n.args {
        let (Arg::Named(_, e) | Arg::Positional(e)) = a;
        subst_expr(e, exprs, patterns, err);
    }
}

fn subst_expr(e: &mut Expr, exprs: &HashMap<&str, &Expr>, patterns: &[&str], err: &mut Option<String>) {
    match e {
        Expr::Ident(name) => {
            if let Some(v) = exprs.get(name.as_str()) {
                *e = (*v).clone();
            } else if patterns.contains(&name.as_str()) && err.is_none() {
                *err = Some(name.clone());
            }
        }
        Expr::Node(n) => subst_node(n, exprs, patterns, err),
        Expr::BinOp(l, _, r) => {
            subst_expr(l, exprs, patterns, err);
            subst_expr(r, exprs, patterns, err);
        }
        Expr::Neg(x) | Expr::UnaryNot(x) | Expr::Member(x, _) => subst_expr(x, exprs, patterns, err),
        Expr::List(xs) => {
            for x in xs {
                subst_expr(x, exprs, patterns, err);
            }
        }
        _ => {}
    }
}
