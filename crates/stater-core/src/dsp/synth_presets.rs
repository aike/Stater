//! `synth.va(preset: "...")` の組み込みプリセット（language.md §8.8.4）。
//!
//! プリセットは引数の既定値の組で、音色とディレイ・リバーブを一緒に持つ。
//! 書いた引数がプリセットの値より優先される。

use crate::lang::ast::{Arg, Expr};

#[derive(Clone, Copy)]
pub enum PV {
    N(f64),
    S(&'static str),
    R(u32, u32),
    B(bool),
}

use PV::*;

/// synth.va が受け付ける引数（名前の打ち間違いを知らせるため）
pub const PARAMS: &[&str] = &[
    "freq", "preset", "osc1", "osc2", "osc2_oct", "osc2_semi", "osc2_fine", "osc_mix", "pw", "unison", "detune", "spread", "sub",
    "noise", "sync", "fm", "ring", "filter", "cutoff", "res", "drive", "keytrack", "env_amt", "vel_amt", "a", "d", "s", "r", "fa", "fd",
    "fs", "fr", "lfo_rate", "lfo_shape", "vib", "lfo_cutoff", "lfo_pw", "lfo_amp", "vel_sens", "level", "delay_time", "delay_fb",
    "delay_mix", "delay_tone", "delay_pingpong", "reverb_mix", "reverb_decay", "reverb_size", "reverb_damp", "reverb_predelay",
    "shimmer", "shimmer_pitch", "freeze", "dry",
];

pub const PRESETS: &[(&str, &[(&str, PV)])] = &[
    (
        "warm_pad",
        &[
            ("osc1", S("saw")),
            ("osc2", S("saw")),
            ("osc2_fine", N(7.0)),
            ("osc_mix", N(0.5)),
            ("unison", N(4.0)),
            ("detune", N(18.0)),
            ("spread", N(0.8)),
            ("filter", S("lp24")),
            ("cutoff", N(700.0)),
            ("res", N(0.15)),
            ("env_amt", N(1.5)),
            ("a", N(0.8)),
            ("d", N(1.2)),
            ("s", N(0.8)),
            ("r", N(2.5)),
            ("fa", N(1.2)),
            ("fd", N(2.0)),
            ("fs", N(0.5)),
            ("fr", N(2.5)),
            ("lfo_rate", N(0.25)),
            ("lfo_cutoff", N(0.3)),
            ("level", N(0.45)),
            ("delay_time", R(3, 8)),
            ("delay_mix", N(0.15)),
            ("delay_fb", N(0.35)),
            ("reverb_mix", N(0.45)),
            ("reverb_decay", N(6.0)),
            ("reverb_size", N(0.85)),
        ],
    ),
    (
        "brass",
        &[
            ("osc1", S("saw")),
            ("osc2", S("saw")),
            ("osc2_fine", N(-6.0)),
            ("unison", N(2.0)),
            ("detune", N(8.0)),
            ("filter", S("lp24")),
            ("cutoff", N(500.0)),
            ("res", N(0.1)),
            ("env_amt", N(3.0)),
            ("drive", N(0.3)),
            ("a", N(0.03)),
            ("d", N(0.2)),
            ("s", N(0.85)),
            ("r", N(0.25)),
            ("fa", N(0.06)),
            ("fd", N(0.4)),
            ("fs", N(0.4)),
            ("fr", N(0.3)),
            ("vib", N(0.08)),
            ("lfo_rate", N(5.5)),
            ("vel_amt", N(0.4)),
            ("level", N(0.5)),
            ("reverb_mix", N(0.2)),
            ("reverb_decay", N(1.8)),
        ],
    ),
    (
        "pluck",
        &[
            ("osc1", S("saw")),
            ("osc2", S("square")),
            ("osc2_oct", N(1.0)),
            ("osc_mix", N(0.3)),
            ("filter", S("lp24")),
            ("cutoff", N(260.0)),
            ("res", N(0.25)),
            ("env_amt", N(4.5)),
            ("fa", N(0.0)),
            ("fd", N(0.25)),
            ("fs", N(0.0)),
            ("fr", N(0.2)),
            ("a", N(0.001)),
            ("d", N(0.45)),
            ("s", N(0.0)),
            ("r", N(0.3)),
            ("vel_amt", N(0.5)),
            ("vel_sens", N(0.5)),
            ("level", N(0.55)),
            ("delay_time", R(3, 16)),
            ("delay_mix", N(0.3)),
            ("delay_fb", N(0.45)),
            ("delay_pingpong", B(true)),
            ("reverb_mix", N(0.25)),
            ("reverb_decay", N(2.5)),
        ],
    ),
    (
        "lead",
        &[
            ("osc1", S("saw")),
            ("osc2", S("square")),
            ("osc2_fine", N(5.0)),
            ("osc_mix", N(0.4)),
            ("unison", N(3.0)),
            ("detune", N(12.0)),
            ("spread", N(0.5)),
            ("filter", S("lp24")),
            ("cutoff", N(1800.0)),
            ("res", N(0.3)),
            ("env_amt", N(1.5)),
            ("drive", N(0.4)),
            ("a", N(0.005)),
            ("d", N(0.3)),
            ("s", N(0.8)),
            ("r", N(0.25)),
            ("fa", N(0.005)),
            ("fd", N(0.3)),
            ("fs", N(0.5)),
            ("vib", N(0.15)),
            ("lfo_rate", N(5.0)),
            ("level", N(0.45)),
            ("delay_time", R(3, 16)),
            ("delay_mix", N(0.25)),
            ("delay_fb", N(0.35)),
            ("reverb_mix", N(0.2)),
            ("reverb_decay", N(2.5)),
        ],
    ),
    (
        "bass",
        &[
            ("osc1", S("saw")),
            ("osc2", S("square")),
            ("osc2_oct", N(-1.0)),
            ("osc_mix", N(0.35)),
            ("sub", N(0.5)),
            ("filter", S("lp24")),
            ("cutoff", N(160.0)),
            ("res", N(0.35)),
            ("env_amt", N(3.5)),
            ("drive", N(0.5)),
            ("keytrack", N(0.5)),
            ("fa", N(0.001)),
            ("fd", N(0.18)),
            ("fs", N(0.1)),
            ("fr", N(0.1)),
            ("a", N(0.002)),
            ("d", N(0.3)),
            ("s", N(0.7)),
            ("r", N(0.1)),
            ("level", N(0.6)),
        ],
    ),
    (
        "strings",
        &[
            ("osc1", S("saw")),
            ("osc2", S("saw")),
            ("osc2_fine", N(-4.0)),
            ("osc_mix", N(0.5)),
            ("unison", N(6.0)),
            ("detune", N(25.0)),
            ("spread", N(1.0)),
            ("filter", S("lp12")),
            ("cutoff", N(3000.0)),
            ("res", N(0.05)),
            ("env_amt", N(0.5)),
            ("a", N(0.4)),
            ("d", N(0.5)),
            ("s", N(0.9)),
            ("r", N(1.2)),
            ("fa", N(0.5)),
            ("fd", N(1.0)),
            ("fs", N(0.6)),
            ("fr", N(1.2)),
            ("vib", N(0.1)),
            ("lfo_rate", N(5.0)),
            ("level", N(0.4)),
            ("reverb_mix", N(0.4)),
            ("reverb_decay", N(4.0)),
            ("reverb_size", N(0.8)),
        ],
    ),
    (
        "bell",
        &[
            ("osc1", S("sine")),
            ("osc2", S("sine")),
            // 3.5 倍（+21.69 半音）の FM
            ("osc2_oct", N(1.0)),
            ("osc2_semi", N(9.0)),
            ("osc2_fine", N(69.0)),
            ("osc_mix", N(0.0)),
            ("fm", N(2.5)),
            ("filter", S("lp12")),
            ("cutoff", N(8000.0)),
            ("a", N(0.001)),
            ("d", N(2.5)),
            ("s", N(0.0)),
            ("r", N(2.5)),
            ("vel_sens", N(0.6)),
            ("level", N(0.5)),
            ("delay_time", R(3, 8)),
            ("delay_mix", N(0.2)),
            ("delay_fb", N(0.4)),
            ("delay_pingpong", B(true)),
            ("reverb_mix", N(0.45)),
            ("reverb_decay", N(5.0)),
            ("shimmer", N(0.3)),
        ],
    ),
    (
        "sweep",
        &[
            ("osc1", S("saw")),
            ("osc2", S("saw")),
            ("osc2_fine", N(9.0)),
            ("osc_mix", N(0.5)),
            ("unison", N(5.0)),
            ("detune", N(20.0)),
            ("spread", N(0.9)),
            ("filter", S("lp24")),
            ("cutoff", N(350.0)),
            ("res", N(0.55)),
            ("lfo_rate", R(1, 1)),
            ("lfo_shape", S("tri")),
            ("lfo_cutoff", N(2.5)),
            ("a", N(0.5)),
            ("d", N(1.0)),
            ("s", N(0.9)),
            ("r", N(2.0)),
            ("level", N(0.4)),
            ("delay_time", R(1, 4)),
            ("delay_mix", N(0.25)),
            ("delay_fb", N(0.4)),
            ("reverb_mix", N(0.5)),
            ("reverb_decay", N(8.0)),
            ("reverb_size", N(0.9)),
        ],
    ),
    (
        "shimmer_pad",
        &[
            ("osc1", S("saw")),
            ("osc2", S("tri")),
            ("osc2_oct", N(1.0)),
            ("osc_mix", N(0.4)),
            ("unison", N(4.0)),
            ("detune", N(14.0)),
            ("spread", N(1.0)),
            ("filter", S("lp12")),
            ("cutoff", N(1600.0)),
            ("res", N(0.1)),
            ("a", N(2.0)),
            ("d", N(2.0)),
            ("s", N(0.9)),
            ("r", N(6.0)),
            ("lfo_rate", N(0.2)),
            ("lfo_cutoff", N(0.4)),
            ("level", N(0.35)),
            ("delay_time", R(3, 8)),
            ("delay_mix", N(0.2)),
            ("delay_fb", N(0.5)),
            ("delay_pingpong", B(true)),
            ("reverb_mix", N(0.8)),
            ("reverb_decay", N(30.0)),
            ("reverb_size", N(1.0)),
            ("reverb_damp", N(0.35)),
            ("reverb_predelay", N(0.06)),
            ("shimmer", N(0.6)),
        ],
    ),
];

pub fn names() -> Vec<&'static str> {
    PRESETS.iter().map(|(n, _)| *n).collect()
}

/// 書いた引数のあとに、プリセットの値を名前付き引数として足す（前にある方が優先）
pub fn merged_args(args: &[Arg], preset: Option<&str>) -> Result<Vec<Arg>, String> {
    let mut out = args.to_vec();
    if let Some(name) = preset {
        let Some((_, values)) = PRESETS.iter().find(|(n, _)| *n == name) else {
            return Err(format!("unknown synth preset \"{}\" (available: {})", name, names().join(", ")));
        };
        for (k, v) in values.iter() {
            let e = match v {
                N(x) => Expr::Num(*x),
                S(s) => Expr::Str(s.to_string()),
                R(n, d) => Expr::Rate(*n, *d),
                B(b) => Expr::Bool(*b),
            };
            out.push(Arg::Named(k.to_string(), e));
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_use_known_params() {
        for (name, values) in PRESETS {
            for (k, _) in values.iter() {
                assert!(PARAMS.contains(k), "preset {name}: unknown param {k}");
            }
        }
    }
}
