use super::{Node, NodeCtx, ParamSource, Stereo};
use std::f64::consts::PI;

#[derive(Clone, Copy, PartialEq)]
pub enum LfoKind {
    Sine,
    Tri,
    Square,
}

pub struct Lfo {
    pub kind: LfoKind,
    pub rate_hz: f64,
    pub min: ParamSource,
    pub max: ParamSource,
    phase: f64,
}

impl Lfo {
    pub fn new(kind: LfoKind, rate_hz: f64, min: ParamSource, max: ParamSource) -> Self {
        Lfo { kind, rate_hz, min, max, phase: 0.0 }
    }
}

impl Node for Lfo {
    fn process(&mut self, ctx: &NodeCtx, _input: Stereo) -> Stereo {
        let t = self.phase;
        let raw = match self.kind {
            LfoKind::Sine => (2.0 * PI * t).sin(),
            LfoKind::Tri => {
                if t < 0.5 {
                    -1.0 + 4.0 * t
                } else {
                    3.0 - 4.0 * t
                }
            }
            LfoKind::Square => {
                if t < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
        };
        self.phase += self.rate_hz / ctx.sample_rate;
        self.phase -= self.phase.floor();

        let min = self.min.current(ctx) as f64;
        let max = self.max.current(ctx) as f64;
        let v = (min + (raw + 1.0) * 0.5 * (max - min)) as f32;
        (v, v)
    }
}
