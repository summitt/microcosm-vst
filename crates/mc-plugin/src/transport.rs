//! Host transport -> engine `BlockContext` clock.

use mc_dsp::engine::BlockContext;
use mc_dsp::{BLOCK, SAMPLE_RATE};

pub const DEFAULT_TEMPO: f64 = 120.0;
pub const JUMP_TOLERANCE_BEATS: f64 = 0.01;

/// Host transport sampled at the first frame of a host buffer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HostTransport {
    pub tempo: Option<f64>,
    pub beat: Option<f64>,
    pub playing: bool,
}

#[derive(Clone, Debug)]
pub struct TransportClock {
    tempo: f64,
    /// Beat of the next block's first sample, by the clock's own prediction.
    beat: f64,
    playing: bool,
    jumped: bool,
    anchored: bool,
}

impl Default for TransportClock {
    fn default() -> Self {
        Self::new()
    }
}

impl TransportClock {
    pub fn new() -> Self {
        Self { tempo: DEFAULT_TEMPO, beat: 0.0, playing: false, jumped: false, anchored: false }
    }

    /// `next_block_offset_s`: time from the host buffer's first input sample to the first input
    /// sample of the next engine block (may be negative).
    pub fn begin_buffer(&mut self, host: &HostTransport, next_block_offset_s: f64) {
        if let Some(t) = host.tempo.filter(|t| t.is_finite() && *t > 0.0) {
            self.tempo = t;
        }
        self.playing = host.playing && host.beat.is_some_and(f64::is_finite);
        if let (true, Some(b)) = (host.playing, host.beat.filter(|b| b.is_finite())) {
            let anchored = b + next_block_offset_s * self.tempo / 60.0;
            // Always follow the host's position (the prediction drifts under tempo
            // automation); a deviation beyond the tolerance is a jump (loop, locate).
            if !self.anchored || (anchored - self.beat).abs() > JUMP_TOLERANCE_BEATS {
                self.jumped = true;
                self.anchored = true;
            }
            self.beat = anchored;
        }
    }

    pub fn next_block(&mut self) -> BlockContext {
        let ctx = BlockContext {
            tempo_bpm: self.tempo,
            beat: self.beat,
            playing: self.playing,
            jumped: self.jumped,
        };
        self.jumped = false;
        self.beat += BLOCK as f64 * self.tempo / 60.0 / SAMPLE_RATE as f64;
        ctx
    }
}
