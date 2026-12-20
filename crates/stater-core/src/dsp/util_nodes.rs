use super::{Node, NodeCtx, ParamSource, Stereo};

pub struct Gain {
    pub amount: ParamSource,
}
impl Node for Gain {
    fn process(&mut self, ctx: &NodeCtx, input: Stereo) -> Stereo {
        let g = self.amount.current(ctx);
        (input.0 * g, input.1 * g)
    }
}

/// `fx.volume(gain)`：元の音源のパラメータを触らずに、後段で音量だけを下げる。gain は 0.0〜1.0 に収める
pub struct Volume {
    pub gain: ParamSource,
}
impl Node for Volume {
    fn process(&mut self, ctx: &NodeCtx, input: Stereo) -> Stereo {
        let g = self.gain.current(ctx).clamp(0.0, 1.0);
        (input.0 * g, input.1 * g)
    }
}

pub struct Pan {
    pub position: ParamSource,
}
impl Node for Pan {
    fn process(&mut self, ctx: &NodeCtx, input: Stereo) -> Stereo {
        let pos = self.position.current(ctx).clamp(-1.0, 1.0) as f64;
        let mono = (input.0 + input.1) as f64 * 0.5;
        let angle = (pos + 1.0) * 0.25 * std::f64::consts::PI;
        let gain_l = angle.cos();
        let gain_r = angle.sin();
        ((mono * gain_l) as f32, (mono * gain_r) as f32)
    }
}

/// ノブの現在値。エディタからの操作（別スレッドの可能性がある）で書き換わり、
/// `KnobNode` が毎サンプル読む。
#[derive(Debug)]
pub struct ControlCell(std::sync::atomic::AtomicU32);

impl ControlCell {
    pub fn new(v: f64) -> Self {
        ControlCell(std::sync::atomic::AtomicU32::new((v as f32).to_bits()))
    }
    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(std::sync::atomic::Ordering::Relaxed))
    }
    pub fn set(&self, v: f64) {
        self.0.store((v as f32).to_bits(), std::sync::atomic::Ordering::Relaxed)
    }
}

/// `beat(...)` のステップ列。エディタのボタン操作で書き換わり、トリガーレーンがステップごとに読む。
/// 長さは固定（長さの変更は構造の変更なので、新しいセルを作る）。
#[derive(Debug)]
pub struct BeatCell(Box<[std::sync::atomic::AtomicU8]>);

impl BeatCell {
    pub fn new(steps: &[u8]) -> Self {
        BeatCell(steps.iter().map(|s| std::sync::atomic::AtomicU8::new(*s)).collect())
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn get(&self, i: usize) -> u8 {
        self.0[i % self.0.len()].load(std::sync::atomic::Ordering::Relaxed)
    }
    /// 長さが違えば何もしない（false）
    pub fn set(&self, steps: &[u8]) -> bool {
        if steps.len() != self.0.len() {
            return false;
        }
        for (c, s) in self.0.iter().zip(steps) {
            c.store(*s, std::sync::atomic::Ordering::Relaxed);
        }
        true
    }
}

/// コントロールの値（ノブは数値、beat はステップ列）
#[derive(Debug, Clone, PartialEq)]
pub enum ControlValue {
    Num(f64),
    Steps(Vec<u8>),
}

/// ノブの値を出力するパラメータ源。値の急な変化でノイズが出ないよう、約 30ms でならす
/// （language.md §7.2 の「連続パラメータの変更は自動ランプで補間」）。
pub struct KnobNode {
    cell: std::sync::Arc<ControlCell>,
    current: Option<f32>,
}

impl KnobNode {
    pub fn new(cell: std::sync::Arc<ControlCell>) -> Self {
        KnobNode { cell, current: None }
    }
}

const KNOB_SMOOTHING_SECONDS: f64 = 0.03;

impl Node for KnobNode {
    fn process(&mut self, ctx: &NodeCtx, _input: Stereo) -> Stereo {
        let target = self.cell.get();
        let v = match self.current {
            None => target,
            Some(cur) => {
                let coef = (1.0 - (-1.0 / (KNOB_SMOOTHING_SECONDS * ctx.sample_rate)).exp()) as f32;
                cur + (target - cur) * coef
            }
        };
        self.current = Some(v);
        (v, v)
    }
}
