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

// ---- synth.fm（language.md §8.9） ----

/// synth.fm が受け付ける引数（op1_〜op4_ の付くものは FM_OP_PARAMS）
pub const FM_PARAMS: &[&str] = &[
    "freq", "preset", "algo", "feedback", "index", "keyscale", "pitch_amt", "pitch_decay", "unison", "detune", "spread", "filter",
    "cutoff", "res", "a", "d", "s", "r", "vel_sens", "level", "lfo_rate", "lfo_shape", "vib", "lfo_amp", "lfo_index", "delay_time",
    "delay_fb", "delay_mix", "delay_tone", "delay_pingpong", "reverb_mix", "reverb_decay", "reverb_size", "reverb_damp",
    "reverb_predelay", "shimmer", "shimmer_pitch", "freeze", "dry",
];

/// オペレーターごとの引数（`op1_ratio` など）
pub const FM_OP_PARAMS: &[&str] = &["ratio", "fine", "fixed", "level", "wave", "a", "d", "s", "r", "vel"];

pub fn is_fm_param(k: &str) -> bool {
    if FM_PARAMS.contains(&k) {
        return true;
    }
    match k.strip_prefix("op").and_then(|rest| rest.split_once('_')) {
        Some((n, p)) => matches!(n, "1" | "2" | "3" | "4") && FM_OP_PARAMS.contains(&p),
        None => false,
    }
}

pub const FM_PRESETS: &[(&str, &[(&str, PV)])] = &[
    (
        // DX 系のエレピ：ボディ（op2→op1、1:1）とティン（op4→op3、14:1）の 2 系統。強く弾くと金属的なアタック
        "e_piano",
        &[
            ("algo", N(5.0)),
            ("op1_a", N(0.002)), ("op1_d", N(2.0)), ("op1_s", N(0.0)), ("op1_r", N(0.5)),
            ("op2_level", N(0.3)), ("op2_d", N(0.8)), ("op2_s", N(0.1)), ("op2_r", N(0.5)), ("op2_vel", N(0.8)),
            ("op3_level", N(0.35)), ("op3_d", N(0.6)), ("op3_s", N(0.0)), ("op3_r", N(0.3)),
            ("op4_ratio", N(14.0)), ("op4_level", N(0.18)), ("op4_d", N(0.15)), ("op4_s", N(0.0)), ("op4_vel", N(1.0)),
            ("keyscale", N(0.4)),
            ("vel_sens", N(0.6)),
            ("lfo_rate", N(4.5)),
            ("lfo_amp", N(0.08)),
            ("level", N(0.55)),
            ("reverb_mix", N(0.2)),
            ("reverb_decay", N(2.5)),
        ],
    ),
    (
        // チューブラーベル：整数でない比と長い減衰
        "bell",
        &[
            ("algo", N(5.0)),
            ("op1_a", N(0.001)), ("op1_d", N(5.0)), ("op1_s", N(0.0)), ("op1_r", N(4.0)),
            ("op2_ratio", N(3.5)), ("op2_level", N(0.45)), ("op2_d", N(3.0)), ("op2_s", N(0.0)), ("op2_r", N(3.0)), ("op2_vel", N(0.6)),
            ("op3_ratio", N(2.0)), ("op3_level", N(0.35)), ("op3_d", N(3.5)), ("op3_s", N(0.0)), ("op3_r", N(3.0)),
            ("op4_ratio", N(5.19)), ("op4_level", N(0.3)), ("op4_d", N(1.5)), ("op4_s", N(0.0)), ("op4_r", N(2.0)),
            ("keyscale", N(0.3)),
            ("level", N(0.32)),
            ("reverb_mix", N(0.45)),
            ("reverb_decay", N(7.0)),
            ("reverb_size", N(0.9)),
            ("shimmer", N(0.2)),
        ],
    ),
    (
        // アタックの立った FM ベース
        "fm_bass",
        &[
            ("algo", N(1.0)),
            ("op1_a", N(0.002)), ("op1_d", N(0.6)), ("op1_s", N(0.6)), ("op1_r", N(0.08)),
            ("op2_level", N(0.55)), ("op2_d", N(0.18)), ("op2_s", N(0.15)), ("op2_r", N(0.08)), ("op2_vel", N(0.5)),
            ("op3_ratio", N(2.0)), ("op3_level", N(0.15)), ("op3_d", N(0.1)), ("op3_s", N(0.0)),
            ("feedback", N(0.0)),
            ("level", N(0.48)),
        ],
    ),
    (
        // モジュレーターのエンベロープがゆっくり開くブラス
        "brass",
        &[
            ("algo", N(2.0)),
            ("op1_a", N(0.04)), ("op1_d", N(0.3)), ("op1_s", N(0.85)), ("op1_r", N(0.25)),
            ("op2_level", N(0.4)), ("op2_a", N(0.1)), ("op2_d", N(0.4)), ("op2_s", N(0.6)), ("op2_r", N(0.25)), ("op2_vel", N(0.5)),
            ("op3_level", N(0.2)), ("op3_a", N(0.15)), ("op3_s", N(0.5)), ("op3_r", N(0.25)),
            ("op4_level", N(0.15)), ("op4_a", N(0.1)), ("op4_s", N(0.6)), ("op4_r", N(0.25)),
            ("feedback", N(0.35)),
            ("unison", N(2.0)),
            ("detune", N(8.0)),
            ("vib", N(0.08)),
            ("lfo_rate", N(5.0)),
            ("level", N(0.22)),
            ("reverb_mix", N(0.15)),
        ],
    ),
    (
        // algo 8 のドローバーオルガン（0.5 / 1 / 2 / 3）
        "organ",
        &[
            ("algo", N(8.0)),
            ("op1_ratio", N(0.5)), ("op1_level", N(0.5)),
            ("op2_ratio", N(1.0)), ("op2_level", N(0.5)),
            ("op3_ratio", N(2.0)), ("op3_level", N(0.35)),
            ("op4_ratio", N(3.0)), ("op4_level", N(0.25)),
            ("a", N(0.005)), ("d", N(0.1)), ("s", N(1.0)), ("r", N(0.08)),
            ("vib", N(0.05)),
            ("lfo_rate", N(6.0)),
            ("lfo_amp", N(0.1)),
            ("level", N(0.28)),
            ("reverb_mix", N(0.2)),
        ],
    ),
    (
        // 短い打撃音の木琴系
        "marimba",
        &[
            ("algo", N(5.0)),
            ("op1_a", N(0.001)), ("op1_d", N(0.5)), ("op1_s", N(0.0)), ("op1_r", N(0.3)),
            ("op2_ratio", N(4.0)), ("op2_level", N(0.3)), ("op2_d", N(0.06)), ("op2_s", N(0.0)), ("op2_vel", N(0.7)),
            ("op3_ratio", N(4.0)), ("op3_level", N(0.15)), ("op3_d", N(0.12)), ("op3_s", N(0.0)), ("op3_r", N(0.1)),
            ("op4_ratio", N(10.0)), ("op4_level", N(0.15)), ("op4_d", N(0.03)), ("op4_s", N(0.0)),
            ("keyscale", N(0.5)),
            ("vel_sens", N(0.5)),
            ("level", N(0.75)),
            ("reverb_mix", N(0.15)),
        ],
    ),
    (
        // algo 4 とフィードバックの金属的なパーカッション
        "metal",
        &[
            ("algo", N(4.0)),
            ("op2_ratio", N(1.41)), ("op2_level", N(0.6)),
            ("op3_ratio", N(2.73)), ("op3_level", N(0.5)),
            ("op4_ratio", N(3.9)), ("op4_level", N(0.4)),
            ("feedback", N(0.3)),
            ("a", N(0.001)), ("d", N(1.5)), ("s", N(0.0)), ("r", N(1.0)),
            ("level", N(0.55)),
            ("reverb_mix", N(0.3)),
            ("reverb_decay", N(3.0)),
        ],
    ),
    (
        // 固定周波数とピッチエンベロープの FM キック
        "kick",
        &[
            ("algo", N(1.0)),
            ("op1_fixed", N(50.0)), ("op1_a", N(0.001)), ("op1_d", N(0.35)), ("op1_s", N(0.0)), ("op1_r", N(0.05)),
            ("op2_fixed", N(50.0)), ("op2_level", N(0.3)), ("op2_a", N(0.001)), ("op2_d", N(0.04)), ("op2_s", N(0.0)),
            ("pitch_amt", N(24.0)),
            ("pitch_decay", N(0.04)),
            ("vel_sens", N(0.5)),
            ("level", N(1.0)),
        ],
    ),
    (
        // 2 系統をデチューンしたガラス質のパッド。シマー付き
        "glass_pad",
        &[
            ("algo", N(5.0)),
            ("op1_a", N(1.2)), ("op1_d", N(2.0)), ("op1_s", N(0.8)), ("op1_r", N(3.0)),
            ("op2_ratio", N(3.0)), ("op2_level", N(0.2)), ("op2_a", N(1.5)), ("op2_d", N(2.0)), ("op2_s", N(0.6)), ("op2_r", N(3.0)),
            ("op3_fine", N(7.0)), ("op3_level", N(0.7)), ("op3_a", N(1.2)), ("op3_d", N(2.0)), ("op3_s", N(0.8)), ("op3_r", N(3.0)),
            ("op4_ratio", N(5.0)), ("op4_level", N(0.12)), ("op4_a", N(2.0)), ("op4_s", N(0.5)), ("op4_r", N(3.0)),
            ("unison", N(3.0)),
            ("detune", N(14.0)),
            ("spread", N(0.9)),
            ("level", N(0.22)),
            ("delay_time", R(3, 8)),
            ("delay_mix", N(0.15)),
            ("reverb_mix", N(0.5)),
            ("reverb_decay", N(8.0)),
            ("reverb_size", N(0.9)),
            ("shimmer", N(0.3)),
        ],
    ),
    (
        // lfo_index で唸るベース・リード
        "growl",
        &[
            ("algo", N(1.0)),
            ("op1_a", N(0.005)), ("op1_s", N(0.9)), ("op1_r", N(0.15)),
            ("op2_level", N(0.5)), ("op2_s", N(1.0)),
            ("op3_ratio", N(0.5)), ("op3_level", N(0.3)), ("op3_s", N(1.0)),
            ("feedback", N(0.2)),
            ("lfo_rate", R(1, 8)),
            ("lfo_index", N(0.6)),
            ("unison", N(2.0)),
            ("detune", N(12.0)),
            ("filter", S("lp24")),
            ("cutoff", N(1800.0)),
            ("res", N(0.2)),
            ("level", N(0.34)),
        ],
    ),
    // ---- ユニゾンとデチューンで厚くした、アナログ的な音 ----
    (
        // のこぎり波のキャリア 2 つを 6 重のユニゾンで広げたパッド。軽い FM でうっすら倍音を足す
        "thick_pad",
        &[
            ("algo", N(5.0)),
            ("op1_wave", S("saw")), ("op1_a", N(0.9)), ("op1_d", N(2.0)), ("op1_s", N(0.85)), ("op1_r", N(2.5)),
            ("op2_level", N(0.12)), ("op2_a", N(1.5)), ("op2_d", N(3.0)), ("op2_s", N(0.6)), ("op2_r", N(2.5)),
            ("op3_wave", S("saw")), ("op3_fine", N(6.0)), ("op3_level", N(0.8)), ("op3_a", N(0.9)), ("op3_d", N(2.0)), ("op3_s", N(0.85)), ("op3_r", N(2.5)),
            ("op4_ratio", N(2.0)), ("op4_level", N(0.08)), ("op4_a", N(1.0)), ("op4_s", N(0.7)), ("op4_r", N(2.5)),
            ("unison", N(6.0)),
            ("detune", N(28.0)),
            ("spread", N(1.0)),
            ("filter", S("lp24")),
            ("cutoff", N(1400.0)),
            ("res", N(0.1)),
            ("lfo_rate", N(0.2)),
            ("lfo_index", N(0.4)),
            ("level", N(0.3)),
            ("delay_time", R(3, 8)),
            ("delay_mix", N(0.15)),
            ("reverb_mix", N(0.45)),
            ("reverb_decay", N(6.0)),
            ("reverb_size", N(0.85)),
        ],
    ),
    (
        // のこぎり波とオクターブ下の矩形波のキャリアに、短い FM のアタック。3 重のユニゾン
        "fat_bass",
        &[
            ("algo", N(5.0)),
            ("op1_wave", S("saw")), ("op1_a", N(0.003)), ("op1_d", N(0.4)), ("op1_s", N(0.75)), ("op1_r", N(0.12)),
            ("op2_level", N(0.3)), ("op2_a", N(0.002)), ("op2_d", N(0.25)), ("op2_s", N(0.2)), ("op2_r", N(0.12)), ("op2_vel", N(0.5)),
            ("op3_wave", S("square")), ("op3_ratio", N(0.5)), ("op3_level", N(0.55)), ("op3_a", N(0.003)), ("op3_d", N(0.4)), ("op3_s", N(0.8)), ("op3_r", N(0.12)),
            ("unison", N(3.0)),
            ("detune", N(14.0)),
            ("spread", N(0.3)),
            ("filter", S("lp24")),
            ("cutoff", N(700.0)),
            ("res", N(0.25)),
            ("level", N(0.45)),
        ],
    ),
    (
        // 5 重のユニゾンで広げたのこぎり波のリード。ビブラートとピンポンディレイ
        "wide_lead",
        &[
            ("algo", N(3.0)),
            ("op1_wave", S("saw")), ("op1_a", N(0.01)), ("op1_d", N(0.3)), ("op1_s", N(0.85)), ("op1_r", N(0.3)),
            ("op2_ratio", N(2.0)), ("op2_level", N(0.18)), ("op2_d", N(0.4)), ("op2_s", N(0.5)), ("op2_r", N(0.3)), ("op2_vel", N(0.6)),
            ("op3_level", N(0.15)), ("op3_s", N(0.8)), ("op3_r", N(0.3)),
            ("op4_ratio", N(3.0)), ("op4_level", N(0.2)), ("op4_s", N(0.8)), ("op4_r", N(0.3)),
            ("feedback", N(0.2)),
            ("unison", N(5.0)),
            ("detune", N(22.0)),
            ("spread", N(0.8)),
            ("filter", S("lp12")),
            ("cutoff", N(3500.0)),
            ("vib", N(0.15)),
            ("lfo_rate", N(5.5)),
            ("level", N(0.35)),
            ("delay_time", R(3, 16)),
            ("delay_mix", N(0.25)),
            ("delay_fb", N(0.35)),
            ("delay_pingpong", B(true)),
            ("reverb_mix", N(0.2)),
        ],
    ),
    (
        // のこぎり波を 6 重に重ねたストリングス。弱い FM で弓の擦れを足す
        "fm_strings",
        &[
            ("algo", N(2.0)),
            ("op1_wave", S("saw")), ("op1_a", N(0.4)), ("op1_d", N(1.0)), ("op1_s", N(0.9)), ("op1_r", N(0.8)),
            ("op2_level", N(0.15)), ("op2_a", N(0.5)), ("op2_s", N(0.7)), ("op2_r", N(0.8)),
            ("op3_ratio", N(2.0)), ("op3_level", N(0.08)), ("op3_a", N(0.5)), ("op3_s", N(0.7)), ("op3_r", N(0.8)),
            ("op4_ratio", N(3.0)), ("op4_level", N(0.06)), ("op4_a", N(0.5)), ("op4_s", N(0.7)), ("op4_r", N(0.8)),
            ("unison", N(6.0)),
            ("detune", N(20.0)),
            ("spread", N(1.0)),
            ("filter", S("lp12")),
            ("cutoff", N(2500.0)),
            ("vib", N(0.08)),
            ("lfo_rate", N(5.0)),
            ("level", N(0.3)),
            ("reverb_mix", N(0.35)),
            ("reverb_decay", N(4.0)),
            ("reverb_size", N(0.85)),
        ],
    ),
];

pub fn names() -> Vec<&'static str> {
    PRESETS.iter().map(|(n, _)| *n).collect()
}

/// 書いた引数のあとに、プリセットの値を名前付き引数として足す（前にある方が優先）
pub fn merged_args(args: &[Arg], preset: Option<&str>) -> Result<Vec<Arg>, String> {
    merge(PRESETS, args, preset)
}

/// synth.fm のプリセット
pub fn fm_names() -> Vec<&'static str> {
    FM_PRESETS.iter().map(|(n, _)| *n).collect()
}

pub fn merged_fm_args(args: &[Arg], preset: Option<&str>) -> Result<Vec<Arg>, String> {
    merge(FM_PRESETS, args, preset)
}

fn merge(table: &[(&str, &[(&str, PV)])], args: &[Arg], preset: Option<&str>) -> Result<Vec<Arg>, String> {
    let mut out = args.to_vec();
    if let Some(name) = preset {
        let Some((_, values)) = table.iter().find(|(n, _)| *n == name) else {
            let names: Vec<&str> = table.iter().map(|(n, _)| *n).collect();
            return Err(format!("unknown synth preset \"{}\" (available: {})", name, names.join(", ")));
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

    #[test]
    fn fm_presets_use_known_params() {
        for (name, values) in FM_PRESETS {
            for (k, _) in values.iter() {
                assert!(is_fm_param(k), "fm preset {name}: unknown param {k}");
            }
        }
    }
}
