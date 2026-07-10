use super::{Node, NodeCtx, ParamSource, Stereo};
use std::f64::consts::PI;

// ---------- Reverb ----------

struct Comb {
    buf: Vec<f32>,
    idx: usize,
    store: f32,
}
impl Comb {
    fn new(len: usize) -> Self {
        Comb { buf: vec![0.0; len.max(1)], idx: 0, store: 0.0 }
    }
    fn process(&mut self, x: f32, feedback: f32, damp: f32) -> f32 {
        let y = self.buf[self.idx];
        self.store = y * (1.0 - damp) + self.store * damp;
        self.buf[self.idx] = x + self.store * feedback;
        self.idx = (self.idx + 1) % self.buf.len();
        y
    }
}

struct Allpass {
    buf: Vec<f32>,
    idx: usize,
}
impl Allpass {
    fn new(len: usize) -> Self {
        Allpass { buf: vec![0.0; len.max(1)], idx: 0 }
    }
    fn process(&mut self, x: f32, feedback: f32) -> f32 {
        let bufout = self.buf[self.idx];
        let y = -x + bufout;
        self.buf[self.idx] = x + bufout * feedback;
        self.idx = (self.idx + 1) % self.buf.len();
        y
    }
}

struct ChannelReverb {
    combs: Vec<Comb>,
    allpasses: Vec<Allpass>,
}
impl ChannelReverb {
    fn new(sr: f64, stereo_offset_samples: usize) -> Self {
        let comb_ms = [25.3, 26.9, 28.9, 30.8];
        let allpass_ms = [12.6, 10.0];
        let combs = comb_ms
            .iter()
            .map(|ms| Comb::new((ms / 1000.0 * sr) as usize + stereo_offset_samples))
            .collect();
        let allpasses = allpass_ms
            .iter()
            .map(|ms| Allpass::new((ms / 1000.0 * sr) as usize + stereo_offset_samples))
            .collect();
        ChannelReverb { combs, allpasses }
    }
    fn process(&mut self, x: f32, feedback: f32, damp: f32) -> f32 {
        let mut sum = 0.0;
        for c in self.combs.iter_mut() {
            sum += c.process(x, feedback, damp);
        }
        sum /= self.combs.len() as f32;
        for a in self.allpasses.iter_mut() {
            sum = a.process(sum, 0.5);
        }
        sum
    }
}

pub struct Reverb {
    pub size: ParamSource,
    pub damp: ParamSource,
    pub mix: ParamSource,
    left: ChannelReverb,
    right: ChannelReverb,
    initialized: bool,
    sr: f64,
}
impl Reverb {
    pub fn new(size: ParamSource, damp: ParamSource, mix: ParamSource) -> Self {
        Reverb {
            size,
            damp,
            mix,
            left: ChannelReverb::new(44100.0, 0),
            right: ChannelReverb::new(44100.0, 23),
            initialized: false,
            sr: 44100.0,
        }
    }
}
impl Node for Reverb {
    fn process(&mut self, ctx: &NodeCtx, input: Stereo) -> Stereo {
        if !self.initialized || (self.sr - ctx.sample_rate).abs() > 0.5 {
            self.sr = ctx.sample_rate;
            self.left = ChannelReverb::new(ctx.sample_rate, 0);
            self.right = ChannelReverb::new(ctx.sample_rate, 23);
            self.initialized = true;
        }
        let size = self.size.current(ctx).clamp(0.0, 1.0);
        let damp = self.damp.current(ctx).clamp(0.0, 0.99);
        let mix = self.mix.current(ctx).clamp(0.0, 1.0);
        let feedback = 0.7 + size * 0.28;

        let wet_l = self.left.process(input.0, feedback, damp);
        let wet_r = self.right.process(input.1, feedback, damp);

        (input.0 * (1.0 - mix) + wet_l * mix, input.1 * (1.0 - mix) + wet_r * mix)
    }
}

// ---------- Delay ----------

struct DelayLine {
    buf: Vec<f32>,
    idx: usize,
}
impl DelayLine {
    fn new(len: usize) -> Self {
        DelayLine { buf: vec![0.0; len.max(1)], idx: 0 }
    }
    fn process(&mut self, x: f32, feedback: f32) -> f32 {
        let y = self.buf[self.idx];
        self.buf[self.idx] = x + y * feedback;
        self.idx = (self.idx + 1) % self.buf.len();
        y
    }
}

pub struct Delay {
    pub time_seconds: f64,
    pub feedback: ParamSource,
    pub mix: ParamSource,
    left: DelayLine,
    right: DelayLine,
}
impl Delay {
    pub fn new(time_seconds: f64, feedback: ParamSource, mix: ParamSource, sr: f64) -> Self {
        let len = ((time_seconds.max(0.001)) * sr) as usize;
        Delay { time_seconds, feedback, mix, left: DelayLine::new(len), right: DelayLine::new(len) }
    }
}
impl Node for Delay {
    fn process(&mut self, ctx: &NodeCtx, input: Stereo) -> Stereo {
        let fb = self.feedback.current(ctx).clamp(0.0, 0.98);
        let mix = self.mix.current(ctx).clamp(0.0, 1.0);
        let wl = self.left.process(input.0, fb);
        let wr = self.right.process(input.1, fb);
        (input.0 * (1.0 - mix) + wl * mix, input.1 * (1.0 - mix) + wr * mix)
    }
}

// ---------- Distortion ----------

pub struct Distortion {
    pub drive: ParamSource,
}
impl Node for Distortion {
    fn process(&mut self, ctx: &NodeCtx, input: Stereo) -> Stereo {
        let drive = self.drive.current(ctx).clamp(0.0, 1.0);
        let k = 1.0 + drive * 9.0;
        let norm = (k as f64).tanh() as f32;
        let shape = |x: f32| (x * k).tanh() / norm.max(0.0001);
        (shape(input.0), shape(input.1))
    }
}

// ---------- Chorus ----------

pub struct Chorus {
    pub rate_hz: f64,
    pub depth: ParamSource,
    pub mix: ParamSource,
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    idx: usize,
    phase: f64,
}
impl Chorus {
    pub fn new(rate_hz: f64, depth: ParamSource, mix: ParamSource, sr: f64) -> Self {
        let max_len = (0.05 * sr) as usize + 4;
        Chorus { rate_hz, depth, mix, buf_l: vec![0.0; max_len], buf_r: vec![0.0; max_len], idx: 0, phase: 0.0 }
    }

    fn read_interp(buf: &[f32], write_idx: usize, delay_samples: f64) -> f32 {
        let len = buf.len();
        let read_pos = (write_idx as f64 + len as f64 - delay_samples) % len as f64;
        let i0 = read_pos.floor() as usize % len;
        let i1 = (i0 + 1) % len;
        let frac = (read_pos - read_pos.floor()) as f32;
        buf[i0] * (1.0 - frac) + buf[i1] * frac
    }
}
impl Node for Chorus {
    fn process(&mut self, ctx: &NodeCtx, input: Stereo) -> Stereo {
        let depth = self.depth.current(ctx).clamp(0.0, 1.0) as f64;
        let mix = self.mix.current(ctx).clamp(0.0, 1.0);

        let base_ms = 12.0;
        let sweep_ms = 8.0 * depth;
        let lfo = (2.0 * PI * self.phase).sin();
        self.phase += self.rate_hz / ctx.sample_rate;
        self.phase -= self.phase.floor();

        let delay_ms = base_ms + sweep_ms * lfo;
        let delay_samples = (delay_ms / 1000.0) * ctx.sample_rate;

        self.buf_l[self.idx] = input.0;
        self.buf_r[self.idx] = input.1;

        let wet_l = Self::read_interp(&self.buf_l, self.idx, delay_samples);
        let wet_r = Self::read_interp(&self.buf_r, self.idx, delay_samples);

        self.idx = (self.idx + 1) % self.buf_l.len();

        (input.0 * (1.0 - mix) + wet_l * mix, input.1 * (1.0 - mix) + wet_r * mix)
    }
}

// ---------- Bitcrush ----------

pub struct Bitcrush {
    pub bits: ParamSource,
    pub downsample: ParamSource,
    counter: u32,
    held: Stereo,
}
impl Bitcrush {
    pub fn new(bits: ParamSource, downsample: ParamSource) -> Self {
        Bitcrush { bits, downsample, counter: 0, held: (0.0, 0.0) }
    }
}
impl Node for Bitcrush {
    fn process(&mut self, ctx: &NodeCtx, input: Stereo) -> Stereo {
        let ds = (self.downsample.current(ctx).max(1.0)) as u32;
        if self.counter % ds == 0 {
            let bits = self.bits.current(ctx).clamp(1.0, 16.0);
            let levels = 2f32.powf(bits);
            let step = 2.0 / levels;
            let q = |x: f32| (x / step).round() * step;
            self.held = (q(input.0), q(input.1));
        }
        self.counter = self.counter.wrapping_add(1);
        self.held
    }
}
