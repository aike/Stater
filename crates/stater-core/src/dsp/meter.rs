//! 本文中に書くメーター（`meter.level()` / `meter.scope()` / `meter.spectrum()`。protocol.md §11）。
//!
//! パイプラインの途中に素通しのノードとして置き、その地点の信号を `MeterTap` に足す。
//! 同じタップを複数のボイスが使う（voice の中に書いた場合）ので、ノードは足すだけにして、
//! エンジンがサンプルごとに `end_sample` で 1 サンプル分の合計を確定させる。

use std::sync::Mutex;

use super::{Node, NodeCtx, Stereo};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TapKind {
    Level,
    Scope,
    Spectrum,
}

impl TapKind {
    pub fn from_name(name: &str) -> Option<TapKind> {
        match name {
            "level" => Some(TapKind::Level),
            "scope" => Some(TapKind::Scope),
            "spectrum" => Some(TapKind::Spectrum),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            TapKind::Level => "level",
            TapKind::Scope => "scope",
            TapKind::Spectrum => "spectrum",
        }
    }
}

/// スコープで送るサンプル数（チャンネルごと）
pub const SCOPE_LEN: usize = 256;
/// スペクトラムの FFT の長さと、送る帯の数
pub const FFT_LEN: usize = 1024;
pub const SPECTRUM_BANDS: usize = 64;
const RING_LEN: usize = 2048;

#[derive(Debug)]
struct TapData {
    /// このサンプルの合計（ボイスごとに足される）
    acc: Stereo,
    peak: [f32; 2],
    sumsq: [f64; 2],
    n: u32,
    /// 直近のサンプル（スコープとスペクトラム用）
    ring: Vec<Stereo>,
    pos: usize,
}

#[derive(Debug)]
pub struct MeterTap {
    pub kind: TapKind,
    data: Mutex<TapData>,
}

impl MeterTap {
    pub fn new(kind: TapKind) -> Self {
        let ring = if kind == TapKind::Level { Vec::new() } else { vec![(0.0, 0.0); RING_LEN] };
        MeterTap { kind, data: Mutex::new(TapData { acc: (0.0, 0.0), peak: [0.0; 2], sumsq: [0.0; 2], n: 0, ring, pos: 0 }) }
    }

    pub fn add(&self, s: Stereo) {
        if let Ok(mut d) = self.data.lock() {
            d.acc.0 += s.0;
            d.acc.1 += s.1;
        }
    }

    /// 1 サンプル分を確定させる（エンジンがサンプルごとに呼ぶ）
    pub fn end_sample(&self) {
        let Ok(mut d) = self.data.lock() else { return };
        let s = std::mem::take(&mut d.acc);
        d.peak[0] = d.peak[0].max(s.0.abs());
        d.peak[1] = d.peak[1].max(s.1.abs());
        d.sumsq[0] += (s.0 as f64) * (s.0 as f64);
        d.sumsq[1] += (s.1 as f64) * (s.1 as f64);
        d.n += 1;
        if !d.ring.is_empty() {
            let p = d.pos;
            d.ring[p] = s;
            d.pos = (p + 1) % RING_LEN;
        }
    }

    /// 公開する値（protocol.md §11.3）を作り、レベルの集計をリセットする
    pub fn take(&self, sample_rate: f64) -> Vec<f32> {
        let Ok(mut d) = self.data.lock() else { return vec![] };
        match self.kind {
            TapKind::Level => {
                let n = d.n.max(1) as f64;
                let out = vec![(d.sumsq[0] / n).sqrt() as f32, d.peak[0], (d.sumsq[1] / n).sqrt() as f32, d.peak[1]];
                d.peak = [0.0; 2];
                d.sumsq = [0.0; 2];
                d.n = 0;
                out
            }
            TapKind::Scope => {
                let ordered: Vec<Stereo> = (0..RING_LEN).map(|i| d.ring[(d.pos + i) % RING_LEN]).collect();
                scope_frame(&ordered)
            }
            TapKind::Spectrum => {
                let mono: Vec<f32> = (RING_LEN - FFT_LEN..RING_LEN).map(|i| d.ring[(d.pos + i) % RING_LEN]).map(|(l, r)| 0.5 * (l + r)).collect();
                spectrum_frame(&mono, sample_rate)
            }
        }
    }
}

/// 波形が止まって見えるよう、立ち上がりのゼロ交差から SCOPE_LEN サンプルを取る。`[L × 256, R × 256]`
fn scope_frame(buf: &[Stereo]) -> Vec<f32> {
    let n = buf.len();
    let mut start = n - SCOPE_LEN;
    // 新しい方から探す（表示の遅れを小さくする）
    for i in (n - 4 * SCOPE_LEN..n - SCOPE_LEN).rev() {
        let a = buf[i - 1].0 + buf[i - 1].1;
        let b = buf[i].0 + buf[i].1;
        if a < 0.0 && b >= 0.0 {
            start = i;
            break;
        }
    }
    let w = &buf[start..start + SCOPE_LEN];
    w.iter().map(|s| s.0).chain(w.iter().map(|s| s.1)).collect()
}

/// ハン窓の FFT を、30Hz〜ナイキストの対数の帯に分けた dBFS（-90〜0）。フルスケールの正弦波が 0dB
pub fn spectrum_frame(x: &[f32], sample_rate: f64) -> Vec<f32> {
    let n = x.len();
    let mut re: Vec<f64> = x
        .iter()
        .enumerate()
        .map(|(i, v)| *v as f64 * (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos()))
        .collect();
    let mut im = vec![0.0; n];
    fft(&mut re, &mut im);
    let mag: Vec<f64> = (0..n / 2).map(|k| (re[k] * re[k] + im[k] * im[k]).sqrt() / (n as f64 / 4.0)).collect();
    let nyq = sample_rate / 2.0;
    let (lo, hi) = (30.0f64, nyq);
    let bin_hz = sample_rate / n as f64;
    (0..SPECTRUM_BANDS)
        .map(|b| {
            let f0 = lo * (hi / lo).powf(b as f64 / SPECTRUM_BANDS as f64);
            let f1 = lo * (hi / lo).powf((b + 1) as f64 / SPECTRUM_BANDS as f64);
            let k0 = ((f0 / bin_hz).floor() as usize).max(1);
            let k1 = ((f1 / bin_hz).ceil() as usize).clamp(k0 + 1, n / 2);
            let m = mag[k0.min(n / 2 - 1)..k1].iter().cloned().fold(0.0, f64::max);
            (20.0 * m.max(1e-9).log10()).clamp(-90.0, 0.0) as f32
        })
        .collect()
}

/// 反復型の基数 2 FFT（長さは 2 のべき乗）
fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j |= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * std::f64::consts::PI / len as f64;
        let (wr, wi) = (ang.cos(), ang.sin());
        for i in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0, 0.0);
            for k in 0..len / 2 {
                let (ar, ai) = (re[i + k], im[i + k]);
                let (br, bi) = (re[i + k + len / 2], im[i + k + len / 2]);
                let (tr, ti) = (br * cr - bi * ci, br * ci + bi * cr);
                re[i + k] = ar + tr;
                im[i + k] = ai + ti;
                re[i + k + len / 2] = ar - tr;
                im[i + k + len / 2] = ai - ti;
                let ncr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = ncr;
            }
        }
        len <<= 1;
    }
}

/// 素通しのノード。タップがなければ（エンジンの外で組んだときなど）何もしない
pub struct MeterNode(pub Option<std::sync::Arc<MeterTap>>);

impl Node for MeterNode {
    fn process(&mut self, _ctx: &NodeCtx, input: Stereo) -> Stereo {
        if let Some(t) = &self.0 {
            t.add(input);
        }
        input
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spectrum_peaks_at_the_sine_frequency() {
        let sr = 48000.0;
        let f = 1000.0;
        let x: Vec<f32> = (0..FFT_LEN).map(|i| (2.0 * std::f64::consts::PI * f * i as f64 / sr).sin() as f32).collect();
        let s = spectrum_frame(&x, sr);
        let (best, db) = s.iter().enumerate().fold((0, -999.0f32), |a, (i, v)| if *v > a.1 { (i, *v) } else { a });
        let band_hz = |b: usize| 30.0 * (24000.0f64 / 30.0).powf((b as f64 + 0.5) / SPECTRUM_BANDS as f64);
        assert!((band_hz(best) / f - 1.0).abs() < 0.15, "peak band {} Hz", band_hz(best));
        assert!(db > -3.0 && db <= 0.0, "full-scale sine ≈ 0 dB, got {db}");
        assert!(s[2] < -40.0, "low bands are quiet: {}", s[2]);
    }

    #[test]
    fn voices_sum_before_measuring() {
        let t = MeterTap::new(TapKind::Level);
        for _ in 0..100 {
            t.add((0.3, 0.3));
            t.add((0.3, 0.3)); // 2 つ目のボイス
            t.end_sample();
        }
        let v = t.take(48000.0);
        assert!((v[1] - 0.6).abs() < 1e-6, "{v:?}");
    }
}
