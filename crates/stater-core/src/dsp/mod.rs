pub mod eg;
pub mod filter;
pub mod fx;
pub mod graph;
pub mod lfo;
pub mod meter;
pub mod osc;
pub mod ramp;
pub mod sample;
pub mod synth_fm;
pub mod synth_fx;
pub mod synth_presets;
pub mod synth_va;
pub mod util_nodes;

pub type Stereo = (f32, f32);

pub struct NodeCtx {
    pub sample_rate: f64,
}

pub trait Node: Send {
    fn process(&mut self, ctx: &NodeCtx, input: Stereo) -> Stereo;
    fn is_lifetime(&self) -> bool {
        false
    }
    fn finished(&self) -> bool {
        false
    }
    /// Called when the owning state instance's loop restarts, so tempo-synced
    /// generators (e.g. a synced sample loop) can re-align. `target_seconds`
    /// is the duration of one loop.
    fn on_loop_restart(&mut self, _target_seconds: f64) {}
    /// mono のレーン：鳴っているボイスに次の音を渡す（鍵盤を押したまま次の鍵盤へ）。
    /// 受け取れたら true（synth.va だけが受け取る）
    fn legato(&mut self, _hz: f64, _gate_samples: u64, _glide: f64, _sample_rate: f64) -> bool {
        false
    }
    /// mono のレーン：新しいボイスが、前の音の高さから `glide` 秒かけて移る
    fn glide_from(&mut self, _hz: f64, _glide: f64, _sample_rate: f64) {}
    /// 今鳴らしている音の高さ（Hz）。分からなければ None
    fn current_hz(&self) -> Option<f64> {
        None
    }
}

pub enum ParamSource {
    Const(f32),
    Dyn(Box<dyn Node>),
}

impl ParamSource {
    pub fn current(&mut self, ctx: &NodeCtx) -> f32 {
        match self {
            ParamSource::Const(v) => *v,
            ParamSource::Dyn(n) => n.process(ctx, (0.0, 0.0)).0,
        }
    }
}

/// A node that evaluates a dynamic parameter expression (arithmetic combination
/// of two sub-parameters) and returns it as a mono value duplicated to both channels.
pub struct ParamNode(pub ParamSource);
impl Node for ParamNode {
    fn process(&mut self, ctx: &NodeCtx, _input: Stereo) -> Stereo {
        let v = self.0.current(ctx);
        (v, v)
    }
}

pub enum MathOp {
    Add,
    Sub,
    Mul,
    Div,
}

/// Combines two dynamic parameter sources arithmetically, sample-by-sample.
pub struct MathNode {
    pub lhs: ParamSource,
    pub op: MathOp,
    pub rhs: ParamSource,
}
impl Node for MathNode {
    fn process(&mut self, ctx: &NodeCtx, _input: Stereo) -> Stereo {
        let l = self.lhs.current(ctx);
        let r = self.rhs.current(ctx);
        let v = match self.op {
            MathOp::Add => l + r,
            MathOp::Sub => l - r,
            MathOp::Mul => l * r,
            MathOp::Div => {
                if r.abs() < 1e-9 {
                    0.0
                } else {
                    l / r
                }
            }
        };
        (v, v)
    }
}

/// One step of a compiled signal chain. `Send` taps the current signal, scales it,
/// and routes it to a bus (identified by index into the program's bus table) while
/// passing the original signal through unchanged.
pub enum ChainStep {
    Node(Box<dyn Node>),
    Send { bus_idx: usize, amount: ParamSource },
}

#[derive(Default)]
pub struct Chain(pub Vec<ChainStep>);

impl Chain {
    /// Processes one sample through the chain, starting from `input` (ignored
    /// by leading generator nodes such as oscillators or sample players, but
    /// used as the real input by effect chains like buses). Any `send()`
    /// contributions encountered are appended to `sends_out` as (bus_idx, contribution).
    pub fn process(&mut self, ctx: &NodeCtx, input: Stereo, sends_out: &mut Vec<(usize, Stereo)>) -> Stereo {
        let mut sig: Stereo = input;
        for step in self.0.iter_mut() {
            match step {
                ChainStep::Node(n) => {
                    sig = n.process(ctx, sig);
                }
                ChainStep::Send { bus_idx, amount } => {
                    let amt = amount.current(ctx);
                    sends_out.push((*bus_idx, (sig.0 * amt, sig.1 * amt)));
                }
            }
        }
        sig
    }

    /// True once every lifetime-controlling node (EG, one-shot sample) in the
    /// chain has finished. A chain with no lifetime nodes never auto-finishes.
    pub fn finished(&self) -> bool {
        let mut has_lifetime = false;
        for step in &self.0 {
            if let ChainStep::Node(n) = step {
                if n.is_lifetime() {
                    has_lifetime = true;
                    if !n.finished() {
                        return false;
                    }
                }
            }
        }
        has_lifetime
    }

    fn nodes_mut(&mut self) -> impl Iterator<Item = &mut Box<dyn Node>> {
        self.0.iter_mut().filter_map(|s| match s {
            ChainStep::Node(n) => Some(n),
            ChainStep::Send { .. } => None,
        })
    }

    /// Node::legato をチェーンの中の最初に受け取ったノードへ
    pub fn legato(&mut self, hz: f64, gate_samples: u64, glide: f64, sample_rate: f64) -> bool {
        self.nodes_mut().any(|n| n.legato(hz, gate_samples, glide, sample_rate))
    }

    pub fn glide_from(&mut self, hz: f64, glide: f64, sample_rate: f64) {
        for n in self.nodes_mut() {
            n.glide_from(hz, glide, sample_rate);
        }
    }

    pub fn current_hz(&self) -> Option<f64> {
        self.0.iter().find_map(|s| match s {
            ChainStep::Node(n) => n.current_hz(),
            ChainStep::Send { .. } => None,
        })
    }

    pub fn on_loop_restart(&mut self, target_seconds: f64) {
        for step in self.0.iter_mut() {
            if let ChainStep::Node(n) = step {
                n.on_loop_restart(target_seconds);
            }
        }
    }
}
