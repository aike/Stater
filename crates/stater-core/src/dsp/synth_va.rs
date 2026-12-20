//! `synth.va(...)`：バーチャルアナログ（減算方式）の 1 ボイス（language.md §8.8）。
//!
//! 2 つのオシレーター（PolyBLEP。ユニゾン、サブ、ノイズ、ハードシンク、FM、リング）→
//! フィルター（ZDF のラダー 24dB / SVF 12dB）→ アンプ。エンベロープはアンプ用とフィルター用の 2 つ、
//! LFO が 1 つ。ディレイとリバーブ（synth_fx.rs）はレーンに 1 つで、ボイスの合計に掛ける。

use super::synth_fx::{FxParams, SynthFx};
use super::{Node, NodeCtx, ParamSource, Stereo};
use std::f64::consts::PI;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Wave {
    Saw,
    Square,
    Pulse,
    Tri,
    Sine,
}

impl Wave {
    pub fn from_name(s: &str) -> Option<Wave> {
        Some(match s {
            "saw" => Wave::Saw,
            "square" => Wave::Square,
            "pulse" => Wave::Pulse,
            "tri" | "triangle" => Wave::Tri,
            "sine" => Wave::Sine,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum FilterMode {
    Lp24,
    Lp12,
    Hp,
    Bp,
    Notch,
    Off,
}

impl FilterMode {
    pub fn from_name(s: &str) -> Option<FilterMode> {
        Some(match s {
            "lp24" | "ladder" => FilterMode::Lp24,
            "lp12" | "lp" => FilterMode::Lp12,
            "hp" => FilterMode::Hp,
            "bp" => FilterMode::Bp,
            "notch" => FilterMode::Notch,
            "off" | "none" => FilterMode::Off,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum LfoShape {
    Sine,
    Tri,
    Square,
    Saw,
    Random,
}

impl LfoShape {
    pub fn from_name(s: &str) -> Option<LfoShape> {
        Some(match s {
            "sine" => LfoShape::Sine,
            "tri" | "triangle" => LfoShape::Tri,
            "square" => LfoShape::Square,
            "saw" => LfoShape::Saw,
            "random" | "sh" => LfoShape::Random,
            _ => return None,
        })
    }
}

/// 時間の決まった（発音のときに決める）設定
pub struct VaConfig {
    pub hz: f64,
    pub vel: f64,
    pub osc1: Wave,
    pub osc2: Wave,
    /// osc2 の osc1 に対する周波数の比（oct・semi・fine から）
    pub osc2_ratio: f64,
    pub unison: usize,
    pub spread: f32,
    pub sync: bool,
    pub filter: FilterMode,
    pub keytrack: f64,
    pub vel_amt: f64,
    pub vel_sens: f64,
    pub amp: AdsrTimes,
    pub fenv: AdsrTimes,
    pub lfo_hz: f64,
    pub lfo_shape: LfoShape,
    /// 鍵盤を押している長さ（サンプル）。None は離さない（連続レーン）
    pub gate_samples: Option<u64>,
}

/// 音の高さ以外で、ノブや LFO で動かせる設定
pub struct VaParams {
    pub detune: ParamSource,
    pub osc_mix: ParamSource,
    pub pw: ParamSource,
    pub sub: ParamSource,
    pub noise: ParamSource,
    pub fm: ParamSource,
    pub ring: ParamSource,
    pub cutoff: ParamSource,
    pub res: ParamSource,
    pub drive: ParamSource,
    pub env_amt: ParamSource,
    pub vib: ParamSource,
    pub lfo_cutoff: ParamSource,
    pub lfo_pw: ParamSource,
    pub lfo_amp: ParamSource,
    pub level: ParamSource,
}

#[derive(Clone, Copy, Debug)]
pub struct AdsrTimes {
    pub a: f64,
    pub d: f64,
    pub s: f64,
    pub r: f64,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Stage {
    Attack,
    Decay,
    Release,
    Done,
}

/// アタックは直線、ディケイとリリースは指数カーブ。リリースは鍵盤を離した時点の値から下がる
pub(crate) struct Adsr {
    t: AdsrTimes,
    pub(crate) stage: Stage,
    level: f64,
    a_inc: f64,
    d_coef: f64,
    r_coef: f64,
}

impl Adsr {
    pub(crate) fn new(t: AdsrTimes, sr: f64) -> Self {
        let coef = |secs: f64| (-1.0 / (secs.max(0.001) * sr / 5.0)).exp();
        Adsr {
            t,
            stage: Stage::Attack,
            level: 0.0,
            a_inc: 1.0 / (t.a.max(0.0005) * sr),
            d_coef: coef(t.d),
            r_coef: coef(t.r),
        }
    }
    pub(crate) fn release(&mut self) {
        if self.stage != Stage::Done {
            self.stage = Stage::Release;
        }
    }
    pub(crate) fn next(&mut self) -> f64 {
        match self.stage {
            Stage::Attack => {
                self.level += self.a_inc;
                if self.level >= 1.0 {
                    self.level = 1.0;
                    self.stage = Stage::Decay;
                }
            }
            Stage::Decay => {
                let s = self.t.s.clamp(0.0, 1.0);
                self.level = s + (self.level - s) * self.d_coef;
            }
            Stage::Release => {
                self.level *= self.r_coef;
                if self.level < 1e-4 {
                    self.level = 0.0;
                    self.stage = Stage::Done;
                }
            }
            Stage::Done => {}
        }
        self.level
    }
}

pub(crate) fn poly_blep(t: f64, dt: f64) -> f64 {
    if t < dt {
        let t = t / dt;
        t + t - t * t - 1.0
    } else if t > 1.0 - dt {
        let t = (t - 1.0) / dt;
        t * t + t + t + 1.0
    } else {
        0.0
    }
}

fn wave_value(w: Wave, phase: f64, dt: f64, pw: f64) -> f64 {
    let dt = dt.clamp(1e-9, 0.5);
    match w {
        Wave::Sine => (2.0 * PI * phase).sin(),
        Wave::Saw => 2.0 * phase - 1.0 - poly_blep(phase, dt),
        Wave::Square | Wave::Pulse => {
            let pw = if w == Wave::Square { 0.5 } else { pw.clamp(0.05, 0.95) };
            let mut v = if phase < pw { 1.0 } else { -1.0 };
            v += poly_blep(phase, dt);
            v -= poly_blep((phase - pw).rem_euclid(1.0), dt);
            v
        }
        Wave::Tri => {
            if phase < 0.5 {
                4.0 * phase - 1.0
            } else {
                3.0 - 4.0 * phase
            }
        }
    }
}

/// ゼロ遅延帰還（TPT）の 4 段ラダー
#[derive(Default, Clone, Copy)]
pub(crate) struct Ladder {
    s: [f64; 4],
}

impl Ladder {
    pub(crate) fn process(&mut self, x: f64, g: f64, k: f64, drive: f64) -> f64 {
        let big_g = g / (1.0 + g);
        let b = 1.0 / (1.0 + g);
        let sigma = big_g * big_g * big_g * self.s[0] * b + big_g * big_g * self.s[1] * b + big_g * self.s[2] * b + self.s[3] * b;
        let g4 = big_g * big_g * big_g * big_g;
        let mut u = (x - k * sigma) / (1.0 + k * g4);
        if drive > 0.0 {
            u = u.tanh();
        }
        let mut y = u;
        for s in &mut self.s {
            let v = (y - *s) * big_g;
            let out = v + *s;
            *s = out + v;
            y = out;
        }
        y
    }
}

/// 状態変数フィルター（Cytomic の SVF）
#[derive(Default, Clone, Copy)]
pub(crate) struct Svf {
    ic1: f64,
    ic2: f64,
}

impl Svf {
    pub(crate) fn process(&mut self, x: f64, g: f64, k: f64, mode: FilterMode) -> f64 {
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = x - self.ic2;
        let v1 = a1 * self.ic1 + a2 * v3;
        let v2 = self.ic2 + a2 * self.ic1 + a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        let low = v2;
        let band = v1;
        let high = x - k * v1 - v2;
        match mode {
            FilterMode::Hp => high,
            FilterMode::Bp => band,
            FilterMode::Notch => low + high,
            _ => low,
        }
    }
}

const MAX_UNISON: usize = 8;

pub struct SynthVa {
    c: VaConfig,
    p: VaParams,
    /// ディレイとリバーブ（連続レーンに置いたときだけ。トリガーレーンではレーンに 1 つ）
    fx: Option<SynthFx>,
    ph1: [f64; MAX_UNISON],
    ph2: [f64; MAX_UNISON],
    sub_ph: f64,
    detune_off: [f64; MAX_UNISON],
    pan_l: [f32; MAX_UNISON],
    pan_r: [f32; MAX_UNISON],
    last2: [f64; MAX_UNISON],
    unison_norm: f64,
    ladder: [Ladder; 2],
    svf: [Svf; 2],
    amp: Adsr,
    fenv: Adsr,
    lfo_ph: f64,
    lfo_hold: f64,
    rng: u32,
    elapsed: u64,
    gate_end: Option<u64>,
    cur_hz: f64,
    target_hz: f64,
    glide_coef: f64,
    initialized: bool,
}

impl SynthVa {
    pub fn new(c: VaConfig, p: VaParams, fx: Option<FxParams>, sr: f64) -> Self {
        let n = c.unison.clamp(1, MAX_UNISON);
        let mut detune_off = [0.0; MAX_UNISON];
        let mut pan_l = [std::f32::consts::FRAC_1_SQRT_2; MAX_UNISON];
        let mut pan_r = [std::f32::consts::FRAC_1_SQRT_2; MAX_UNISON];
        for i in 0..n {
            // -1..1 に均等に並べる
            let x = if n == 1 { 0.0 } else { -1.0 + 2.0 * i as f64 / (n - 1) as f64 };
            detune_off[i] = x;
            // 隣り合うユニゾンを左右交互に
            let pan = if n == 1 { 0.0 } else { (if i % 2 == 0 { x } else { -x }) as f32 * c.spread.clamp(0.0, 1.0) };
            let a = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
            pan_l[i] = a.cos();
            pan_r[i] = a.sin();
        }
        // 音の高さから決まる乱数で、ユニゾンの位相をばらす（同じ音は毎回同じ響き）
        let mut rng = (c.hz * 1000.0) as u32 ^ 0x9E37_79B9;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            rng as f64 / u32::MAX as f64
        };
        let mut ph1 = [0.0; MAX_UNISON];
        let mut ph2 = [0.0; MAX_UNISON];
        if n > 1 {
            for i in 0..n {
                ph1[i] = next();
                ph2[i] = next();
            }
        }
        let gate_end = c.gate_samples;
        let amp = Adsr::new(c.amp, sr);
        let fenv = Adsr::new(c.fenv, sr);
        let hz = c.hz;
        SynthVa {
            fx: fx.map(|f| SynthFx::new(f, sr)),
            ph1,
            ph2,
            sub_ph: 0.0,
            detune_off,
            pan_l,
            pan_r,
            last2: [0.0; MAX_UNISON],
            unison_norm: 1.0 / (n as f64).sqrt(),
            ladder: [Ladder::default(); 2],
            svf: [Svf::default(); 2],
            amp,
            fenv,
            lfo_ph: 0.0,
            lfo_hold: 0.0,
            rng: rng | 1,
            elapsed: 0,
            gate_end,
            cur_hz: hz,
            target_hz: hz,
            glide_coef: 0.0,
            initialized: false,
            c,
            p,
        }
    }

    fn noise(&mut self) -> f64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.rng as f64 / u32::MAX as f64 * 2.0 - 1.0
    }

    fn lfo(&mut self, sr: f64) -> f64 {
        let ph = self.lfo_ph;
        let v = match self.c.lfo_shape {
            LfoShape::Sine => (2.0 * PI * ph).sin(),
            LfoShape::Tri => {
                if ph < 0.5 {
                    4.0 * ph - 1.0
                } else {
                    3.0 - 4.0 * ph
                }
            }
            LfoShape::Square => {
                if ph < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            LfoShape::Saw => 2.0 * ph - 1.0,
            LfoShape::Random => self.lfo_hold,
        };
        self.lfo_ph += self.c.lfo_hz / sr;
        if self.lfo_ph >= 1.0 {
            self.lfo_ph -= self.lfo_ph.floor();
            if self.c.lfo_shape == LfoShape::Random {
                self.lfo_hold = self.noise();
            }
        }
        v
    }

    fn set_glide(&mut self, glide: f64, sr: f64) {
        self.glide_coef = if glide > 0.0 { (-1.0 / (glide * sr / 3.0)).exp() } else { 0.0 };
    }
}

impl Node for SynthVa {
    fn process(&mut self, ctx: &NodeCtx, _input: Stereo) -> Stereo {
        let sr = ctx.sample_rate;
        if !self.initialized {
            self.initialized = true;
            if self.c.lfo_shape == LfoShape::Random {
                self.lfo_hold = self.noise();
            }
        }
        if let Some(end) = self.gate_end {
            if self.elapsed == end {
                self.amp.release();
                self.fenv.release();
            }
        }
        self.elapsed += 1;

        // 音の高さ（グライド）
        self.cur_hz = self.target_hz + (self.cur_hz - self.target_hz) * self.glide_coef;

        let lfo = self.lfo(sr);
        let detune = self.p.detune.current(ctx) as f64;
        let osc_mix = (self.p.osc_mix.current(ctx) as f64).clamp(0.0, 1.0);
        let pw = self.p.pw.current(ctx) as f64 + self.p.lfo_pw.current(ctx) as f64 * lfo * 0.4;
        let sub = self.p.sub.current(ctx) as f64;
        let noise_amt = self.p.noise.current(ctx) as f64;
        let fm = self.p.fm.current(ctx) as f64;
        let ring = (self.p.ring.current(ctx) as f64).clamp(0.0, 1.0);
        let cutoff = self.p.cutoff.current(ctx) as f64;
        let res = (self.p.res.current(ctx) as f64).clamp(0.0, 1.0);
        let drive = (self.p.drive.current(ctx) as f64).max(0.0);
        let env_amt = self.p.env_amt.current(ctx) as f64;
        let vib = self.p.vib.current(ctx) as f64;
        let lfo_cutoff = self.p.lfo_cutoff.current(ctx) as f64;
        let lfo_amp = (self.p.lfo_amp.current(ctx) as f64).clamp(0.0, 1.0);
        let level = self.p.level.current(ctx) as f64;

        let hz = self.cur_hz * 2f64.powf(vib * lfo / 12.0);
        let n = self.c.unison.clamp(1, MAX_UNISON);
        let mut l = 0.0f64;
        let mut r = 0.0f64;
        for i in 0..n {
            let cents = self.detune_off[i] * detune * 0.5;
            let f1 = hz * 2f64.powf(cents / 1200.0);
            let f2 = f1 * self.c.osc2_ratio;
            let dt2 = f2 / sr;
            // osc2（osc1 を FM で揺らすので先に）
            let o2 = wave_value(self.c.osc2, self.ph2[i], dt2, pw);
            let dt1 = (f1 * (1.0 + fm * self.last2[i]) / sr).abs();
            let o1 = wave_value(self.c.osc1, self.ph1[i], f1 / sr, pw);
            self.last2[i] = o2;
            self.ph1[i] += dt1;
            let wrapped = self.ph1[i] >= 1.0;
            self.ph1[i] -= self.ph1[i].floor();
            self.ph2[i] += dt2;
            if self.c.sync && wrapped {
                // ハードシンク：osc1 が一周したら osc2 を頭に戻す
                self.ph2[i] = self.ph1[i] * self.c.osc2_ratio.max(1.0);
                self.ph2[i] -= self.ph2[i].floor();
            } else {
                self.ph2[i] -= self.ph2[i].floor();
            }
            let mix = o1 * (1.0 - osc_mix) + o2 * osc_mix;
            let v = mix * (1.0 - ring) + o1 * o2 * ring;
            l += v * self.pan_l[i] as f64;
            r += v * self.pan_r[i] as f64;
        }
        let norm = self.unison_norm * std::f64::consts::SQRT_2;
        l *= norm;
        r *= norm;
        // サブ（1 オクターブ下の矩形波）とノイズ（中央）
        let mut center = 0.0;
        if sub > 0.0 {
            let dt = hz * 0.5 / sr;
            center += sub * wave_value(Wave::Square, self.sub_ph, dt, 0.5);
            self.sub_ph += dt;
            self.sub_ph -= self.sub_ph.floor();
        }
        if noise_amt > 0.0 {
            center += noise_amt * self.noise();
        }
        l += center;
        r += center;

        // フィルター
        let fenv = self.fenv.next();
        let vel = self.c.vel.clamp(0.0, 1.0);
        let octaves = env_amt * fenv + lfo_cutoff * lfo + self.c.keytrack * (self.cur_hz / 261.63).log2() + self.c.vel_amt * 3.0 * (vel - 1.0);
        let fc = (cutoff * 2f64.powf(octaves)).clamp(20.0, sr * 0.45);
        let g = (PI * fc / sr).tan();
        let pre = 1.0 + drive * 4.0;
        let (fl, fr) = match self.c.filter {
            FilterMode::Off => (l, r),
            FilterMode::Lp24 => {
                let k = res * 3.9;
                // 共振を上げると低音が痩せるので、少し補う
                let comp = (1.0 + res * 0.8) / pre.sqrt();
                (self.ladder[0].process(l * pre, g, k, drive) * comp, self.ladder[1].process(r * pre, g, k, drive) * comp)
            }
            mode => {
                let k = 2.0 - 1.95 * res;
                let (il, ir) = if drive > 0.0 { ((l * pre).tanh(), (r * pre).tanh()) } else { (l, r) };
                (self.svf[0].process(il, g, k, mode), self.svf[1].process(ir, g, k, mode))
            }
        };

        let amp = self.amp.next();
        let vel_gain = 1.0 - self.c.vel_sens * (1.0 - vel);
        let trem = 1.0 - lfo_amp * 0.5 * (1.0 + lfo);
        let gain = amp * vel_gain * level * trem * 0.5;
        let out = ((fl * gain) as f32, (fr * gain) as f32);
        match &mut self.fx {
            Some(fx) => fx.process(ctx, out),
            None => out,
        }
    }

    fn is_lifetime(&self) -> bool {
        true
    }

    fn finished(&self) -> bool {
        self.amp.stage == Stage::Done && self.fx.as_ref().is_none_or(|f| !f.tail_active())
    }

    fn legato(&mut self, hz: f64, gate_samples: u64, glide: f64, sr: f64) -> bool {
        // 離した後（リリース中）は受け取らない。新しいボイスで鳴らし直す
        if self.amp.stage == Stage::Release || self.amp.stage == Stage::Done {
            return false;
        }
        self.target_hz = hz;
        self.set_glide(glide, sr);
        if self.glide_coef == 0.0 {
            self.cur_hz = hz;
        }
        self.gate_end = self.c.gate_samples.map(|_| self.elapsed + gate_samples);
        true
    }

    fn glide_from(&mut self, hz: f64, glide: f64, sr: f64) {
        if glide > 0.0 {
            self.cur_hz = hz;
            self.set_glide(glide, sr);
        }
    }

    fn current_hz(&self) -> Option<f64> {
        Some(self.cur_hz)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(hz: f64, gate: Option<u64>) -> VaConfig {
        VaConfig {
            hz,
            vel: 1.0,
            osc1: Wave::Saw,
            osc2: Wave::Saw,
            osc2_ratio: 1.0,
            unison: 3,
            spread: 0.5,
            sync: false,
            filter: FilterMode::Lp24,
            keytrack: 0.0,
            vel_amt: 0.0,
            vel_sens: 0.0,
            amp: AdsrTimes { a: 0.01, d: 0.1, s: 0.7, r: 0.1 },
            fenv: AdsrTimes { a: 0.01, d: 0.2, s: 0.3, r: 0.1 },
            lfo_hz: 1.0,
            lfo_shape: LfoShape::Sine,
            gate_samples: gate,
        }
    }

    fn params(cutoff: f32, res: f32) -> VaParams {
        let c = ParamSource::Const;
        VaParams {
            detune: c(10.0),
            osc_mix: c(0.5),
            pw: c(0.5),
            sub: c(0.0),
            noise: c(0.0),
            fm: c(0.0),
            ring: c(0.0),
            cutoff: c(cutoff),
            res: c(res),
            drive: c(0.0),
            env_amt: c(0.0),
            vib: c(0.0),
            lfo_cutoff: c(0.0),
            lfo_pw: c(0.0),
            lfo_amp: c(0.0),
            level: c(1.0),
        }
    }

    #[test]
    fn releases_after_gate_and_finishes() {
        let sr = 8000.0;
        let ctx = NodeCtx { sample_rate: sr };
        let mut v = SynthVa::new(cfg(220.0, Some(800)), params(2000.0, 0.2), None, sr);
        let mut peak_held = 0.0f32;
        for _ in 0..800 {
            let (l, _) = v.process(&ctx, (0.0, 0.0));
            peak_held = peak_held.max(l.abs());
        }
        assert!(peak_held > 0.05, "{peak_held}");
        let mut n = 0;
        while !v.finished() {
            let (l, r) = v.process(&ctx, (0.0, 0.0));
            assert!(l.is_finite() && r.is_finite());
            n += 1;
            assert!(n < 8000, "release should end within 1s");
        }
    }

    #[test]
    fn ladder_with_high_resonance_stays_bounded() {
        let sr = 44100.0;
        let ctx = NodeCtx { sample_rate: sr };
        let mut v = SynthVa::new(cfg(110.0, None), params(800.0, 1.0), None, sr);
        for _ in 0..44100 {
            let (l, r) = v.process(&ctx, (0.0, 0.0));
            assert!(l.abs() < 4.0 && r.abs() < 4.0);
        }
    }

    #[test]
    fn legato_moves_pitch_without_retrigger() {
        let sr = 8000.0;
        let mut v = SynthVa::new(cfg(220.0, Some(400)), params(4000.0, 0.0), None, sr);
        let ctx = NodeCtx { sample_rate: sr };
        for _ in 0..200 {
            v.process(&ctx, (0.0, 0.0));
        }
        assert!(v.legato(440.0, 400, 0.05, sr));
        for _ in 0..800 {
            v.process(&ctx, (0.0, 0.0));
        }
        assert!((v.current_hz().unwrap() - 440.0).abs() < 1.0);
        // 離した後は受け取らない
        for _ in 0..200 {
            v.process(&ctx, (0.0, 0.0));
        }
        assert!(!v.legato(330.0, 400, 0.0, sr));
    }
}
