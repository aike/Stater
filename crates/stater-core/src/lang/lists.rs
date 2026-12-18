//! リストを扱う関数（language.md §5.2.3）：`pick` `deal` `shuffle` `rep` `rev` `rotate` `updown`
//! `stutter` `interleave` `transpose` `oct` `take` `drop` `walk`。
//!
//! リストの値は `PatternToken` の列（音・和音・休み・ヒット・数）。乱数を使う関数は、
//! レーンの `seed:` から作った乱数で loop の頭ごとに計算し直す（同じ seed なら同じ並び）。

use rand::{Rng, RngCore};

use crate::lang::ast::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListFn {
    Pick,
    Deal,
    Shuffle,
    Rep,
    Rev,
    Rotate,
    Updown,
    Stutter,
    Interleave,
    Transpose,
    Oct,
    Take,
    Drop,
    Walk,
}

/// 引数の形
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// (list)
    List,
    /// (list, 整数)
    ListInt,
    /// (list, list)
    ListList,
}

impl ListFn {
    pub fn from_name(n: &str) -> Option<ListFn> {
        Some(match n {
            "pick" => ListFn::Pick,
            "deal" => ListFn::Deal,
            "shuffle" => ListFn::Shuffle,
            "rep" => ListFn::Rep,
            "rev" => ListFn::Rev,
            "rotate" => ListFn::Rotate,
            "updown" => ListFn::Updown,
            "stutter" => ListFn::Stutter,
            "interleave" => ListFn::Interleave,
            "transpose" => ListFn::Transpose,
            "oct" => ListFn::Oct,
            "take" => ListFn::Take,
            "drop" => ListFn::Drop,
            "walk" => ListFn::Walk,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self {
            ListFn::Pick => "pick",
            ListFn::Deal => "deal",
            ListFn::Shuffle => "shuffle",
            ListFn::Rep => "rep",
            ListFn::Rev => "rev",
            ListFn::Rotate => "rotate",
            ListFn::Updown => "updown",
            ListFn::Stutter => "stutter",
            ListFn::Interleave => "interleave",
            ListFn::Transpose => "transpose",
            ListFn::Oct => "oct",
            ListFn::Take => "take",
            ListFn::Drop => "drop",
            ListFn::Walk => "walk",
        }
    }
    pub fn shape(self) -> Shape {
        match self {
            ListFn::Shuffle | ListFn::Rev | ListFn::Updown => Shape::List,
            ListFn::Interleave => Shape::ListList,
            _ => Shape::ListInt,
        }
    }
    /// 乱数を使う（loop の頭ごとに計算し直す）
    pub fn is_random(self) -> bool {
        matches!(self, ListFn::Pick | ListFn::Deal | ListFn::Shuffle | ListFn::Walk)
    }
    pub fn usage(self) -> &'static str {
        match self {
            ListFn::Pick => "pick(list, n): n items at random (repeats allowed)",
            ListFn::Deal => "deal(list, n): n items at random, each at most once",
            ListFn::Shuffle => "shuffle(list)",
            ListFn::Rep => "rep(x, n): x repeated n times",
            ListFn::Rev => "rev(list)",
            ListFn::Rotate => "rotate(list, n): shift left by n (negative: right)",
            ListFn::Updown => "updown(list): up then back down",
            ListFn::Stutter => "stutter(list, n): each item n times",
            ListFn::Interleave => "interleave(a, b)",
            ListFn::Transpose => "transpose(list, semitones)",
            ListFn::Oct => "oct(list, octaves)",
            ListFn::Take => "take(list, n): the first n items",
            ListFn::Drop => "drop(list, n): without the first n items",
            ListFn::Walk => "walk(list, n): n steps moving to a neighbour each time",
        }
    }
}

/// 決まった数から作る乱数（SplitMix64）。同じ種なら、どの環境でも同じ並びになる
#[derive(Debug, Clone)]
pub struct SeedRng(u64);

impl SeedRng {
    pub fn new(seed: u64) -> Self {
        SeedRng(seed)
    }
}

impl RngCore for SeedRng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn next_u32(&mut self) -> u32 {
        (self.next_u64() >> 32) as u32
    }
    fn fill_bytes(&mut self, dest: &mut [u8]) {
        for c in dest.chunks_mut(8) {
            let v = self.next_u64().to_le_bytes();
            c.copy_from_slice(&v[..c.len()]);
        }
    }
    fn try_fill_bytes(&mut self, dest: &mut [u8]) -> Result<(), rand::Error> {
        self.fill_bytes(dest);
        Ok(())
    }
}

/// レーンの乱数の種：レーンの名前と `seed:` の値から
pub fn lane_seed(lane: &str, seed: f64) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in lane.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x0100_0000_01b3);
    }
    let mut r = SeedRng::new(h ^ (seed.round() as i64 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    r.next_u64()
}

/// 名前（let）を含んでいる
pub fn has_names(items: &[PatItem]) -> bool {
    items.iter().any(|i| match i {
        PatItem::Name(..) => true,
        PatItem::Pack(x, _) | PatItem::List(x) => has_names(x),
        PatItem::Func { args, .. } => has_names(args),
        _ => false,
    })
}

/// 乱数を使う関数を含んでいる
pub fn has_random(items: &[PatItem]) -> bool {
    items.iter().any(|i| match i {
        PatItem::Pack(x, _) | PatItem::List(x) => has_random(x),
        PatItem::Func { f, args, .. } => f.is_random() || has_random(args),
        _ => false,
    })
}

/// 要素の並びを値にする（名前は置き換え済みであること）
pub fn eval_items(items: &[PatItem], rng: &mut SeedRng) -> Result<Vec<PatternToken>, (Span, String)> {
    let mut out = Vec::new();
    for i in items {
        eval_item(i, rng, &mut out)?;
    }
    Ok(out)
}

fn eval_item(i: &PatItem, rng: &mut SeedRng, out: &mut Vec<PatternToken>) -> Result<(), (Span, String)> {
    match i {
        PatItem::Tok(t) => out.push(*t),
        PatItem::Notes(n) => out.extend(n.iter().map(|m| PatternToken::Pitch(Pitch { midi: *m }))),
        PatItem::List(x) => out.extend(eval_items(x, rng)?),
        PatItem::Name(n, span) => return Err((*span, format!("unknown name '{n}'"))),
        PatItem::Pack(x, span) => {
            let mut notes = Vec::new();
            for t in eval_items(x, rng)? {
                match t {
                    PatternToken::Pitch(p) => notes.push(p.midi),
                    PatternToken::Chord(c) => notes.extend(c.pitches().map(|p| p.midi)),
                    _ => return Err((*span, "a chord <...> holds only notes (no ~, x or numbers)".into())),
                }
            }
            if notes.is_empty() {
                return Err((*span, "a chord <...> needs at least one note".into()));
            }
            // 数は重なりを除く前で数える（乱数で数が変わってもエラーにならないように）
            if notes.len() > CHORD_MAX {
                return Err((*span, format!("a chord can hold at most {CHORD_MAX} notes")));
            }
            let c = Chord::new(&notes).ok_or((*span, format!("a chord can hold at most {CHORD_MAX} notes")))?;
            out.push(PatternToken::Chord(c));
        }
        PatItem::Func { f, args, num, span } => {
            let err = |m: &str| (*span, format!("{}: {m} ({})", f.name(), f.usage()));
            let a = match args.first() {
                Some(x) => eval_items(std::slice::from_ref(x), rng)?,
                None => vec![],
            };
            let n = *num;
            let count = |lo: i64, hi: i64| -> Result<usize, (Span, String)> {
                if n < lo || n > hi {
                    Err(err(&format!("n must be {lo} to {hi}")))
                } else {
                    Ok(n as usize)
                }
            };
            let need = |a: &Vec<PatternToken>| if a.is_empty() { Err(err("the list is empty")) } else { Ok(()) };
            match f {
                ListFn::Pick => {
                    need(&a)?;
                    for _ in 0..count(1, 256)? {
                        out.push(a[rng.gen_range(0..a.len())]);
                    }
                }
                ListFn::Deal => {
                    need(&a)?;
                    let k = count(1, a.len() as i64)?;
                    let mut v = a;
                    shuffle(&mut v, rng);
                    out.extend(v.into_iter().take(k));
                }
                ListFn::Shuffle => {
                    let mut v = a;
                    shuffle(&mut v, rng);
                    out.extend(v);
                }
                ListFn::Rep => {
                    for _ in 0..count(1, 256)? {
                        out.extend(a.iter().copied());
                    }
                }
                ListFn::Rev => out.extend(a.into_iter().rev()),
                ListFn::Rotate => {
                    let mut v = a;
                    if !v.is_empty() {
                        let k = n.rem_euclid(v.len() as i64) as usize;
                        v.rotate_left(k);
                    }
                    out.extend(v);
                }
                ListFn::Updown => {
                    let len = a.len();
                    out.extend(a.iter().copied());
                    if len > 2 {
                        out.extend(a[1..len - 1].iter().rev().copied());
                    }
                }
                ListFn::Stutter => {
                    let k = count(1, 64)?;
                    for t in a {
                        for _ in 0..k {
                            out.push(t);
                        }
                    }
                }
                ListFn::Interleave => {
                    let b = match args.get(1) {
                        Some(x) => eval_items(std::slice::from_ref(x), rng)?,
                        None => vec![],
                    };
                    for k in 0..a.len().max(b.len()) {
                        out.extend(a.get(k).copied());
                        out.extend(b.get(k).copied());
                    }
                }
                ListFn::Transpose | ListFn::Oct => {
                    let semi = if *f == ListFn::Oct { n * 12 } else { n } as i32;
                    for t in a {
                        out.push(match t {
                            PatternToken::Pitch(p) => PatternToken::Pitch(Pitch { midi: p.midi + semi }),
                            PatternToken::Chord(c) => {
                                let ns: Vec<i32> = c.pitches().map(|p| p.midi + semi).collect();
                                PatternToken::Chord(Chord::new(&ns).unwrap())
                            }
                            other => other,
                        });
                    }
                }
                ListFn::Take => {
                    let k = count(0, 4096)?;
                    out.extend(a.into_iter().take(k));
                }
                ListFn::Drop => {
                    let k = count(0, 4096)?;
                    out.extend(a.into_iter().skip(k));
                }
                ListFn::Walk => {
                    need(&a)?;
                    let k = count(1, 256)?;
                    let len = a.len();
                    let mut at = rng.gen_range(0..len);
                    for _ in 0..k {
                        out.push(a[at]);
                        if len > 1 {
                            // 隣へ。端では折り返す
                            let up = rng.gen::<bool>();
                            at = if (up && at + 1 < len) || at == 0 { at + 1 } else { at - 1 };
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

fn shuffle(v: &mut [PatternToken], rng: &mut SeedRng) {
    for i in (1..v.len()).rev() {
        let j = rng.gen_range(0..=i);
        v.swap(i, j);
    }
}

/// 鍵盤の印に使う、出てきうる音（乱数を変えて何度か計算する）
pub fn possible_notes(items: &[PatItem]) -> Vec<i32> {
    let mut out = Vec::new();
    for s in 0..16u64 {
        if let Ok(toks) = eval_items(items, &mut SeedRng::new(s.wrapping_mul(0x2545_F491_4F6C_DD1D))) {
            for t in toks {
                match t {
                    PatternToken::Pitch(p) => out.push(p.midi),
                    PatternToken::Chord(c) => out.extend(c.pitches().map(|p| p.midi)),
                    _ => {}
                }
            }
        }
        if !has_random(items) {
            break;
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}
