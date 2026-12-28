//! WAV decoding.
//!
//! Integer PCM samples are returned as raw integer values in float64.
//! A 16-bit sample of `-32768` becomes `-32768.0`, not `-1.0`. The host
//! does not divide by `2^(bits-1)` or by `2^bits`. Float32 and float64
//! samples are returned as stored. The sample rate comes from the `fmt `
//! chunk.

use crate::import_error::ImportError;

#[derive(Clone, Debug)]
pub struct WavData {
    pub sample_rate_hz: f64,
    pub channels: Vec<Vec<f64>>,
    pub dtype: String,
    pub integer_extremes: Option<(f64, f64)>,
}

pub fn parse_wav(bytes: &[u8], max_values: u64) -> Result<WavData, ImportError> {
    if bytes.len() < 12 {
        return Err(ImportError::Truncated {
            reason: "WAV header is incomplete".into(),
        });
    }
    if &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return Err(ImportError::Malformed {
            reason: "file is not a RIFF/WAVE file".into(),
        });
    }
    let mut offset = 12_usize;
    let mut fmt = None;
    let mut data = None;
    while offset + 8 <= bytes.len() {
        let id = &bytes[offset..offset + 4];
        let size = u32::from_le_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]) as usize;
        let start = offset + 8;
        let end = start.checked_add(size).ok_or(ImportError::Malformed {
            reason: "WAV chunk size overflows".into(),
        })?;
        if end > bytes.len() {
            return Err(ImportError::Truncated {
                reason: "WAV chunk is incomplete".into(),
            });
        }
        if id == b"fmt " {
            fmt = Some(parse_fmt(&bytes[start..end])?);
        } else if id == b"data" {
            data = Some(&bytes[start..end]);
        }
        offset = end + (size % 2); // chunks are word-aligned
    }
    let fmt = fmt.ok_or(ImportError::Malformed {
        reason: "WAV file has no fmt chunk".into(),
    })?;
    let data = data.ok_or(ImportError::Malformed {
        reason: "WAV file has no data chunk".into(),
    })?;
    if fmt.block_align == 0 || fmt.channels == 0 {
        return Err(ImportError::Malformed {
            reason: "WAV fmt chunk has a zero channel count or block align".into(),
        });
    }
    let bytes_per_sample = usize::from(fmt.bits_per_sample / 8);
    let expected_align = usize::from(fmt.channels)
        .checked_mul(bytes_per_sample)
        .ok_or(ImportError::Malformed {
            reason: "WAV block align overflows".into(),
        })?;
    if fmt.block_align != expected_align {
        return Err(ImportError::Malformed {
            reason: format!(
                "WAV block_align {} does not equal channels {} times {} bytes per sample",
                fmt.block_align, fmt.channels, bytes_per_sample
            ),
        });
    }
    if data.len() % fmt.block_align != 0 {
        return Err(ImportError::Malformed {
            reason: "WAV data length is not a multiple of the block align".into(),
        });
    }
    let n_frames = (data.len() / fmt.block_align) as u64;
    let requested =
        n_frames
            .checked_mul(u64::from(fmt.channels))
            .ok_or(ImportError::Malformed {
                reason: "WAV value count overflows".into(),
            })?;
    if requested > max_values {
        return Err(ImportError::OverLimit {
            requested,
            allowed: max_values,
        });
    }
    if u64::from(fmt.channels) > max_values {
        return Err(ImportError::OverLimit {
            requested: u64::from(fmt.channels),
            allowed: max_values,
        });
    }
    let n_channels = usize::from(fmt.channels);
    let n_frames_usize = data.len() / fmt.block_align;
    let mut channels = vec![Vec::with_capacity(n_frames_usize); n_channels];
    let bytes_per_sample = fmt.bits_per_sample as usize / 8;
    for frame in 0..n_frames_usize {
        let base = frame * fmt.block_align;
        for (ch, channel) in channels.iter_mut().enumerate() {
            let start = base + ch * bytes_per_sample;
            let sample = decode_sample(&fmt, &data[start..start + bytes_per_sample])?;
            channel.push(sample);
        }
    }
    Ok(WavData {
        sample_rate_hz: f64::from(fmt.sample_rate),
        channels,
        dtype: fmt.dtype_name,
        integer_extremes: fmt.integer_extremes,
    })
}

struct Fmt {
    audio_format: u16,
    channels: u16,
    sample_rate: u32,
    block_align: usize,
    bits_per_sample: u16,
    dtype_name: String,
    integer_extremes: Option<(f64, f64)>,
}

fn parse_fmt(chunk: &[u8]) -> Result<Fmt, ImportError> {
    if chunk.len() < 16 {
        return Err(ImportError::Truncated {
            reason: "WAV fmt chunk is shorter than 16 bytes".into(),
        });
    }
    let mut audio_format = u16::from_le_bytes([chunk[0], chunk[1]]);
    let channels = u16::from_le_bytes([chunk[2], chunk[3]]);
    let sample_rate = u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]);
    let block_align = u16::from_le_bytes([chunk[12], chunk[13]]) as usize;
    let bits_per_sample = u16::from_le_bytes([chunk[14], chunk[15]]);
    if audio_format == 0xFFFE {
        if chunk.len() < 40 {
            return Err(ImportError::Truncated {
                reason: "WAV extensible fmt chunk is incomplete".into(),
            });
        }
        audio_format = u16::from_le_bytes([chunk[24], chunk[25]]);
    }
    let (dtype_name, integer_extremes) = match (audio_format, bits_per_sample) {
        (1, 16) => (
            "pcm_i16".into(),
            Some((f64::from(i16::MIN), f64::from(i16::MAX))),
        ),
        (1, 24) => ("pcm_i24".into(), Some((-8_388_608.0, 8_388_607.0))),
        (1, 32) => (
            "pcm_i32".into(),
            Some((f64::from(i32::MIN), f64::from(i32::MAX))),
        ),
        (3, 32) => ("float32".into(), None),
        (3, 64) => ("float64".into(), None),
        _ => {
            return Err(ImportError::Unsupported {
                reason: format!(
                    "WAV format {audio_format} with {bits_per_sample} bits is not supported"
                ),
            });
        }
    };
    if sample_rate == 0 {
        return Err(ImportError::MissingSampleRate {
            needed: "the WAV fmt chunk stores a sample rate of 0".into(),
        });
    }
    Ok(Fmt {
        audio_format,
        channels,
        sample_rate,
        block_align,
        bits_per_sample,
        dtype_name,
        integer_extremes,
    })
}

fn decode_sample(fmt: &Fmt, raw: &[u8]) -> Result<f64, ImportError> {
    match (fmt.audio_format, fmt.bits_per_sample) {
        (1, 16) => Ok(f64::from(i16::from_le_bytes([raw[0], raw[1]]))),
        (1, 24) => {
            let mut value =
                i32::from(raw[0]) | (i32::from(raw[1]) << 8) | (i32::from(raw[2]) << 16);
            if value & 0x80_0000 != 0 {
                value |= !0xff_ffff;
            }
            Ok(f64::from(value))
        }
        (1, 32) => Ok(f64::from(i32::from_le_bytes([
            raw[0], raw[1], raw[2], raw[3],
        ]))),
        (3, 32) => Ok(f32::from_bits(u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]])) as f64),
        (3, 64) => Ok(f64::from_bits(u64::from_le_bytes([
            raw[0], raw[1], raw[2], raw[3], raw[4], raw[5], raw[6], raw[7],
        ]))),
        _ => Err(ImportError::Unsupported {
            reason: "WAV sample format is not supported".into(),
        }),
    }
}

/// Build a minimal PCM WAV for tests.
#[cfg(test)]
pub fn write_pcm16_mono(sample_rate: u32, samples: &[i16]) -> Vec<u8> {
    let data_len = samples.len() * 2;
    let mut out = Vec::new();
    out.extend_from_slice(b"RIFF");
    let riff_size = 36 + data_len as u32;
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    let byte_rate = sample_rate * 2;
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&2_u16.to_le_bytes());
    out.extend_from_slice(&16_u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data_len as u32).to_le_bytes());
    for sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    out
}
