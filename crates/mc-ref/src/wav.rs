//! WAV I/O and sample format conversion.

use anyhow::{bail, Context, Result};
use std::path::Path;

/// Sample rate of the firmware's audio path.
pub const SAMPLE_RATE: u32 = 48_000;

/// Float to 1.31 fixed point, saturating. NaN maps to 0.
pub fn f32_to_q31(x: f32) -> i32 {
    // f64 -> i32 `as` casts saturate
    (f64::from(x) * 2_147_483_648.0) as i32
}

pub fn q31_to_f32(x: i32) -> f32 {
    (f64::from(x) / 2_147_483_648.0) as f32
}

/// Reads a mono or stereo 48 kHz WAV as mono samples: a stereo frame becomes (L + R) / 2
/// (controller ruling 17), a mono sample is taken as is. The firmware's mono input mode uses only
/// the second input word of each frame (re/findings/audio-io.md), so a stereo file's channels
/// cannot be fed separately.
pub fn read_mono(path: &Path) -> Result<Vec<f32>> {
    let mut r =
        hound::WavReader::open(path).with_context(|| format!("opening {}", path.display()))?;
    let spec = r.spec();
    if spec.sample_rate != SAMPLE_RATE {
        bail!(
            "input sample rate is {} Hz; only {SAMPLE_RATE} Hz is supported",
            spec.sample_rate
        );
    }
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            if !(1..=32).contains(&spec.bits_per_sample) {
                bail!("unsupported bit depth {}", spec.bits_per_sample);
            }
            let scale = 2f64.powi(i32::from(spec.bits_per_sample) - 1);
            r.samples::<i32>()
                .map(|s| s.map(|v| (f64::from(v) / scale) as f32))
                .collect::<Result<_, _>>()?
        }
    };
    match spec.channels {
        1 => Ok(samples),
        2 => Ok(samples
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&[l, r]| (l + r) / 2.0)
            .collect()),
        n => bail!("unsupported channel count {n}; need mono or stereo"),
    }
}

/// Writes 48 kHz stereo 32-bit float WAV.
pub fn write_stereo(path: &Path, frames: &[[f32; 2]]) -> Result<()> {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(path, spec)
        .with_context(|| format!("creating {}", path.display()))?;
    for f in frames {
        w.write_sample(f[0])?;
        w.write_sample(f[1])?;
    }
    w.finalize()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn q31_saturates() {
        assert_eq!(f32_to_q31(1.5), i32::MAX);
        assert_eq!(f32_to_q31(-2.0), i32::MIN);
        assert_eq!(f32_to_q31(f32::NAN), 0);
    }

    fn write(p: &Path, channels: u16, samples: &[i16]) {
        let spec = hound::WavSpec {
            channels,
            sample_rate: SAMPLE_RATE,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(p, spec).unwrap();
        for &v in samples {
            w.write_sample(v).unwrap();
        }
        w.finalize().unwrap();
    }

    /// A mono file is read as is.
    #[test]
    fn mono_is_read_as_is() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("mono.wav");
        write(&p, 1, &[0, 16_384, -32_768, 123]);
        assert_eq!(read_mono(&p).unwrap(), [0.0, 0.5, -1.0, 123.0 / 32_768.0]);
    }

    /// A stereo frame is summed to (L + R) / 2.
    #[test]
    fn stereo_is_summed_to_mono() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("stereo.wav");
        write(
            &p,
            2,
            &[16_384, 0, 0, -16_384, 16_384, 16_384, -32_768, -32_768],
        );
        assert_eq!(read_mono(&p).unwrap(), [0.25, -0.25, 0.5, -1.0]);
    }

    #[test]
    fn q31_roundtrip() {
        assert_eq!(q31_to_f32(f32_to_q31(0.25)), 0.25);
        assert_eq!(q31_to_f32(i32::MIN), -1.0);
    }
}
