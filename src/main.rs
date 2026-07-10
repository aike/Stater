mod ast;
mod engine;
mod lexer;
mod parser;
mod pattern;
mod runtime;
mod status;
mod transport;
mod wav;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clap::Parser;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};

use status::StatusBar;

/// Stater: a state-oriented live coding language for generative music.
#[derive(Parser)]
#[command(name = "stater")]
struct Cli {
    /// Path to a .stater file to play. Edit and save it while running to hot-reload.
    file: PathBuf,

    /// Disable the live State/loop_count/bar/beat status line.
    #[arg(long)]
    no_status: bool,
}

fn main() {
    let cli = Cli::parse();
    if let Err(e) = run(cli) {
        eprintln!("stater: {}", e);
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> anyhow::Result<()> {
    let path = cli.file;
    let status_bar = Arc::new(StatusBar::new(!cli.no_status));
    let base_dir = path.parent().unwrap_or_else(|| std::path::Path::new(".")).to_path_buf();

    let src = std::fs::read_to_string(&path).map_err(|e| anyhow::anyhow!("failed to read '{}': {}", path.display(), e))?;
    let program = parser::parse_source(&src).map_err(|e| anyhow::anyhow!("parse error: {}", e))?;

    let host = cpal::default_host();
    let device = host.default_output_device().ok_or_else(|| anyhow::anyhow!("no audio output device found"))?;
    let supported_config = device.default_output_config()?;
    let sample_format = supported_config.sample_format();
    let channels = supported_config.channels() as usize;
    let sample_rate = supported_config.sample_rate().0 as f64;
    let stream_config: cpal::StreamConfig = supported_config.into();

    status_bar.log(&format!("stater: playing '{}'", path.display()));
    status_bar.log(&format!("stater: sample rate {} Hz, {} channel(s)", sample_rate, channels));

    let engine = runtime::Engine::new(&program, base_dir.clone(), sample_rate).map_err(|e| anyhow::anyhow!("engine init error: {}", e))?;
    status_bar.log(&format!("stater: entered state '{}'", engine.active_state_name().unwrap_or("<none>")));
    status_bar.log(&format!("stater: edit and save '{}' to hot-reload", path.display()));

    let latest_status = Arc::new(Mutex::new(engine.status()));

    let (tx, rx) = crossbeam_channel::unbounded::<ast::Program>();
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

    let stream = match sample_format {
        cpal::SampleFormat::F32 => build_stream::<f32>(&device, &stream_config, engine, rx, channels, status_bar.clone(), latest_status)?,
        cpal::SampleFormat::I16 => build_stream::<i16>(&device, &stream_config, engine, rx, channels, status_bar.clone(), latest_status)?,
        cpal::SampleFormat::U16 => build_stream::<u16>(&device, &stream_config, engine, rx, channels, status_bar.clone(), latest_status)?,
        other => return Err(anyhow::anyhow!("unsupported sample format: {:?}", other)),
    };
    stream.play()?;

    loop {
        std::thread::sleep(Duration::from_secs(3600));
    }
}

#[allow(clippy::too_many_arguments)]
fn build_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    mut engine: runtime::Engine,
    rx: crossbeam_channel::Receiver<ast::Program>,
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
            while let Ok(prog) = rx.try_recv() {
                match engine.apply_reload(&prog) {
                    Ok(()) => status_bar.log("stater: reloaded"),
                    Err(e) => status_bar.log(&format!("stater: reload rejected, keeping previous program: {}", e)),
                }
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
            if let Ok(mut g) = latest_status.lock() {
                *g = engine.status();
            }
        },
        move |err| eprintln!("stater: audio stream error: {}", err),
        None,
    )?;
    Ok(stream)
}

fn spawn_watcher(path: PathBuf, tx: crossbeam_channel::Sender<ast::Program>, status_bar: Arc<StatusBar>) {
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
                        let _ = tx.send(prog);
                    }
                    Err(e) => status_bar.log(&format!("stater: parse error, keeping previous program:\n  {}", e)),
                },
                Err(e) => status_bar.log(&format!("stater: failed to read '{}': {}", path.display(), e)),
            }
        }
    });
}
