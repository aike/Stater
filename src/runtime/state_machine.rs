use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rand::rngs::SmallRng;
use rand::{Rng, SeedableRng};

use crate::ast::*;
use crate::engine::graph::{self, Env, EnvVal};
use crate::engine::sample::SampleData;
use crate::engine::{Chain, NodeCtx, Stereo};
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
    pub voices: Vec<Chain>,
}

pub enum LaneRuntime {
    Continuous(Chain),
    Triggered(TriggeredLaneState),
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
    pub tail_only: bool,
}

impl StateInstance {
    fn all_voices_finished(&self) -> bool {
        self.lanes.iter().all(|(_, l)| match l {
            LaneRuntime::Triggered(t) => t.voices.is_empty(),
            LaneRuntime::Continuous(_) => true,
        })
    }
}

struct BusRuntime {
    chain: Chain,
    input_accum: Stereo,
}

struct Crossfade {
    old: StateInstance,
    elapsed: u64,
    total: u64,
    hard: bool,
}

pub struct Engine {
    pub sample_rate: f64,
    tempo_default: f64,
    base_dir: PathBuf,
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
    pending_transition: Option<TransitionCall>,

    rng: SmallRng,
    executed_live: HashSet<(usize, u64)>,
}

fn live_command_key(lc: &LiveCommand) -> (usize, u64) {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    lc.source_text.hash(&mut hasher);
    (lc.line, hasher.finish())
}

fn eval_condition(expr: &Expr, loop_count: u64, bar: u32, elapsed: f64, rng: &mut SmallRng) -> f64 {
    match expr {
        Expr::Num(n) => *n,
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
            let lv = eval_condition(l, loop_count, bar, elapsed, rng);
            let rv = eval_condition(r, loop_count, bar, elapsed, rng);
            match op {
                BinOp::Add => lv + rv,
                BinOp::Sub => lv - rv,
                BinOp::Mul => lv * rv,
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
            let v = eval_condition(e, loop_count, bar, elapsed, rng);
            if v == 0.0 {
                1.0
            } else {
                0.0
            }
        }
        Expr::Neg(e) => -eval_condition(e, loop_count, bar, elapsed, rng),
        _ => 0.0,
    }
}

fn evaluate_on_clauses(inst: &StateInstance, rng: &mut SmallRng, pending: &mut Option<TransitionCall>) {
    let loop_count = inst.transport.loop_count();
    let bar = inst.transport.bar_in_loop();
    let elapsed = inst.transport.elapsed_seconds();
    for oc in &inst.on_clauses {
        let v = eval_condition(&oc.condition, loop_count, bar, elapsed, rng);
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
        LaneKind::Continuous(pipeline) => {
            let chain = graph::build_pipeline(pipeline, globals, build_ctx)?;
            Ok(LaneRuntime::Continuous(chain))
        }
        LaneKind::Triggered { pattern, rate, voice } => {
            let compiled = CompiledPattern::compile(pattern);
            let beats = graph::rate_literal_beats(rate.0, rate.1);
            let step_seconds = beats * 60.0 / tempo;
            let step_samples = (step_seconds * sample_rate).max(1.0);
            Ok(LaneRuntime::Triggered(TriggeredLaneState {
                pattern: compiled,
                step_samples,
                next_step_at: 0.0,
                step_index: 0,
                voice_pipeline: voice.clone(),
                voices: vec![],
            }))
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
    base_dir: &Path,
    sample_rate: f64,
    globals: &Env,
) -> Result<(), String> {
    let tempo = new_decl.tempo.unwrap_or(inst.tempo);
    let mut old_lanes = std::mem::take(&mut inst.lanes);
    let mut new_lanes = Vec::with_capacity(new_decl.lanes.len());

    for lane_decl in &new_decl.lanes {
        let pos = old_lanes
            .iter()
            .position(|(ld, _)| ld.name == lane_decl.name && format!("{:?}", ld) == format!("{:?}", lane_decl));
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
                base_dir: base_dir.to_path_buf(),
                gate_samples_hint: 0,
            };
            let runtime = build_one_lane(lane_decl, globals, &mut build_ctx, tempo, sample_rate)?;
            new_lanes.push((lane_decl.clone(), runtime));
        }
    }

    inst.loop_bars = new_decl.loop_bars;
    inst.on_clauses = new_decl.on_clauses.clone();
    inst.lanes = new_lanes;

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
    rng: &mut SmallRng,
    sends_out: &mut Vec<(usize, Stereo)>,
    globals: &Env,
    fn_defs: &HashMap<String, FnDecl>,
    bus_index: &HashMap<String, usize>,
    sample_cache: &mut HashMap<String, Arc<SampleData>>,
    base_dir: &Path,
    sample_rate: f64,
) -> Stereo {
    let mut mix: Stereo = (0.0, 0.0);
    let elapsed = inst.transport.elapsed_samples as f64;
    let tempo = inst.tempo;
    let tail_only = inst.tail_only;

    for (_, lane) in inst.lanes.iter_mut() {
        match lane {
            LaneRuntime::Continuous(chain) => {
                if tail_only {
                    continue;
                }
                let (l, r) = chain.process(ctx, (0.0, 0.0), sends_out);
                mix.0 += l;
                mix.1 += r;
            }
            LaneRuntime::Triggered(t) => {
                if !tail_only {
                    while elapsed >= t.next_step_at {
                        let tok = t.pattern.step_value(t.step_index, rng);
                        t.step_index += 1;
                        t.next_step_at += t.step_samples;
                        if !matches!(tok, PatternToken::Rest) {
                            let mut env = globals.clone();
                            match tok {
                                PatternToken::Pitch(p) => {
                                    env.insert("note".to_string(), EnvVal::Pitch(p));
                                    env.insert("vel".to_string(), EnvVal::Num(1.0));
                                }
                                PatternToken::Hit => {
                                    env.insert("vel".to_string(), EnvVal::Num(1.0));
                                }
                                PatternToken::Num(v) => {
                                    env.insert("vel".to_string(), EnvVal::Num(v));
                                }
                                PatternToken::Rest => unreachable!(),
                            }
                            let mut build_ctx = graph::BuildCtx {
                                sample_rate,
                                tempo,
                                bus_index,
                                fns: fn_defs,
                                sample_cache,
                                base_dir: base_dir.to_path_buf(),
                                gate_samples_hint: t.step_samples.max(1.0) as u64,
                            };
                            match graph::build_pipeline(&t.voice_pipeline, &env, &mut build_ctx) {
                                Ok(chain) => t.voices.push(chain),
                                Err(e) => eprintln!("stater: voice build error: {}", e),
                            }
                        }
                    }
                }
                t.voices.retain_mut(|v| {
                    let (l, r) = v.process(ctx, (0.0, 0.0), sends_out);
                    mix.0 += l;
                    mix.1 += r;
                    !v.finished()
                });
            }
        }
    }
    mix
}

impl Engine {
    pub fn new(program: &Program, base_dir: PathBuf, sample_rate: f64) -> Result<Engine, String> {
        let mut engine = Engine {
            sample_rate,
            tempo_default: program.tempo,
            base_dir,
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
            pending_transition: None,
            rng: SmallRng::from_entropy(),
            executed_live: HashSet::new(),
        };
        engine.apply_reload(program)?;
        let entry_name = engine.entry.clone().or_else(|| program.states.first().map(|s| s.name.clone()));
        let entry_name = entry_name.ok_or_else(|| "program has no states".to_string())?;
        let decl = engine
            .state_defs
            .get(&entry_name)
            .cloned()
            .ok_or_else(|| format!("entry state '{}' not found", entry_name))?;
        let inst = engine.instantiate_state(&decl)?;
        engine.active = Some(inst);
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
                base_dir: self.base_dir.clone(),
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
            tail_only: false,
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
                base_dir: self.base_dir.clone(),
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
                    base_dir: self.base_dir.clone(),
                    gate_samples_hint: 44100,
                };
                match &lane.kind {
                    LaneKind::Continuous(p) => {
                        graph::build_pipeline(p, &globals, &mut build_ctx)
                            .map_err(|e| format!("state '{}' lane '{}': {}", state.name, lane.name, e))?;
                    }
                    LaneKind::Triggered { voice, .. } => {
                        let mut env = globals.clone();
                        env.insert("note".to_string(), EnvVal::Pitch(Pitch { midi: 60 }));
                        env.insert("vel".to_string(), EnvVal::Num(1.0));
                        graph::build_pipeline(voice, &env, &mut build_ctx)
                            .map_err(|e| format!("state '{}' lane '{}' voice: {}", state.name, lane.name, e))?;
                    }
                }
            }
        }
        Ok(cache_clone)
    }

    /// Re-parses program applied: validates the whole program first (rejecting
    /// the reload atomically on any error), then merges definitions in,
    /// queuing structural changes to the currently active state for its next
    /// loop boundary, and firing any newly-added live commands.
    pub fn apply_reload(&mut self, program: &Program) -> Result<(), String> {
        let new_cache = self.validate_program(program)?;
        self.sample_cache = new_cache;

        for f in &program.fns {
            self.fn_defs.insert(f.name.clone(), f.clone());
        }

        for bus in &program.buses {
            let changed = match self.bus_defs.get(&bus.name) {
                Some(old) => format!("{:?}", old) != format!("{:?}", bus),
                None => true,
            };
            let next_idx = self.bus_runtimes.len();
            let idx = *self.bus_index.entry(bus.name.clone()).or_insert(next_idx);
            if idx == self.bus_runtimes.len() {
                self.bus_runtimes.push(BusRuntime { chain: Chain::default(), input_accum: (0.0, 0.0) });
            }
            if changed {
                let mut build_ctx = graph::BuildCtx {
                    sample_rate: self.sample_rate,
                    tempo: program.tempo,
                    bus_index: &self.bus_index,
                    fns: &self.fn_defs,
                    sample_cache: &mut self.sample_cache,
                    base_dir: self.base_dir.clone(),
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
        self.tempo_default = program.tempo;
        if self.entry.is_none() {
            self.entry = program.entry.clone();
        }

        for state in &program.states {
            let changed = match self.state_defs.get(&state.name) {
                Some(old) => format!("{:?}", old) != format!("{:?}", state),
                None => true,
            };
            self.state_defs.insert(state.name.clone(), state.clone());
            if changed {
                if let Some(active) = &mut self.active {
                    if active.state_name == state.name {
                        active.pending_lane_update = Some(state.clone());
                        active.pending_control_update = Some(state.on_clauses.clone());
                    }
                }
            }
        }

        for lc in &program.live_commands {
            let key = live_command_key(lc);
            if !self.executed_live.contains(&key) {
                self.executed_live.insert(key);
                self.pending_transition = Some(lc.action.clone());
            }
        }

        Ok(())
    }

    fn start_transition(&mut self, action: TransitionCall) {
        let target_name = match &action {
            TransitionCall::Goto { state, .. } => state,
            TransitionCall::Fadeto { state, .. } => state,
        };
        let Some(decl) = self.state_defs.get(target_name).cloned() else {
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
        match action {
            TransitionCall::Goto { .. } => {
                if let Some(mut old) = self.active.take() {
                    old.tail_only = true;
                    let safety_total = (8.0 * self.sample_rate) as u64;
                    self.crossfade = Some(Crossfade { old, elapsed: 0, total: safety_total, hard: true });
                }
                self.active = Some(new_inst);
            }
            TransitionCall::Fadeto { time, .. } => {
                if let Some(old) = self.active.take() {
                    let total = (graph::time_to_seconds(time, old.tempo) * self.sample_rate).max(1.0) as u64;
                    self.crossfade = Some(Crossfade { old, elapsed: 0, total, hard: false });
                }
                self.active = Some(new_inst);
            }
        }
    }

    pub fn process_sample(&mut self) -> (f32, f32) {
        let ctx = NodeCtx { sample_rate: self.sample_rate };
        let mut sends: Vec<(usize, Stereo)> = Vec::new();
        let mut master: Stereo = (0.0, 0.0);

        if let Some(active) = &mut self.active {
            let (bar_started, loop_started) = active.transport.tick();

            if bar_started {
                if let Some(new_on) = active.pending_control_update.take() {
                    active.on_clauses = new_on;
                }
            }
            if loop_started {
                if let Some(new_decl) = active.pending_lane_update.take() {
                    if let Err(e) = rebuild_instance_lanes(
                        active,
                        &new_decl,
                        &self.fn_defs,
                        &self.bus_index,
                        &mut self.sample_cache,
                        &self.base_dir,
                        self.sample_rate,
                        &self.globals,
                    ) {
                        eprintln!("stater: hot reload rebuild failed for '{}': {}", active.state_name, e);
                    }
                }
                let target_seconds = active.transport.loop_len_samples / self.sample_rate;
                for (_, lane) in active.lanes.iter_mut() {
                    if let LaneRuntime::Continuous(chain) = lane {
                        chain.on_loop_restart(target_seconds);
                    }
                }
            }

            if bar_started && self.pending_transition.is_none() {
                evaluate_on_clauses(active, &mut self.rng, &mut self.pending_transition);
            }

            if self.crossfade.is_none() {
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
                    }
                }
            }
        }

        if let Some(active) = &mut self.active {
            let (l, r) = process_instance(
                active,
                &ctx,
                &mut self.rng,
                &mut sends,
                &self.globals,
                &self.fn_defs,
                &self.bus_index,
                &mut self.sample_cache,
                &self.base_dir,
                self.sample_rate,
            );
            if let Some(cf) = &self.crossfade {
                if cf.hard {
                    master.0 += l;
                    master.1 += r;
                } else {
                    let progress = (cf.elapsed as f64 / cf.total.max(1) as f64).min(1.0);
                    let g_in = (progress * std::f64::consts::FRAC_PI_2).sin() as f32;
                    master.0 += l * g_in;
                    master.1 += r * g_in;
                }
            } else {
                master.0 += l;
                master.1 += r;
            }
        }

        let mut clear_crossfade = false;
        if let Some(cf) = &mut self.crossfade {
            cf.old.transport.tick();
            let (l, r) = process_instance(
                &mut cf.old,
                &ctx,
                &mut self.rng,
                &mut sends,
                &self.globals,
                &self.fn_defs,
                &self.bus_index,
                &mut self.sample_cache,
                &self.base_dir,
                self.sample_rate,
            );
            if cf.hard {
                master.0 += l;
                master.1 += r;
                cf.elapsed += 1;
                if cf.old.all_voices_finished() || cf.elapsed >= cf.total {
                    clear_crossfade = true;
                }
            } else {
                let progress = (cf.elapsed as f64 / cf.total.max(1) as f64).min(1.0);
                let g_out = (progress * std::f64::consts::FRAC_PI_2).cos() as f32;
                master.0 += l * g_out;
                master.1 += r * g_out;
                cf.elapsed += 1;
                if cf.elapsed >= cf.total {
                    clear_crossfade = true;
                }
            }
        }
        if clear_crossfade {
            self.crossfade = None;
        }

        for (idx, contrib) in sends {
            if let Some(b) = self.bus_runtimes.get_mut(idx) {
                b.input_accum.0 += contrib.0;
                b.input_accum.1 += contrib.1;
            }
        }
        let mut bus_sends: Vec<(usize, Stereo)> = Vec::new();
        for b in self.bus_runtimes.iter_mut() {
            let (l, r) = b.chain.process(&ctx, b.input_accum, &mut bus_sends);
            master.0 += l;
            master.1 += r;
            b.input_accum = (0.0, 0.0);
        }

        (master.0.clamp(-1.0, 1.0), master.1.clamp(-1.0, 1.0))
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
