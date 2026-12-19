use crate::dsp::graph::{beat_key, Env, EnvVal};
use crate::dsp::util_nodes::BeatCell;
use crate::lang::ast::{PatternExpr, PatternToken, BEAT_ACCENT, BEAT_HIT};
use rand::Rng;
use std::sync::Arc;

/// beat の強さ（language.md：`x` は普通、`X` はアクセント）
pub const BEAT_HIT_VEL: f64 = 0.7;
pub const BEAT_ACCENT_VEL: f64 = 1.0;

pub enum CompiledPattern {
    Seq(Vec<PatternToken>),
    Euclidean(Vec<bool>),
    Choice(Vec<PatternToken>),
    Prob(f64, Box<CompiledPattern>),
    /// ステップ列はセルから毎回読む（評価しなくてもボタン操作が次のステップから効く）
    Beat(Arc<BeatCell>),
}

impl CompiledPattern {
    /// `globals` は、beat のセル（`beat_key(id)`）を探すのに使う。なければテキストの値で作る
    /// 省略したパターン（小節の頭で 1 回）を、1 ステップの拍数から `euclidean(1, 1 小節のステップ数)` にする
    pub fn downbeat_steps(expr: &PatternExpr, step_beats: f64) -> PatternExpr {
        match expr {
            PatternExpr::Downbeat => {
                // 1 小節は 4 拍
                let steps = (4.0 / step_beats).round().clamp(1.0, 4096.0) as u32;
                PatternExpr::Euclidean { hits: 1, steps, rotate: 0 }
            }
            other => other.clone(),
        }
    }

    pub fn compile(expr: &PatternExpr, globals: &Env) -> Self {
        Self::compile_seeded(expr, globals, &mut crate::lang::lists::SeedRng::new(0))
    }

    /// 乱数を使うリスト（Dynamic）を `rng` で計算する
    pub fn compile_seeded(expr: &PatternExpr, globals: &Env, rng: &mut crate::lang::lists::SeedRng) -> Self {
        match expr {
            PatternExpr::Beat(b) => match globals.get(&beat_key(&b.id)) {
                Some(EnvVal::Beat(cell)) if cell.len() == b.steps.len() => CompiledPattern::Beat(cell.clone()),
                _ => CompiledPattern::Beat(Arc::new(BeatCell::new(&b.steps))),
            },
            PatternExpr::Seq(toks) => CompiledPattern::Seq(toks.clone()),
            // 名前はステートを評価する前に置き換えてある（残っていれば鳴らさない）
            // 乱数を使うリスト：レーンが loop の頭ごとに、seed から作った乱数で計算し直す
            PatternExpr::Pending { .. } => CompiledPattern::Seq(vec![]),
            PatternExpr::Dynamic { choice, items } => {
                let toks = crate::lang::lists::eval_items(items, rng).unwrap_or_default();
                if *choice {
                    CompiledPattern::Choice(toks)
                } else {
                    CompiledPattern::Seq(toks)
                }
            }
            PatternExpr::Choice(toks) => CompiledPattern::Choice(toks.clone()),
            PatternExpr::Euclidean { hits, steps, rotate } => {
                CompiledPattern::Euclidean(euclidean_bools(*hits as usize, *steps as usize, *rotate as usize))
            }
            PatternExpr::Prob(p, inner) => CompiledPattern::Prob(*p, Box::new(CompiledPattern::compile_seeded(inner, globals, rng))),
            // レーンを作るときに downbeat_steps で置き換える。ここに来たら毎ステップ
            PatternExpr::Downbeat => CompiledPattern::Seq(vec![PatternToken::Hit]),
        }
    }

    pub fn len(&self) -> usize {
        match self {
            CompiledPattern::Seq(t) => t.len().max(1),
            CompiledPattern::Euclidean(b) => b.len().max(1),
            CompiledPattern::Choice(t) => t.len().max(1),
            CompiledPattern::Prob(_, inner) => inner.len(),
            CompiledPattern::Beat(c) => c.len().max(1),
        }
    }

    pub fn step_value(&self, index: usize, rng: &mut impl Rng) -> PatternToken {
        match self {
            CompiledPattern::Seq(t) => {
                if t.is_empty() {
                    PatternToken::Rest
                } else {
                    t[index % t.len()]
                }
            }
            CompiledPattern::Euclidean(b) => {
                if b.is_empty() {
                    PatternToken::Rest
                } else if b[index % b.len()] {
                    PatternToken::Hit
                } else {
                    PatternToken::Rest
                }
            }
            CompiledPattern::Choice(t) => {
                if t.is_empty() {
                    PatternToken::Rest
                } else {
                    t[rng.gen_range(0..t.len())]
                }
            }
            CompiledPattern::Beat(c) => {
                if c.is_empty() {
                    return PatternToken::Rest;
                }
                match c.get(index) {
                    BEAT_HIT => PatternToken::Num(BEAT_HIT_VEL),
                    BEAT_ACCENT => PatternToken::Num(BEAT_ACCENT_VEL),
                    _ => PatternToken::Rest,
                }
            }
            CompiledPattern::Prob(p, inner) => {
                let v = inner.step_value(index, rng);
                match v {
                    PatternToken::Rest => PatternToken::Rest,
                    other => {
                        if rng.gen::<f64>() < *p {
                            other
                        } else {
                            PatternToken::Rest
                        }
                    }
                }
            }
        }
    }
}

/// Bjorklund's algorithm: distributes `hits` pulses as evenly as possible
/// across `steps` slots, then rotates so the first slot is a hit, plus an
/// additional user-specified rotation.
fn euclidean_bools(hits: usize, steps: usize, rotate: usize) -> Vec<bool> {
    if steps == 0 {
        return vec![];
    }
    let hits = hits.min(steps);
    if hits == 0 {
        return vec![false; steps];
    }
    if hits == steps {
        return vec![true; steps];
    }

    let mut counts = vec![];
    let mut remainders = vec![hits];
    let mut divisor = steps - hits;
    let mut level = 0usize;
    loop {
        counts.push(divisor / remainders[level]);
        remainders.push(divisor % remainders[level]);
        divisor = remainders[level];
        level += 1;
        if remainders[level] <= 1 {
            break;
        }
    }
    counts.push(divisor);

    fn build(level: i32, counts: &[usize], remainders: &[usize], pattern: &mut Vec<bool>) {
        if level == -1 {
            pattern.push(false);
        } else if level == -2 {
            pattern.push(true);
        } else {
            let lvl = level as usize;
            for _ in 0..counts[lvl] {
                build(level - 1, counts, remainders, pattern);
            }
            if remainders[lvl] != 0 {
                build(level - 2, counts, remainders, pattern);
            }
        }
    }

    let mut pattern = vec![];
    build(level as i32, &counts, &remainders, &mut pattern);

    let first_hit = pattern.iter().position(|&b| b).unwrap_or(0);
    pattern.rotate_left(first_hit);

    let len = pattern.len();
    if len > 0 {
        pattern.rotate_left(rotate % len);
    }
    pattern
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn euclidean_3_8_matches_tresillo() {
        // The canonical 3-in-8 Cuban tresillo pattern: x..x..x.
        let p = euclidean_bools(3, 8, 0);
        let expected = vec![true, false, false, true, false, false, true, false];
        assert_eq!(p, expected);
    }

    #[test]
    fn euclidean_4_16() {
        let p = euclidean_bools(4, 16, 0);
        assert_eq!(p.iter().filter(|&&b| b).count(), 4);
        assert_eq!(p.len(), 16);
    }
}

/// 乱数を使うリスト（loop ごとに計算し直すもの）を含む
pub fn is_dynamic(expr: &PatternExpr) -> bool {
    match expr {
        PatternExpr::Dynamic { .. } => true,
        PatternExpr::Prob(_, inner) => is_dynamic(inner),
        _ => false,
    }
}
