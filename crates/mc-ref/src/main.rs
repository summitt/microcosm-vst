use anyhow::{bail, Result};
use bfin_emu::audio::process_block;
use clap::{Parser, Subcommand};
use mc_ref::wav::{self, f32_to_q31, q31_to_f32, SAMPLE_RATE};
use std::path::PathBuf;
use std::time::Instant;

#[derive(Parser)]
#[command(about = "Render audio through the Microcosm firmware emulator")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Render a WAV file (48 kHz mono/stereo) through the firmware to a 48 kHz stereo f32 WAV.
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
        /// MIDI events to apply (not yet supported).
        #[arg(long)]
        midi: Option<String>,
        /// Do not send CC 102 = 127 (engage) at start; the firmware boots bypassed.
        #[arg(long)]
        no_engage: bool,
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
        } => render(elf, input, out, tail_secs, midi, no_engage),
    }
}

fn render(
    elf: PathBuf,
    input: PathBuf,
    out: PathBuf,
    tail_secs: f32,
    midi: Option<String>,
    no_engage: bool,
) -> Result<()> {
    if midi.is_some() {
        bail!("--midi is not yet supported");
    }
    if !tail_secs.is_finite() || tail_secs < 0.0 {
        bail!("--tail-secs must be a non-negative number");
    }
    let mut frames = wav::read_stereo(&input)?;
    let total = frames.len() + (f64::from(tail_secs) * f64::from(SAMPLE_RATE)).round() as usize;
    frames.resize(total, [0.0; 2]);

    let mut m = bfin_emu::boot::boot(&elf)?;
    if !no_engage {
        bfin_emu::midi::cc(&mut m, 102, 127)?;
    }

    let start = Instant::now();
    let mut rendered = Vec::with_capacity(total);
    for chunk in frames.chunks(16) {
        let mut block = [[0i32; 2]; 16];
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
