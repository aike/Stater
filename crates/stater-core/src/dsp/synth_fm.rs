//! `synth.fm(...)`：4 オペレーターの FM（位相変調）シンセの 1 ボイス（language.md §8.9）。
//!
//! オペレーターは位相の累算と波形（sine / saw / square）。アルゴリズム（8 種類）で
//! オペレーター同士のつなぎ方を選び、op4 はセルフフィードバックを持つ。
//! ユニゾン、後段のフィルター、LFO、mono / glide は synth.va と同じ考え方。
//! ディレイとリバーブ（synth_fx.rs）はレーンに 1 つで、ボイスの合計に掛ける。

use super::synth_fx::{FxParams, SynthFx};
use super::synth_va::{poly_blep, Adsr, AdsrTimes, FilterMode, Ladder, LfoShape, Stage, Svf};
use super::{Node, NodeCtx, ParamSource, Stereo};
use std::f64::consts::PI;

pub const OPS: usize = 4;
const MAX_UNISON: usize = 8;

/// オペレーターの波形
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum OpWave {
    Sine,
    Saw,
    Square,
}

impl OpWave {
    pub fn from_name(s: &str) -> Option<OpWave> {
        Some(match s {
            "sine" => OpWave::Sine,
            "saw" => OpWave::Saw,
            "square" => OpWave::Square,
            _ => return None,
        })
    }
}

/// アルゴリズムごとの、各オペレーター（op1〜op4 = 0〜3）を変調するオペレーターのビット集合と、キャリアのビット集合。
/// 変調はいつも番号の大きいオペレーターから小さいオペレーターへ向かうので、op4 → op1 の順に計算すればよい。
const ALGORITHMS: [([u8; OPS], u8); 8] = [
    // 1: 4→3→2→1
    ([0b0010, 0b0100, 0b1000, 0], 0b0001),
    // 2: (3+4)→2→1
    ([0b0010, 0b1100, 0, 0], 0b0001),
    // 3: (4→3)+2 → 1
    ([0b0110, 0, 0b1000, 0], 0b0001),
    // 4: 4→(2+3)→1
    ([0b0110, 0b1000, 0b1000, 0], 0b0001),
    // 5: 4→3、2→1
    ([0b0010, 0, 0b1000, 0], 0b0101),
    // 6: 4→(1+2+3)
    ([0b1000, 0b1000, 0b1000, 0], 0b0111),
    // 7: 4→3、2、1
    ([0, 0, 0b1000, 0], 0b0111),
    // 8: 1+2+3+4
    ([0, 0, 0, 0], 0b1111),
];

pub const ALGORITHM_COUNT: usize = ALGORITHMS.len();

/// オペレーターの設定（発音のときに決める）
#[derive(Clone, Copy, Debug)]
pub struct OpConfig {
    pub ratio: f64,
    /// セント
    pub fine: f64,
    /// 固定周波数（Hz）。Some なら ratio と fine は使わない
    pub fixed: Option<f64>,
    pub wave: OpWave,
    pub env: AdsrTimes,
    /// 強さでレベルを変える量（0〜1）
    pub vel: f64,
}

/// 時間の決まった（発音のときに決める）設定
pub struct FmConfig {
    pub hz: f64,
    pub vel: f64,
    /// 1〜8
    pub algo: usize,
    pub ops: [OpConfig; OPS],
    pub keyscale: f64,
    pub pitch_amt: f64,
    pub pitch_decay: f64,
    pub unison: usize,
    pub spread: f32,
    pub filter: FilterMode,
    pub vel_sens: f64,
    pub lfo_hz: f64,
    pub lfo_shape: LfoShape,
    /// 鍵盤を押している長さ（サンプル）。None は離さない（連続レーン）
    pub gate_samples: Option<u64>,
}

/// ノブや LFO で動かせる設定
pub struct FmParams {
    pub op_level: [ParamSource; OPS],
    pub feedback: ParamSource,
    pub index: ParamSource,
    pub detune: ParamSource,
    pub cutoff: ParamSource,
    pub res: ParamSource,
    pub vib: ParamSource,
    pub lfo_amp: ParamSource,
    pub lfo_index: ParamSource,
    pub level: ParamSource,
}

/// モジュレーターのレベル 1.0 が表す変調指数（4π ラジアン）を、位相（周回）の単位で
const INDEX_CYCLES_PER_LEVEL: f64 = 2.0;
/// feedback 1.0 で op4 が自分の位相をずらす量（周回）
const FEEDBACK_CYCLES: f64 = 0.7;

fn op_wave(w: OpWave, phase: f64, dt: f64) -> f64 {
    let dt = dt.clamp(1e-9, 0.5);
    match w {
        OpWave::Sine => (2.0 * PI * phase).sin(),
        OpWave::Saw => 2.0 * phase - 1.0 - poly_blep(phase, dt),
        OpWave::Square => {
            let mut v = if phase < 0.5 { 1.0 } else { -1.0 };
            v += poly_blep(phase, dt);
            v -= poly_blep((phase + 0.5).rem_euclid(1.0), dt);
            v
        }
    }
}

pub struct SynthFm {
    c: FmConfig,
    p: FmParams,
    fx: Option<SynthFx>,
    mods: [u8; OPS],
    carriers: u8,
    ph: [[f64; OPS]; MAX_UNISON],
    /// op4 の直前 2 サンプルの出力（フィードバック用）
    fb_hist: [[f64; 2]; MAX_UNISON],
    detune_off: [f64; MAX_UNISON],
    pan_l: [f32; MAX_UNISON],
    pan_r: [f32; MAX_UNISON],
    unison_norm: f64,
    env: [Adsr; OPS],
    /// オペレーターごとの、強さによるレベルの倍率
    vel_fac: [f64; OPS],
    ladder: [Ladder; 2],
    svf: [Svf; 2],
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

impl SynthFm {
    pub fn new(c: FmConfig, p: FmParams, fx: Option<FxParams>, sr: f64) -> Self {
        let (mods, carriers) = ALGORITHMS[c.algo.clamp(1, ALGORITHM_COUNT) - 1];
        let n = c.unison.clamp(1, MAX_UNISON);
        let mut detune_off = [0.0; MAX_UNISON];
        let mut pan_l = [std::f32::consts::FRAC_1_SQRT_2; MAX_UNISON];
        let mut pan_r = [std::f32::consts::FRAC_1_SQRT_2; MAX_UNISON];
        for i in 0..n {
            let x = if n == 1 { 0.0 } else { -1.0 + 2.0 * i as f64 / (n - 1) as f64 };
            detune_off[i] = x;
            let pan = if n == 1 { 0.0 } else { (if i % 2 == 0 { x } else { -x }) as f32 * c.spread.clamp(0.0, 1.0) };
            let a = (pan + 1.0) * std::f32::consts::FRAC_PI_4;
            pan_l[i] = a.cos();
            pan_r[i] = a.sin();
        }
        // 音の高さから決まる乱数で、ユニゾンの位相をばらす（同じ音は毎回同じ響き）
        let mut rng = (c.hz * 1000.0) as u32 ^ 0x85EB_CA6B;
        let mut next = || {
            rng ^= rng << 13;
            rng ^= rng >> 17;
            rng ^= rng << 5;
            rng as f64 / u32::MAX as f64
        };
        let mut ph = [[0.0; OPS]; MAX_UNISON];
        if n > 1 {
            for row in ph.iter_mut().take(n) {
                for v in row.iter_mut() {
                    *v = next();
                }
            }
        }
        // キースケール：C4 より 1 オクターブ上がるごとに、エンベロープの時間を 2^-keyscale 倍にする
        let ks = 2f64.powf(-c.keyscale.max(0.0) * (c.hz / 261.63).log2());
        let vel = c.vel.clamp(0.0, 1.0);
        let env = std::array::from_fn(|k| {
            let t = c.ops[k].env;
            Adsr::new(AdsrTimes { a: t.a * ks, d: t.d * ks, s: t.s, r: t.r * ks }, sr)
        });
        let vel_fac = std::array::from_fn(|k| 1.0 - c.ops[k].vel.clamp(0.0, 1.0) * (1.0 - vel));
        let hz = c.hz;
        SynthFm {
            fx: fx.map(|f| SynthFx::new(f, sr)),
            mods,
            carriers,
            ph,
            fb_hist: [[0.0; 2]; MAX_UNISON],
            detune_off,
            pan_l,
            pan_r,
            unison_norm: 1.0 / (n as f64).sqrt(),
            env,
            vel_fac,
            ladder: [Ladder::default(); 2],
            svf: [Svf::default(); 2],
            lfo_ph: 0.0,
            lfo_hold: 0.0,
            rng: rng | 1,
            elapsed: 0,
            gate_end: c.gate_samples,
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

    fn carriers_done(&self) -> bool {
        (0..OPS).filter(|k| self.carriers & (1 << k) != 0).all(|k| self.env[k].stage == Stage::Done)
    }
}

impl Node for SynthFm {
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
                for e in &mut self.env {
                    e.release();
                }
            }
        }
        let t = self.elapsed as f64 / sr;
        self.elapsed += 1;

        self.cur_hz = self.target_hz + (self.cur_hz - self.target_hz) * self.glide_coef;

        let lfo = self.lfo(sr);
        let detune = self.p.detune.current(ctx) as f64;
        let feedback = (self.p.feedback.current(ctx) as f64).clamp(0.0, 1.0) * FEEDBACK_CYCLES;
        let lfo_index = self.p.lfo_index.current(ctx) as f64;
        let index = ((self.p.index.current(ctx) as f64) * (1.0 + lfo_index * lfo)).max(0.0);
        let vib = self.p.vib.current(ctx) as f64;
        let lfo_amp = (self.p.lfo_amp.current(ctx) as f64).clamp(0.0, 1.0);
        let level = self.p.level.current(ctx) as f64;

        // エンベロープとレベル（ユニゾンで共通）
        let mut amp = [0.0f64; OPS];
        for k in 0..OPS {
            let lv = (self.p.op_level[k].current(ctx) as f64).max(0.0);
            amp[k] = self.env[k].next() * lv * self.vel_fac[k];
        }

        // 音の高さ（グライド、ビブラート、ピッチエンベロープ）
        let pitch_semis = vib * lfo + if self.c.pitch_amt != 0.0 { self.c.pitch_amt * (-t / self.c.pitch_decay.max(0.001)).exp() } else { 0.0 };
        let pitch = 2f64.powf(pitch_semis / 12.0);
        let hz = self.cur_hz * pitch;

        let n = self.c.unison.clamp(1, MAX_UNISON);
        let mut l = 0.0f64;
        let mut r = 0.0f64;
        for u in 0..n {
            let base = hz * 2f64.powf(self.detune_off[u] * detune * 0.5 / 1200.0);
            let mut out = [0.0f64; OPS];
            let mut voice = 0.0;
            for k in (0..OPS).rev() {
                let op = &self.c.ops[k];
                let f = match op.fixed {
                    Some(fixed) => fixed * pitch,
                    None => base * op.ratio * 2f64.powf(op.fine / 1200.0),
                };
                let dt = f / sr;
                // このオペレーターを変調する音（位相のずれ。周回の単位）
                let mut m = 0.0;
                let bits = self.mods[k];
                for j in 0..OPS {
                    if bits & (1 << j) != 0 {
                        m += out[j];
                    }
                }
                if k == OPS - 1 && feedback > 0.0 {
                    let h = self.fb_hist[u];
                    m += feedback * 0.5 * (h[0] + h[1]);
                }
                let v = op_wave(op.wave, (self.ph[u][k] + m).rem_euclid(1.0), dt);
                if k == OPS - 1 {
                    self.fb_hist[u] = [v, self.fb_hist[u][0]];
                }
                self.ph[u][k] += dt;
                self.ph[u][k] -= self.ph[u][k].floor();
                if self.carriers & (1 << k) != 0 {
                    voice += v * amp[k];
                } else {
                    // 変調指数。高い音で折り返しが出ないよう、カーソンの法則で帯域がナイキストに収まるまでに抑える
                    let depth = amp[k] * index * INDEX_CYCLES_PER_LEVEL;
                    let limit = ((sr / (4.0 * f.max(1.0)) - 1.0).max(0.0)) / (2.0 * PI);
                    out[k] = v * depth.min(limit);
                }
            }
            l += voice * self.pan_l[u] as f64;
            r += voice * self.pan_r[u] as f64;
        }
        let norm = self.unison_norm * std::f64::consts::SQRT_2;
        l *= norm;
        r *= norm;

        // 後段のフィルター（既定は off）
        let (fl, fr) = match self.c.filter {
            FilterMode::Off => (l, r),
            mode => {
                let cutoff = self.p.cutoff.current(ctx) as f64;
                let res = (self.p.res.current(ctx) as f64).clamp(0.0, 1.0);
                let g = (PI * cutoff.clamp(20.0, sr * 0.45) / sr).tan();
                if mode == FilterMode::Lp24 {
                    let k = res * 3.9;
                    let comp = 1.0 + res * 0.8;
                    (self.ladder[0].process(l, g, k, 0.0) * comp, self.ladder[1].process(r, g, k, 0.0) * comp)
                } else {
                    let k = 2.0 - 1.95 * res;
                    (self.svf[0].process(l, g, k, mode), self.svf[1].process(r, g, k, mode))
                }
            }
        };

        let vel = self.c.vel.clamp(0.0, 1.0);
        let vel_gain = 1.0 - self.c.vel_sens * (1.0 - vel);
        let trem = 1.0 - lfo_amp * 0.5 * (1.0 + lfo);
        let gain = vel_gain * level * trem * 0.5;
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
        self.carriers_done() && self.fx.as_ref().is_none_or(|f| !f.tail_active())
    }

    fn legato(&mut self, hz: f64, gate_samples: u64, glide: f64, sr: f64) -> bool {
        // 離した後（リリース中）は受け取らない。新しいボイスで鳴らし直す
        if self.env.iter().any(|e| e.stage == Stage::Release || e.stage == Stage::Done) {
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

    fn op(ratio: f64, wave: OpWave) -> OpConfig {
        OpConfig { ratio, fine: 0.0, fixed: None, wave, env: AdsrTimes { a: 0.005, d: 0.2, s: 0.8, r: 0.1 }, vel: 0.0 }
    }

    fn cfg(algo: usize, gate: Option<u64>) -> FmConfig {
        FmConfig {
            hz: 220.0,
            vel: 1.0,
            algo,
            ops: [op(1.0, OpWave::Sine), op(2.0, OpWave::Sine), op(1.0, OpWave::Sine), op(3.0, OpWave::Sine)],
            keyscale: 0.0,
            pitch_amt: 0.0,
            pitch_decay: 0.05,
            unison: 1,
            spread: 0.5,
            filter: FilterMode::Off,
            vel_sens: 0.0,
            lfo_hz: 1.0,
            lfo_shape: LfoShape::Sine,
            gate_samples: gate,
        }
    }

    fn params(levels: [f32; OPS], feedback: f32) -> FmParams {
        let c = ParamSource::Const;
        FmParams {
            op_level: levels.map(c),
            feedback: c(feedback),
            index: c(1.0),
            detune: c(0.0),
            cutoff: c(2000.0),
            res: c(0.1),
            vib: c(0.0),
            lfo_amp: c(0.0),
            lfo_index: c(0.0),
            level: c(1.0),
        }
    }

    fn render(v: &mut SynthFm, sr: f64, n: usize) -> Vec<f32> {
        let ctx = NodeCtx { sample_rate: sr };
        (0..n).map(|_| v.process(&ctx, (0.0, 0.0)).0).collect()
    }

    /// 0 を横切る回数（倍音が増えると増える）
    fn crossings(xs: &[f32]) -> usize {
        xs.windows(2).filter(|w| (w[0] >= 0.0) != (w[1] >= 0.0)).count()
    }

    #[test]
    fn modulation_adds_harmonics() {
        let sr = 16000.0;
        let pure = render(&mut SynthFm::new(cfg(1, None), params([1.0, 0.0, 0.0, 0.0], 0.0), None, sr), sr, 4000);
        let fm = render(&mut SynthFm::new(cfg(1, None), params([1.0, 0.8, 0.0, 0.0], 0.0), None, sr), sr, 4000);
        assert!(crossings(&fm[2000..]) > crossings(&pure[2000..]) + 20, "{} vs {}", crossings(&fm[2000..]), crossings(&pure[2000..]));
    }

    #[test]
    fn every_algorithm_and_wave_stays_bounded() {
        let sr = 16000.0;
        for algo in 1..=ALGORITHM_COUNT {
            for wave in [OpWave::Sine, OpWave::Saw, OpWave::Square] {
                let mut c = cfg(algo, Some(4000));
                for o in &mut c.ops {
                    o.wave = wave;
                }
                let mut v = SynthFm::new(c, params([1.0, 1.0, 1.0, 1.0], 1.0), None, sr);
                let out = render(&mut v, sr, 8000);
                let peak = out.iter().fold(0.0f32, |m, x| m.max(x.abs()));
                assert!(out.iter().all(|x| x.is_finite()) && peak > 0.01 && peak < 2.5, "algo {algo} {wave:?}: {peak}");
            }
        }
    }

    #[test]
    fn releases_after_gate_and_finishes() {
        let sr = 8000.0;
        let mut v = SynthFm::new(cfg(5, Some(800)), params([1.0, 0.5, 1.0, 0.5], 0.2), None, sr);
        render(&mut v, sr, 800);
        let ctx = NodeCtx { sample_rate: sr };
        let mut n = 0;
        while !v.finished() {
            v.process(&ctx, (0.0, 0.0));
            n += 1;
            assert!(n < 8000, "release should end within 1s");
        }
    }
}
