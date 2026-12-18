use crate::dsp::sample::SampleData;
use std::sync::Arc;

pub fn load_wav(path: &str) -> Result<Arc<SampleData>, String> {
    let (raw, channels, sample_rate) = match read_hound(path) {
        Ok(v) => v,
        // hound が受け付けない形（fmt チャンクの長さが 16/18/40 以外など。Dirt-Samples の mute, pluck）は自前で読む
        Err(e) => {
            let bytes = std::fs::read(path).map_err(|e| format!("failed to open '{}': {}", path, e))?;
            read_riff(&bytes).map_err(|e2| format!("failed to open '{}': {} ({})", path, e, e2))?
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

/// インターリーブされたサンプル列、チャンネル数、サンプルレート
type Decoded = (Vec<f32>, usize, f64);

fn read_hound(path: &str) -> Result<Decoded, String> {
    let mut reader = hound::WavReader::open(path).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().map(|s| s.unwrap_or(0.0)).collect(),
        hound::SampleFormat::Int => {
            let max = (1i64 << (spec.bits_per_sample - 1)) as f32;
            reader.samples::<i32>().map(|s| s.unwrap_or(0) as f32 / max).collect()
        }
    };
    Ok((raw, spec.channels as usize, spec.sample_rate as f64))
}

/// RIFF/WAVE を直接読む（PCM 8/16/24/32 ビット、浮動小数点 32/64 ビット、WAVE_FORMAT_EXTENSIBLE）
fn read_riff(b: &[u8]) -> Result<Decoded, String> {
    let u16le = |i: usize| -> Option<u16> { Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?)) };
    let u32le = |i: usize| -> Option<u32> { Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?)) };
    if b.get(0..4) != Some(b"RIFF") || b.get(8..12) != Some(b"WAVE") {
        return Err("not a RIFF/WAVE file".into());
    }
    let mut fmt: Option<(u16, usize, u32, u16)> = None;
    let mut data: Option<&[u8]> = None;
    let mut i = 12;
    while i + 8 <= b.len() {
        let id = &b[i..i + 4];
        let len = u32le(i + 4).unwrap_or(0) as usize;
        let body = &b[i + 8..(i + 8 + len).min(b.len())];
        if id == b"fmt " {
            let mut tag = u16le(i + 8).ok_or("short fmt")?;
            let channels = u16le(i + 10).ok_or("short fmt")? as usize;
            let rate = u32le(i + 12).ok_or("short fmt")?;
            let bits = u16le(i + 22).ok_or("short fmt")?;
            if tag == 0xFFFE && len >= 26 {
                tag = u16le(i + 8 + 24).ok_or("short fmt")?; // サブフォーマットの GUID の先頭
            }
            fmt = Some((tag, channels, rate, bits));
        } else if id == b"data" {
            data = Some(body);
        }
        i += 8 + len + (len & 1); // チャンクは偶数バイトに揃う
    }
    let (tag, channels, rate, bits) = fmt.ok_or("no fmt chunk")?;
    let data = data.ok_or("no data chunk")?;
    if channels == 0 {
        return Err("0 channels".into());
    }
    let raw: Vec<f32> = match (tag, bits) {
        (1, 8) => data.iter().map(|v| (*v as f32 - 128.0) / 128.0).collect(),
        (1, 16) => data.as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c) as f32 / 32768.0).collect(),
        (1, 24) => data.as_chunks::<3>().0.iter().map(|c| (i32::from_le_bytes([0, c[0], c[1], c[2]]) >> 8) as f32 / 8388608.0).collect(),
        (1, 32) => data.as_chunks::<4>().0.iter().map(|c| i32::from_le_bytes(*c) as f32 / 2147483648.0).collect(),
        (3, 32) => data.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect(),
        (3, 64) => data.as_chunks::<8>().0.iter().map(|c| f64::from_le_bytes(*c) as f32).collect(),
        _ => return Err(format!("unsupported WAV format (tag {tag}, {bits} bits)")),
    };
    Ok((raw, channels, rate as f64))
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

    #[test]
    fn reads_pcm_with_an_unusual_fmt_chunk_size() {
        // fmt チャンクが 20 バイト（PCM 16 ビット、ステレオ。Dirt-Samples の mute, pluck と同じ形）
        let mut b = Vec::new();
        let frames: [i16; 4] = [16384, -16384, 8192, 8192];
        let data: Vec<u8> = frames.iter().flat_map(|v| v.to_le_bytes()).collect();
        b.extend(b"RIFF");
        b.extend(((4 + 8 + 20 + 8 + data.len()) as u32).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(20u32.to_le_bytes());
        b.extend(1u16.to_le_bytes()); // PCM
        b.extend(2u16.to_le_bytes());
        b.extend(44100u32.to_le_bytes());
        b.extend((44100u32 * 4).to_le_bytes());
        b.extend(4u16.to_le_bytes());
        b.extend(16u16.to_le_bytes());
        b.extend([0u8; 4]);
        b.extend(b"data");
        b.extend((data.len() as u32).to_le_bytes());
        b.extend(&data);
        let path = std::env::temp_dir().join(format!("stater-fmt20-{}.wav", std::process::id()));
        std::fs::write(&path, &b).unwrap();
        let d = load_wav(path.to_str().unwrap()).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(d.sample_rate, 44100.0);
        assert_eq!(d.samples, vec![0.0, 0.25]);
    }
}
