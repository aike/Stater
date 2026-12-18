use super::{Node, NodeCtx, ParamSource, Stereo};
use std::f64::consts::PI;

#[derive(Clone, Copy, PartialEq)]
pub enum FilterKind {
    Lowpass,
    Highpass,
    Bandpass,
    Notch,
}

#[derive(Default, Clone, Copy)]
struct BiquadState {
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl BiquadState {
    fn process(&mut self, x0: f64, b0: f64, b1: f64, b2: f64, a1: f64, a2: f64) -> f64 {
        let y0 = b0 * x0 + b1 * self.x1 + b2 * self.x2 - a1 * self.y1 - a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x0;
        self.y2 = self.y1;
        self.y1 = y0;
        y0
    }
}

pub struct Filter {
    pub kind: FilterKind,
    pub cutoff: ParamSource,
    pub q: ParamSource,
    left: BiquadState,
    right: BiquadState,
}

impl Filter {
    pub fn new(kind: FilterKind, cutoff: ParamSource, q: ParamSource) -> Self {
        Filter { kind, cutoff, q, left: BiquadState::default(), right: BiquadState::default() }
    }
}

impl Node for Filter {
    fn process(&mut self, ctx: &NodeCtx, input: Stereo) -> Stereo {
        let cutoff = (self.cutoff.current(ctx) as f64).clamp(20.0, ctx.sample_rate * 0.45);
        let q = (self.q.current(ctx) as f64).max(0.05);

        let w0 = 2.0 * PI * cutoff / ctx.sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);

        let (b0, b1, b2, a0, a1, a2) = match self.kind {
            FilterKind::Lowpass => {
                let b1 = 1.0 - cos_w0;
                let b0 = b1 / 2.0;
                let b2 = b0;
                (b0, b1, b2, 1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha)
            }
            FilterKind::Highpass => {
                let b1 = -(1.0 + cos_w0);
                let b0 = (1.0 + cos_w0) / 2.0;
                let b2 = b0;
                (b0, b1, b2, 1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha)
            }
            FilterKind::Bandpass => {
                let b0 = alpha;
                (b0, 0.0, -alpha, 1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha)
            }
            FilterKind::Notch => (1.0, -2.0 * cos_w0, 1.0, 1.0 + alpha, -2.0 * cos_w0, 1.0 - alpha),
        };

        let (b0, b1, b2, a1, a2) = (b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0);

        let l = self.left.process(input.0 as f64, b0, b1, b2, a1, a2) as f32;
        let r = self.right.process(input.1 as f64, b0, b1, b2, a1, a2) as f32;
        (l, r)
    }
}
