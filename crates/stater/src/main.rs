mod samples_cmd;
mod server;
mod status;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clap::Parser;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};

use stater_core::lang::parser;
use stater_core::runtime;
use server::{AudioCmd, Snapshot};
use status::StatusBar;

/// Stater: a state-oriented live coding language for generative music.
#[derive(Parser)]
#[command(name = "stater")]
struct Cli {
    /// Path to a .stater file to play. Edit and save it while running to hot-reload.
    /// Not used with --serve.
    file: Option<PathBuf>,

    /// Wait for an editor (Live Coding Editor) on ws://127.0.0.1:<port>/lcp instead of playing a file.
    /// Nothing plays until the editor evaluates code.
    #[arg(long)]
    serve: bool,

    /// Port for --serve.
    #[arg(long, default_value_t = lcp::DEFAULT_PORT)]
    port: u16,

    /// Exit when stdin is closed. The editor uses this so the engine never outlives it.
    #[arg(long, hide = true)]
    exit_with_stdin: bool,

    /// Disable the live State/loop_count/bar/beat status line (always off with --serve).
    #[arg(long)]
    no_status: bool,
}

fn main() {
    // `stater samples ...` はファイルの再生とは別のコマンド（位置引数のファイルと区別するため先に見る）
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("samples") {
        if let Err(e) = samples_cmd::run(&args[2..]) {
            eprintln!("stater: {}", e);
            std::process::exit(1);
        }
        return;
    }
    let cli = Cli::parse();
    if let Err(e) = run(cli) {
        eprintln!("stater: {}", e);
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> anyhow::Result<()> {
    if cli.serve {
        if cli.file.is_some() {
            return Err(anyhow::anyhow!("--serve does not take a file; the editor sends the code"));
        }
        if cli.exit_with_stdin {
            std::thread::spawn(|| {
                use std::io::Read;
                let mut buf = [0u8; 64];
                let mut stdin = std::io::stdin();
                while matches!(stdin.read(&mut buf), Ok(n) if n > 0) {}
                std::process::exit(0);
            });
        }
        return run_serve(cli.port);
    }
    let Some(path) = cli.file else {
        return Err(anyhow::anyhow!("no file given (usage: stater <file.stater>, or stater --serve)"));
    };
    let status_bar = Arc::new(StatusBar::new(!cli.no_status));
    let base_dir = path.parent().unwrap_or_else(|| std::path::Path::new(".")).to_path_buf();

    let src = std::fs::read_to_string(&path).map_err(|e| anyhow::anyhow!("failed to read '{}': {}", path.display(), e))?;
    let program = parser::parse_source(&src).map_err(|e| anyhow::anyhow!("parse error: {}", e))?;

    let audio = AudioOut::open()?;
    let sample_rate = audio.sample_rate;
    let channels = audio.channels;

    status_bar.log(&format!("stater: playing '{}'", path.display()));
    status_bar.log(&format!("stater: sample rate {} Hz, {} channel(s)", sample_rate, channels));

    let engine = runtime::Engine::new(&program, base_dir.clone(), sample_rate).map_err(|e| anyhow::anyhow!("engine init error: {}", e))?;
    status_bar.log(&format!("stater: entered state '{}'", engine.active_state_name().unwrap_or("<none>")));
    status_bar.log(&format!("stater: edit and save '{}' to hot-reload", path.display()));

    let latest_status = Arc::new(Mutex::new(engine.status()));

    let (tx, rx) = crossbeam_channel::unbounded::<AudioCmd>();
    let (ev_tx, _ev_rx) = crossbeam_channel::unbounded();
    spawn_watcher(path, tx, status_bar.clone());

    if !cli.no_status {
        let status_bar = status_bar.clone();
        let latest_status = latest_status.clone();
        std::thread::spawn(move || loop {
            std::thread::sleep(Duration::from_millis(100));
            if let Ok(guard) = latest_status.lock() {
                if let Some(st) = guard.as_ref() {
                    status_bar.update(st);
                }
            }
        });
    }

    let stream = audio.start(engine, rx, ev_tx, status_bar.clone(), latest_status)?;
    let _ = channels;
    stream.play()?;

    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

/// エディタ連携モード：何も鳴らさずに待ち、lcp でコードを受け取る。
fn run_serve(port: u16) -> anyhow::Result<()> {
    let status_bar = Arc::new(StatusBar::new(false));
    let audio = AudioOut::open()?;
    status_bar.log(&format!("stater: sample rate {} Hz, {} channel(s)", audio.sample_rate, audio.channels));
    let engine = runtime::Engine::new_idle(PathBuf::from("."), audio.sample_rate);

    let (tx, rx) = crossbeam_channel::unbounded::<AudioCmd>();
    let (ev_tx, ev_rx) = crossbeam_channel::unbounded();
    let log_bar = status_bar.clone();
    server::spawn(port, tx, ev_rx, move |m| log_bar.log(m))?;

    let latest_status = Arc::new(Mutex::new(None));
    let stream = audio.start(engine, rx, ev_tx, status_bar.clone(), latest_status)?;
    stream.play()?;

    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

struct AudioOut {
    device: cpal::Device,
    config: cpal::StreamConfig,
    sample_format: cpal::SampleFormat,
    sample_rate: f64,
    channels: usize,
}

impl AudioOut {
    fn open() -> anyhow::Result<AudioOut> {
        let host = cpal::default_host();
        let device = host.default_output_device().ok_or_else(|| anyhow::anyhow!("no audio output device found"))?;
        let supported_config = device.default_output_config()?;
        let sample_format = supported_config.sample_format();
        let channels = supported_config.channels() as usize;
        let sample_rate = supported_config.sample_rate().0 as f64;
        Ok(AudioOut { device, config: supported_config.into(), sample_format, sample_rate, channels })
    }

    fn start(
        &self,
        engine: runtime::Engine,
        rx: crossbeam_channel::Receiver<AudioCmd>,
        ev_tx: crossbeam_channel::Sender<runtime::EngineEvent>,
        status_bar: Arc<StatusBar>,
        latest_status: Arc<Mutex<Option<runtime::Status>>>,
    ) -> anyhow::Result<cpal::Stream> {
        let (d, c, ch) = (&self.device, &self.config, self.channels);
        match self.sample_format {
            cpal::SampleFormat::F32 => build_stream::<f32>(d, c, engine, rx, ev_tx, ch, status_bar, latest_status),
            cpal::SampleFormat::I16 => build_stream::<i16>(d, c, engine, rx, ev_tx, ch, status_bar, latest_status),
            cpal::SampleFormat::U16 => build_stream::<u16>(d, c, engine, rx, ev_tx, ch, status_bar, latest_status),
            other => Err(anyhow::anyhow!("unsupported sample format: {:?}", other)),
        }
    }
}

fn handle_cmd(engine: &mut runtime::Engine, cmd: AudioCmd, status_bar: &StatusBar) {
    match cmd {
        AudioCmd::Reload(prog) => match engine.apply_reload(&prog) {
            Ok(_) => status_bar.log("stater: reloaded"),
            Err(e) => status_bar.log(&format!("stater: reload rejected, keeping previous program: {}", e)),
        },
        AudioCmd::Eval { program, ticket, start_candidates, control_values, base_dir, reply } => {
            if let Some(dir) = base_dir {
                engine.set_base_dir(dir);
            }
            let _ = reply.send(engine.apply_eval(&program, ticket, &start_candidates, &control_values));
        }
        AudioCmd::SetControl { id, value } => {
            engine.set_control(&id, &value);
        }
        AudioCmd::Mute { lane, muted } => engine.set_mute(&lane, muted),
        AudioCmd::Solo(lane) => engine.set_solo(lane),
        AudioCmd::Exec { call, reply } => {
            let _ = reply.send(engine.exec_command(call));
        }
        AudioCmd::Hush(fade) => engine.hush(fade),
        AudioCmd::Panic => engine.panic(),
        AudioCmd::Query { reply } => {
            let _ = reply.send(Snapshot { active: engine.active_state_name().map(|s| s.to_string()), beat: engine.beat() });
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    mut engine: runtime::Engine,
    rx: crossbeam_channel::Receiver<AudioCmd>,
    ev_tx: crossbeam_channel::Sender<runtime::EngineEvent>,
    channels: usize,
    status_bar: Arc<StatusBar>,
    latest_status: Arc<Mutex<Option<runtime::Status>>>,
) -> anyhow::Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let stream = device.build_output_stream(
        config,
        move |data: &mut [T], _info: &cpal::OutputCallbackInfo| {
            while let Ok(cmd) = rx.try_recv() {
                handle_cmd(&mut engine, cmd, &status_bar);
            }
            for frame in data.chunks_mut(channels) {
                let (l, r) = engine.process_sample();
                if channels == 1 {
                    frame[0] = T::from_sample(((l + r) * 0.5) as f32);
                } else {
                    for (i, sample) in frame.iter_mut().enumerate() {
                        let v = if i % 2 == 0 { l } else { r };
                        *sample = T::from_sample(v);
                    }
                }
            }
            for ev in engine.drain_events() {
                let _ = ev_tx.send(ev);
            }
            if let Ok(mut g) = latest_status.lock() {
                *g = engine.status();
            }
        },
        move |err| eprintln!("stater: audio stream error: {}", err),
        None,
    )?;
    Ok(stream)
}

fn spawn_watcher(path: PathBuf, tx: crossbeam_channel::Sender<AudioCmd>, status_bar: Arc<StatusBar>) {
    std::thread::spawn(move || {
        use notify::{RecursiveMode, Watcher};

        let (fs_tx, fs_rx) = std::sync::mpsc::channel();
        let mut watcher = match notify::recommended_watcher(move |res| {
            let _ = fs_tx.send(res);
        }) {
            Ok(w) => w,
            Err(e) => {
                status_bar.log(&format!("stater: failed to create file watcher: {}", e));
                return;
            }
        };
        let watch_dir = path.parent().unwrap_or_else(|| std::path::Path::new("."));
        if let Err(e) = watcher.watch(watch_dir, RecursiveMode::NonRecursive) {
            status_bar.log(&format!("stater: failed to watch '{}': {}", watch_dir.display(), e));
            return;
        }
        let canonical_target = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());

        for res in fs_rx {
            let event = match res {
                Ok(e) => e,
                Err(e) => {
                    status_bar.log(&format!("stater: watch error: {}", e));
                    continue;
                }
            };
            if !matches!(event.kind, notify::EventKind::Modify(_) | notify::EventKind::Create(_)) {
                continue;
            }
            let matches_target = event.paths.iter().any(|p| {
                p == &path || std::fs::canonicalize(p).map(|cp| cp == canonical_target).unwrap_or(false)
            });
            if !matches_target {
                continue;
            }
            std::thread::sleep(Duration::from_millis(80));
            match std::fs::read_to_string(&path) {
                Ok(src) => match parser::parse_source(&src) {
                    Ok(prog) => {
                        let _ = tx.send(AudioCmd::Reload(prog));
                    }
                    Err(e) => status_bar.log(&format!("stater: parse error, keeping previous program:\n  {}", e)),
                },
                Err(e) => status_bar.log(&format!("stater: failed to read '{}': {}", path.display(), e)),
            }
        }
    });
}
