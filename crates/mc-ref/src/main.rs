use anyhow::{bail, Result};
use bfin_emu::audio::process_block;
use clap::{Parser, Subcommand};
use mc_ref::wav::{self, f32_to_q31, q31_to_f32, SAMPLE_RATE};
use std::path::PathBuf;
use std::time::Instant;

/// Frames per firmware audio block (MIDI events are applied between blocks).
const BLOCK: usize = bfin_emu::audio::FRAMES;

#[derive(Parser)]
#[command(about = "Render audio through the Microcosm firmware emulator")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Render a WAV file (48 kHz mono/stereo) through the firmware to a 48 kHz stereo f32 WAV.
    ///
    /// Power-up state: the firmware boots as the pedal powers up, with every knob fully
    /// counter-clockwise (the emulator's pots read 0), so Mix is fully dry: without --midi the
    /// output is only the dry signal, fading in over the first 0.5 s, and no effect is heard
    /// (with --no-engage the pedal stays bypassed and the output is silent).
    /// To hear an effect, select a preset and set Mix and the knobs with --midi, e.g.
    /// --midi "cc:9=127,cc:6=64,cc:11=64,pc:20". The firmware loads a power-up preset
    /// (program 20, MOSAIC A) ~2 s after power-up and a Program Change sent before then is
    /// loaded at that point; so when --midi has a pc event, mc-ref first runs silent pre-roll
    /// (not written to the output, length printed to stderr) with the events at time 0 already
    /// sent, until that load has completed: the input then starts with the requested preset
    /// loaded (--no-preroll disables this). Later Program Changes take ~0.25 s. MIDI events take
    /// effect at 16-sample block granularity.
    #[command(verbatim_doc_comment)]
    Render {
        /// Firmware ELF.
        #[arg(long, default_value = "re/build/mc_app.elf")]
        elf: PathBuf,
        #[arg(long = "in")]
        input: PathBuf,
        #[arg(long)]
        out: PathBuf,
        /// Seconds of silence appended to capture the effect tail.
        #[arg(long, default_value_t = 2.0)]
        tail_secs: f32,
        /// MIDI events, comma-separated: pc:<program 0-127> (0-based: the manual's PC #21 is
        /// pc:20), cc:<controller>=<value>, each optionally prefixed @<seconds>: (default @0:).
        /// Sent on channel 1 through the firmware's UART parser, after the engage CC.
        #[arg(long)]
        midi: Option<String>,
        /// Do not send CC 102 = 127 (engage) at start; the firmware boots bypassed.
        #[arg(long)]
        no_engage: bool,
        /// With a pc event, do not run the silent pre-roll that lets the power-up preset load
        /// finish before the input starts (the PC then loads ~2 s into the output).
        #[arg(long)]
        no_preroll: bool,
    },
}

fn main() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::Render {
            elf,
            input,
            out,
            tail_secs,
            midi,
            no_engage,
            no_preroll,
        } => render(elf, input, out, tail_secs, midi, no_engage, no_preroll),
    }
}

/// Longest pre-roll: the power-up load completes ~96 000 samples (6 000 blocks) after boot.
const MAX_PREROLL_BLOCKS: usize = 9_000;

/// Runs silent blocks until no preset load is pending; returns how many ran.
fn preroll(m: &mut bfin_emu::Machine) -> Result<usize> {
    for n in 0..MAX_PREROLL_BLOCKS {
        if !bfin_emu::midi::preset_load_pending(m)? {
            return Ok(n);
        }
        process_block(m, &[[0; 2]; BLOCK])?;
    }
    bail!("preset load still pending after {MAX_PREROLL_BLOCKS} pre-roll blocks")
}

fn render(
    elf: PathBuf,
    input: PathBuf,
    out: PathBuf,
    tail_secs: f32,
    midi: Option<String>,
    no_engage: bool,
    no_preroll: bool,
) -> Result<()> {
    let events = mc_ref::midi::parse(midi.as_deref().unwrap_or(""))?;
    if !tail_secs.is_finite() || tail_secs < 0.0 {
        bail!("--tail-secs must be a non-negative number");
    }
    let mut frames = wav::read_stereo(&input)?;
    let total = frames.len() + (f64::from(tail_secs) * f64::from(SAMPLE_RATE)).round() as usize;
    frames.resize(total, [0.0; 2]);
    let mut timed = mc_ref::midi::schedule(&events, total)?
        .into_iter()
        .peekable();

    let mut m = bfin_emu::boot::boot(&elf)?;
    if !no_engage {
        bfin_emu::midi::cc(&mut m, 102, 127)?;
    }
    let has_pc = events.iter().any(|e| e.bytes[0] & 0xF0 == 0xC0);
    if has_pc && !no_preroll {
        // The events at the start go in first, so a PC there becomes the target of the
        // firmware's pending power-up load and is loaded when the pre-roll ends.
        while let Some((_, bytes)) = timed.next_if(|(b, _)| *b == 0) {
            bfin_emu::midi::send(&mut m, &bytes)?;
        }
        let blocks = preroll(&mut m)?;
        eprintln!(
            "pre-roll: {blocks} silent blocks ({:.3} s, not in the output) until the power-up \
             preset load completed; preset {} loaded",
            (blocks * BLOCK) as f64 / f64::from(SAMPLE_RATE),
            bfin_emu::midi::loaded_preset(&m)?
        );
    }

    let start = Instant::now();
    let mut rendered = Vec::with_capacity(total);
    for (n, chunk) in frames.chunks(BLOCK).enumerate() {
        while let Some((_, bytes)) = timed.next_if(|(b, _)| *b == n) {
            bfin_emu::midi::send(&mut m, &bytes)?;
        }
        let mut block = [[0i32; 2]; BLOCK];
        for (b, f) in block.iter_mut().zip(chunk) {
            *b = [f32_to_q31(f[0]), f32_to_q31(f[1])];
        }
        let o = process_block(&mut m, &block)?;
        rendered.extend(
            o.iter()
                .take(chunk.len())
                .map(|f| [q31_to_f32(f[0]), q31_to_f32(f[1])]),
        );
    }
    let secs = start.elapsed().as_secs_f64();
    let audio_secs = total as f64 / f64::from(SAMPLE_RATE);
    wav::write_stereo(&out, &rendered)?;
    eprintln!(
        "rendered {audio_secs:.2} s of audio in {secs:.2} s (realtime factor {:.2}x)",
        audio_secs / secs.max(1e-9)
    );
    Ok(())
}
