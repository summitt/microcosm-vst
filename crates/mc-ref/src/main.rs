use anyhow::{bail, Result};
use bfin_emu::audio::process_block;
use clap::{Parser, Subcommand};
use mc_ref::wav::{self, SAMPLE_RATE};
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
    /// Input: the input is summed to mono, (L + R) / 2 for a stereo file, and fed to the
    /// firmware's mono input (the second word of each frame; the firmware's mono input mode
    /// ignores the first). Which physical jack that word is, and which output word is which
    /// jack, is not established: the word -> jack mapping is CONFIDENCE low.
    /// Output: the firmware inverts polarity on its dry path (output = -input, delayed 17
    /// samples by its input filter); mc-ref writes the firmware's output words as they are.
    ///
    /// Power-up state: the firmware boots as the pedal powers up, with every knob fully
    /// counter-clockwise (the emulator's pots read 0), so Mix is fully dry: without --midi the
    /// output is the dry signal only and no effect is heard (with --no-engage the pedal stays
    /// bypassed and the output is silent). The firmware loads a power-up preset (program 20,
    /// MOSAIC A) ~2 s after power-up and fades its dry gain in over 0.5 s; so mc-ref first runs
    /// silent pre-roll (not written to the output; its length and the preset loaded are
    /// printed to stderr) until that load has completed and every gain ramp has settled. The
    /// --midi events at time 0 are sent before the pre-roll: a Program Change there becomes the
    /// target of the pending power-up load, so the input starts with the requested preset
    /// loaded and the requested knobs settled (--no-preroll disables the pre-roll: the input
    /// then starts right after power-up and the load lands ~2 s into the output).
    /// To hear an effect, select a preset and set Mix and the knobs with --midi, e.g.
    /// --midi "cc:9=127,cc:6=64,cc:11=64,pc:20". Later Program Changes take ~0.25 s. MIDI
    /// events take effect at 16-sample block granularity.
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
        /// Do not run the silent pre-roll that lets the power-up preset load and the gain
        /// fades finish before the input starts (the preset then loads ~2 s into the output).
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

/// Longest pre-roll: the power-up load completes 5 910 blocks after boot and the gains it fades
/// settle a few hundred blocks later.
const MAX_PREROLL_BLOCKS: usize = 9_000;

/// Runs silent blocks until no preset load is pending and every gain ramp has settled; returns
/// how many ran.
fn preroll(m: &mut bfin_emu::Machine) -> Result<usize> {
    for n in 0..MAX_PREROLL_BLOCKS {
        if !bfin_emu::midi::preset_load_pending(m)? && bfin_emu::audio::gains_settled(m)? {
            return Ok(n);
        }
        process_block(m, &[[0; 2]; BLOCK])?;
    }
    bail!(
        "pre-roll: preset load still pending or gains not settled after \
         {MAX_PREROLL_BLOCKS} blocks"
    )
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
    let mut samples = wav::read_mono(&input)?;
    let total = samples.len() + (f64::from(tail_secs) * f64::from(SAMPLE_RATE)).round() as usize;
    samples.resize(total, 0.0);
    let mut timed = mc_ref::midi::schedule(&events, total)?
        .into_iter()
        .peekable();

    let mut m = bfin_emu::boot::boot(&elf)?;
    if !no_engage {
        bfin_emu::midi::cc(&mut m, 102, 127)?;
    }
    // The events at the start go in first, so a PC there becomes the target of the firmware's
    // pending power-up load and is loaded when the pre-roll ends.
    while let Some((_, bytes)) = timed.next_if(|(b, _)| *b == 0) {
        bfin_emu::midi::send(&mut m, &bytes)?;
    }
    if !no_preroll {
        let blocks = preroll(&mut m)?;
        eprintln!(
            "pre-roll: {blocks} silent blocks ({:.3} s, not in the output) until the power-up \
             preset load completed and the gains settled; preset {} loaded",
            (blocks * BLOCK) as f64 / f64::from(SAMPLE_RATE),
            bfin_emu::midi::loaded_preset(&m)?
        );
    }

    let start = Instant::now();
    let r = mc_ref::render::run(&mut m, &samples, &timed.collect::<Vec<_>>())?;
    let secs = start.elapsed().as_secs_f64();
    let audio_secs = total as f64 / f64::from(SAMPLE_RATE);
    wav::write_stereo(&out, &r.frames)?;
    if let Some(w) = mc_ref::render::skipped_warning(&r) {
        eprintln!("{w}");
    }
    eprintln!(
        "rendered {audio_secs:.2} s of audio in {secs:.2} s (realtime factor {:.2}x)",
        audio_secs / secs.max(1e-9)
    );
    Ok(())
}
