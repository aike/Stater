use crate::samples::SampleLocator;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use rand::rngs::SmallRng;

use crate::lang::lists::SeedRng;
use rand::{Rng, SeedableRng};

use crate::lang::ast::*;
use crate::dsp::graph::{self, Env, EnvVal};
use crate::dsp::sample::SampleData;
use crate::dsp::synth_fx::SynthFx;
use crate::dsp::util_nodes::{BeatCell, ControlCell, ControlValue};
use crate::dsp::{Chain, NodeCtx, Stereo};
use crate::pattern::CompiledPattern;
use crate::transport::Transport;

/// A snapshot of playback position, safe to read from another thread (e.g.
/// for a terminal status display) without touching the engine itself.
#[derive(Clone, Debug)]
pub struct Status {
    pub state_name: String,
    pub loop_count: u64,
    pub bar: u32,
    pub loop_bars: u32,
    pub beat: u32,
}

pub struct TriggeredLaneState {
    pub pattern: CompiledPattern,
    pub step_samples: f64,
    pub next_step_at: f64,
    pub step_index: usize,
    pub voice_pipeline: Pipeline,
    /// 鳴っているボイス（古い順）
    pub voices: Vec<Voice>,
    /// poly・mono・glide・gate
    pub opts: VoiceOpts,
    /// synth.va のディレイとリバーブ（レーンに 1 つ。ボイスの合計に掛ける）
    pub fx: Option<Box<SynthFx>>,
    /// fx の設定を比べるための文字列（リロードで同じなら fx を引き継ぐ）
    pub fx_fp: String,
    /// 設定が変わる前の fx。残響が消えるまで鳴らしておく
    pub old_fx: Vec<Box<SynthFx>>,
    /// mono のレーンで、最後に鳴らした音の高さ（グライドの始まり）
    pub last_hz: Option<f64>,
    /// `pattern: ... |> meter.keys()` の書き込み先
    pub keys: Option<Box<KeysView>>,
    /// このレーンが鳴らしたサンプル数（ボイスの鍵盤を押している長さを測る）
    pub clock: u64,
    /// beat のレーンで、ボイスが `vel` を使っていなければ、ステップの強さ（`x` 0.7 / `X` 1.0）を自動で掛ける
    pub auto_vel: bool,
    /// パターンの乱数（choice・prob）。loop の頭ごとに seed から作り直すので、同じ seed なら毎回同じ並び
    pub rng: SeedRng,
    /// 乱数の種の元：レーンの名前と `seed:` の式
    pub seed_name: String,
    pub seed_expr: Option<Box<Expr>>,
    /// 乱数を使うリスト（pick など）を含むパターン。loop の頭ごとに計算し直す
    pub dynamic: Option<Box<PatternExpr>>,
}

impl TriggeredLaneState {
    /// loop の頭：乱数を作り直し、乱数を使うリストを計算し直す
    pub fn on_loop_start(&mut self, loop_count: u64, globals: &Env) {
        let v = match &self.seed_expr {
            Some(e) => {
                let mut env = globals.clone();
                env.insert("loop_count".to_string(), EnvVal::Num(loop_count as f64));
                graph::try_const(e, &env, 120.0).unwrap_or(0.0)
            }
            None => 0.0,
        };
        let base = crate::lang::lists::lane_seed(&self.seed_name, v);
        self.rng = SeedRng::new(base);
        if let Some(p) = &self.dynamic {
            self.pattern = CompiledPattern::compile_seeded(p, globals, &mut SeedRng::new(base ^ 0x5bd1_e995));
        }
    }
}

/// パイプライン（と、そこから呼ぶ fn の本体）が `vel` を参照しているか
pub struct Voice {
    pub chain: Chain,
    /// 出力に掛ける強さ（beat の x / X）
    pub gain: f32,
    /// ボイスを止めるときのフェード（1.0 から 0 へ。止めていなければ None）
    pub fade: Option<f32>,
    /// 鍵盤の表示用：音の高さ、強さ、鍵盤を離す時刻（レーンの clock）、出力の大きさ、離したときの大きさ
    pub midi: Option<i32>,
    pub vel: f32,
    pub held_until: u64,
    pub env: f32,
    pub rel_ref: f32,
}

impl Voice {
    fn new(chain: Chain, gain: f32) -> Self {
        Voice { chain, gain, fade: None, midi: None, vel: 1.0, held_until: 0, env: 0.0, rel_ref: 0.0 }
    }
}

/// `meter.keys()` へ書き込む（前に送ってからの最大を貯め、ときどきまとめてタップへ渡す）
pub struct KeysView {
    tap: Arc<crate::dsp::meter::MeterTap>,
    acc: Vec<(i32, f32)>,
    since_flush: u32,
}

impl KeysView {
    fn note(&mut self, midi: i32, v: f32) {
        match self.acc.iter_mut().find(|(m, _)| *m == midi) {
            Some(e) => e.1 = e.1.max(v),
            None => self.acc.push((midi, v)),
        }
    }
    fn tick(&mut self) {
        self.since_flush += 1;
        if self.since_flush >= 128 {
            self.since_flush = 0;
            if !self.acc.is_empty() {
                self.tap.add_keys(&self.acc);
                self.acc.clear();
            }
        }
    }
}

/// 鍵盤の範囲：`range:` があればそれ、なければパターンの音を含むオクターブ（1〜4 オクターブ）
fn keys_range(pattern: &PatternExpr, node: &NodeExpr) -> (i32, i32, Vec<i32>) {
    fn notes(p: &PatternExpr, out: &mut Vec<i32>) {
        match p {
            PatternExpr::Seq(t) | PatternExpr::Choice(t) => {
                for t in t {
                    match t {
                        PatternToken::Pitch(p) => out.push(p.midi),
                        PatternToken::Chord(c) => out.extend(c.pitches().map(|p| p.midi)),
                        _ => {}
                    }
                }
            }
            PatternExpr::Prob(_, inner) => notes(inner, out),
            PatternExpr::Dynamic { items, .. } => out.extend(crate::lang::lists::possible_notes(items)),
            _ => {}
        }
    }
    let mut ns = Vec::new();
    notes(pattern, &mut ns);
    let range = node.args.iter().find_map(|a| match a {
        Arg::Named(k, Expr::List(v)) if k == "range" => match v.as_slice() {
            [Expr::Pitch(a), Expr::Pitch(b)] => Some((a.midi, b.midi)),
            _ => None,
        },
        _ => None,
    });
    let (lo, hi) = match range {
        Some(r) => r,
        None => match (ns.iter().min(), ns.iter().max()) {
            (Some(&mn), Some(&mx)) => {
                let lo = mn - mn.rem_euclid(12);
                let hi = (mx + 11 - mx.rem_euclid(12)).max(lo + 11).min(lo + 47);
                (lo, hi)
            }
            _ => (0, -1),
        },
    };
    (lo, hi, ns)
}

/// 同時発音数を超えたボイスや、mono で置き換えるボイスを止めるフェード
const STEAL_FADE_SECONDS: f64 = 0.006;

impl TriggeredLaneState {
    fn tail_active(&self) -> bool {
        self.fx.as_ref().is_some_and(|f| f.tail_active()) || !self.old_fx.is_empty()
    }

    /// 残響が消えるまでのおよその秒数
    fn tail_seconds(&self) -> f64 {
        self.fx.iter().chain(self.old_fx.iter()).map(|f| f.tail_seconds()).fold(0.0, f64::max)
    }
}

fn uses_vel(p: &Pipeline, fns: &HashMap<String, FnDecl>, depth: usize) -> bool {
    fn expr(e: &Expr, fns: &HashMap<String, FnDecl>, depth: usize) -> bool {
        match e {
            Expr::Ident(n) => n == "vel",
            Expr::Node(n) => node(n, fns, depth),
            Expr::BinOp(l, _, r) => expr(l, fns, depth) || expr(r, fns, depth),
            Expr::Neg(x) | Expr::UnaryNot(x) | Expr::Member(x, _) => expr(x, fns, depth),
            Expr::List(xs) => xs.iter().any(|x| expr(x, fns, depth)),
            _ => false,
        }
    }
    fn node(n: &NodeExpr, fns: &HashMap<String, FnDecl>, depth: usize) -> bool {
        let in_args = n.args.iter().any(|a| match a {
            Arg::Named(_, e) | Arg::Positional(e) => expr(e, fns, depth),
        });
        let in_fn = n.namespace.is_none() && depth < 8 && fns.get(&n.name).is_some_and(|f| uses_vel(&f.body, fns, depth + 1));
        in_args || in_fn
    }
    p.0.iter().any(|n| node(n, fns, depth))
}

fn beat_id(p: &PatternExpr) -> Option<String> {
    match p {
        PatternExpr::Beat(b) if !b.id.is_empty() => Some(b.id.clone()),
        PatternExpr::Prob(_, inner) => beat_id(inner),
        _ => None,
    }
}

fn is_beat(p: &PatternExpr) -> bool {
    match p {
        PatternExpr::Beat(_) => true,
        PatternExpr::Prob(_, inner) => is_beat(inner),
        _ => false,
    }
}

pub enum LaneRuntime {
    Continuous(Chain),
    Triggered(Box<TriggeredLaneState>),
}

/// エンジンからホストへの通知。オーディオスレッドで積まれ、ホストが `drain_events` で取り出す。
#[derive(Debug, Clone)]
pub enum EngineEvent {
    /// `apply_eval` で予約された変更が、実際に音に反映された
    Applied { ticket: u64, at_beat: f64 },
    /// 再生中のステートが変わった（None は停止）
    ActiveChanged { state: Option<String>, at_beat: f64 },
    /// ステートが切り替わったので、レーンのソロとミュートを解除した（バスのミュートは残す）
    LaneMixCleared,
    /// 予約中の遷移が変わった（None は予約なし）。`at_beat` は切り替わる見込みの通算拍
    /// 予約中の遷移の行き先（None は無名のステート＝無音）と、見込みの通算拍
    NextChanged { next: Option<(Option<String>, f64)> },
    /// 再生位置（ステート、ループ回数、小節）が変わった。None は停止
    Position(Option<Position>),
    /// メーター。ID はレーン `ステート.レーン`、バス `bus:名前`、全体 `master`、本文中のメーターはその ID。
    /// 値は protocol.md §11.3 の形（level は `[rms_l, peak_l, rms_r, peak_r]`、線形振幅）
    Meters { time: f64, levels: Vec<(String, Vec<f32>)> },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Position {
    pub state: String,
    /// 完了したループの回数（言語の `loop_count`）
    pub loop_count: u64,
    /// ループ内の小節（0 から）
    pub bar: u32,
    pub loop_bars: u32,
    pub tempo: f64,
    /// 通算拍（知らせた時点）
    pub beat: f64,
    /// いまの小節の頭の通算拍
    pub bar_start_beat: f64,
    /// エンジン時刻（秒。出力したサンプル数から数える単調増加の時計）
    pub engine_time: f64,
    /// `beat(...)` のステップの位置：ID ごとに、ステップ 0 の通算拍・1 ステップの拍数・ステップ数。
    /// 今のステップは `floor((拍 - origin) / step) mod len`
    pub steps: Vec<StepClock>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StepClock {
    pub id: String,
    pub origin_beat: f64,
    pub step_beats: f64,
    pub len: usize,
}

/// `apply_eval` の結果
#[derive(Debug, Clone)]
pub struct EvalOutcome {
    /// true なら即時に反映済み。false なら `at_beat` で反映予定（反映時に `EngineEvent::Applied`）
    pub applied_now: bool,
    pub at_beat: f64,
    /// 停止中だったため、このステートから再生を始めた
    pub started: Option<String>,
}

/// `apply_reload` が再生中のステートに対して保留した変更
#[derive(Debug, Clone, Copy, Default)]
pub struct ReloadEffect {
    /// レーン構造の変更をループ境界まで保留した
    pub lane_pending: bool,
    /// on 節の変更を小節頭まで保留した
    pub control_pending: bool,
}

struct HushFade {
    elapsed: u64,
    total: u64,
}

pub struct StateInstance {
    pub state_name: String,
    pub tempo: f64,
    pub loop_bars: u32,
    pub transport: Transport,
    pub lanes: Vec<(LaneDecl, LaneRuntime)>,
    pub on_clauses: Vec<OnClause>,
    pub pending_lane_update: Option<StateDecl>,
    pub pending_control_update: Option<Vec<OnClause>>,
    /// 定義（fn / let）の変更に追従するため、次のループ境界で全レーンを作り直す
    pub force_rebuild: bool,
    pub pending_lane_tickets: Vec<u64>,
    pub pending_control_tickets: Vec<u64>,
    pub tail_only: bool,
    /// レーンごとのミュートのゲイン（現在値と目標値。lanes と同じ並び）
    pub lane_gain: Vec<f32>,
    pub lane_target: Vec<f32>,
    /// 出ていくステート（クロスフェードや残響の鳴り終わり）。ミュート・ソロの変更を受けず、いまの音量のまま鳴り終わる
    pub mix_frozen: bool,
    /// レーンごとのレベルメーター（lanes と同じ並び）
    pub lane_meters: Vec<MeterAcc>,
}

/// ミュート・ソロの切り替えにかけるフェード
const MUTE_FADE_SECONDS: f64 = 0.02;

impl StateInstance {
    fn tail_seconds(&self) -> f64 {
        self.lanes
            .iter()
            .map(|(_, l)| match l {
                LaneRuntime::Triggered(t) => t.tail_seconds(),
                LaneRuntime::Continuous(_) => 0.0,
            })
            .fold(0.0, f64::max)
    }

    fn all_voices_finished(&self) -> bool {
        self.lanes.iter().all(|(_, l)| match l {
            LaneRuntime::Triggered(t) => t.voices.is_empty() && !t.tail_active(),
            LaneRuntime::Continuous(_) => true,
        })
    }
}

struct BusRuntime {
    chain: Chain,
    input_accum: Stereo,
    /// ミュートのゲイン（現在値と目標値）
    gain: f32,
    target: f32,
    meter: MeterAcc,
}

impl BusRuntime {
    fn new() -> Self {
        BusRuntime { chain: Chain::default(), input_accum: (0.0, 0.0), gain: 1.0, target: 1.0, meter: MeterAcc::default() }
    }
}

/// レベルメーターの集計（公開の間隔ごとにリセットする）
#[derive(Debug, Clone, Copy, Default)]
pub struct MeterAcc {
    peak: [f32; 2],
    sumsq: [f64; 2],
    n: u32,
}

impl MeterAcc {
    fn add(&mut self, s: Stereo) {
        self.peak[0] = self.peak[0].max(s.0.abs());
        self.peak[1] = self.peak[1].max(s.1.abs());
        self.sumsq[0] += (s.0 as f64) * (s.0 as f64);
        self.sumsq[1] += (s.1 as f64) * (s.1 as f64);
        self.n += 1;
    }

    /// `[rms_l, peak_l, rms_r, peak_r]`（protocol.md §11.3 の level）を返してリセットする
    fn take(&mut self) -> Vec<f32> {
        let n = self.n.max(1) as f64;
        let out = vec![(self.sumsq[0] / n).sqrt() as f32, self.peak[0], (self.sumsq[1] / n).sqrt() as f32, self.peak[1]];
        *self = MeterAcc::default();
        out
    }
}

/// メーターを公開する間隔（秒）
const METER_INTERVAL: f64 = 1.0 / 30.0;

/// バスをミュートするときの ID（レーンの `ステート.レーン` と衝突しない）
pub fn bus_mute_id(name: &str) -> String {
    format!("bus:{}", name)
}

/// 無名のステート（無音）から `fadeto(x)` で入ったときのフェードイン
struct FadeIn {
    elapsed: u64,
    total: u64,
}

struct Crossfade {
    old: StateInstance,
    elapsed: u64,
    total: u64,
    hard: bool,
    /// 入ってくるステートと対になっているか（無名のステートへのフェードアウトなら false）
    incoming: bool,
}

pub struct Engine {
    pub sample_rate: f64,
    tempo_default: f64,
    base_dir: PathBuf,
    /// 文書の `samples:`（サンプルを探すフォルダ）
    sample_dirs: Vec<String>,
    entry: Option<String>,

    state_defs: HashMap<String, StateDecl>,
    fn_defs: HashMap<String, FnDecl>,
    bus_defs: HashMap<String, BusDecl>,
    bus_index: HashMap<String, usize>,
    bus_runtimes: Vec<BusRuntime>,
    globals: Env,
    sample_cache: HashMap<String, Arc<SampleData>>,

    active: Option<StateInstance>,
    crossfade: Option<Crossfade>,
    fade_in: Option<FadeIn>,
    pending_transition: Option<TransitionCall>,
    /// 最後に知らせた予約中の遷移（変わったときだけ NextChanged を出す）
    reported_next: Option<(Option<String>, i64)>,
    /// 最後に知らせた再生位置
    reported_position: Option<(String, u64, u32, u32, f64)>,
    master_meter: MeterAcc,
    samples_since_meter: u64,
    samples_total: u64,
    /// 1 秒ごとの位置の送信用
    since_clock: u64,
    clock_mark: u64,

    rng: SmallRng,

    /// エンジン起動からの通算拍（全ステート共通の時計）
    beat_clock: f64,
    events: Vec<EngineEvent>,
    hush_fade: Option<HushFade>,
    /// 定義の変更検出用（let の内容）
    lets_fingerprint: String,

    /// ノブの値（ID ごと）。環境に `graph::knob_key(id)` の名前で入れて、グラフから読む
    controls: HashMap<String, Arc<ControlCell>>,
    /// 本文中のメーター（ID ごと）。環境に `graph::meter_key(id)` の名前で入れ、メーターのノードが足す
    taps: HashMap<String, Arc<crate::dsp::meter::MeterTap>>,
    /// beat のステップ列（ID ごと）。環境に `graph::beat_key(id)` の名前で入れ、トリガーレーンが読む
    beats: HashMap<String, Arc<BeatCell>>,
    /// ミュート中のレーン（`ステート.レーン`）とソロ中のレーン
    muted: HashSet<String>,
    solo: Option<String>,
}

/// プログラム中のメーター（`meter.*` のノード）の ID と種類
fn collect_meters(program: &Program) -> Vec<(String, crate::dsp::meter::TapKind)> {
    use crate::dsp::meter::TapKind;
    let mut out = Vec::new();
    let mut pipeline = |p: &Pipeline| {
        for n in &p.0 {
            if n.namespace.as_deref() == Some("meter") && !n.tag.is_empty() {
                if let Some(k) = TapKind::from_name(&n.name) {
                    out.push((n.tag.clone(), k));
                }
            }
        }
    };
    program.fns.iter().for_each(|f| pipeline(&f.body));
    program.buses.iter().for_each(|b| pipeline(&b.body));
    for st in &program.states {
        for lane in &st.lanes {
            match &lane.kind {
                LaneKind::Continuous(p) => pipeline(p),
                LaneKind::Triggered { voice, .. } => pipeline(voice),
                LaneKind::Use(_) => {}
            }
        }
    }
    for st in &program.states {
        for lane in &st.lanes {
            if let LaneKind::Triggered { keys: Some(k), .. } = &lane.kind {
                if !k.tag.is_empty() {
                    out.push((k.tag.clone(), TapKind::Keys));
                }
            }
        }
    }
    out
}

/// プログラム中のコントロール（ノブと beat）の ID と、テキストに書かれた値
fn collect_controls(program: &Program) -> Vec<(String, ControlValue)> {
    type Out = Vec<(String, ControlValue)>;
    fn expr(e: &Expr, out: &mut Out) {
        match e {
            Expr::Knob(k) => out.push((k.id.clone(), ControlValue::Num(k.value))),
            Expr::Node(n) => node(n, out),
            Expr::BinOp(l, _, r) => {
                expr(l, out);
                expr(r, out);
            }
            Expr::Neg(x) | Expr::UnaryNot(x) | Expr::Member(x, _) => expr(x, out),
            Expr::List(xs) => xs.iter().for_each(|x| expr(x, out)),
            _ => {}
        }
    }
    fn node(n: &NodeExpr, out: &mut Out) {
        for a in &n.args {
            match a {
                Arg::Named(_, e) | Arg::Positional(e) => expr(e, out),
            }
        }
    }
    fn pipeline(p: &Pipeline, out: &mut Out) {
        p.0.iter().for_each(|n| node(n, out));
    }
    fn pattern(p: &PatternExpr, out: &mut Out) {
        match p {
            PatternExpr::Beat(b) => out.push((b.id.clone(), ControlValue::Steps(b.steps.clone()))),
            PatternExpr::Prob(_, inner) => pattern(inner, out),
            _ => {}
        }
    }
    let mut out = Vec::new();
    program.fns.iter().for_each(|f| pipeline(&f.body, &mut out));
    program.buses.iter().for_each(|b| pipeline(&b.body, &mut out));
    for st in &program.states {
        for lane in &st.lanes {
            match &lane.kind {
                LaneKind::Continuous(p) => pipeline(p, &mut out),
                LaneKind::Triggered { pattern: pat, voice, .. } => {
                    pattern(pat, &mut out);
                    pipeline(voice, &mut out);
                }
                LaneKind::Use(_) => {}
            }
        }
    }
    out.retain(|(id, _)| !id.is_empty());
    out
}

/// `on` の条件を評価する。時間（`60s`、`4bars` など）は秒にして比べる（`elapsed` が秒なので）
fn eval_condition(expr: &Expr, loop_count: u64, bar: u32, elapsed: f64, tempo: f64, rng: &mut SmallRng) -> f64 {
    match expr {
        Expr::Num(n) => *n,
        Expr::Time(t) => graph::time_to_seconds(*t, tempo),
        Expr::Bool(b) => {
            if *b {
                1.0
            } else {
                0.0
            }
        }
        Expr::Ident(name) => match name.as_str() {
            "loop_count" => loop_count as f64,
            "bar" => bar as f64,
            "elapsed" => elapsed,
            _ => 0.0,
        },
        Expr::Node(n) if n.namespace.is_none() && n.name == "random" && n.args.is_empty() => rng.gen::<f64>(),
        Expr::BinOp(l, op, r) => {
            let lv = eval_condition(l, loop_count, bar, elapsed, tempo, rng);
            let rv = eval_condition(r, loop_count, bar, elapsed, tempo, rng);
            match op {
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
            }
        }
        Expr::UnaryNot(e) => {
            let v = eval_condition(e, loop_count, bar, elapsed, tempo, rng);
            if v == 0.0 {
                1.0
            } else {
                0.0
            }
        }
        Expr::Neg(e) => -eval_condition(e, loop_count, bar, elapsed, tempo, rng),
        _ => 0.0,
    }
}

fn evaluate_on_clauses(inst: &StateInstance, rng: &mut SmallRng, pending: &mut Option<TransitionCall>) {
    let loop_count = inst.transport.loop_count();
    let bar = inst.transport.bar_in_loop();
    let elapsed = inst.transport.elapsed_seconds();
    for oc in &inst.on_clauses {
        let v = eval_condition(&oc.condition, loop_count, bar, elapsed, inst.tempo, rng);
        if v != 0.0 {
            *pending = Some(oc.action.clone());
            break;
        }
    }
}

fn build_one_lane(
    lane_decl: &LaneDecl,
    globals: &Env,
    build_ctx: &mut graph::BuildCtx,
    tempo: f64,
    sample_rate: f64,
) -> Result<LaneRuntime, String> {
    match &lane_decl.kind {
        LaneKind::Use(u) => Err(format!("def lane '{}' was not expanded", u.def)),
        LaneKind::Continuous(pipeline) => {
            let chain = graph::build_pipeline(pipeline, globals, build_ctx)?;
            Ok(LaneRuntime::Continuous(chain))
        }
        LaneKind::Triggered { pattern, rate, opts, voice, keys, seed } => {
            let beats = graph::rate_literal_beats(rate.0, rate.1);
            let pattern = &CompiledPattern::downbeat_steps(pattern, beats);
            let compiled = CompiledPattern::compile(pattern, globals);
            let mut fx_env = globals.clone();
            fx_env.insert("note".to_string(), EnvVal::Pitch(Pitch { midi: 60 }));
            fx_env.insert("vel".to_string(), EnvVal::Num(1.0));
            let (fx, fx_fp) = match graph::lane_synth_fx(voice, &fx_env, build_ctx)? {
                Some((p, fp)) => (Some(Box::new(SynthFx::new(p, sample_rate))), fp),
                None => (None, String::new()),
            };
            let auto_vel = is_beat(pattern) && !uses_vel(voice, build_ctx.fns, 0);
            let step_seconds = beats * 60.0 / tempo;
            let step_samples = (step_seconds * sample_rate).max(1.0);
            let mut t = TriggeredLaneState {
                pattern: compiled,
                step_samples,
                next_step_at: 0.0,
                step_index: 0,
                voice_pipeline: voice.clone(),
                voices: vec![],
                opts: opts.clone(),
                fx,
                fx_fp,
                old_fx: vec![],
                last_hz: None,
                keys: keys.as_ref().and_then(|k| match globals.get(&graph::meter_key(&k.tag)) {
                    Some(EnvVal::Meter(tap)) => {
                        let (lo, hi, notes) = keys_range(pattern, k);
                        tap.set_keys_range(lo, hi, &notes);
                        Some(Box::new(KeysView { tap: tap.clone(), acc: Vec::new(), since_flush: 0 }))
                    }
                    _ => None,
                }),
                clock: 0,
                auto_vel,
                rng: SeedRng::new(0),
                seed_name: lane_decl.name.clone(),
                seed_expr: seed.clone(),
                dynamic: crate::pattern::is_dynamic(pattern).then(|| Box::new(pattern.clone())),
            };
            // 最初の loop の乱数（loop の頭でも作り直す）
            t.on_loop_start(0, globals);
            Ok(LaneRuntime::Triggered(Box::new(t)))
        }
    }
}

fn build_lanes(
    decl: &StateDecl,
    globals: &Env,
    build_ctx: &mut graph::BuildCtx,
    tempo: f64,
    sample_rate: f64,
) -> Result<Vec<(LaneDecl, LaneRuntime)>, String> {
    let mut out = Vec::with_capacity(decl.lanes.len());
    for lane_decl in &decl.lanes {
        let runtime = build_one_lane(lane_decl, globals, build_ctx, tempo, sample_rate)?;
        out.push((lane_decl.clone(), runtime));
    }
    Ok(out)
}

fn rebuild_instance_lanes(
    inst: &mut StateInstance,
    new_decl: &StateDecl,
    fn_defs: &HashMap<String, FnDecl>,
    bus_index: &HashMap<String, usize>,
    sample_cache: &mut HashMap<String, Arc<SampleData>>,
    base_dir: &SampleLocator,
    sample_rate: f64,
    globals: &Env,
) -> Result<(), String> {
    let tempo = new_decl.tempo.unwrap_or(inst.tempo);
    let force = std::mem::take(&mut inst.force_rebuild);
    // ミュートのゲインはレーン名で引き継ぐ（並びが変わってもフェードが飛ばない）
    let old_gains: HashMap<String, (f32, f32)> = inst
        .lanes
        .iter()
        .enumerate()
        .map(|(i, (d, _))| (d.name.clone(), (inst.lane_gain.get(i).copied().unwrap_or(1.0), inst.lane_target.get(i).copied().unwrap_or(1.0))))
        .collect();
    let mut old_lanes = std::mem::take(&mut inst.lanes);
    let mut new_lanes = Vec::with_capacity(new_decl.lanes.len());

    for lane_decl in &new_decl.lanes {
        let pos = if force {
            None
        } else {
            old_lanes
                .iter()
                .position(|(ld, _)| ld.name == lane_decl.name && format!("{:?}", ld) == format!("{:?}", lane_decl))
        };
        if let Some(idx) = pos {
            let (_, runtime) = old_lanes.remove(idx);
            new_lanes.push((lane_decl.clone(), runtime));
        } else {
            let mut build_ctx = graph::BuildCtx {
                sample_rate,
                tempo,
                bus_index,
                fns: fn_defs,
                sample_cache,
                samples: base_dir.clone(),
                gate_samples_hint: 0,
            };
            let mut runtime = build_one_lane(lane_decl, globals, &mut build_ctx, tempo, sample_rate)?;
            // 途中で足したトリガーレーンは、今の位置（ループの頭）から始める。
            // 0 から始めると、過ぎたステップをまとめて鳴らしてしまう
            if let LaneRuntime::Triggered(t) = &mut runtime {
                t.next_step_at = inst.transport.elapsed_samples as f64;
                // 同じ名前の前のレーンで鳴っている音（リリースや残響）は切らずに引き継ぐ
                if let Some(idx) = old_lanes.iter().position(|(ld, _)| ld.name == lane_decl.name) {
                    if let (_, LaneRuntime::Triggered(old)) = &mut old_lanes[idx] {
                        t.voices.append(&mut old.voices);
                        t.old_fx.append(&mut old.old_fx);
                        t.last_hz = old.last_hz;
                        t.clock = old.clock;
                        match old.fx.take() {
                            Some(f) if t.fx.is_some() && old.fx_fp == t.fx_fp => t.fx = Some(f),
                            Some(f) if f.tail_active() => t.old_fx.push(f),
                            _ => {}
                        }
                    }
                }
            }
            new_lanes.push((lane_decl.clone(), runtime));
        }
    }

    inst.loop_bars = new_decl.loop_bars;
    inst.on_clauses = new_decl.on_clauses.clone();
    inst.lanes = new_lanes;
    let gains: Vec<(f32, f32)> = inst.lanes.iter().map(|(d, _)| old_gains.get(&d.name).copied().unwrap_or((1.0, 1.0))).collect();
    inst.lane_gain = gains.iter().map(|g| g.0).collect();
    inst.lane_target = gains.iter().map(|g| g.1).collect();

    if (tempo - inst.tempo).abs() > 1e-9 || new_decl.loop_bars != inst.transport.loop_bars {
        inst.transport = Transport::new(sample_rate, tempo, new_decl.loop_bars);
    }
    inst.tempo = tempo;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn process_instance(
    inst: &mut StateInstance,
    ctx: &NodeCtx,
    sends_out: &mut Vec<(usize, Stereo)>,
    globals: &Env,
    fn_defs: &HashMap<String, FnDecl>,
    bus_index: &HashMap<String, usize>,
    sample_cache: &mut HashMap<String, Arc<SampleData>>,
    base_dir: &SampleLocator,
    sample_rate: f64,
) -> Stereo {
    let mut mix: Stereo = (0.0, 0.0);
    let elapsed = inst.transport.elapsed_samples as f64;
    let tempo = inst.tempo;
    let tail_only = inst.tail_only;
    let n_lanes = inst.lanes.len();
    inst.lane_gain.resize(n_lanes, 1.0);
    inst.lane_target.resize(n_lanes, 1.0);
    inst.lane_meters.resize(n_lanes, MeterAcc::default());
    let ramp = (1.0 / (MUTE_FADE_SECONDS * sample_rate)).min(1.0) as f32;

    for (i, (_, lane)) in inst.lanes.iter_mut().enumerate() {
        // ミュートのゲイン（目標値へ直線で近づける）
        let target = inst.lane_target[i];
        let g = &mut inst.lane_gain[i];
        if *g < target {
            *g = (*g + ramp).min(target);
        } else if *g > target {
            *g = (*g - ramp).max(target);
        }
        let gain = *g;
        let sends_start = sends_out.len();
        let mut lane_mix: Stereo = (0.0, 0.0);
        match lane {
            LaneRuntime::Continuous(chain) => {
                if tail_only {
                    continue;
                }
                let (l, r) = chain.process(ctx, (0.0, 0.0), sends_out);
                lane_mix.0 += l;
                lane_mix.1 += r;
            }
            LaneRuntime::Triggered(t) => {
                if !tail_only {
                    while elapsed >= t.next_step_at {
                        let tok = t.pattern.step_value(t.step_index, &mut t.rng);
                        t.step_index += 1;
                        t.next_step_at += t.step_samples;
                        // このステップで鳴らす音（和音なら全部。mono では一番高い音だけ）
                        let mut notes = [None; CHORD_MAX];
                        let count = match tok {
                            PatternToken::Rest => 0,
                            PatternToken::Pitch(p) => {
                                notes[0] = Some(p);
                                1
                            }
                            PatternToken::Chord(c) if t.opts.mono => {
                                notes[0] = Some(c.highest());
                                1
                            }
                            PatternToken::Chord(c) => {
                                let mut n = 0;
                                for (slot, p) in notes.iter_mut().zip(c.pitches()) {
                                    *slot = Some(p);
                                    n += 1;
                                }
                                n
                            }
                            PatternToken::Hit | PatternToken::Num(_) => 1,
                        };
                        for &pitch in &notes[..count] {
                            let voice_gain = match tok {
                                PatternToken::Num(v) if t.auto_vel => v as f32,
                                _ => 1.0,
                            };
                            let vel = match tok {
                                PatternToken::Num(v) => v as f32,
                                _ => 1.0,
                            };
                            // voice を省略したレーンでは、音名のないステップも A4 で鳴らす
                            let pitch = pitch.or(t.opts.hit_note.map(|midi| Pitch { midi }));
                            let mut env = globals.clone();
                            if let Some(p) = pitch {
                                env.insert("note".to_string(), EnvVal::Pitch(p));
                            }
                            env.insert("vel".to_string(), EnvVal::Num(if let PatternToken::Num(v) = tok { v } else { 1.0 }));
                            let gate = (t.step_samples * t.opts.gate).max(1.0) as u64;
                            let midi = pitch.map(|p| p.midi);
                            let hz = pitch.map(|p| p.hz());
                            // mono：押したままの前の音があれば、それに次の音を渡す（レガート）
                            let clock = t.clock;
                            let handed = t.opts.mono
                                && hz.is_some_and(|hz| {
                                    t.voices.iter_mut().rev().find(|v| v.fade.is_none()).is_some_and(|v| {
                                        let ok = v.chain.legato(hz, gate, t.opts.glide, sample_rate);
                                        if ok {
                                            v.midi = midi;
                                            v.vel = vel;
                                            v.held_until = clock + gate;
                                            v.rel_ref = 0.0;
                                        }
                                        ok
                                    })
                                });
                            if handed {
                                t.last_hz = hz;
                            } else {
                                let mut build_ctx = graph::BuildCtx {
                                    sample_rate,
                                    tempo,
                                    bus_index,
                                    fns: fn_defs,
                                    sample_cache,
                                    samples: base_dir.clone(),
                                    gate_samples_hint: gate,
                                };
                                match graph::build_pipeline(&t.voice_pipeline, &env, &mut build_ctx) {
                                    Ok(mut chain) => {
                                        if t.opts.mono {
                                            if let (Some(from), Some(_)) = (t.last_hz, hz) {
                                                chain.glide_from(from, t.opts.glide, sample_rate);
                                            }
                                            for v in t.voices.iter_mut() {
                                                v.fade.get_or_insert(1.0);
                                            }
                                        } else {
                                            // 同時発音数を超えたら、一番古いボイスから止める
                                            let live = t.voices.iter().filter(|v| v.fade.is_none()).count();
                                            let over = (live + 1).saturating_sub(t.opts.poly as usize);
                                            for v in t.voices.iter_mut().filter(|v| v.fade.is_none()).take(over) {
                                                v.fade = Some(1.0);
                                            }
                                        }
                                        // フェード中のボイスが溜まりすぎたら、古いものから捨てる
                                        let cap = t.opts.poly as usize * 2 + 4;
                                        if t.voices.len() >= cap {
                                            let drop = t.voices.len() + 1 - cap;
                                            t.voices.drain(..drop);
                                        }
                                        let mut v = Voice::new(chain, voice_gain);
                                        v.midi = midi;
                                        v.vel = vel;
                                        v.held_until = clock + gate;
                                        t.voices.push(v);
                                        if hz.is_some() {
                                            t.last_hz = hz;
                                        }
                                    }
                                    Err(e) => eprintln!("stater: voice build error: {}", e),
                                }
                            }
                        }
                    }
                }
                let fade_step = (1.0 / (STEAL_FADE_SECONDS * sample_rate)).min(1.0) as f32;
                let mut voices_mix: Stereo = (0.0, 0.0);
                let clock = t.clock;
                t.clock += 1;
                let keys = &mut t.keys;
                // 鍵盤の明るさを追う、出力の大きさの減り方（約 30ms）
                let env_decay = (-1.0 / (0.03 * sample_rate)).exp() as f32;
                t.voices.retain_mut(|v| {
                    let sends_before = sends_out.len();
                    let (l, r) = v.chain.process(ctx, (0.0, 0.0), sends_out);
                    let mut g = v.gain;
                    if let Some(f) = &mut v.fade {
                        *f -= fade_step;
                        g *= f.max(0.0);
                    }
                    // 鍵盤：押している間は強さに応じて明るく、離した後は音が消えるまで薄く
                    if let (Some(k), Some(m)) = (keys.as_mut(), v.midi) {
                        let a = l.abs().max(r.abs()) * g;
                        v.env = a.max(v.env * env_decay);
                        let b = if v.fade.is_some() {
                            0.0
                        } else if clock < v.held_until {
                            0.55 + 0.45 * v.vel.clamp(0.0, 1.0)
                        } else {
                            if v.rel_ref == 0.0 {
                                v.rel_ref = v.env.max(1e-6);
                            }
                            0.4 * (v.env / v.rel_ref).min(1.0)
                        };
                        if b > 0.01 {
                            k.note(m, b);
                        }
                    }
                    if g != 1.0 {
                        for (_, s) in &mut sends_out[sends_before..] {
                            s.0 *= g;
                            s.1 *= g;
                        }
                    }
                    voices_mix.0 += l * g;
                    voices_mix.1 += r * g;
                    !(v.chain.finished() || v.fade.is_some_and(|f| f <= 0.0))
                });
                if let Some(k) = &mut t.keys {
                    k.tick();
                }
                // synth.va のディレイとリバーブ（ボイスの合計に）
                if let Some(fx) = &mut t.fx {
                    voices_mix = fx.process(ctx, voices_mix);
                }
                t.old_fx.retain_mut(|fx| {
                    let (l, r) = fx.process(ctx, (0.0, 0.0));
                    voices_mix.0 += l;
                    voices_mix.1 += r;
                    fx.tail_active()
                });
                lane_mix.0 += voices_mix.0;
                lane_mix.1 += voices_mix.1;
            }
        }
        if gain != 1.0 {
            for (_, s) in &mut sends_out[sends_start..] {
                s.0 *= gain;
                s.1 *= gain;
            }
        }
        mix.0 += lane_mix.0 * gain;
        mix.1 += lane_mix.1 * gain;
        inst.lane_meters[i].add((lane_mix.0 * gain, lane_mix.1 * gain));
    }
    mix
}

impl Engine {
    /// 何も再生していない状態で作る（エディタから評価されるのを待つ）。
    pub fn new_idle(base_dir: PathBuf, sample_rate: f64) -> Engine {
        Engine {
            sample_rate,
            tempo_default: 120.0,
            base_dir,
            sample_dirs: Vec::new(),
            entry: None,
            state_defs: HashMap::new(),
            fn_defs: HashMap::new(),
            bus_defs: HashMap::new(),
            bus_index: HashMap::new(),
            bus_runtimes: vec![],
            globals: HashMap::new(),
            sample_cache: HashMap::new(),
            active: None,
            crossfade: None,
            fade_in: None,
            pending_transition: None,
            reported_next: None,
            reported_position: None,
            master_meter: MeterAcc::default(),
            samples_since_meter: 0,
            samples_total: 0,
            since_clock: 0,
            clock_mark: 0,
            rng: SmallRng::from_entropy(),
            beat_clock: 0.0,
            events: Vec::new(),
            hush_fade: None,
            lets_fingerprint: String::new(),
            controls: HashMap::new(),
            beats: HashMap::new(),
            taps: HashMap::new(),
            muted: HashSet::new(),
            solo: None,
        }
    }

    pub fn new(program: &Program, base_dir: PathBuf, sample_rate: f64) -> Result<Engine, String> {
        let mut engine = Engine {
            sample_rate,
            tempo_default: program.tempo,
            base_dir,
            sample_dirs: program.sample_dirs.clone(),
            entry: None,
            state_defs: HashMap::new(),
            fn_defs: HashMap::new(),
            bus_defs: HashMap::new(),
            bus_index: HashMap::new(),
            bus_runtimes: vec![],
            globals: HashMap::new(),
            sample_cache: HashMap::new(),
            active: None,
            crossfade: None,
            fade_in: None,
            pending_transition: None,
            reported_next: None,
            reported_position: None,
            master_meter: MeterAcc::default(),
            samples_since_meter: 0,
            samples_total: 0,
            since_clock: 0,
            clock_mark: 0,
            rng: SmallRng::from_entropy(),
            beat_clock: 0.0,
            events: Vec::new(),
            hush_fade: None,
            lets_fingerprint: String::new(),
            controls: HashMap::new(),
            beats: HashMap::new(),
            taps: HashMap::new(),
            muted: HashSet::new(),
            solo: None,
        };
        engine.sync_controls(program, &[]);
        engine.apply_reload(program)?;
        if engine.entry.as_deref() == Some(VOID) {
            // entry: void：何も鳴らさずに始める
            return Ok(engine);
        }
        let entry_name = engine.entry.clone().or_else(|| program.states.first().map(|s| s.name.clone()));
        let entry_name = entry_name.ok_or_else(|| "program has no states".to_string())?;
        let decl = engine
            .state_defs
            .get(&entry_name)
            .cloned()
            .ok_or_else(|| format!("entry state '{}' not found", entry_name))?;
        let inst = engine.instantiate_state(&decl)?;
        engine.active = Some(inst);
        engine.refresh_lane_targets();
        Ok(engine)
    }

    fn instantiate_state(&mut self, decl: &StateDecl) -> Result<StateInstance, String> {
        let tempo = decl.tempo.unwrap_or(self.tempo_default);
        let mut lanes = {
            let mut build_ctx = graph::BuildCtx {
                sample_rate: self.sample_rate,
                tempo,
                bus_index: &self.bus_index,
                fns: &self.fn_defs,
                sample_cache: &mut self.sample_cache,
                samples: SampleLocator::new(self.base_dir.clone(), self.sample_dirs.clone()),
                gate_samples_hint: 0,
            };
            build_lanes(decl, &self.globals, &mut build_ctx, tempo, self.sample_rate)?
        };

        let transport = Transport::new(self.sample_rate, tempo, decl.loop_bars);
        let target_seconds = transport.loop_len_samples / self.sample_rate;
        for (_, lane) in lanes.iter_mut() {
            if let LaneRuntime::Continuous(chain) = lane {
                chain.on_loop_restart(target_seconds);
            }
        }

        Ok(StateInstance {
            state_name: decl.name.clone(),
            tempo,
            loop_bars: decl.loop_bars,
            transport,
            lanes,
            on_clauses: decl.on_clauses.clone(),
            pending_lane_update: None,
            pending_control_update: None,
            force_rebuild: false,
            pending_lane_tickets: Vec::new(),
            pending_control_tickets: Vec::new(),
            tail_only: false,
            lane_gain: Vec::new(),
            lane_target: Vec::new(),
            mix_frozen: false,
            lane_meters: Vec::new(),
        })
    }

    fn validate_program(&self, program: &Program) -> Result<HashMap<String, Arc<SampleData>>, String> {
        let mut cache_clone = self.sample_cache.clone();
        let fn_map: HashMap<String, FnDecl> = program.fns.iter().cloned().map(|f| (f.name.clone(), f)).collect();
        let mut bus_index = self.bus_index.clone();
        for b in &program.buses {
            let next = bus_index.len();
            bus_index.entry(b.name.clone()).or_insert(next);
        }
        let globals = graph::make_global_env(&program.lets, program.tempo);

        for bus in &program.buses {
            let mut build_ctx = graph::BuildCtx {
                sample_rate: self.sample_rate,
                tempo: program.tempo,
                bus_index: &bus_index,
                fns: &fn_map,
                sample_cache: &mut cache_clone,
                samples: SampleLocator::new(self.base_dir.clone(), self.sample_dirs.clone()),
                gate_samples_hint: 0,
            };
            graph::build_pipeline(&bus.body, &globals, &mut build_ctx).map_err(|e| format!("bus '{}': {}", bus.name, e))?;
        }

        for state in &program.states {
            let tempo = state.tempo.unwrap_or(program.tempo);
            for lane in &state.lanes {
                let mut build_ctx = graph::BuildCtx {
                    sample_rate: self.sample_rate,
                    tempo,
                    bus_index: &bus_index,
                    fns: &fn_map,
                    sample_cache: &mut cache_clone,
                    samples: SampleLocator::new(self.base_dir.clone(), self.sample_dirs.clone()),
                    gate_samples_hint: 44100,
                };
                // def lane から展開したレーンは、どの def かも添える
                let lane_label = match &lane.from_def {
                    Some(d) => format!("lane '{}' (def lane '{}')", lane.name, d),
                    None => format!("lane '{}'", lane.name),
                };
                match &lane.kind {
                    LaneKind::Continuous(p) => {
                        graph::build_pipeline(p, &globals, &mut build_ctx)
                            .map_err(|e| format!("state '{}' {}: {}", state.name, lane_label, e))?;
                    }
                    LaneKind::Triggered { voice, .. } => {
                        let mut env = globals.clone();
                        env.insert("note".to_string(), EnvVal::Pitch(Pitch { midi: 60 }));
                        env.insert("vel".to_string(), EnvVal::Num(1.0));
                        graph::build_pipeline(voice, &env, &mut build_ctx)
                            .map_err(|e| format!("state '{}' {} voice: {}", state.name, lane_label, e))?;
                        graph::lane_synth_fx(voice, &env, &mut build_ctx)
                            .map_err(|e| format!("state '{}' {} voice: {}", state.name, lane_label, e))?;
                    }
                    LaneKind::Use(u) => {
                        return Err(format!("state '{}' lane '{}': def lane '{}' was not expanded", state.name, lane.name, u.def));
                    }
                }
            }
        }
        Ok(cache_clone)
    }

    /// Re-parses program applied: validates the whole program first (rejecting
    /// the reload atomically on any error), then merges definitions in,
    /// queuing structural changes to the currently active state for its next
    /// loop boundary.
    pub fn apply_reload(&mut self, program: &Program) -> Result<ReloadEffect, String> {
        let new_cache = self.validate_program(program)?;
        self.sample_cache = new_cache;
        let mut effect = ReloadEffect::default();

        let mut defs_changed = false;
        for f in &program.fns {
            let changed = match self.fn_defs.get(&f.name) {
                Some(old) => format!("{:?}", old) != format!("{:?}", f),
                None => true,
            };
            defs_changed |= changed;
            self.fn_defs.insert(f.name.clone(), f.clone());
        }
        // サンプルのフォルダが変わったら、サンプルを読み直すためにレーンを作り直す
        self.sample_dirs = program.sample_dirs.clone();
        let lets_fp = format!("{:?}/{}/{:?}/{:?}", program.lets, program.tempo, program.sample_dirs, self.base_dir);
        if lets_fp != self.lets_fingerprint {
            defs_changed |= !self.lets_fingerprint.is_empty();
            self.lets_fingerprint = lets_fp;
        }

        for bus in &program.buses {
            let changed = match self.bus_defs.get(&bus.name) {
                Some(old) => format!("{:?}", old) != format!("{:?}", bus),
                None => true,
            };
            let next_idx = self.bus_runtimes.len();
            let idx = *self.bus_index.entry(bus.name.clone()).or_insert(next_idx);
            if idx == self.bus_runtimes.len() {
                self.bus_runtimes.push(BusRuntime::new());
            }
            if changed {
                let mut build_ctx = graph::BuildCtx {
                    sample_rate: self.sample_rate,
                    tempo: program.tempo,
                    bus_index: &self.bus_index,
                    fns: &self.fn_defs,
                    sample_cache: &mut self.sample_cache,
                    samples: SampleLocator::new(self.base_dir.clone(), self.sample_dirs.clone()),
                    gate_samples_hint: 0,
                };
                match graph::build_pipeline(&bus.body, &self.globals, &mut build_ctx) {
                    Ok(chain) => self.bus_runtimes[idx].chain = chain,
                    Err(e) => eprintln!("stater: bus '{}' rebuild failed: {}", bus.name, e),
                }
            }
            self.bus_defs.insert(bus.name.clone(), bus.clone());
        }

        self.globals = graph::make_global_env(&program.lets, program.tempo);
        self.install_controls();
        self.tempo_default = program.tempo;
        // entry はプログラムに従う（消えたら、前の entry を使い続けない）
        self.entry = program.entry.clone();

        for state in &program.states {
            let old = self.state_defs.get(&state.name).cloned();
            self.state_defs.insert(state.name.clone(), state.clone());
            let Some(active) = &mut self.active else { continue };
            if active.state_name != state.name {
                continue;
            }
            let (structural, on_changed) = match &old {
                Some(old) => (
                    format!("{:?}/{:?}/{}", old.lanes, old.tempo, old.loop_bars)
                        != format!("{:?}/{:?}/{}", state.lanes, state.tempo, state.loop_bars),
                    format!("{:?}", old.on_clauses) != format!("{:?}", state.on_clauses),
                ),
                None => (true, true),
            };
            if structural {
                active.pending_lane_update = Some(state.clone());
                effect.lane_pending = true;
            }
            if on_changed {
                active.pending_control_update = Some(state.on_clauses.clone());
                effect.control_pending = true;
            }
        }

        // fn / let が変わったら、再生中のステートの連続レーンを次のループ境界で作り直す
        // （トリガーレーンのボイスは発音のたびに作られるので、すぐに新しい定義を使う）
        if defs_changed {
            if let Some(active) = &mut self.active {
                if active.pending_lane_update.is_none() {
                    if let Some(decl) = self.state_defs.get(&active.state_name) {
                        active.pending_lane_update = Some(decl.clone());
                    }
                }
                active.force_rebuild = true;
                effect.lane_pending = true;
            }
        }

        Ok(effect)
    }

    pub fn set_base_dir(&mut self, base_dir: PathBuf) {
        self.base_dir = base_dir;
    }

    /// 通算拍（全ステート共通の時計）
    pub fn beat(&self) -> f64 {
        self.beat_clock
    }

    /// 定義済みのステート名
    pub fn has_state(&self, name: &str) -> bool {
        self.state_defs.contains_key(name)
    }

    /// エディタからの評価。検証に失敗したら何も変えずにエラーを返す（atomic）。
    /// 停止中なら、`entry`（未定義なら `start_candidates` の先頭）のステートから再生を始める。
    ///
    /// `control_values` は評価対象のブロックにあるノブの、テキスト上の値（テキストが正なので、そろえる）。
    pub fn apply_eval(
        &mut self,
        program: &Program,
        ticket: u64,
        start_candidates: &[String],
        control_values: &[(String, ControlValue)],
    ) -> Result<EvalOutcome, String> {
        // 新しいノブのセルは先に作る（グラフを組むときに参照するため）。値をそろえるのは成功してから
        self.sync_controls(program, &[]);
        let effect = self.apply_reload(program)?;
        self.sync_controls(program, control_values);

        if self.active.is_none() {
            // entry: void なら、評価しても何も始めない（`fadeto(state)` などで始める）
            let name = match self.entry.as_deref() {
                Some(VOID) => None,
                _ => self
                    .entry
                    .clone()
                    .filter(|e| self.state_defs.contains_key(e))
                    .or_else(|| start_candidates.iter().find(|n| self.state_defs.contains_key(*n)).cloned()),
            };
            if let Some(name) = name {
                let decl = self.state_defs.get(&name).cloned().expect("checked above");
                let inst = self.instantiate_state(&decl)?;
                self.hush_fade = None;
                self.active = Some(inst);
                self.refresh_lane_targets();
                self.events.push(EngineEvent::ActiveChanged { state: Some(name.clone()), at_beat: self.beat_clock });
                return Ok(EvalOutcome { applied_now: true, at_beat: self.beat_clock, started: Some(name) });
            }
            return Ok(EvalOutcome { applied_now: true, at_beat: self.beat_clock, started: None });
        }

        let active = self.active.as_mut().expect("checked above");
        let beat_len = active.transport.beat_len_samples.max(1.0);
        if effect.lane_pending {
            active.pending_lane_tickets.push(ticket);
            let at = self.beat_clock + active.transport.samples_to_next_loop() / beat_len;
            Ok(EvalOutcome { applied_now: false, at_beat: at, started: None })
        } else if effect.control_pending {
            active.pending_control_tickets.push(ticket);
            let at = self.beat_clock + active.transport.samples_to_next_bar() / beat_len;
            Ok(EvalOutcome { applied_now: false, at_beat: at, started: None })
        } else {
            Ok(EvalOutcome { applied_now: true, at_beat: self.beat_clock, started: None })
        }
    }

    /// 新しいノブのセルを作り、評価したノブの値をテキストの値にそろえる。
    fn sync_controls(&mut self, program: &Program, control_values: &[(String, ControlValue)]) {
        // 本文中のメーター：種類が変わったら作り直す（消えたものは残しておく。鳴らないので 0 を送るだけ）
        for (id, kind) in collect_meters(program) {
            if self.taps.get(&id).is_none_or(|t| t.kind != kind) {
                self.taps.insert(id, Arc::new(crate::dsp::meter::MeterTap::new(kind)));
            }
        }
        for (id, value) in collect_controls(program) {
            match value {
                ControlValue::Num(v) => {
                    self.controls.entry(id).or_insert_with(|| Arc::new(ControlCell::new(v)));
                }
                ControlValue::Steps(steps) => {
                    // 長さが変わったら新しいセルにする。再生中のレーンは古いセルを持ったまま、
                    // ループの終わりで作り直されるときに新しいセルに切り替わる
                    let same_len = self.beats.get(&id).is_some_and(|c| c.len() == steps.len());
                    if !same_len {
                        self.beats.insert(id, Arc::new(BeatCell::new(&steps)));
                    }
                }
            }
        }
        for (id, value) in control_values {
            self.set_control(id, value);
        }
        self.install_controls();
    }

    fn install_controls(&mut self) {
        for (id, cell) in &self.controls {
            self.globals.insert(graph::knob_key(id), EnvVal::Control(cell.clone()));
        }
        for (id, cell) in &self.beats {
            self.globals.insert(graph::beat_key(id), EnvVal::Beat(cell.clone()));
        }
        for (id, tap) in &self.taps {
            self.globals.insert(graph::meter_key(id), EnvVal::Meter(tap.clone()));
        }
    }

    /// コントロールの値を変える（評価なしで、すぐに音に反映される）。
    /// 未知の ID、種類の違う値、長さの違うステップ列なら false
    pub fn set_control(&mut self, id: &str, value: &ControlValue) -> bool {
        match value {
            ControlValue::Num(v) => self.controls.get(id).map(|c| c.set(*v)).is_some(),
            ControlValue::Steps(steps) => self.beats.get(id).is_some_and(|c| c.set(steps)),
        }
    }

    /// レーン（`ステート.レーン`）かバス（`bus_mute_id(名前)`）をミュートする／解除する。短いフェードで切り替わる
    pub fn set_mute(&mut self, lane_id: &str, muted: bool) {
        if muted {
            self.muted.insert(lane_id.to_string());
        } else {
            self.muted.remove(lane_id);
        }
        self.refresh_lane_targets();
    }

    /// ソロ（None で解除）。ソロ中は、そのレーン以外を鳴らさない
    pub fn set_solo(&mut self, lane_id: Option<String>) {
        self.solo = lane_id;
        self.refresh_lane_targets();
    }

    pub fn is_muted(&self, lane_id: &str) -> bool {
        self.muted.contains(lane_id)
    }

    pub fn solo(&self) -> Option<&str> {
        self.solo.as_deref()
    }

    fn lane_target(muted: &HashSet<String>, solo: &Option<String>, id: &str) -> f32 {
        let audible = match solo {
            Some(s) => s == id,
            None => !muted.contains(id),
        };
        if audible {
            1.0
        } else {
            0.0
        }
    }

    fn refresh_lane_targets(&mut self) {
        // バス：ミュートだけ（ソロ中のレーンのセンドを聞けるよう、レーンのソロでは止めない）
        for (name, idx) in &self.bus_index {
            if let Some(b) = self.bus_runtimes.get_mut(*idx) {
                b.target = if self.muted.contains(&bus_mute_id(name)) { 0.0 } else { 1.0 };
            }
        }
        let (muted, solo) = (&self.muted, &self.solo);
        let insts = self.active.iter_mut().chain(self.crossfade.as_mut().map(|c| &mut c.old));
        for inst in insts.filter(|i| !i.mix_frozen) {
            inst.lane_target = inst
                .lanes
                .iter()
                .map(|(d, _)| Self::lane_target(muted, solo, &format!("{}.{}", inst.state_name, d.name)))
                .collect();
            if inst.lane_gain.len() != inst.lane_target.len() {
                inst.lane_gain = inst.lane_target.clone();
            }
        }
    }

    /// ライブコマンド（`goto` / `fadeto`）を実行する。成功時は説明文を返す。
    pub fn exec_command(&mut self, call: TransitionCall) -> Result<String, String> {
        let (target, when) = match &call {
            TransitionCall::Goto { state, timing } => {
                let when = match timing {
                    Timing::Immediate => "now",
                    Timing::Bar => "at next bar",
                    Timing::LoopEnd => "at loop end",
                };
                let Some(state) = state else {
                    // 無名のステート（無音）へ：鳴っている音は自然にリリースさせて止まる
                    if self.active.is_none() {
                        return Ok("already silent".to_string());
                    }
                    self.pending_transition = Some(call);
                    self.report_next();
                    return Ok(format!("goto void ({})", when));
                };
                (state.clone(), when)
            }
            TransitionCall::Fadeto { state: None, .. } => {
                // 無名のステート（無音）へフェードアウトする
                if self.active.is_none() {
                    return Ok("already silent".to_string());
                }
                self.pending_transition = Some(call);
                self.report_next();
                return Ok("fadeto void (from next bar)".to_string());
            }
            TransitionCall::Fadeto { state: Some(state), time } => {
                if !self.state_defs.contains_key(state) {
                    return Err(format!("unknown state '{}'", state));
                }
                // 無名のステート（何も鳴っていない）からは、すぐにフェードインで始める
                if self.active.is_none() {
                    let tempo = self.state_defs[state].tempo.unwrap_or(self.tempo_default);
                    let total = (graph::time_to_seconds(*time, tempo) * self.sample_rate).max(1.0) as u64;
                    let name = state.clone();
                    self.start_now(&name)?;
                    self.fade_in = Some(FadeIn { elapsed: 0, total });
                    return Ok(format!("fading in '{}'", name));
                }
                (state.clone(), "from next bar")
            }
        };
        if !self.state_defs.contains_key(&target) {
            return Err(format!("unknown state '{}'", target));
        }
        if self.active.is_none() {
            let decl = self.state_defs.get(&target).cloned().expect("checked above");
            let inst = self.instantiate_state(&decl)?;
            self.hush_fade = None;
            self.active = Some(inst);
            self.refresh_lane_targets();
            self.events.push(EngineEvent::ActiveChanged { state: Some(target.clone()), at_beat: self.beat_clock });
            return Ok(format!("started '{}'", target));
        }
        let verb = if matches!(call, TransitionCall::Goto { .. }) { "goto" } else { "fadeto" };
        self.pending_transition = Some(call);
        self.report_next();
        Ok(format!("{} {} ({})", verb, target, when))
    }

    /// 停止中に、ステートをすぐに始める
    fn start_now(&mut self, name: &str) -> Result<(), String> {
        let decl = self.state_defs.get(name).cloned().ok_or_else(|| format!("unknown state '{}'", name))?;
        let inst = self.instantiate_state(&decl)?;
        self.hush_fade = None;
        self.fade_in = None;
        self.active = Some(inst);
        self.refresh_lane_targets();
        self.events.push(EngineEvent::ActiveChanged { state: Some(name.to_string()), at_beat: self.beat_clock });
        Ok(())
    }

    /// エンジン時刻（秒）
    pub fn engine_time(&self) -> f64 {
        self.samples_total as f64 / self.sample_rate
    }

    /// 今の再生位置（停止中は None）
    pub fn position_now(&self) -> Option<Position> {
        let a = self.active.as_ref()?;
        let t = &a.transport;
        let beat_len = t.beat_len_samples.max(1.0);
        let elapsed = t.elapsed_samples as f64;
        let bar_start = t.next_bar_boundary_samples() - t.bar_len_samples;
        let mut steps = Vec::new();
        for (decl, rt) in &a.lanes {
            let (LaneKind::Triggered { pattern, .. }, LaneRuntime::Triggered(tl)) = (&decl.kind, rt) else { continue };
            let Some(id) = beat_id(pattern) else { continue };
            // ステップ 0 が鳴った（鳴るはずだった）位置
            let origin = tl.next_step_at - tl.step_index as f64 * tl.step_samples;
            steps.push(StepClock {
                id,
                origin_beat: self.beat_clock - (elapsed - origin) / beat_len,
                step_beats: tl.step_samples / beat_len,
                len: tl.pattern.len(),
            });
        }
        Some(Position {
            state: a.state_name.clone(),
            loop_count: t.loop_count(),
            bar: t.bar_in_loop(),
            loop_bars: a.loop_bars,
            tempo: a.tempo,
            beat: self.beat_clock,
            bar_start_beat: self.beat_clock - (elapsed - bar_start) / beat_len,
            engine_time: self.engine_time(),
            steps,
        })
    }

    /// 予約中の遷移と、切り替わる見込みの通算拍
    pub fn next_transition(&self) -> Option<(Option<String>, f64)> {
        let call = self.pending_transition.as_ref()?;
        let active = self.active.as_ref()?;
        let samples_per_beat = self.sample_rate * 60.0 / active.tempo;
        let t = &active.transport;
        let (state, wait) = match call {
            TransitionCall::Goto { state, timing } => (
                state.clone(),
                match timing {
                    Timing::Immediate => 0.0,
                    Timing::Bar => t.samples_to_next_bar(),
                    Timing::LoopEnd => t.samples_to_next_loop(),
                },
            ),
            TransitionCall::Fadeto { state, .. } => (state.clone(), t.samples_to_next_bar()),
        };
        Some((state, self.beat_clock + wait / samples_per_beat))
    }

    fn report_next(&mut self) {
        let next = self.next_transition();
        // 見込みの拍は時間とともに変わらないが、浮動小数の誤差で揺れないよう丸めて比べる
        let key = next.as_ref().map(|(s, b)| (s.clone(), (b * 1000.0).round() as i64));
        if key != self.reported_next {
            self.reported_next = key;
            self.events.push(EngineEvent::NextChanged { next });
        }
    }

    /// 短いフェードをかけて全停止する。
    pub fn hush(&mut self, fade_seconds: f64) {
        if self.active.is_none() && self.crossfade.is_none() {
            return;
        }
        let total = (fade_seconds.max(0.0) * self.sample_rate) as u64;
        if total == 0 {
            self.stop_all();
        } else {
            self.hush_fade = Some(HushFade { elapsed: 0, total });
        }
    }

    /// 即時に全停止し、バス（リバーブなど）の残響も切る。
    pub fn panic(&mut self) {
        self.stop_all();
        for (name, bus) in self.bus_defs.clone() {
            let Some(&idx) = self.bus_index.get(&name) else { continue };
            let mut build_ctx = graph::BuildCtx {
                sample_rate: self.sample_rate,
                tempo: self.tempo_default,
                bus_index: &self.bus_index,
                fns: &self.fn_defs,
                sample_cache: &mut self.sample_cache,
                samples: SampleLocator::new(self.base_dir.clone(), self.sample_dirs.clone()),
                gate_samples_hint: 0,
            };
            if let Ok(chain) = graph::build_pipeline(&bus.body, &self.globals, &mut build_ctx) {
                self.bus_runtimes[idx].chain = chain;
            }
            self.bus_runtimes[idx].input_accum = (0.0, 0.0);
        }
    }

    fn stop_all(&mut self) {
        let was_playing = self.active.is_some();
        self.active = None;
        self.crossfade = None;
        self.fade_in = None;
        self.pending_transition = None;
        self.hush_fade = None;
        self.report_next();
        if was_playing {
            self.events.push(EngineEvent::ActiveChanged { state: None, at_beat: self.beat_clock });
        }
    }

    /// 溜まった通知を取り出す。
    /// ホストがバッファごとに呼ぶ。位置が変わっていれば Position を、間隔が来ていれば Meters を足して返す
    pub fn drain_events(&mut self) -> Vec<EngineEvent> {
        let pos = self.active.as_ref().map(|a| (a.state_name.clone(), a.transport.loop_count(), a.transport.bar_in_loop(), a.loop_bars, a.tempo));
        if pos != self.reported_position {
            self.reported_position = pos.clone();
            let p = pos.map(|_| self.position_now());
            self.events.push(EngineEvent::Position(p.flatten()));
            self.since_clock = 0;
        }
        // 時計合わせ用に、1 秒ごとにも位置を送る（§10.1）
        self.since_clock += self.samples_total - self.clock_mark;
        self.clock_mark = self.samples_total;
        if self.active.is_some() && self.since_clock as f64 >= self.sample_rate {
            self.since_clock = 0;
            let p = self.position_now();
            self.events.push(EngineEvent::Position(p));
        }
        if self.samples_since_meter as f64 >= METER_INTERVAL * self.sample_rate {
            self.samples_since_meter = 0;
            let mut levels = vec![("master".to_string(), self.master_meter.take())];
            let insts = self.active.iter_mut().chain(self.crossfade.as_mut().map(|c| &mut c.old));
            for inst in insts {
                for (i, (d, _)) in inst.lanes.iter().enumerate() {
                    if let Some(m) = inst.lane_meters.get_mut(i) {
                        levels.push((format!("{}.{}", inst.state_name, d.name), m.take()));
                    }
                }
            }
            for (name, idx) in &self.bus_index {
                if let Some(b) = self.bus_runtimes.get_mut(*idx) {
                    levels.push((bus_mute_id(name), b.meter.take()));
                }
            }
            for (id, tap) in &self.taps {
                levels.push((id.clone(), tap.take(self.sample_rate)));
            }
            self.events.push(EngineEvent::Meters { time: self.samples_total as f64 / self.sample_rate, levels });
        }
        std::mem::take(&mut self.events)
    }

    fn start_transition(&mut self, action: TransitionCall) {
        let target_name = match &action {
            TransitionCall::Goto { state: Some(state), .. } => state.clone(),
            TransitionCall::Goto { state: None, .. } => {
                // 無名のステート（無音）へ：新しい音は鳴らさず、鳴っている音は自然にリリースさせて止まる（goto と同じ）
                if let Some(mut old) = self.active.take() {
                    old.tail_only = true;
                    old.mix_frozen = true;
                    let tail = old.tail_seconds().clamp(8.0, 300.0);
                    let safety_total = (tail * self.sample_rate) as u64;
                    self.crossfade = Some(Crossfade { old, elapsed: 0, total: safety_total, hard: true, incoming: false });
                }
                self.fade_in = None;
                self.pending_transition = None;
                self.report_next();
                self.events.push(EngineEvent::ActiveChanged { state: None, at_beat: self.beat_clock });
                return;
            }
            TransitionCall::Fadeto { state: Some(state), .. } => state.clone(),
            TransitionCall::Fadeto { state: None, time } => {
                // 無名のステート（無音）へ：今のステートをフェードアウトして、止まった状態になる
                if let Some(mut old) = self.active.take() {
                    let total = (graph::time_to_seconds(*time, old.tempo) * self.sample_rate).max(1.0) as u64;
                    old.mix_frozen = true;
                    self.crossfade = Some(Crossfade { old, elapsed: 0, total, hard: false, incoming: false });
                }
                self.fade_in = None;
                self.pending_transition = None;
                self.report_next();
                self.events.push(EngineEvent::ActiveChanged { state: None, at_beat: self.beat_clock });
                return;
            }
        };
        let Some(decl) = self.state_defs.get(&target_name).cloned() else {
            eprintln!("stater: unknown state '{}' in transition", target_name);
            return;
        };
        let new_inst = match self.instantiate_state(&decl) {
            Ok(i) => i,
            Err(e) => {
                eprintln!("stater: failed to start state '{}': {}", target_name, e);
                return;
            }
        };
        // フェードインの途中で切り替わったら、残りのフェードインはやめる（出ていく側の音量が跳ねないよう、遷移はフェードインが終わるまで待つ）
        self.fade_in = None;
        match action {
            TransitionCall::Goto { .. } => {
                if let Some(mut old) = self.active.take() {
                    old.tail_only = true;
                    // 長いリバーブは、残響が消えるまで待つ（上限 5 分。最後の 2 秒でフェードアウト）
                    let tail = old.tail_seconds().clamp(8.0, 300.0);
                    let safety_total = (tail * self.sample_rate) as u64;
                    self.crossfade = Some(Crossfade { old, elapsed: 0, total: safety_total, hard: true, incoming: true });
                }
                self.active = Some(new_inst);
            }
            TransitionCall::Fadeto { time, .. } => {
                if let Some(old) = self.active.take() {
                    let total = (graph::time_to_seconds(time, old.tempo) * self.sample_rate).max(1.0) as u64;
                    self.crossfade = Some(Crossfade { old, elapsed: 0, total, hard: false, incoming: true });
                }
                self.active = Some(new_inst);
            }
        }
        // 出ていくステートは、いまのミュート・ソロのまま鳴り終わる
        if let Some(c) = self.crossfade.as_mut() {
            c.old.mix_frozen = true;
        }
        // レーンのソロ・ミュートは次のステートに持ち越さない（ソロのまま移ると解除しづらいため）。
        // 次にそのステートに入るときは、元の音量で始まる
        let lane_mutes = self.muted.iter().any(|id| !id.starts_with("bus:"));
        if self.solo.is_some() || lane_mutes {
            self.solo = None;
            self.muted.retain(|id| id.starts_with("bus:"));
            self.events.push(EngineEvent::LaneMixCleared);
        }
        self.refresh_lane_targets();
        self.events.push(EngineEvent::ActiveChanged { state: Some(target_name.clone()), at_beat: self.beat_clock });
    }

    pub fn process_sample(&mut self) -> (f32, f32) {
        let ctx = NodeCtx { sample_rate: self.sample_rate };
        let mut sends: Vec<(usize, Stereo)> = Vec::new();
        let mut master: Stereo = (0.0, 0.0);

        let beat_len = match &self.active {
            Some(a) => a.transport.beat_len_samples,
            None => 60.0 / self.tempo_default.max(1.0) * self.sample_rate,
        };
        self.beat_clock += 1.0 / beat_len.max(1.0);
        self.samples_total += 1;

        let mut lanes_rebuilt = false;
        if let Some(active) = &mut self.active {
            let (bar_started, loop_started) = active.transport.tick();

            if bar_started {
                if let Some(new_on) = active.pending_control_update.take() {
                    active.on_clauses = new_on;
                }
                for ticket in active.pending_control_tickets.drain(..) {
                    self.events.push(EngineEvent::Applied { ticket, at_beat: self.beat_clock });
                }
            }
            if loop_started {
                for ticket in active.pending_lane_tickets.drain(..) {
                    self.events.push(EngineEvent::Applied { ticket, at_beat: self.beat_clock });
                }
                if let Some(new_decl) = active.pending_lane_update.take() {
                    if let Err(e) = rebuild_instance_lanes(
                        active,
                        &new_decl,
                        &self.fn_defs,
                        &self.bus_index,
                        &mut self.sample_cache,
                        &SampleLocator::new(self.base_dir.clone(), self.sample_dirs.clone()),
                        self.sample_rate,
                        &self.globals,
                    ) {
                        eprintln!("stater: hot reload rebuild failed for '{}': {}", active.state_name, e);
                    }
                    lanes_rebuilt = true;
                }
                let target_seconds = active.transport.loop_len_samples / self.sample_rate;
                let loop_count = active.transport.loop_count();
                for (_, lane) in active.lanes.iter_mut() {
                    match lane {
                        LaneRuntime::Continuous(chain) => chain.on_loop_restart(target_seconds),
                        LaneRuntime::Triggered(t) => t.on_loop_start(loop_count, &self.globals),
                    }
                }
            }

            let mut next_changed = false;
            if bar_started && self.pending_transition.is_none() {
                evaluate_on_clauses(active, &mut self.rng, &mut self.pending_transition);
                next_changed = self.pending_transition.is_some();
            }

            if self.crossfade.is_none() && self.fade_in.is_none() {
                if let Some(pt) = self.pending_transition.clone() {
                    let fire = match &pt {
                        TransitionCall::Goto { timing, .. } => match timing {
                            Timing::Immediate => true,
                            Timing::Bar => bar_started,
                            Timing::LoopEnd => loop_started,
                        },
                        TransitionCall::Fadeto { .. } => bar_started,
                    };
                    if fire {
                        self.pending_transition = None;
                        self.start_transition(pt);
                        next_changed = true;
                    }
                }
            }
            if next_changed {
                self.report_next();
            }
        }

        if lanes_rebuilt {
            // 追加されたレーンがミュート対象かもしれないので、目標値を計算し直す
            self.refresh_lane_targets();
        }

        if let Some(active) = &mut self.active {
            let sends_from = sends.len();
            let (l, r) = process_instance(
                active,
                &ctx,
                &mut sends,
                &self.globals,
                &self.fn_defs,
                &self.bus_index,
                &mut self.sample_cache,
                &SampleLocator::new(self.base_dir.clone(), self.sample_dirs.clone()),
                self.sample_rate,
            );
            // 入ってくる側の音量（fadeto のクロスフェードと、無名のステートからのフェードイン）。センドにもかける
            let mut g_in = 1.0f32;
            if let Some(cf) = &self.crossfade {
                if !cf.hard && cf.incoming {
                    let progress = (cf.elapsed as f64 / cf.total.max(1) as f64).min(1.0);
                    g_in = (progress * std::f64::consts::FRAC_PI_2).sin() as f32;
                }
            }
            if let Some(f) = &mut self.fade_in {
                let progress = (f.elapsed as f64 / f.total.max(1) as f64).min(1.0);
                g_in *= (progress * std::f64::consts::FRAC_PI_2).sin() as f32;
                f.elapsed += 1;
                if f.elapsed >= f.total {
                    self.fade_in = None;
                }
            }
            master.0 += l * g_in;
            master.1 += r * g_in;
            if g_in != 1.0 {
                for s in &mut sends[sends_from..] {
                    s.1 .0 *= g_in;
                    s.1 .1 *= g_in;
                }
            }
        }

        let mut clear_crossfade = false;
        if let Some(cf) = &mut self.crossfade {
            cf.old.transport.tick();
            let sends_from = sends.len();
            let (l, r) = process_instance(
                &mut cf.old,
                &ctx,
                &mut sends,
                &self.globals,
                &self.fn_defs,
                &self.bus_index,
                &mut self.sample_cache,
                &SampleLocator::new(self.base_dir.clone(), self.sample_dirs.clone()),
                self.sample_rate,
            );
            if cf.hard {
                let left = cf.total.saturating_sub(cf.elapsed) as f64 / self.sample_rate;
                let g = (left / 2.0).min(1.0) as f32;
                master.0 += l * g;
                master.1 += r * g;
                cf.elapsed += 1;
                if cf.old.all_voices_finished() || cf.elapsed >= cf.total {
                    clear_crossfade = true;
                }
            } else {
                let progress = (cf.elapsed as f64 / cf.total.max(1) as f64).min(1.0);
                let g_out = (progress * std::f64::consts::FRAC_PI_2).cos() as f32;
                master.0 += l * g_out;
                master.1 += r * g_out;
                for s in &mut sends[sends_from..] {
                    s.1 .0 *= g_out;
                    s.1 .1 *= g_out;
                }
                cf.elapsed += 1;
                if cf.elapsed >= cf.total {
                    clear_crossfade = true;
                }
            }
        }
        if clear_crossfade {
            self.crossfade = None;
        }

        // hush のフェードはステートの出力とセンドにだけかける（バスの残響は自然に減衰させる）
        let mut hush_gain = 1.0f32;
        if let Some(h) = &mut self.hush_fade {
            hush_gain = (1.0 - (h.elapsed as f64 / h.total.max(1) as f64).min(1.0)) as f32;
            master.0 *= hush_gain;
            master.1 *= hush_gain;
            h.elapsed += 1;
            if h.elapsed >= h.total {
                self.stop_all();
            }
        }

        for (idx, contrib) in sends {
            if let Some(b) = self.bus_runtimes.get_mut(idx) {
                b.input_accum.0 += contrib.0 * hush_gain;
                b.input_accum.1 += contrib.1 * hush_gain;
            }
        }
        let mut bus_sends: Vec<(usize, Stereo)> = Vec::new();
        let ramp = (1.0 / (MUTE_FADE_SECONDS * self.sample_rate)).min(1.0) as f32;
        for b in self.bus_runtimes.iter_mut() {
            let (l, r) = b.chain.process(&ctx, b.input_accum, &mut bus_sends);
            if b.gain < b.target {
                b.gain = (b.gain + ramp).min(b.target);
            } else if b.gain > b.target {
                b.gain = (b.gain - ramp).max(b.target);
            }
            let out = (l * b.gain, r * b.gain);
            b.meter.add(out);
            master.0 += out.0;
            master.1 += out.1;
            b.input_accum = (0.0, 0.0);
        }

        let out = (master.0.clamp(-1.0, 1.0), master.1.clamp(-1.0, 1.0));
        self.master_meter.add(out);
        for tap in self.taps.values() {
            tap.end_sample();
        }
        self.samples_since_meter += 1;
        out
    }

    pub fn active_state_name(&self) -> Option<&str> {
        self.active.as_ref().map(|a| a.state_name.as_str())
    }

    /// A cheap, clonable snapshot of the currently active state's playback
    /// position, meant to be read periodically from another thread.
    pub fn status(&self) -> Option<Status> {
        self.active.as_ref().map(|a| Status {
            state_name: a.state_name.clone(),
            loop_count: a.transport.loop_count(),
            bar: a.transport.bar_in_loop(),
            loop_bars: a.loop_bars,
            beat: a.transport.beat_in_bar(),
        })
    }
}
