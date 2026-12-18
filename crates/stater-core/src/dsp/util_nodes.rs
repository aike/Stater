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
