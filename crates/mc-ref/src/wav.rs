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

/// Reads a mono or stereo 48 kHz WAV as stereo frames (mono is duplicated to both channels).
pub fn read_stereo(path: &Path) -> Result<Vec<[f32; 2]>> {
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
        1 => Ok(samples.iter().map(|&s| [s, s]).collect()),
        2 => Ok(samples.as_chunks::<2>().0.to_vec()),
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

    #[test]
    fn q31_roundtrip() {
        assert_eq!(q31_to_f32(f32_to_q31(0.25)), 0.25);
        assert_eq!(q31_to_f32(i32::MIN), -1.0);
    }
}
