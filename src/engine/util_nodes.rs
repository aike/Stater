use super::{Node, NodeCtx, ParamSource, Stereo};

pub struct Gain {
    pub amount: ParamSource,
}
impl Node for Gain {
    fn process(&mut self, ctx: &NodeCtx, input: Stereo) -> Stereo {
        let g = self.amount.current(ctx);
        (input.0 * g, input.1 * g)
    }
}

pub struct Pan {
    pub position: ParamSource,
}
impl Node for Pan {
    fn process(&mut self, ctx: &NodeCtx, input: Stereo) -> Stereo {
        let pos = self.position.current(ctx).clamp(-1.0, 1.0) as f64;
        let mono = (input.0 + input.1) as f64 * 0.5;
        let angle = (pos + 1.0) * 0.25 * std::f64::consts::PI;
        let gain_l = angle.cos();
        let gain_r = angle.sin();
        ((mono * gain_l) as f32, (mono * gain_r) as f32)
    }
}
