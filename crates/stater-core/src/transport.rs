pub struct Transport {
    pub sample_rate: f64,
    pub tempo: f64,
    pub loop_bars: u32,
    pub elapsed_samples: u64,
    pub beat_len_samples: f64,
    pub bar_len_samples: f64,
    pub loop_len_samples: f64,
    next_bar_boundary: f64,
    next_loop_boundary: f64,
    bar_index: u64,
    loop_index: u64,
}

impl Transport {
    pub fn new(sample_rate: f64, tempo: f64, loop_bars: u32) -> Self {
        let loop_bars = loop_bars.max(1);
        let beat = 60.0 / tempo.max(1.0) * sample_rate;
        let bar = beat * 4.0;
        let loop_len = bar * loop_bars as f64;
        Transport {
            sample_rate,
            tempo,
            loop_bars,
            elapsed_samples: 0,
            beat_len_samples: beat,
            bar_len_samples: bar,
            loop_len_samples: loop_len,
            next_bar_boundary: bar,
            next_loop_boundary: loop_len,
            bar_index: 0,
            loop_index: 0,
        }
    }

    /// Advances by one sample. Returns (bar_just_started, loop_just_started).
    pub fn tick(&mut self) -> (bool, bool) {
        self.elapsed_samples += 1;
        let t = self.elapsed_samples as f64;
        let mut bar_started = false;
        let mut loop_started = false;
        if t >= self.next_bar_boundary {
            self.next_bar_boundary += self.bar_len_samples;
            self.bar_index += 1;
            bar_started = true;
        }
        if t >= self.next_loop_boundary {
            self.next_loop_boundary += self.loop_len_samples;
            self.loop_index += 1;
            loop_started = true;
        }
        (bar_started, loop_started)
    }

    pub fn loop_count(&self) -> u64 {
        self.loop_index
    }

    pub fn bar_in_loop(&self) -> u32 {
        (self.bar_index % self.loop_bars as u64) as u32
    }

    /// Current beat within the bar (0..4, 4/4 time).
    pub fn beat_in_bar(&self) -> u32 {
        if self.beat_len_samples <= 0.0 {
            return 0;
        }
        (((self.elapsed_samples as f64) / self.beat_len_samples) as u64 % 4) as u32
    }

    /// 次の小節頭（ステートの経過サンプル数で）
    pub fn next_bar_boundary_samples(&self) -> f64 {
        self.next_bar_boundary
    }

    /// 次の小節頭までのサンプル数
    pub fn samples_to_next_bar(&self) -> f64 {
        (self.next_bar_boundary - self.elapsed_samples as f64).max(0.0)
    }

    /// 次のループ境界までのサンプル数
    pub fn samples_to_next_loop(&self) -> f64 {
        (self.next_loop_boundary - self.elapsed_samples as f64).max(0.0)
    }

    pub fn elapsed_seconds(&self) -> f64 {
        self.elapsed_samples as f64 / self.sample_rate
    }
}
