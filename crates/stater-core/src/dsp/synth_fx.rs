//! `synth.va` に載っているディレイとリバーブ（language.md §8.8）。
//!
//! ボイスごとではなく、レーンに 1 つ作り、鳴っているボイスの合計に掛ける（トリガーレーン）。
//! 連続レーンに置いた `synth.va` では、そのノードの中で掛ける。
//!
//! - ディレイ：ステレオ（ピンポン可）。帰還路にローパス
//! - リバーブ：8 本のディレイ線のフィードバック・ディレイ・ネットワーク（FDN）。残響時間は秒で指定し、
//!   数十秒から数分の、非常に長い残響まで作れる。ディレイ線の長さを少しずつ揺らして金属的な響きを抑える
//! - シマー：リバーブの出力のピッチを上げて（既定 +12 半音）、リバーブに戻す。音が上へ上へと積み重なる

use super::{NodeCtx, ParamSource, Stereo};

pub struct FxParams {
    pub delay_seconds: f64,
    pub delay_fb: ParamSource,
    pub delay_mix: ParamSource,
    pub delay_tone_hz: f64,
    pub delay_pingpong: bool,
    pub reverb_size: f64,
    pub reverb_decay: ParamSource,
    pub reverb_damp: ParamSource,
    pub reverb_predelay: f64,
    pub reverb_mix: ParamSource,
    pub shimmer: ParamSource,
    pub shimmer_pitch: f64,
    /// 元の音の大きさ（0 にすると残響だけ）
    pub dry: ParamSource,
}

/// これより長い残響時間は「止まらない」（フリーズ）として扱う
pub const FREEZE_DECAY: f64 = 1000.0;

struct DelayLine {
    buf: Vec<f32>,
    w: usize,
}

impl DelayLine {
    fn new(len: usize) -> Self {
        DelayLine { buf: vec![0.0; len.max(4)], w: 0 }
    }
    fn write(&mut self, v: f32) {
        self.buf[self.w] = v;
        self.w = (self.w + 1) % self.buf.len();
    }
    /// `d` サンプル前（小数可。線形補間）
    fn read(&self, d: f64) -> f32 {
        let n = self.buf.len();
        let d = d.clamp(1.0, (n - 2) as f64);
        let pos = self.w as f64 + n as f64 - d;
        let i = pos.floor() as usize;
        let f = (pos - pos.floor()) as f32;
        let a = self.buf[i % n];
        let b = self.buf[(i + 1) % n];
        a + (b - a) * f
    }
}

struct Allpass {
    line: DelayLine,
    d: f64,
    g: f32,
}

impl Allpass {
    fn new(samples: usize, g: f32) -> Self {
        Allpass { line: DelayLine::new(samples + 2), d: samples as f64, g }
    }
    fn process(&mut self, x: f32) -> f32 {
        let delayed = self.line.read(self.d);
        let v = x + self.g * delayed;
        self.line.write(v);
        delayed - self.g * v
    }
}

/// 窓を重ねる方式のピッチシフター（2 つの読み出し位置を交互にフェード）
struct PitchShifter {
    line: DelayLine,
    window: f64,
    phase: f64,
    ratio: f64,
}

impl PitchShifter {
    fn new(sr: f64, semitones: f64) -> Self {
        let window = (0.09 * sr).max(64.0);
        PitchShifter { line: DelayLine::new(window as usize + 8), window, phase: 0.0, ratio: 2f64.powf(semitones / 12.0) }
    }
    fn process(&mut self, x: f32) -> f32 {
        self.line.write(x);
        self.phase = (self.phase + (self.ratio - 1.0) / self.window).rem_euclid(1.0);
        let tap = |ph: f64| {
            let ph = ph.rem_euclid(1.0);
            let d = (1.0 - ph) * (self.window - 2.0) + 1.0;
            let w = (std::f64::consts::PI * ph).sin() as f32;
            self.line.read(d) * w
        };
        tap(self.phase) + tap(self.phase + 0.5)
    }
}

const N: usize = 8;
/// ディレイ線の基本の長さ（ミリ秒。互いに素に近い値）
const BASE_MS: [f64; N] = [29.7, 37.1, 41.1, 43.7, 53.3, 59.9, 67.7, 73.1];
const MOD_RATES: [f64; N] = [0.11, 0.17, 0.23, 0.29, 0.13, 0.19, 0.31, 0.37];
const OUT_L: [f32; N] = [1.0, -1.0, 1.0, 1.0, -1.0, 1.0, -1.0, 1.0];
const OUT_R: [f32; N] = [1.0, 1.0, -1.0, 1.0, 1.0, -1.0, 1.0, -1.0];

struct Reverb {
    pre_l: DelayLine,
    pre_r: DelayLine,
    predelay: f64,
    diff_l: Vec<Allpass>,
    diff_r: Vec<Allpass>,
    lines: Vec<DelayLine>,
    len: [f64; N],
    mod_phase: [f64; N],
    mod_depth: f64,
    lp: [f32; N],
    gains: [f32; N],
    damp_coef: f32,
    shifter: PitchShifter,
    shim_hp: f32,
    shim_prev: f32,
    decay: f64,
}

impl Reverb {
    fn new(sr: f64, size: f64, predelay: f64, shimmer_pitch: f64) -> Self {
        let scale = 0.5 + 2.5 * size.clamp(0.0, 1.0);
        let mut len = [0.0; N];
        for i in 0..N {
            len[i] = BASE_MS[i] * scale * sr / 1000.0;
        }
        let mod_depth = 0.0004 * sr;
        let diff = |ms: &[f64]| ms.iter().map(|m| Allpass::new((m * sr / 1000.0) as usize, 0.6)).collect::<Vec<_>>();
        let pre_len = (predelay.clamp(0.0, 1.0) * sr) as usize + 4;
        Reverb {
            pre_l: DelayLine::new(pre_len),
            pre_r: DelayLine::new(pre_len),
            predelay: predelay.clamp(0.0, 1.0) * sr,
            diff_l: diff(&[4.7, 3.6, 12.7, 9.3]),
            diff_r: diff(&[5.1, 3.3, 11.9, 8.9]),
            lines: len.iter().map(|l| DelayLine::new((*l + mod_depth) as usize + 8)).collect(),
            len,
            mod_phase: [0.0, 0.3, 0.6, 0.1, 0.8, 0.45, 0.2, 0.7],
            mod_depth,
            lp: [0.0; N],
            gains: [0.0; N],
            damp_coef: 1.0,
            shifter: PitchShifter::new(sr, shimmer_pitch),
            shim_hp: 0.0,
            shim_prev: 0.0,
            decay: -1.0,
        }
    }

    fn update(&mut self, sr: f64, decay: f64, damp: f64) {
        if (decay - self.decay).abs() > 1e-6 {
            self.decay = decay;
            for i in 0..N {
                self.gains[i] = if decay >= FREEZE_DECAY {
                    1.0
                } else {
                    // 残響時間で -60dB になるゲイン（ディレイ線 1 周あたり）
                    10f64.powf(-3.0 * self.len[i] / (decay.max(0.05) * sr)) as f32
                };
            }
        }
        let fc = 18000.0 * (1.0 - damp.clamp(0.0, 1.0)).powi(2) + 400.0;
        self.damp_coef = (1.0 - (-2.0 * std::f64::consts::PI * fc / sr).exp()) as f32;
    }

    fn process(&mut self, sr: f64, input: Stereo, shimmer: f32) -> Stereo {
        self.pre_l.write(input.0);
        self.pre_r.write(input.1);
        let (mut l, mut r) = if self.predelay >= 1.0 { (self.pre_l.read(self.predelay), self.pre_r.read(self.predelay)) } else { input };
        for a in &mut self.diff_l {
            l = a.process(l);
        }
        for a in &mut self.diff_r {
            r = a.process(r);
        }

        let mut y = [0.0f32; N];
        for i in 0..N {
            self.mod_phase[i] = (self.mod_phase[i] + MOD_RATES[i] / sr).fract();
            let m = (2.0 * std::f64::consts::PI * self.mod_phase[i]).sin() * self.mod_depth;
            let raw = self.lines[i].read(self.len[i] + m);
            self.lp[i] += (raw - self.lp[i]) * self.damp_coef;
            y[i] = self.lp[i];
        }
        let mut out_l = 0.0;
        let mut out_r = 0.0;
        for i in 0..N {
            out_l += OUT_L[i] * y[i];
            out_r += OUT_R[i] * y[i];
        }
        out_l *= 0.35;
        out_r *= 0.35;

        // シマー：出力のピッチを上げ、低い音を削ってから戻す
        let mut shim = 0.0;
        if shimmer > 0.0 {
            let s = self.shifter.process(0.5 * (out_l + out_r));
            // 1 次のハイパス（約 300Hz）
            let a = 0.96f32;
            self.shim_hp = a * (self.shim_hp + s - self.shim_prev);
            self.shim_prev = s;
            shim = self.shim_hp * shimmer * 0.45;
        }

        // 混ぜる（アダマール行列。エネルギーを保つ）
        let mut v = y;
        let mut h = 1;
        while h < N {
            for i in (0..N).step_by(h * 2) {
                for j in i..i + h {
                    let (a, b) = (v[j], v[j + h]);
                    v[j] = a + b;
                    v[j + h] = a - b;
                }
            }
            h *= 2;
        }
        let norm = 1.0 / (N as f32).sqrt();
        for i in 0..N {
            let inject = if i % 2 == 0 { l } else { r } * 0.5 + shim;
            let x = v[i] * norm * self.gains[i] + inject;
            // 帰還が大きくなりすぎないように、なめらかに抑える（小さい音ではほぼ素通し）
            let x = 2.0 * (0.5 * x).tanh();
            self.lines[i].write(x);
        }
        (out_l, out_r)
    }
}

pub struct SynthFx {
    p: FxParams,
    sr: f64,
    dl: DelayLine,
    dr: DelayLine,
    delay_samples: f64,
    tone_coef: f32,
    tone: [f32; 2],
    reverb: Reverb,
    counter: u32,
    quiet: u64,
}

impl SynthFx {
    pub fn new(p: FxParams, sr: f64) -> Self {
        let delay_samples = (p.delay_seconds.clamp(0.001, 4.0) * sr).max(1.0);
        let tone_coef = (1.0 - (-2.0 * std::f64::consts::PI * p.delay_tone_hz.clamp(200.0, 20000.0) / sr).exp()) as f32;
        let reverb = Reverb::new(sr, p.reverb_size, p.reverb_predelay, p.shimmer_pitch);
        SynthFx {
            dl: DelayLine::new(delay_samples as usize + 4),
            dr: DelayLine::new(delay_samples as usize + 4),
            delay_samples,
            tone_coef,
            tone: [0.0; 2],
            reverb,
            counter: 0,
            quiet: u64::MAX / 2,
            sr,
            p,
        }
    }

    /// 残響がまだ鳴っているか（入力が止まってから約 0.5 秒、出力がほぼ 0 になるまで）
    pub fn tail_active(&self) -> bool {
        (self.quiet as f64) < 0.5 * self.sr
    }

    /// 今の設定で、音が消えるまでのおよその秒数（ステートを捨てるまで待つ上限に使う）
    pub fn tail_seconds(&self) -> f64 {
        let d = self.reverb.decay.max(0.0);
        if d >= FREEZE_DECAY { 300.0 } else { d + 2.0 }
    }

    pub fn process(&mut self, ctx: &NodeCtx, input: Stereo) -> Stereo {
        let silent_in = input.0.abs() + input.1.abs() < 1e-7;
        // 入力も出力も長く無音なら計算を省く
        if silent_in && self.quiet as f64 > self.sr {
            return input;
        }
        if self.counter == 0 {
            let decay = self.p.reverb_decay.current(ctx) as f64;
            let damp = self.p.reverb_damp.current(ctx) as f64;
            self.reverb.update(self.sr, decay, damp);
        }
        self.counter = (self.counter + 1) % 64;

        // ディレイ
        let fb = self.p.delay_fb.current(ctx).clamp(0.0, 0.98);
        let dmix = self.p.delay_mix.current(ctx).max(0.0);
        let yl = self.dl.read(self.delay_samples);
        let yr = self.dr.read(self.delay_samples);
        self.tone[0] += (yl - self.tone[0]) * self.tone_coef;
        self.tone[1] += (yr - self.tone[1]) * self.tone_coef;
        if self.p.delay_pingpong {
            self.dl.write(0.5 * (input.0 + input.1) + fb * self.tone[1]);
            self.dr.write(fb * self.tone[0]);
        } else {
            self.dl.write(input.0 + fb * self.tone[0]);
            self.dr.write(input.1 + fb * self.tone[1]);
        }
        let x = (input.0 + dmix * yl, input.1 + dmix * yr);
        let dry = self.p.dry.current(ctx).max(0.0);

        // リバーブ（ディレイの音も響かせる）
        let rmix = self.p.reverb_mix.current(ctx).max(0.0);
        let shimmer = self.p.shimmer.current(ctx).clamp(0.0, 1.0);
        let out = if rmix > 0.0 {
            let w = self.reverb.process(self.sr, x, shimmer);
            (dry * x.0 + rmix * w.0, dry * x.1 + rmix * w.1)
        } else {
            (dry * x.0, dry * x.1)
        };

        let energy = (out.0 - input.0).abs() + (out.1 - input.1).abs();
        if !silent_in || energy > 1e-5 {
            self.quiet = 0;
        } else {
            self.quiet += 1;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(decay: f32, mix: f32, shimmer: f32) -> FxParams {
        FxParams {
            delay_seconds: 0.25,
            delay_fb: ParamSource::Const(0.4),
            delay_mix: ParamSource::Const(0.0),
            delay_tone_hz: 5000.0,
            delay_pingpong: true,
            reverb_size: 0.8,
            reverb_decay: ParamSource::Const(decay),
            reverb_damp: ParamSource::Const(0.3),
            reverb_predelay: 0.02,
            reverb_mix: ParamSource::Const(mix),
            shimmer: ParamSource::Const(shimmer),
            shimmer_pitch: 12.0,
            dry: ParamSource::Const(1.0),
        }
    }

    /// 1 秒ごとの出力のピーク（最初の 0.2 秒だけノイズを入れる）
    fn run(fx: &mut SynthFx, sr: f64, seconds: usize) -> Vec<f32> {
        let ctx = NodeCtx { sample_rate: sr };
        let mut seed = 1u32;
        let mut peaks = vec![];
        for s in 0..seconds {
            let mut p = 0.0f32;
            for i in 0..sr as usize {
                let x = if s == 0 && i < (0.2 * sr) as usize {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    (seed as f32 / u32::MAX as f32 - 0.5) * 0.5
                } else {
                    0.0
                };
                let (l, r) = fx.process(&ctx, (x, x));
                assert!(l.is_finite() && r.is_finite());
                p = p.max(l.abs()).max(r.abs());
            }
            peaks.push(p);
        }
        peaks
    }

    #[test]
    fn decay_time_controls_the_tail() {
        let sr = 8000.0;
        let short = run(&mut SynthFx::new(params(1.0, 1.0, 0.0), sr), sr, 4);
        let long = run(&mut SynthFx::new(params(20.0, 1.0, 0.0), sr), sr, 4);
        // 1 秒の残響は 3 秒後にはほぼ消え、20 秒の残響はまだ大きい
        assert!(short[3] < 0.01 * short[0], "{short:?}");
        assert!(long[3] > 0.3 * long[1], "{long:?}");
    }

    #[test]
    fn very_long_reverb_and_shimmer_stay_bounded() {
        let sr = 8000.0;
        let mut fx = SynthFx::new(params(FREEZE_DECAY as f32, 1.0, 1.0), sr);
        let peaks = run(&mut fx, sr, 30);
        assert!(peaks.iter().all(|p| *p < 4.0), "{peaks:?}");
        assert!(peaks[29] > 0.001, "frozen reverb keeps ringing: {peaks:?}");
        assert!(fx.tail_active());
    }
}
