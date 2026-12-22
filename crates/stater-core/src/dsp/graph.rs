use std::collections::HashMap;
use std::sync::Arc;

use crate::lang::ast::*;
use crate::dsp::eg::{Eg, EgKind};
use crate::dsp::filter::{Filter, FilterKind};
use crate::dsp::fx::{Bitcrush, Chorus, Delay, Distortion, Reverb};
use crate::dsp::lfo::{Lfo, LfoKind};
use crate::dsp::osc::{Osc, OscKind};
use crate::dsp::ramp::{Ramp, RampKind};
use crate::dsp::sample::{SampleData, SampleMode, SamplePlayer};
use crate::dsp::util_nodes::{BeatCell, ControlCell, Gain, KnobNode, Pan};
use crate::dsp::{Chain, ChainStep, MathNode, MathOp, Node, NodeCtx, ParamSource, Stereo};
use crate::lang::lexer::TimeUnit;

#[derive(Clone, Debug)]
pub enum EnvVal {
    Num(f64),
    Pitch(Pitch),
    /// ノブの値（`knob_key(id)` の名前で環境に入れる）
    Control(Arc<ControlCell>),
    /// beat のステップ列（`beat_key(id)` の名前で環境に入れる）
    Beat(Arc<BeatCell>),
    /// 本文中のメーター（`meter_key(id)` の名前で環境に入れる）
    Meter(Arc<crate::dsp::meter::MeterTap>),
}

/// メーターのタップを環境に入れるときの名前
pub fn meter_key(id: &str) -> String {
    format!("#meter:{}", id)
}

/// beat のセルを環境に入れるときの名前
pub fn beat_key(id: &str) -> String {
    format!("#beat:{}", id)
}

/// ノブのセルを環境に入れるときの名前（識別子と衝突しない）
pub fn knob_key(id: &str) -> String {
    format!("#knob:{}", id)
}

/// 式がノブを含むか（含むなら定数にたたまず、毎サンプル読む）
fn contains_knob(expr: &Expr) -> bool {
    match expr {
        Expr::Knob(_) => true,
        Expr::BinOp(l, _, r) => contains_knob(l) || contains_knob(r),
        Expr::Neg(e) | Expr::UnaryNot(e) => contains_knob(e),
        _ => false,
    }
}

pub type Env = HashMap<String, EnvVal>;

pub struct BuildCtx<'a> {
    pub sample_rate: f64,
    pub tempo: f64,
    pub bus_index: &'a HashMap<String, usize>,
    pub fns: &'a HashMap<String, FnDecl>,
    pub sample_cache: &'a mut HashMap<String, Arc<SampleData>>,
    /// サンプルの探し方（文書のフォルダと `samples:`。samples.rs）
    pub samples: crate::samples::SampleLocator,
    /// Duration (in samples) of the pattern step that triggered the voice being
    /// built, used as the ADSR sustain/gate length. Irrelevant outside of
    /// triggered-lane voice construction.
    pub gate_samples_hint: u64,
}

impl<'a> BuildCtx<'a> {
    /// Loads (and caches) a wav file. A missing or unreadable file is not a
    /// build error: live performance should keep running even if one sample
    /// path is wrong, so this logs a warning and falls back to silence.
    fn load_sample(&mut self, path: &str) -> Result<Arc<SampleData>, String> {
        // `"bd:3"` やパスをファイルにして読む。見つからなければ無音（警告はエディタに出す。server.rs）
        let full = match self.samples.resolve(path) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("stater: warning: sample '{}': {}", path, e);
                return Ok(Arc::new(SampleData { samples: vec![], sample_rate: 44100.0 }));
            }
        };
        let key = full.to_string_lossy().into_owned();
        if let Some(d) = self.sample_cache.get(&key) {
            return Ok(d.clone());
        }
        let data = match crate::wav::load_wav(&key) {
            Ok(d) => d,
            Err(e) => {
                eprintln!("stater: warning: could not load sample '{}': {}", path, e);
                Arc::new(SampleData { samples: vec![], sample_rate: 44100.0 })
            }
        };
        self.sample_cache.insert(key, data.clone());
        Ok(data)
    }
}

pub fn time_to_seconds(t: TimeLit, tempo: f64) -> f64 {
    let beat_sec = 60.0 / tempo;
    match t.unit {
        TimeUnit::Seconds => t.value,
        TimeUnit::Ms => t.value / 1000.0,
        TimeUnit::Beats => t.value * beat_sec,
        TimeUnit::Bars => t.value * 4.0 * beat_sec,
        TimeUnit::Steps => t.value * beat_sec / 4.0,
    }
}

pub fn rate_literal_beats(n: u32, d: u32) -> f64 {
    4.0 * n as f64 / d.max(1) as f64
}

pub fn rate_literal_to_seconds(n: u32, d: u32, tempo: f64) -> f64 {
    rate_literal_beats(n, d) * 60.0 / tempo
}

pub fn rate_literal_to_hz(n: u32, d: u32, tempo: f64) -> f64 {
    let secs = rate_literal_to_seconds(n, d, tempo);
    if secs <= 0.0 {
        1.0
    } else {
        1.0 / secs
    }
}

fn try_const_pitch(expr: &Expr, env: &Env) -> Option<Pitch> {
    match expr {
        Expr::Pitch(p) => Some(*p),
        Expr::Ident(name) => match env.get(name)? {
            EnvVal::Pitch(p) => Some(*p),
            EnvVal::Num(_) | EnvVal::Control(_) | EnvVal::Beat(_) | EnvVal::Meter(_) => None,
        },
        _ => None,
    }
}

pub fn try_const(expr: &Expr, env: &Env, tempo: f64) -> Option<f64> {
    match expr {
        Expr::Num(n) => Some(*n),
        Expr::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
        Expr::Pitch(p) => Some(p.hz()),
        Expr::Time(t) => Some(time_to_seconds(*t, tempo)),
        Expr::Rate(n, d) => Some(*n as f64 / *d as f64),
        Expr::Str(_) => None,
        Expr::List(_) => None,
        Expr::Ident(name) => match env.get(name)? {
            EnvVal::Num(v) => Some(*v),
            EnvVal::Pitch(p) => Some(p.hz()),
            EnvVal::Control(c) => Some(c.get() as f64),
            EnvVal::Beat(_) | EnvVal::Meter(_) => None,
        },
        // 定数しか受け付けない位置では、その時点のノブの値を使う
        // （トリガーレーンのボイスは発音のたびに作られるので、次の音から新しい値になる）
        Expr::Knob(k) => match env.get(&knob_key(&k.id)) {
            Some(EnvVal::Control(c)) => Some(c.get() as f64),
            _ => Some(k.value),
        },
        Expr::Member(inner, field) => {
            let p = try_const_pitch(inner, env)?;
            match field.as_str() {
                "hz" => Some(p.hz()),
                "midi" => Some(p.midi as f64),
                _ => None,
            }
        }
        Expr::Node(_) | Expr::Notes(_) => None,
        Expr::BinOp(l, op, r) => {
            let lv = try_const(l, env, tempo)?;
            let rv = try_const(r, env, tempo)?;
            Some(match op {
                BinOp::Add => lv + rv,
                BinOp::Sub => lv - rv,
                BinOp::Mul => lv * rv,
                BinOp::Mod => {
                    if rv.abs() < 1e-12 {
                        0.0
                    } else {
                        lv.rem_euclid(rv)
                    }
                }
                BinOp::Div => {
                    if rv.abs() < 1e-12 {
                        0.0
                    } else {
                        lv / rv
                    }
                }
                BinOp::Eq => ((lv - rv).abs() < 1e-9) as i32 as f64,
                BinOp::Neq => ((lv - rv).abs() >= 1e-9) as i32 as f64,
                BinOp::Gt => (lv > rv) as i32 as f64,
                BinOp::Lt => (lv < rv) as i32 as f64,
                BinOp::Ge => (lv >= rv) as i32 as f64,
                BinOp::Le => (lv <= rv) as i32 as f64,
                BinOp::And => ((lv != 0.0) && (rv != 0.0)) as i32 as f64,
                BinOp::Or => ((lv != 0.0) || (rv != 0.0)) as i32 as f64,
            })
        }
        Expr::UnaryNot(e) => try_const(e, env, tempo).map(|v| if v == 0.0 { 1.0 } else { 0.0 }),
        Expr::Neg(e) => try_const(e, env, tempo).map(|v| -v),
    }
}

fn resolve_duration_seconds(expr: &Expr, env: &Env, tempo: f64) -> Result<f64, String> {
    match expr {
        Expr::Rate(n, d) => Ok(rate_literal_to_seconds(*n, *d, tempo)),
        Expr::Time(t) => Ok(time_to_seconds(*t, tempo)),
        other => try_const(other, env, tempo).ok_or_else(|| "expected a constant duration".to_string()),
    }
}

fn resolve_rate_hz(expr: &Expr, env: &Env, tempo: f64) -> Result<f64, String> {
    match expr {
        Expr::Rate(n, d) => Ok(rate_literal_to_hz(*n, *d, tempo)),
        other => try_const(other, env, tempo).ok_or_else(|| "expected a constant rate".to_string()),
    }
}

fn find_named<'e>(args: &'e [Arg], name: &str) -> Option<&'e Expr> {
    args.iter().find_map(|a| match a {
        Arg::Named(n, e) if n == name => Some(e),
        _ => None,
    })
}

fn find_positional(args: &[Arg], idx: usize) -> Option<&Expr> {
    args.iter()
        .filter_map(|a| match a {
            Arg::Positional(e) => Some(e),
            _ => None,
        })
        .nth(idx)
}

fn arg<'e>(args: &'e [Arg], name: &str, pos: usize) -> Option<&'e Expr> {
    find_named(args, name).or_else(|| find_positional(args, pos))
}

fn param_or(args: &[Arg], env: &Env, ctx: &mut BuildCtx, name: &str, pos: usize, default: f32) -> Result<ParamSource, String> {
    match arg(args, name, pos) {
        Some(e) => build_param(e, env, ctx),
        None => Ok(ParamSource::Const(default)),
    }
}

fn const_or(args: &[Arg], env: &Env, tempo: f64, name: &str, pos: usize, default: f64) -> Result<f64, String> {
    match arg(args, name, pos) {
        Some(e) => try_const(e, env, tempo).ok_or_else(|| format!("'{}' must be a constant value", name)),
        None => Ok(default),
    }
}

fn node_display_name(n: &NodeExpr) -> String {
    match &n.namespace {
        Some(ns) => format!("{}.{}", ns, n.name),
        None => n.name.clone(),
    }
}

/// パラメータ位置の `eg.*`：入力を 1 にして、エンベロープの値を出す
struct EnvelopeValue(Box<dyn Node>);
impl Node for EnvelopeValue {
    fn process(&mut self, ctx: &NodeCtx, _input: Stereo) -> Stereo {
        self.0.process(ctx, (1.0, 1.0))
    }
}

pub fn build_param(expr: &Expr, env: &Env, ctx: &mut BuildCtx) -> Result<ParamSource, String> {
    if !contains_knob(expr) {
        if let Some(v) = try_const(expr, env, ctx.tempo) {
            return Ok(ParamSource::Const(v as f32));
        }
    }
    match expr {
        Expr::Knob(k) => match env.get(&knob_key(&k.id)) {
            Some(EnvVal::Control(c)) => Ok(ParamSource::Dyn(Box::new(KnobNode::new(c.clone())))),
            _ => Ok(ParamSource::Const(k.value as f32)),
        },
        Expr::Node(node_expr) => {
            let node = build_builtin_node(node_expr, env, ctx)?;
            // eg.* は入力に倍率を掛けるノードなので、パラメータ位置では 1 を入れて、エンベロープの値（0〜1）そのものを出す
            if node_expr.namespace.as_deref() == Some("eg") {
                return Ok(ParamSource::Dyn(Box::new(EnvelopeValue(node))));
            }
            Ok(ParamSource::Dyn(node))
        }
        Expr::BinOp(l, op, r) => {
            let ls = build_param(l, env, ctx)?;
            let rs = build_param(r, env, ctx)?;
            let mop = match op {
                BinOp::Add => MathOp::Add,
                BinOp::Sub => MathOp::Sub,
                BinOp::Mul => MathOp::Mul,
                BinOp::Div => MathOp::Div,
                _ => return Err("comparison, logical and % operators cannot be used in a signal parameter".into()),
            };
            Ok(ParamSource::Dyn(Box::new(MathNode { lhs: ls, op: mop, rhs: rs })))
        }
        Expr::Neg(inner) => {
            let s = build_param(inner, env, ctx)?;
            Ok(ParamSource::Dyn(Box::new(MathNode { lhs: ParamSource::Const(0.0), op: MathOp::Sub, rhs: s })))
        }
        other => Err(format!("cannot use {:?} as a signal parameter", other)),
    }
}

fn bind_fn_args(fndecl: &FnDecl, call: &NodeExpr, caller_env: &Env, tempo: f64) -> Result<Env, String> {
    let mut inner = caller_env.clone();
    let positional: Vec<&Expr> = call
        .args
        .iter()
        .filter_map(|a| match a {
            Arg::Positional(e) => Some(e),
            _ => None,
        })
        .collect();
    let mut pos_idx = 0usize;
    for pname in &fndecl.params {
        let val_expr = find_named(&call.args, pname).or_else(|| {
            let e = positional.get(pos_idx).copied();
            if e.is_some() {
                pos_idx += 1;
            }
            e
        });
        match val_expr {
            Some(e) => {
                let v = try_const(e, caller_env, tempo)
                    .ok_or_else(|| format!("function '{}' argument '{}' must be a constant expression (line {})", fndecl.name, pname, call.line))?;
                inner.insert(pname.clone(), EnvVal::Num(v));
            }
            None => return Err(format!("missing argument '{}' for function '{}' (line {})", pname, fndecl.name, call.line)),
        }
    }
    Ok(inner)
}

fn build_builtin_node(n: &NodeExpr, env: &Env, ctx: &mut BuildCtx) -> Result<Box<dyn Node>, String> {
    match (n.namespace.as_deref(), n.name.as_str()) {
        (Some("osc"), kind) => {
            let osc_kind = match kind {
                "sine" => OscKind::Sine,
                "saw" => OscKind::Saw,
                "square" => OscKind::Square,
                "triangle" => OscKind::Triangle,
                "noise" => match find_named(&n.args, "kind") {
                    Some(Expr::Str(s)) if s == "pink" => OscKind::NoisePink,
                    _ => OscKind::NoiseWhite,
                },
                other => return Err(format!("unknown osc.{} (line {})", other, n.line)),
            };
            let freq = param_or(&n.args, env, ctx, "freq", 0, 440.0)?;
            let detune = param_or(&n.args, env, ctx, "detune", 1, 0.0)?;
            let pw = param_or(&n.args, env, ctx, "pulse_width", 2, 0.5)?;
            Ok(Box::new(Osc::new(osc_kind, freq, detune, pw)))
        }
        (Some("filter"), kind) => {
            let fk = match kind {
                "lowpass" => FilterKind::Lowpass,
                "highpass" => FilterKind::Highpass,
                "bandpass" => FilterKind::Bandpass,
                "notch" => FilterKind::Notch,
                other => return Err(format!("unknown filter.{} (line {})", other, n.line)),
            };
            let cutoff = param_or(&n.args, env, ctx, "cutoff", 0, 1000.0)?;
            let q = param_or(&n.args, env, ctx, "q", 1, 0.707)?;
            Ok(Box::new(Filter::new(fk, cutoff, q)))
        }
        (Some("eg"), kind) => {
            let tempo = ctx.tempo;
            let gate_samples = ctx.gate_samples_hint;
            let k = match kind {
                "adsr" => {
                    let a = const_or(&n.args, env, tempo, "a", 0, 0.01)?;
                    let d = const_or(&n.args, env, tempo, "d", 1, 0.1)?;
                    let s = const_or(&n.args, env, tempo, "s", 2, 0.7)?;
                    let r = const_or(&n.args, env, tempo, "r", 3, 0.2)?;
                    EgKind::Adsr { attack: a, decay: d, sustain: s, release: r, gate_samples }
                }
                "ar" => {
                    let a = const_or(&n.args, env, tempo, "a", 0, 0.01)?;
                    let r = const_or(&n.args, env, tempo, "r", 1, 0.2)?;
                    EgKind::Ar { attack: a, release: r }
                }
                "perc" => {
                    let d = const_or(&n.args, env, tempo, "decay", 0, 0.2)?;
                    EgKind::Perc { decay: d }
                }
                other => return Err(format!("unknown eg.{} (line {})", other, n.line)),
            };
            Ok(Box::new(Eg::new(k)))
        }
        (Some("synth"), "va") => build_synth_va(n, env, ctx),
        (Some("synth"), "fm") => build_synth_fm(n, env, ctx),
        (Some("synth"), other) => Err(format!("unknown synth.{} (synth.va or synth.fm; line {})", other, n.line)),
        (Some("meter"), "keys") => Err(format!("meter.keys() goes after the pattern: 'pattern: seq(...) |> meter.keys()' (line {})", n.line)),
        (Some("meter"), kind) => {
            if crate::dsp::meter::TapKind::from_name(kind).is_none() {
                return Err(format!("unknown meter.{} (expected level, scope or spectrum; line {})", kind, n.line));
            }
            let tap = match env.get(&meter_key(&n.tag)) {
                Some(EnvVal::Meter(t)) => Some(t.clone()),
                _ => None,
            };
            Ok(Box::new(crate::dsp::meter::MeterNode(tap)))
        }
        (Some("fx"), kind) => match kind {
            "reverb" => {
                let size = param_or(&n.args, env, ctx, "size", 0, 0.5)?;
                let damp = param_or(&n.args, env, ctx, "damp", 1, 0.5)?;
                let mix = param_or(&n.args, env, ctx, "mix", 2, 0.3)?;
                Ok(Box::new(Reverb::new(size, damp, mix)))
            }
            "delay" => {
                let time_sec = match arg(&n.args, "time", 0) {
                    Some(e) => resolve_duration_seconds(e, env, ctx.tempo)?,
                    None => 0.3,
                };
                let feedback = param_or(&n.args, env, ctx, "feedback", 1, 0.4)?;
                let mix = param_or(&n.args, env, ctx, "mix", 2, 0.3)?;
                Ok(Box::new(Delay::new(time_sec, feedback, mix, ctx.sample_rate)))
            }
            "distortion" => {
                let drive = param_or(&n.args, env, ctx, "drive", 0, 0.3)?;
                Ok(Box::new(Distortion { drive }))
            }
            "chorus" => {
                let rate_hz = match arg(&n.args, "rate", 0) {
                    Some(e) => resolve_rate_hz(e, env, ctx.tempo)?,
                    None => 0.5,
                };
                let depth = param_or(&n.args, env, ctx, "depth", 1, 0.5)?;
                let mix = param_or(&n.args, env, ctx, "mix", 2, 0.4)?;
                Ok(Box::new(Chorus::new(rate_hz, depth, mix, ctx.sample_rate)))
            }
            "bitcrush" => {
                let bits = param_or(&n.args, env, ctx, "bits", 0, 8.0)?;
                let downsample = param_or(&n.args, env, ctx, "downsample", 1, 1.0)?;
                Ok(Box::new(Bitcrush::new(bits, downsample)))
            }
            other => Err(format!("unknown fx.{} (line {})", other, n.line)),
        },
        (Some("lfo"), kind) => {
            let lk = match kind {
                "sine" => LfoKind::Sine,
                "tri" => LfoKind::Tri,
                "square" => LfoKind::Square,
                other => return Err(format!("unknown lfo.{} (line {})", other, n.line)),
            };
            let rate_hz = match arg(&n.args, "rate", 0) {
                Some(e) => resolve_rate_hz(e, env, ctx.tempo)?,
                None => 1.0,
            };
            let min = param_or(&n.args, env, ctx, "min", 1, 0.0)?;
            let max = param_or(&n.args, env, ctx, "max", 2, 1.0)?;
            Ok(Box::new(Lfo::new(lk, rate_hz, min, max)))
        }
        (Some("ramp"), kind) => {
            let rk = match kind {
                "up" => RampKind::Up,
                "down" => RampKind::Down,
                "exp_up" => RampKind::ExpUp,
                "exp_down" => RampKind::ExpDown,
                other => return Err(format!("unknown ramp.{} (ramp.up, ramp.down, ramp.exp_up or ramp.exp_down; line {})", other, n.line)),
            };
            if let Some(Arg::Named(name, _)) = n.args.iter().find(|a| matches!(a, Arg::Named(k, _) if !matches!(k.as_str(), "time" | "min" | "max"))) {
                return Err(format!("ramp.{}: unknown parameter '{}' (time, min, max) (line {})", kind, name, n.line));
            }
            if n.args.iter().filter(|a| matches!(a, Arg::Positional(_))).count() > 3 {
                return Err(format!("ramp.{} takes time, min and max (line {})", kind, n.line));
            }
            let Some(time) = arg(&n.args, "time", 0) else {
                return Err(format!("ramp.{} needs a time, e.g. ramp.{}(4bars) (line {})", kind, kind, n.line));
            };
            let seconds = try_const(time, env, ctx.tempo)
                .ok_or_else(|| format!("ramp.{}: 'time' must be a constant value such as 4bars or 2s (line {})", kind, n.line))?;
            let min = param_or(&n.args, env, ctx, "min", 1, 0.0)?;
            let max = param_or(&n.args, env, ctx, "max", 2, 1.0)?;
            Ok(Box::new(Ramp::new(rk, seconds, min, max)))
        }
        (None, "gain") => {
            // 引数は amount だけ。打ち間違いで黙って 1.0 にならないよう、ほかの引数はエラーにする
            let positional = n.args.iter().filter(|a| matches!(a, Arg::Positional(_))).count();
            if positional > 1 {
                return Err(format!("gain takes only 'amount' (line {})", n.line));
            }
            if let Some(Arg::Named(name, _)) = n.args.iter().find(|a| matches!(a, Arg::Named(k, _) if k != "amount")) {
                return Err(format!("gain: unknown parameter '{}' (only 'amount') (line {})", name, n.line));
            }
            let amount = param_or(&n.args, env, ctx, "amount", 0, 1.0)?;
            Ok(Box::new(Gain { amount }))
        }
        (None, "pan") => {
            let position = param_or(&n.args, env, ctx, "position", 0, 0.0)?;
            Ok(Box::new(Pan { position }))
        }
        (None, "sample") => {
            let path = match arg(&n.args, "path", 0) {
                Some(Expr::Str(s)) => s.clone(),
                _ => return Err(format!("sample() requires a string path (line {})", n.line)),
            };
            let mode = match find_named(&n.args, "mode") {
                Some(Expr::Ident(s)) if s == "loop" => SampleMode::Loop,
                _ => SampleMode::Oneshot,
            };
            let sync = matches!(find_named(&n.args, "sync"), Some(Expr::Bool(true)));
            let gain = param_or(&n.args, env, ctx, "gain", usize::MAX, 1.0)?;
            let rate = param_or(&n.args, env, ctx, "rate", usize::MAX, 1.0)?;
            let data = ctx.load_sample(&path)?;
            Ok(Box::new(SamplePlayer::new(data, mode, sync, gain, rate)))
        }
        _ => Err(format!("unknown node '{}' (line {})", node_display_name(n), n.line)),
    }
}

fn build_one_node(n: &NodeExpr, env: &Env, ctx: &mut BuildCtx, out: &mut Vec<ChainStep>) -> Result<(), String> {
    if n.namespace.is_none() {
        if let Some(fndecl) = ctx.fns.get(&n.name).cloned() {
            let inner_env = bind_fn_args(&fndecl, n, env, ctx.tempo)?;
            return build_node_sequence(&fndecl.body.0, &inner_env, ctx, out);
        }
        if n.name == "send" {
            let bus_name = match arg(&n.args, "bus", 0) {
                Some(Expr::Ident(s)) => s.clone(),
                _ => return Err(format!("send() requires a bus name (line {})", n.line)),
            };
            let bus_idx = *ctx
                .bus_index
                .get(&bus_name)
                .ok_or_else(|| format!("unknown bus '{}' (line {})", bus_name, n.line))?;
            let amount = param_or(&n.args, env, ctx, "amount", 1, 1.0)?;
            out.push(ChainStep::Send { bus_idx, amount });
            return Ok(());
        }
    }
    let node = build_builtin_node(n, env, ctx)?;
    out.push(ChainStep::Node(node));
    Ok(())
}

fn build_node_sequence(nodes: &[NodeExpr], env: &Env, ctx: &mut BuildCtx, out: &mut Vec<ChainStep>) -> Result<(), String> {
    for node in nodes {
        build_one_node(node, env, ctx, out)?;
    }
    Ok(())
}

/// Builds a lane/bus pipeline. The final node must be a bare `out`, which is
/// validated but not itself compiled into a chain step.
pub fn build_pipeline(pipeline: &Pipeline, env: &Env, ctx: &mut BuildCtx) -> Result<Chain, String> {
    if pipeline.0.is_empty() {
        return Err("pipeline is empty".into());
    }
    let last = pipeline.0.last().unwrap();
    if last.namespace.is_some() || last.name != "out" {
        return Err(format!("pipeline must end in 'out' (line {})", last.line));
    }
    let mut steps = vec![];
    build_node_sequence(&pipeline.0[..pipeline.0.len() - 1], env, ctx, &mut steps)?;
    Ok(Chain(steps))
}

pub fn make_global_env(lets: &[LetDecl], tempo: f64) -> Env {
    let mut env: Env = HashMap::new();
    for l in lets {
        if let Some(v) = try_const(&l.value, &env, tempo) {
            env.insert(l.name.clone(), EnvVal::Num(v));
        }
    }
    env
}


// ---- synth.va（language.md §8.8） ----

use crate::dsp::synth_fx::{FxParams, FREEZE_DECAY};
use crate::dsp::synth_presets;
use crate::dsp::synth_va::{AdsrTimes, FilterMode, LfoShape, SynthVa, VaConfig, VaParams, Wave};

/// 名前で選ぶ引数（`osc1: "saw"` と `osc1: saw` のどちらでもよい）
fn word_arg(args: &[Arg], env: &Env, name: &str) -> Option<String> {
    match find_named(args, name)? {
        Expr::Str(s) => Some(s.clone()),
        Expr::Ident(id) if !env.contains_key(id) => Some(id.clone()),
        _ => None,
    }
}

/// 引数を確かめ、プリセットの値を足した引数の一覧を返す
fn synth_args(n: &NodeExpr, env: &Env) -> Result<Vec<Arg>, String> {
    for a in &n.args {
        if let Arg::Named(k, _) = a {
            if !synth_presets::PARAMS.contains(&k.as_str()) {
                return Err(format!("synth.va has no parameter '{}' (line {})", k, n.line));
            }
        }
    }
    let preset = match find_named(&n.args, "preset") {
        None => None,
        Some(_) => Some(word_arg(&n.args, env, "preset").ok_or_else(|| format!("preset: expects a name like \"warm_pad\" (line {})", n.line))?),
    };
    synth_presets::merged_args(&n.args, preset.as_deref())
}

fn bool_arg(args: &[Arg], env: &Env, tempo: f64, name: &str) -> bool {
    find_named(args, name).and_then(|e| try_const(e, env, tempo)).is_some_and(|v| v != 0.0)
}

fn named_param(args: &[Arg], env: &Env, ctx: &mut BuildCtx, name: &str, default: f32) -> Result<ParamSource, String> {
    match find_named(args, name) {
        Some(e) => build_param(e, env, ctx).map_err(|e| format!("synth {}: {}", name, e)),
        None => Ok(ParamSource::Const(default)),
    }
}

fn named_const(args: &[Arg], env: &Env, tempo: f64, name: &str, default: f64) -> Result<f64, String> {
    match find_named(args, name) {
        Some(e) => resolve_duration_seconds(e, env, tempo).map_err(|_| format!("synth {}: must be a constant value", name)),
        None => Ok(default),
    }
}

/// ディレイとリバーブの設定（プリセットを足した引数から）
fn synth_fx_params(args: &[Arg], env: &Env, ctx: &mut BuildCtx) -> Result<FxParams, String> {
    let tempo = ctx.tempo;
    let freeze = bool_arg(args, env, tempo, "freeze");
    let reverb_decay = if freeze { ParamSource::Const(FREEZE_DECAY as f32) } else { named_param(args, env, ctx, "reverb_decay", 3.0)? };
    Ok(FxParams {
        delay_seconds: named_const(args, env, tempo, "delay_time", rate_literal_to_seconds(3, 16, tempo))?,
        delay_fb: named_param(args, env, ctx, "delay_fb", 0.4)?,
        delay_mix: named_param(args, env, ctx, "delay_mix", 0.0)?,
        delay_tone_hz: named_const(args, env, tempo, "delay_tone", 4000.0)?,
        delay_pingpong: bool_arg(args, env, tempo, "delay_pingpong"),
        reverb_size: named_const(args, env, tempo, "reverb_size", 0.7)?,
        reverb_decay,
        reverb_damp: named_param(args, env, ctx, "reverb_damp", 0.4)?,
        reverb_predelay: named_const(args, env, tempo, "reverb_predelay", 0.02)?,
        reverb_mix: named_param(args, env, ctx, "reverb_mix", 0.0)?,
        shimmer: named_param(args, env, ctx, "shimmer", 0.0)?,
        shimmer_pitch: named_const(args, env, tempo, "shimmer_pitch", 12.0)?,
        dry: named_param(args, env, ctx, "dry", 1.0)?,
    })
}

/// ディレイかリバーブが掛かる設定か（どちらも 0 の定数なら作らない）
fn fx_in_use(args: &[Arg], env: &Env, tempo: f64) -> bool {
    ["delay_mix", "reverb_mix", "shimmer", "freeze"].iter().any(|k| match find_named(args, k) {
        None => false,
        Some(e) if contains_knob(e) => true,
        Some(e) => try_const(e, env, tempo).is_none_or(|v| v != 0.0),
    })
}

fn build_synth_va(n: &NodeExpr, env: &Env, ctx: &mut BuildCtx) -> Result<Box<dyn Node>, String> {
    let args = synth_args(n, env)?;
    let args = &args[..];
    let tempo = ctx.tempo;
    let hz = match arg(args, "freq", 0) {
        Some(e) => try_const(e, env, tempo).ok_or_else(|| format!("synth.va freq: must be a constant pitch or Hz (line {})", n.line))?,
        None => match env.get("note") {
            Some(EnvVal::Pitch(p)) => p.hz(),
            _ => 220.0,
        },
    };
    let vel = match env.get("vel") {
        Some(EnvVal::Num(v)) => *v,
        _ => 1.0,
    };
    let wave = |name: &str, default: Wave| -> Result<Wave, String> {
        match word_arg(args, env, name) {
            None if find_named(args, name).is_none() => Ok(default),
            Some(w) => Wave::from_name(&w).ok_or_else(|| format!("synth.va {}: unknown wave \"{}\" (saw, square, pulse, tri, sine)", name, w)),
            None => Err(format!("synth.va {}: expects a wave name", name)),
        }
    };
    let osc1 = wave("osc1", Wave::Saw)?;
    let osc2 = wave("osc2", Wave::Saw)?;
    let filter = match word_arg(args, env, "filter") {
        None => FilterMode::Lp24,
        Some(f) => FilterMode::from_name(&f).ok_or_else(|| format!("synth.va filter: unknown \"{}\" (lp24, lp12, hp, bp, notch, off)", f))?,
    };
    let lfo_shape = match word_arg(args, env, "lfo_shape") {
        None => LfoShape::Sine,
        Some(f) => LfoShape::from_name(&f).ok_or_else(|| format!("synth.va lfo_shape: unknown \"{}\" (sine, tri, square, saw, random)", f))?,
    };
    let k = |name: &str, default: f64| -> Result<f64, String> { named_const(args, env, tempo, name, default) };
    let semis = k("osc2_oct", 0.0)? * 12.0 + k("osc2_semi", 0.0)? + k("osc2_fine", 0.0)? / 100.0;
    let lfo_hz = match find_named(args, "lfo_rate") {
        Some(e) => resolve_rate_hz(e, env, tempo)?,
        None => 5.0,
    };
    // 鍵盤を押している長さ：トリガーレーンのボイスはステップ×gate、連続レーンは離さない
    let gate_samples = if ctx.gate_samples_hint == 0 { None } else { Some(ctx.gate_samples_hint) };
    let cfg = VaConfig {
        hz,
        vel,
        osc1,
        osc2,
        osc2_ratio: 2f64.powf(semis / 12.0),
        unison: k("unison", 1.0)?.round().clamp(1.0, 8.0) as usize,
        spread: k("spread", 0.5)? as f32,
        sync: bool_arg(args, env, tempo, "sync"),
        filter,
        keytrack: k("keytrack", 0.0)?,
        vel_amt: k("vel_amt", 0.0)?,
        vel_sens: k("vel_sens", 0.3)?.clamp(0.0, 1.0),
        amp: AdsrTimes { a: k("a", 0.005)?, d: k("d", 0.3)?, s: k("s", 0.8)?, r: k("r", 0.3)? },
        fenv: AdsrTimes { a: k("fa", 0.005)?, d: k("fd", 0.3)?, s: k("fs", 0.0)?, r: k("fr", 0.3)? },
        lfo_hz,
        lfo_shape,
        gate_samples,
    };
    let params = VaParams {
        detune: named_param(args, env, ctx, "detune", 10.0)?,
        osc_mix: named_param(args, env, ctx, "osc_mix", 0.0)?,
        pw: named_param(args, env, ctx, "pw", 0.5)?,
        sub: named_param(args, env, ctx, "sub", 0.0)?,
        noise: named_param(args, env, ctx, "noise", 0.0)?,
        fm: named_param(args, env, ctx, "fm", 0.0)?,
        ring: named_param(args, env, ctx, "ring", 0.0)?,
        cutoff: named_param(args, env, ctx, "cutoff", 2000.0)?,
        res: named_param(args, env, ctx, "res", 0.1)?,
        drive: named_param(args, env, ctx, "drive", 0.0)?,
        env_amt: named_param(args, env, ctx, "env_amt", 2.0)?,
        vib: named_param(args, env, ctx, "vib", 0.0)?,
        lfo_cutoff: named_param(args, env, ctx, "lfo_cutoff", 0.0)?,
        lfo_pw: named_param(args, env, ctx, "lfo_pw", 0.0)?,
        lfo_amp: named_param(args, env, ctx, "lfo_amp", 0.0)?,
        level: named_param(args, env, ctx, "level", 0.6)?,
    };
    // トリガーレーンのボイスでは、ディレイとリバーブはレーンに 1 つ（lane_synth_fx）
    let fx = if gate_samples.is_none() && fx_in_use(args, env, tempo) { Some(synth_fx_params(args, env, ctx)?) } else { None };
    Ok(Box::new(SynthVa::new(cfg, params, fx, ctx.sample_rate)))
}

/// トリガーレーンのボイスにある synth.va のディレイとリバーブの設定。
/// 2 つ目の値は、設定が変わったかを比べるための文字列（同じならリロードのあとも鳴っている残響を引き継ぐ）
pub fn lane_synth_fx(voice: &Pipeline, env: &Env, ctx: &mut BuildCtx) -> Result<Option<(FxParams, String)>, String> {
    fn find(p: &Pipeline, env: &Env, ctx: &mut BuildCtx, depth: usize) -> Result<Option<(NodeExpr, Env)>, String> {
        for n in &p.0 {
            if n.namespace.as_deref() == Some("synth") && (n.name == "va" || n.name == "fm") {
                return Ok(Some((n.clone(), env.clone())));
            }
            if n.namespace.is_none() && depth < 8 {
                if let Some(f) = ctx.fns.get(&n.name).cloned() {
                    let inner = bind_fn_args(&f, n, env, ctx.tempo)?;
                    if let Some(found) = find(&f.body, &inner, ctx, depth + 1)? {
                        return Ok(Some(found));
                    }
                }
            }
        }
        Ok(None)
    }
    let Some((n, env)) = find(voice, env, ctx, 0)? else { return Ok(None) };
    let args = if n.name == "fm" { fm_args(&n, &env)? } else { synth_args(&n, &env)? };
    if !fx_in_use(&args, &env, ctx.tempo) {
        return Ok(None);
    }
    let fp = format!("{:?}", args.iter().filter(|a| matches!(a, Arg::Named(k, _) if k.starts_with("delay_") || k.starts_with("reverb_") || k.starts_with("shimmer") || k == "freeze" || k == "dry")).collect::<Vec<_>>());
    Ok(Some((synth_fx_params(&args, &env, ctx)?, fp)))
}


// ---- synth.fm（language.md §8.9） ----

use crate::dsp::synth_fm::{FmConfig, FmParams, OpConfig, OpWave, SynthFm, ALGORITHM_COUNT, OPS};

/// synth.fm の引数を確かめ、プリセットの値を足した引数の一覧を返す
fn fm_args(n: &NodeExpr, env: &Env) -> Result<Vec<Arg>, String> {
    for a in &n.args {
        if let Arg::Named(k, _) = a {
            if !synth_presets::is_fm_param(k) {
                return Err(format!("synth.fm has no parameter '{}' (line {})", k, n.line));
            }
        }
    }
    let preset = match find_named(&n.args, "preset") {
        None => None,
        Some(_) => Some(word_arg(&n.args, env, "preset").ok_or_else(|| format!("preset: expects a name like \"e_piano\" (line {})", n.line))?),
    };
    synth_presets::merged_fm_args(&n.args, preset.as_deref())
}

fn build_synth_fm(n: &NodeExpr, env: &Env, ctx: &mut BuildCtx) -> Result<Box<dyn Node>, String> {
    let user = &n.args[..];
    let args = fm_args(n, env)?;
    let args = &args[..];
    let tempo = ctx.tempo;
    let hz = match arg(args, "freq", 0) {
        Some(e) => try_const(e, env, tempo).ok_or_else(|| format!("synth.fm freq: must be a constant pitch or Hz (line {})", n.line))?,
        None => match env.get("note") {
            Some(EnvVal::Pitch(p)) => p.hz(),
            _ => 220.0,
        },
    };
    let vel = match env.get("vel") {
        Some(EnvVal::Num(v)) => *v,
        _ => 1.0,
    };
    let k = |name: &str, default: f64| -> Result<f64, String> { named_const(args, env, tempo, name, default) };
    let algo = k("algo", 1.0)?;
    if algo.fract() != 0.0 || !(1.0..=ALGORITHM_COUNT as f64).contains(&algo) {
        return Err(format!("synth.fm algo: must be 1 to {} (line {})", ALGORITHM_COUNT, n.line));
    }
    let filter = match word_arg(args, env, "filter") {
        None => FilterMode::Off,
        Some(f) => FilterMode::from_name(&f).ok_or_else(|| format!("synth.fm filter: unknown \"{}\" (lp24, lp12, hp, bp, notch, off)", f))?,
    };
    let lfo_shape = match word_arg(args, env, "lfo_shape") {
        None => LfoShape::Sine,
        Some(f) => LfoShape::from_name(&f).ok_or_else(|| format!("synth.fm lfo_shape: unknown \"{}\" (sine, tri, square, saw, random)", f))?,
    };
    let lfo_hz = match find_named(args, "lfo_rate") {
        Some(e) => resolve_rate_hz(e, env, tempo)?,
        None => 5.0,
    };
    // エンベロープの時間：書いた opN_x > a・d・s・r（全オペレーター） > プリセットの opN_x > 既定
    let env_time = |op: usize, p: &str, default: f64| -> Result<f64, String> {
        let key = format!("op{}_{}", op + 1, p);
        if find_named(user, &key).is_some() {
            return k(&key, default);
        }
        if find_named(args, p).is_some() {
            return k(p, default);
        }
        k(&key, default)
    };
    let mut ops = [OpConfig { ratio: 1.0, fine: 0.0, fixed: None, wave: OpWave::Sine, env: AdsrTimes { a: 0.005, d: 0.5, s: 1.0, r: 0.3 }, vel: 0.0 }; OPS];
    for (i, op) in ops.iter_mut().enumerate() {
        let key = |p: &str| format!("op{}_{}", i + 1, p);
        let wave = match word_arg(args, env, &key("wave")) {
            None if find_named(args, &key("wave")).is_none() => OpWave::Sine,
            Some(w) => OpWave::from_name(&w).ok_or_else(|| format!("synth.fm {}: unknown wave \"{}\" (sine, saw, square)", key("wave"), w))?,
            None => return Err(format!("synth.fm {}: expects a wave name (sine, saw, square)", key("wave"))),
        };
        let fixed = match find_named(args, &key("fixed")) {
            Some(_) => Some(k(&key("fixed"), 0.0)?.max(0.0)),
            None => None,
        };
        *op = OpConfig {
            ratio: k(&key("ratio"), 1.0)?.max(0.0),
            fine: k(&key("fine"), 0.0)?,
            fixed,
            wave,
            env: AdsrTimes { a: env_time(i, "a", 0.005)?, d: env_time(i, "d", 0.5)?, s: env_time(i, "s", 1.0)?, r: env_time(i, "r", 0.3)? },
            vel: k(&key("vel"), 0.0)?,
        };
    }
    let gate_samples = if ctx.gate_samples_hint == 0 { None } else { Some(ctx.gate_samples_hint) };
    let cfg = FmConfig {
        hz,
        vel,
        algo: algo as usize,
        ops,
        keyscale: k("keyscale", 0.0)?,
        pitch_amt: k("pitch_amt", 0.0)?,
        pitch_decay: k("pitch_decay", 0.05)?,
        unison: k("unison", 1.0)?.round().clamp(1.0, 8.0) as usize,
        spread: k("spread", 0.5)? as f32,
        filter,
        vel_sens: k("vel_sens", 0.3)?.clamp(0.0, 1.0),
        lfo_hz,
        lfo_shape,
        gate_samples,
    };
    let op_level = [
        named_param(args, env, ctx, "op1_level", 1.0)?,
        named_param(args, env, ctx, "op2_level", 0.0)?,
        named_param(args, env, ctx, "op3_level", 0.0)?,
        named_param(args, env, ctx, "op4_level", 0.0)?,
    ];
    let params = FmParams {
        op_level,
        feedback: named_param(args, env, ctx, "feedback", 0.0)?,
        index: named_param(args, env, ctx, "index", 1.0)?,
        detune: named_param(args, env, ctx, "detune", 10.0)?,
        cutoff: named_param(args, env, ctx, "cutoff", 2000.0)?,
        res: named_param(args, env, ctx, "res", 0.1)?,
        vib: named_param(args, env, ctx, "vib", 0.0)?,
        lfo_amp: named_param(args, env, ctx, "lfo_amp", 0.0)?,
        lfo_index: named_param(args, env, ctx, "lfo_index", 0.0)?,
        level: named_param(args, env, ctx, "level", 0.6)?,
    };
    // トリガーレーンのボイスでは、ディレイとリバーブはレーンに 1 つ（lane_synth_fx）
    let fx = if gate_samples.is_none() && fx_in_use(args, env, tempo) { Some(synth_fx_params(args, env, ctx)?) } else { None };
    Ok(Box::new(SynthFm::new(cfg, params, fx, ctx.sample_rate)))
}
