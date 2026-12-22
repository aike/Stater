use super::{Node, NodeCtx, ParamSource, Stereo};

/// `ramp.*`：作られたときから `time` 秒かけて min と max の間を一度だけ動き、最後の値で止まる
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum RampKind {
    /// min → max（リニア）
    Up,
    /// max → min（リニア）
    Down,
    /// min → max（エクスポネンシャル：ゆっくり上がり始め、終わりに向けて急になる）
    ExpUp,
    /// max → min（エクスポネンシャル：すぐ大きく下がり、あとはゆっくり減る）
    ExpDown,
}

/// 片方が 0 以下のときのエクスポネンシャルの幅：0 を -60dB（1/1000）とみなす
const EXP_FLOOR: f64 = 1000.0;

pub struct Ramp {
    kind: RampKind,
    seconds: f64,
    min: ParamSource,
    max: ParamSource,
    elapsed: u64,
}

impl Ramp {
    pub fn new(kind: RampKind, seconds: f64, min: ParamSource, max: ParamSource) -> Self {
        Ramp { kind, seconds: seconds.max(0.0), min, max, elapsed: 0 }
    }
}

/// 進み具合 p（0〜1）での値。from から to へ
fn exp_between(from: f64, to: f64, p: f64) -> f64 {
    if from > 0.0 && to > 0.0 {
        // どちらも正なら等比（耳に等間隔に聞こえる）
        from * (to / from).powf(p)
    } else {
        // 0 を含むときは -60dB から等比に動かし、端がちょうど from / to になるように合わせる
        let up = from < to;
        let q = if up { p } else { 1.0 - p };
        let shape = (EXP_FLOOR.powf(q) - 1.0) / (EXP_FLOOR - 1.0);
        let (lo, hi) = if up { (from, to) } else { (to, from) };
        lo + (hi - lo) * shape
    }
}

impl Node for Ramp {
    fn process(&mut self, ctx: &NodeCtx, _input: Stereo) -> Stereo {
        let min = self.min.current(ctx) as f64;
        let max = self.max.current(ctx) as f64;
        let total = self.seconds * ctx.sample_rate;
        let p = if total <= 0.0 { 1.0 } else { (self.elapsed as f64 / total).min(1.0) };
        if (self.elapsed as f64) < total {
            self.elapsed += 1;
        }
        let v = match self.kind {
            RampKind::Up => min + (max - min) * p,
            RampKind::Down => max + (min - max) * p,
            RampKind::ExpUp => exp_between(min, max, p),
            RampKind::ExpDown => exp_between(max, min, p),
        } as f32;
        (v, v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exp_ends_exactly_and_is_monotonic() {
        for (a, b) in [(0.0, 1.0), (1.0, 0.0), (200.0, 4000.0), (4000.0, 200.0), (-1.0, 1.0)] {
            assert!((exp_between(a, b, 0.0) - a).abs() < 1e-9, "{a}->{b} start");
            assert!((exp_between(a, b, 1.0) - b).abs() < 1e-9, "{a}->{b} end");
            let mut prev = exp_between(a, b, 0.0);
            for i in 1..=100 {
                let v = exp_between(a, b, i as f64 / 100.0);
                assert!(if b > a { v >= prev } else { v <= prev }, "{a}->{b} monotonic");
                prev = v;
            }
        }
        // 上がるときはゆっくり始まり、下がるときはすぐ大きく下がる
        assert!(exp_between(0.0, 1.0, 0.5) < 0.1);
        assert!(exp_between(1.0, 0.0, 0.5) < 0.1);
    }
}
