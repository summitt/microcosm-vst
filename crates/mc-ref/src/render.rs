//! The block loop of `mc-ref render`: input samples through the firmware, MIDI between blocks.

use anyhow::Result;
use bfin_emu::audio::{process_block_checked, FRAMES};
use bfin_emu::Machine;

use crate::wav::{f32_to_q31, q31_to_f32};

/// Output of [`run`].
#[derive(Debug)]
pub struct Rendered {
    /// One stereo output frame per input sample.
    pub frames: Vec<[f32; 2]>,
    /// Blocks for which the firmware's audio callback did not run (muted or audio disabled);
    /// their output is silence.
    pub skipped: usize,
    /// Blocks run.
    pub blocks: usize,
}

/// Runs mono `samples` (fed to both input words of each frame) through `m` in 16-frame blocks.
/// `events` are `(block, bytes)` pairs sorted by block (see [`crate::midi::schedule`]); each is
/// sent before its block.
pub fn run(m: &mut Machine, samples: &[f32], events: &[(usize, Vec<u8>)]) -> Result<Rendered> {
    let mut events = events.iter().peekable();
    let mut frames = Vec::with_capacity(samples.len());
    let (mut skipped, mut blocks) = (0, 0);
    for (n, chunk) in samples.chunks(FRAMES).enumerate() {
        while let Some((_, bytes)) = events.next_if(|(b, _)| *b <= n) {
            bfin_emu::midi::send(m, bytes)?;
        }
        let mut block = [[0i32; 2]; FRAMES];
        for (b, &x) in block.iter_mut().zip(chunk) {
            *b = [f32_to_q31(x); 2];
        }
        let o = process_block_checked(m, &block)?.unwrap_or_else(|| {
            skipped += 1;
            [[0; 2]; FRAMES]
        });
        blocks += 1;
        frames.extend(
            o.iter()
                .take(chunk.len())
                .map(|f| [q31_to_f32(f[0]), q31_to_f32(f[1])]),
        );
    }
    Ok(Rendered {
        frames,
        skipped,
        blocks,
    })
}

/// The stderr warning for blocks the audio callback did not run, if there were any.
pub fn skipped_warning(r: &Rendered) -> Option<String> {
    (r.skipped > 0).then(|| {
        format!(
            "warning: the firmware's audio callback did not run for {} of {} blocks (muted or \
             audio disabled); those blocks are silent in the output",
            r.skipped, r.blocks
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    /// Blocks where the callback does not run (audio-enable byte 0x11901940 cleared) are
    /// counted and reported; normal blocks are not.
    #[test]
    fn counts_blocks_without_callback() {
        let elf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../re/build/mc_app.elf");
        let mut m = bfin_emu::boot::boot(&elf).unwrap();
        bfin_emu::midi::cc(&mut m, 102, 127).unwrap();
        let x = vec![0.25f32; 72]; // 4.5 blocks
        let r = run(&mut m, &x, &[]).unwrap();
        assert_eq!((r.skipped, r.blocks, r.frames.len()), (0, 5, 72));
        assert_eq!(skipped_warning(&r), None);
        m.write_bytes(0x1190_1940, &[0]);
        let r = run(&mut m, &x, &[]).unwrap();
        assert_eq!((r.skipped, r.blocks), (5, 5));
        assert!(r.frames.iter().all(|f| *f == [0.0; 2]));
        let w = skipped_warning(&r).unwrap();
        assert!(w.contains("did not run for 5 of 5 blocks"), "{w}");
    }
}
