use super::{Node, NodeCtx, Stereo};

pub enum EgKind {
    Adsr { attack: f64, decay: f64, sustain: f64, release: f64, gate_samples: u64 },
    Ar { attack: f64, release: f64 },
    Perc { decay: f64 },
}

pub struct Eg {
    kind: EgKind,
    elapsed: u64,
    attack_end: f64,
    decay_end: f64,
    sustain_end: f64,
    release_end: f64,
    sustain_level: f64,
    initialized: bool,
}

impl Eg {
    pub fn new(kind: EgKind) -> Self {
        Eg {
            kind,
            elapsed: 0,
            attack_end: 0.0,
            decay_end: 0.0,
            sustain_end: 0.0,
            release_end: 0.0,
            sustain_level: 0.0,
            initialized: false,
        }
    }

    fn ensure_init(&mut self, sr: f64) {
        if self.initialized {
            return;
        }
        self.initialized = true;
        match &self.kind {
            EgKind::Adsr { attack, decay, sustain, release, gate_samples } => {
                self.attack_end = attack.max(0.0) * sr;
                self.decay_end = self.attack_end + decay.max(0.0) * sr;
                self.sustain_end = self.decay_end.max(*gate_samples as f64);
                self.release_end = self.sustain_end + release.max(0.0) * sr;
                self.sustain_level = sustain.clamp(0.0, 1.0);
            }
            EgKind::Ar { attack, release } => {
                self.attack_end = attack.max(0.0) * sr;
                self.release_end = self.attack_end + release.max(0.001) * sr;
            }
            EgKind::Perc { decay } => {
                self.release_end = decay.max(0.001) * sr;
            }
        }
    }

    fn value(&self) -> f32 {
        let t = self.elapsed as f64;
        match &self.kind {
            EgKind::Adsr { .. } => {
                if t < self.attack_end {
                    if self.attack_end <= 0.0 {
                        1.0
                    } else {
                        (t / self.attack_end) as f32
                    }
                } else if t < self.decay_end {
                    let span = (self.decay_end - self.attack_end).max(1.0);
                    let frac = (t - self.attack_end) / span;
                    (1.0 + (self.sustain_level - 1.0) * frac) as f32
                } else if t < self.sustain_end {
                    self.sustain_level as f32
                } else if t < self.release_end {
                    let span = (self.release_end - self.sustain_end).max(1.0);
                    let frac = (t - self.sustain_end) / span;
                    (self.sustain_level * (1.0 - frac)) as f32
                } else {
                    0.0
                }
            }
            EgKind::Ar { .. } => {
                if t < self.attack_end {
                    if self.attack_end <= 0.0 {
                        1.0
                    } else {
                        (t / self.attack_end) as f32
                    }
                } else if t < self.release_end {
                    let span = (self.release_end - self.attack_end).max(1.0);
                    let frac = (t - self.attack_end) / span;
                    (1.0 - frac) as f32
                } else {
                    0.0
                }
            }
            EgKind::Perc { .. } => {
                if t >= self.release_end {
                    0.0
                } else {
                    let frac = t / self.release_end;
                    (-5.0 * frac).exp() as f32
                }
            }
        }
    }

    fn is_done(&self) -> bool {
        let end = match &self.kind {
            EgKind::Adsr { .. } => self.release_end,
            EgKind::Ar { .. } => self.release_end,
            EgKind::Perc { .. } => self.release_end,
        };
        self.elapsed as f64 >= end
    }
}

impl Node for Eg {
    fn process(&mut self, ctx: &NodeCtx, input: Stereo) -> Stereo {
        self.ensure_init(ctx.sample_rate);
        let v = self.value();
        self.elapsed += 1;
        (input.0 * v, input.1 * v)
    }

    fn is_lifetime(&self) -> bool {
        true
    }

    fn finished(&self) -> bool {
        self.initialized && self.is_done()
    }
}
