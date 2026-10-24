//! Host adapter: runs the 48 kHz / 16-frame engine inside a host running at any rate and
//! buffer size, with constant reported latency, mono input sum, gains and bypass.
//!
//! Chain: input gain -> sanitise -> mono sum -> host->48 kHz -> 16-frame blocks -> engine
//! (output optionally ×−1) -> 48 kHz->host -> latency FIFO -> bypass crossfade -> output gain.
//! Bypass is buffered and level-preserving: the output crossfade and the engine-input fade
//! are sequenced (see `step`) so the latency of the engine path never leaves a gap.
//! Everything is allocated in [`HostAdapter::new`]; `process` is real-time safe.

use crate::resample::StreamResampler;
use crate::transport::{HostTransport, TransportClock, DEFAULT_TEMPO};
use mc_dsp::{Actions, BlockContext, ControlState, Engine, EngineStatus, BLOCK, SAMPLE_RATE};

/// Bypass crossfade length in host samples.
pub const BYPASS_RAMP: usize = 480;
/// Extra frames, beyond the latency, the output waits after the engine input is back at full
/// level before fading from dry to wet (covers the resamplers' filter spread).
const BYPASS_SETTLE: usize = 64;
/// Host frames handled per inner step; bounds the intermediate buffers.
const STEP: usize = 64;
/// Slack in the output FIFO beyond the latency pre-fill, for resampler output bursts.
const QUEUE_SLACK: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AdapterSettings {
    /// Linear gain applied before everything else.
    pub input_gain: f32,
    /// Linear gain applied last.
    pub output_gain: f32,
    pub bypass: bool,
}

pub struct HostAdapter<E: Engine> {
    engine: E,
    clock: TransportClock,
    last_ctx: BlockContext,
    host_rate: f64,
    max_block: usize,
    /// `None` when the host runs at 48 kHz.
    input_rs: Option<StreamResampler>,
    output_rs: Option<StreamResampler>,
    latency: u32,
    /// Silence the output FIFO starts with.
    prefill: usize,
    block: [[f32; 2]; BLOCK],
    block_fill: usize,
    /// Output FIFO (ring) of host-rate wet frames.
    queue: Vec<[f32; 2]>,
    queue_read: usize,
    queue_len: usize,
    /// Dry path delay line of exactly `latency` host frames, for bypass.
    dry_line: Vec<[f32; 2]>,
    dry_pos: usize,
    pending: Actions,
    /// Output crossfade: 0 = fully processed (wet), 1 = fully bypassed (dry).
    bypass_mix: f32,
    /// Engine input gain: 1 = full input, 0 = silence (buffered bypass).
    engine_in: f32,
    /// Frames `engine_in` has been at 1 (saturating); the output fades back to wet only once
    /// full-level input has had `latency + BYPASS_SETTLE` frames to reach the output.
    engine_in_full: usize,
    /// Set by the first `process` call, which starts in its bypass state without a ramp.
    started: bool,
    /// Multiply the engine's output by −1 ([`HostAdapter::with_negated_output`]).
    negate_output: bool,
    host_frames: u64,
    engine_frames: u64,
    wet: [[f32; 2]; STEP],
    dry: [[f32; 2]; STEP],
    scratch: [[f32; 2]; STEP],
}

fn sanitise(x: f32) -> f32 {
    if x.is_finite() {
        x
    } else {
        0.0
    }
}

impl<E: Engine> HostAdapter<E> {
    pub fn new(engine: E, host_rate: f32, max_block: usize) -> Self {
        let engine_rate = SAMPLE_RATE as f64;
        let host_hz = host_rate.round() as u32;
        let engine_latency = engine.latency() as f64;
        let (input_rs, output_rs, prefill, extra) = if host_hz == SAMPLE_RATE {
            (None, None, BLOCK, engine_latency)
        } else {
            let input = StreamResampler::new(host_hz, SAMPLE_RATE, 1);
            let output = StreamResampler::new(SAMPLE_RATE, host_hz, 2);
            let to_host = host_hz as f64 / engine_rate;
            // Worst-case host frames between a sample entering and its result being ready:
            // input resampler buffering, a 16-frame block, output resampler buffering.
            let lag = input.production_lag_frames()
                + (BLOCK as f64 + output.production_lag_frames()) * to_host;
            // Signal delay of the chain beyond the pre-fill, in host frames (the resampler
            // delays cancel to 0 up to rounding; rounded up below).
            let extra = output.delay_frames() + (engine_latency + input.delay_frames()) * to_host;
            (Some(input), Some(output), lag.ceil() as usize, extra)
        };
        let latency = prefill + (extra - 1e-9).ceil().max(0.0) as usize;
        let queue = vec![[0.0; 2]; (prefill + QUEUE_SLACK).next_power_of_two()];
        let mut adapter = Self {
            engine,
            clock: TransportClock::new(),
            last_ctx: Self::initial_context(),
            host_rate: host_hz as f64,
            max_block,
            input_rs,
            output_rs,
            latency: latency as u32,
            prefill,
            block: [[0.0; 2]; BLOCK],
            block_fill: 0,
            queue,
            queue_read: 0,
            queue_len: 0,
            dry_line: vec![[0.0; 2]; latency],
            dry_pos: 0,
            pending: Actions::empty(),
            bypass_mix: 0.0,
            engine_in: 1.0,
            engine_in_full: usize::MAX,
            started: false,
            negate_output: false,
            host_frames: 0,
            engine_frames: 0,
            wet: [[0.0; 2]; STEP],
            dry: [[0.0; 2]; STEP],
            scratch: [[0.0; 2]; STEP],
        };
        adapter.reset_streams();
        adapter
    }

    /// Inverts the engine's output (×−1) before the output resampler; the bypass path is
    /// untouched. For an engine whose polarity is the inverse of the host's.
    pub fn with_negated_output(mut self) -> Self {
        self.negate_output = true;
        self
    }

    fn initial_context() -> BlockContext {
        BlockContext {
            tempo_bpm: DEFAULT_TEMPO,
            beat: 0.0,
            playing: false,
            jumped: false,
        }
    }

    pub fn latency_host_samples(&self) -> u32 {
        self.latency
    }

    pub fn engine(&self) -> &E {
        &self.engine
    }

    /// Exchanges the engine with `other` (a move: no allocation, nothing dropped).
    pub fn swap_engine(&mut self, other: &mut E) {
        std::mem::swap(&mut self.engine, other);
    }

    pub fn last_context(&self) -> BlockContext {
        self.last_ctx
    }

    pub fn status(&self) -> EngineStatus {
        self.engine.status()
    }

    /// Clears all audio state. Pending actions and the bypass state are kept.
    ///
    /// Calls [`Engine::reset`], which for `MicrocosmEngine` re-creates the engine and allocates
    /// (the record buffer, the delay lines): **not real-time safe** for it, so never call this
    /// on the audio thread with that engine. The plugin resets with
    /// [`HostAdapter::reset_keeping_engine`] and swaps in a spare engine booted off the audio
    /// thread (`crates/mc-plugin/src/lib.rs`).
    pub fn reset(&mut self) {
        self.engine.reset();
        self.reset_keeping_engine();
    }

    /// [`HostAdapter::reset`] without resetting the engine (for an engine whose reset is not
    /// real-time safe): the engine keeps its state.
    pub fn reset_keeping_engine(&mut self) {
        self.clock = TransportClock::new();
        self.last_ctx = Self::initial_context();
        self.reset_streams();
    }

    fn reset_streams(&mut self) {
        for rs in [&mut self.input_rs, &mut self.output_rs]
            .into_iter()
            .flatten()
        {
            rs.reset();
        }
        self.block_fill = 0;
        self.queue.fill([0.0; 2]);
        self.queue_read = 0;
        self.queue_len = self.prefill;
        self.dry_line.fill([0.0; 2]);
        self.dry_pos = 0;
        self.host_frames = 0;
        self.engine_frames = 0;
    }

    pub fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        transport: &HostTransport,
        controls: &ControlState,
        actions: Actions,
        settings: &AdapterSettings,
    ) {
        debug_assert_eq!(left.len(), right.len());
        debug_assert!(
            left.len() <= self.max_block,
            "host buffer larger than max_block"
        );
        if !self.started {
            let b = settings.bypass;
            self.bypass_mix = if b { 1.0 } else { 0.0 };
            self.engine_in = if b { 0.0 } else { 1.0 };
            self.engine_in_full = if b { 0 } else { usize::MAX };
        }
        self.started = true;
        self.pending.insert(actions);

        // Time from this buffer's first input sample to the next engine block's first sample.
        let (delay_in, to_engine) = match &self.input_rs {
            Some(rs) => (rs.delay_frames(), SAMPLE_RATE as f64 / self.host_rate),
            None => (0.0, 1.0),
        };
        let next_block_host = (self.engine_frames as f64 - delay_in) / to_engine;
        self.clock.begin_buffer(
            transport,
            (next_block_host - self.host_frames as f64) / self.host_rate,
        );

        let frames = left.len().min(right.len());
        let mut start = 0;
        while start < frames {
            let n = STEP.min(frames - start);
            self.step(
                &mut left[start..start + n],
                &mut right[start..start + n],
                controls,
                settings,
            );
            start += n;
        }
    }

    fn step(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        controls: &ControlState,
        settings: &AdapterSettings,
    ) {
        let n = left.len();
        // Per-frame output crossfade (`mix`: 0 = wet, 1 = dry) and engine input gain (`gain_in`),
        // sequenced so a steady signal keeps its level (the engine path lags by `latency`):
        // - engage: the output fades to dry first; only then is the engine input faded out;
        // - release: the engine input fades in first; the output fades back to wet once that
        //   full-level input has reached the output (`latency` + settle frames later).
        let mut mix = [0.0f32; STEP];
        let mut gain_in = [0.0f32; STEP];
        let ramp = 1.0 / BYPASS_RAMP as f32;
        let wait = self.latency as usize + BYPASS_SETTLE;
        for i in 0..n {
            mix[i] = self.bypass_mix;
            gain_in[i] = self.engine_in;
            if settings.bypass {
                if self.bypass_mix < 1.0 {
                    self.bypass_mix = (self.bypass_mix + ramp).min(1.0);
                } else {
                    self.engine_in = (self.engine_in - ramp).max(0.0);
                }
            } else if self.engine_in < 1.0 {
                self.engine_in = (self.engine_in + ramp).min(1.0);
            } else if self.engine_in_full >= wait {
                self.bypass_mix = (self.bypass_mix - ramp).max(0.0);
            }
            self.engine_in_full = if self.engine_in < 1.0 {
                0
            } else {
                self.engine_in_full.saturating_add(1)
            };
        }

        for i in 0..n {
            let l = sanitise(left[i] * settings.input_gain);
            let r = sanitise(right[i] * settings.input_gain);
            self.dry[i] = std::mem::replace(&mut self.dry_line[self.dry_pos], [l, r]);
            self.dry_pos = (self.dry_pos + 1) % self.dry_line.len();
            // Buffered bypass: the effects get silence while bypassed.
            let mono = (l + r) * 0.5 * gain_in[i];
            self.wet[i] = [mono, mono];
        }

        if let Some(rs) = &mut self.input_rs {
            rs.push(&self.wet[..n]);
        }
        let mut next = 0;
        loop {
            let got = match &mut self.input_rs {
                Some(rs) => rs.pop(&mut self.block[self.block_fill..]),
                None => {
                    let k = (BLOCK - self.block_fill).min(n - next);
                    self.block[self.block_fill..self.block_fill + k]
                        .copy_from_slice(&self.wet[next..next + k]);
                    next += k;
                    k
                }
            };
            if got == 0 {
                break;
            }
            self.block_fill += got;
            if self.block_fill == BLOCK {
                self.run_block(controls);
            }
        }

        let available = self.queue_len.min(n);
        debug_assert_eq!(available, n, "output FIFO underrun");
        let cap = self.queue.len();
        for w in &mut self.wet[..available] {
            *w = self.queue[self.queue_read];
            self.queue_read = (self.queue_read + 1) % cap;
        }
        self.wet[available..n].fill([0.0; 2]);
        self.queue_len -= available;

        for i in 0..n {
            let g = mix[i];
            let [l, r] = if g == 0.0 {
                self.wet[i]
            } else if g == 1.0 {
                self.dry[i]
            } else {
                let (w, d) = (self.wet[i], self.dry[i]);
                [w[0] * (1.0 - g) + d[0] * g, w[1] * (1.0 - g) + d[1] * g]
            };
            left[i] = l * settings.output_gain;
            right[i] = r * settings.output_gain;
        }
        self.host_frames += n as u64;
    }

    fn run_block(&mut self, controls: &ControlState) {
        let ctx = self.clock.next_block();
        let actions = std::mem::replace(&mut self.pending, Actions::empty());
        self.engine
            .process_block(&mut self.block, &ctx, controls, actions);
        if self.negate_output {
            for f in &mut self.block {
                *f = [-f[0], -f[1]];
            }
        }
        self.last_ctx = ctx;
        self.block_fill = 0;
        self.engine_frames += BLOCK as u64;
        match &mut self.output_rs {
            Some(rs) => {
                rs.push(&self.block);
                loop {
                    let got = rs.pop(&mut self.scratch);
                    if got == 0 {
                        break;
                    }
                    Self::enqueue(
                        &mut self.queue,
                        self.queue_read,
                        &mut self.queue_len,
                        &self.scratch[..got],
                    );
                }
            }
            None => Self::enqueue(
                &mut self.queue,
                self.queue_read,
                &mut self.queue_len,
                &self.block,
            ),
        }
    }

    fn enqueue(queue: &mut [[f32; 2]], read: usize, len: &mut usize, frames: &[[f32; 2]]) {
        let cap = queue.len();
        debug_assert!(*len + frames.len() <= cap, "output FIFO overflow");
        for f in frames.iter().take(cap - *len) {
            queue[(read + *len) % cap] = *f;
            *len += 1;
        }
    }
}
