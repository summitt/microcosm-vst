//! Streaming fixed-ratio resampler: a thin wrapper around rubato's `SincFixedIn`.
//!
//! Frames go in with [`StreamResampler::push`] in any amount and come out with
//! [`StreamResampler::pop`]. Everything is allocated in `new`.

use rubato::sinc_interpolator::{ScalarInterpolator, SincInterpolator};
use rubato::{Resampler, SincFixedIn, SincInterpolationType, WindowFunction};

/// Input frames per rubato call.
pub const CHUNK: usize = 64;
const SINC_LEN: usize = 128;
const CUTOFF: f32 = 0.95;
const OVERSAMPLING: usize = 256;
/// Output chunks the output ring can hold. `push` of up to [`CHUNK`] frames completes at
/// most one chunk, so callers that pop after every such push never come near this.
const RING_CHUNKS: usize = 4;

/// Shifts rubato's sinc table lookup by one sub-sample step.
///
/// rubato 0.16 centres sub-index `s` at `(s + 1) / oversampling` past the integer
/// position, so every resampler would add a constant `1 / oversampling` input-frame lag.
/// Looking up `s - 1` instead makes the stream exactly time-aligned (see `delay_frames`),
/// which lets the host adapter report an exact integer latency.
struct Centred(Box<dyn SincInterpolator<f32>>);

impl SincInterpolator<f32> for Centred {
    fn get_sinc_interpolated(&self, wave: &[f32], index: usize, subindex: usize) -> f32 {
        match subindex {
            0 => self
                .0
                .get_sinc_interpolated(wave, index - 1, self.0.nbr_sincs() - 1),
            s => self.0.get_sinc_interpolated(wave, index, s - 1),
        }
    }
    fn len(&self) -> usize {
        self.0.len()
    }
    fn nbr_sincs(&self) -> usize {
        self.0.nbr_sincs()
    }
}

fn make_interpolator(cutoff: f32) -> Box<dyn SincInterpolator<f32>> {
    #[cfg(target_arch = "aarch64")]
    {
        use rubato::sinc_interpolator::sinc_interpolator_neon::NeonInterpolator;
        if let Ok(i) = NeonInterpolator::<f32>::new(
            SINC_LEN,
            OVERSAMPLING,
            cutoff,
            WindowFunction::BlackmanHarris2,
        ) {
            return Box::new(i);
        }
    }
    Box::new(ScalarInterpolator::<f32>::new(
        SINC_LEN,
        OVERSAMPLING,
        cutoff,
        WindowFunction::BlackmanHarris2,
    ))
}

pub struct StreamResampler {
    inner: SincFixedIn<f32>,
    ratio: f64,
    channels: usize,
    /// Planar input chunk being filled.
    input: Vec<Vec<f32>>,
    filled: usize,
    /// Planar rubato output scratch.
    scratch: Vec<Vec<f32>>,
    /// Output ring of interleaved frames.
    ring: Vec<[f32; 2]>,
    read: usize,
    len: usize,
}

impl StreamResampler {
    /// `channels` is 1 (left channel in, duplicated on the way out) or 2.
    pub fn new(from_hz: u32, to_hz: u32, channels: usize) -> Self {
        assert!(channels == 1 || channels == 2, "channels must be 1 or 2");
        let ratio = to_hz as f64 / from_hz as f64;
        // rubato scales the cutoff to the lower of the two Nyquist rates the same way.
        let cutoff = if ratio >= 1.0 {
            CUTOFF
        } else {
            CUTOFF * ratio as f32
        };
        let inner = SincFixedIn::new_with_interpolator(
            ratio,
            1.0,
            SincInterpolationType::Linear,
            Box::new(Centred(make_interpolator(cutoff))),
            CHUNK,
            channels,
        )
        .expect("valid resampler configuration");
        let out_max = inner.output_frames_max();
        Self {
            inner,
            ratio,
            channels,
            input: vec![vec![0.0; CHUNK]; channels],
            filled: 0,
            scratch: vec![vec![0.0; out_max]; channels],
            ring: vec![[0.0; 2]; RING_CHUNKS * out_max],
            read: 0,
            len: 0,
        }
    }

    pub fn push(&mut self, frames: &[[f32; 2]]) {
        for f in frames {
            for (ch, buf) in self.input.iter_mut().enumerate() {
                buf[self.filled] = f[ch];
            }
            self.filled += 1;
            if self.filled == CHUNK {
                self.filled = 0;
                self.run_chunk();
            }
        }
    }

    fn run_chunk(&mut self) {
        let (_, produced) = self
            .inner
            .process_into_buffer(&self.input, &mut self.scratch, None)
            .expect("buffers sized in new");
        let cap = self.ring.len();
        debug_assert!(self.len + produced <= cap, "resampler output ring overflow");
        for i in 0..produced.min(cap - self.len) {
            let l = self.scratch[0][i];
            let r = if self.channels == 2 {
                self.scratch[1][i]
            } else {
                l
            };
            self.ring[(self.read + self.len) % cap] = [l, r];
            self.len += 1;
        }
    }

    /// Moves up to `out.len()` frames out; returns how many.
    pub fn pop(&mut self, out: &mut [[f32; 2]]) -> usize {
        let n = out.len().min(self.len);
        let cap = self.ring.len();
        for o in &mut out[..n] {
            *o = self.ring[self.read];
            self.read = (self.read + 1) % cap;
        }
        self.len -= n;
        n
    }

    /// Group delay in output frames: output frame `m` carries the input signal at input time
    /// `(m - delay_frames) / ratio`. Derived from rubato 0.16's `SincFixedIn` indexing (first
    /// output at position `1 / ratio`, interpolated one input frame early, exactly centred
    /// thanks to [`Centred`]) and checked by a sine-phase unit test. It is negative when
    /// downsampling; the data still only comes out after enough input has been pushed.
    pub fn delay_frames(&self) -> f64 {
        self.ratio - 1.0
    }

    /// Upper bound, in input frames, on how far the input pushed so far must run ahead of an
    /// output frame's input time before `pop` can return that frame: half the sinc, rubato's
    /// end-of-chunk guard and one whole chunk of buffering.
    pub fn production_lag_frames(&self) -> f64 {
        (SINC_LEN / 2 + CHUNK + 2) as f64 + (1.0 / self.ratio).ceil()
    }

    pub fn reset(&mut self) {
        self.inner.reset();
        self.filled = 0;
        self.read = 0;
        self.len = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fits `y[m] = sin(w * (m - d))` and returns `d`.
    fn measured_delay(from: u32, to: u32) -> f64 {
        let mut rs = StreamResampler::new(from, to, 1);
        let f = 0.01 * from.min(to) as f64;
        let mut y = Vec::new();
        let mut out = [[0.0; 2]; 256];
        for k in 0..400 * CHUNK {
            let s = (2.0 * std::f64::consts::PI * f * k as f64 / from as f64).sin() as f32;
            rs.push(&[[s, s]]);
            let n = rs.pop(&mut out);
            y.extend(out[..n].iter().map(|v| v[0] as f64));
        }
        let w = 2.0 * std::f64::consts::PI * f / to as f64;
        let (mut ss, mut sc, mut cc, mut ys, mut yc) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for (m, v) in y.iter().enumerate().skip(2000) {
            let (s, c) = (w * m as f64).sin_cos();
            ss += s * s;
            sc += s * c;
            cc += c * c;
            ys += v * s;
            yc += v * c;
        }
        let det = ss * cc - sc * sc;
        let a = (ys * cc - yc * sc) / det;
        let b = (yc * ss - ys * sc) / det;
        (-b).atan2(a) / w
    }

    #[test]
    fn delay_frames_matches_measured_phase() {
        for (from, to) in [
            (44_100, 48_000),
            (48_000, 44_100),
            (96_000, 48_000),
            (48_000, 96_000),
        ] {
            let rs = StreamResampler::new(from, to, 1);
            let d = measured_delay(from, to);
            assert!(
                (d - rs.delay_frames()).abs() < 1e-3,
                "{from}->{to}: measured {d}, reported {}",
                rs.delay_frames()
            );
        }
    }

    #[test]
    fn stereo_channels_stay_separate() {
        let mut rs = StreamResampler::new(44_100, 48_000, 2);
        let frames: Vec<[f32; 2]> = (0..CHUNK * 8).map(|_| [0.5, -0.25]).collect();
        let mut out = [[0.0; 2]; 1024];
        let mut got = 0;
        for c in frames.chunks(CHUNK) {
            rs.push(c);
            got += rs.pop(&mut out[got..]);
        }
        assert!(got > 300);
        let [l, r] = out[got - 1];
        assert!((l - 0.5).abs() < 1e-3 && (r + 0.25).abs() < 1e-3, "{l} {r}");
    }
}
