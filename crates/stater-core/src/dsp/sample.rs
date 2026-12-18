use super::{Node, NodeCtx, ParamSource, Stereo};
use std::sync::Arc;

pub struct SampleData {
    pub samples: Vec<f32>, // mono
    pub sample_rate: f64,
}

#[derive(Clone, Copy, PartialEq)]
pub enum SampleMode {
    Oneshot,
    Loop,
}

pub struct SamplePlayer {
    pub data: Arc<SampleData>,
    pub mode: SampleMode,
    pub sync: bool,
    pub gain: ParamSource,
    pub rate: ParamSource,
    pos: f64,
    finished: bool,
    sync_rate_factor: f64,
}

impl SamplePlayer {
    pub fn new(data: Arc<SampleData>, mode: SampleMode, sync: bool, gain: ParamSource, rate: ParamSource) -> Self {
        SamplePlayer { data, mode, sync, gain, rate, pos: 0.0, finished: false, sync_rate_factor: 1.0 }
    }

    /// Computes a playback rate multiplier so the sample's natural length fits
    /// exactly into `target_seconds`.
    fn sync_rate_for(&self, target_seconds: f64) -> f64 {
        let native_len_seconds = self.data.samples.len() as f64 / self.data.sample_rate.max(1.0);
        if target_seconds <= 0.0 || native_len_seconds <= 0.0 {
            1.0
        } else {
            native_len_seconds / target_seconds
        }
    }
}

impl Node for SamplePlayer {
    fn process(&mut self, ctx: &NodeCtx, _input: Stereo) -> Stereo {
        if self.finished {
            return (0.0, 0.0);
        }
        let len = self.data.samples.len();
        if len == 0 {
            self.finished = true;
            return (0.0, 0.0);
        }

        let rate_mul = self.rate.current(ctx) as f64 * self.sync_rate_factor;
        let native_rate = self.data.sample_rate;
        let step = native_rate / ctx.sample_rate * rate_mul;

        let i0 = self.pos.floor() as usize;
        let sample = if i0 + 1 < len {
            let frac = self.pos - i0 as f64;
            self.data.samples[i0] as f64 * (1.0 - frac) + self.data.samples[i0 + 1] as f64 * frac
        } else {
            self.data.samples[i0.min(len - 1)] as f64
        };

        self.pos += step;
        if self.pos >= len as f64 {
            match self.mode {
                SampleMode::Oneshot => {
                    self.finished = true;
                }
                SampleMode::Loop => {
                    while self.pos >= len as f64 {
                        self.pos -= len as f64;
                    }
                }
            }
        }

        let gain = self.gain.current(ctx) as f64;
        let v = (sample * gain) as f32;
        (v, v)
    }

    fn is_lifetime(&self) -> bool {
        matches!(self.mode, SampleMode::Oneshot)
    }

    fn finished(&self) -> bool {
        self.finished
    }

    fn on_loop_restart(&mut self, target_seconds: f64) {
        if self.sync && self.mode == SampleMode::Loop {
            self.pos = 0.0;
            self.sync_rate_factor = self.sync_rate_for(target_seconds);
        }
    }
}
