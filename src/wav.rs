use crate::engine::sample::SampleData;
use std::sync::Arc;

pub fn load_wav(path: &str) -> Result<Arc<SampleData>, String> {
    let mut reader = hound::WavReader::open(path).map_err(|e| format!("failed to open '{}': {}", path, e))?;
    let spec = reader.spec();
    let channels = spec.channels as usize;
    let sample_rate = spec.sample_rate as f64;

    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader
            .samples::<f32>()
            .map(|s| s.unwrap_or(0.0))
            .collect(),
        hound::SampleFormat::Int => {
            let max = (1i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.unwrap_or(0) as f32 / max)
                .collect()
        }
    };

    let mono: Vec<f32> = if channels <= 1 {
        raw
    } else {
        raw.chunks(channels)
            .map(|frame| frame.iter().sum::<f32>() / channels as f32)
            .collect()
    };

    Ok(Arc::new(SampleData { samples: mono, sample_rate }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_a_stereo_wav_as_mono() {
        let path = std::env::temp_dir().join("stater_wav_roundtrip_test.wav");
        let spec = hound::WavSpec { channels: 2, sample_rate: 44100, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        {
            let mut writer = hound::WavWriter::create(&path, spec).unwrap();
            for i in 0..100i16 {
                writer.write_sample(i).unwrap(); // left
                writer.write_sample(-i).unwrap(); // right -> should average to ~0
            }
            writer.finalize().unwrap();
        }

        let data = load_wav(path.to_str().unwrap()).expect("load_wav should succeed");
        assert_eq!(data.samples.len(), 100);
        assert_eq!(data.sample_rate, 44100.0);
        for s in &data.samples {
            assert!(s.abs() < 1e-6, "left/right averaged to non-zero: {}", s);
        }

        let _ = std::fs::remove_file(&path);
    }
}
