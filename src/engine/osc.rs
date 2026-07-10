use super::{Node, NodeCtx, ParamSource, Stereo};
use rand::rngs::SmallRng;
use rand::{Rng, SeedableRng};
use std::f64::consts::PI;

#[derive(Clone, Copy, PartialEq)]
pub enum OscKind {
    Sine,
    Saw,
    Square,
    Triangle,
    NoiseWhite,
    NoisePink,
}

pub struct Osc {
    pub kind: OscKind,
    pub freq: ParamSource,
    pub detune: ParamSource,
    pub pulse_width: ParamSource,
    phase: f64,
    rng: SmallRng,
    pink_state: [f64; 7],
}

impl Osc {
    pub fn new(kind: OscKind, freq: ParamSource, detune: ParamSource, pulse_width: ParamSource) -> Self {
        Osc {
            kind,
            freq,
            detune,
            pulse_width,
            phase: 0.0,
            rng: SmallRng::from_entropy(),
            pink_state: [0.0; 7],
        }
    }

    fn next_pink(&mut self) -> f64 {
        // Paul Kellet's refined pink noise approximation.
        let white: f64 = self.rng.gen_range(-1.0..1.0);
        let s = &mut self.pink_state;
        s[0] = 0.99886 * s[0] + white * 0.0555179;
        s[1] = 0.99332 * s[1] + white * 0.0750759;
        s[2] = 0.96900 * s[2] + white * 0.1538520;
        s[3] = 0.86650 * s[3] + white * 0.3104856;
        s[4] = 0.55000 * s[4] + white * 0.5329522;
        s[5] = -0.7616 * s[5] - white * 0.0168980;
        let pink = s[0] + s[1] + s[2] + s[3] + s[4] + s[5] + s[6] + white * 0.5362;
        s[6] = white * 0.115926;
        pink * 0.11
    }
}

impl Node for Osc {
    fn process(&mut self, ctx: &NodeCtx, _input: Stereo) -> Stereo {
        if matches!(self.kind, OscKind::NoiseWhite | OscKind::NoisePink) {
            let v = match self.kind {
                OscKind::NoiseWhite => self.rng.gen_range(-1.0..1.0),
                OscKind::NoisePink => self.next_pink().clamp(-1.0, 1.0),
                _ => unreachable!(),
            } as f32;
            return (v, v);
        }

        let freq_base = self.freq.current(ctx) as f64;
        let detune = self.detune.current(ctx) as f64;
        let freq = freq_base * 2f64.powf(detune / 12.0);

        let t = self.phase;
        let value = match self.kind {
            OscKind::Sine => (2.0 * PI * t).sin(),
            OscKind::Saw => 2.0 * t - 1.0,
            OscKind::Square => {
                let pw = (self.pulse_width.current(ctx) as f64).clamp(0.01, 0.99);
                if t < pw {
                    1.0
                } else {
                    -1.0
                }
            }
            OscKind::Triangle => {
                if t < 0.5 {
                    -1.0 + 4.0 * t
                } else {
                    3.0 - 4.0 * t
                }
            }
            OscKind::NoiseWhite | OscKind::NoisePink => unreachable!(),
        };

        self.phase += freq / ctx.sample_rate;
        self.phase -= self.phase.floor();

        let v = value as f32;
        (v, v)
    }
}
