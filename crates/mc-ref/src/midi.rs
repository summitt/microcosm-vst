//! `--midi` event lists: comma-separated `pc:<program>` and `cc:<controller>=<value>`, each
//! optionally prefixed with `@<seconds>:` (default `@0:`). Everything is sent on MIDI channel 1.

use anyhow::{anyhow, bail, ensure, Context, Result};

use crate::wav::SAMPLE_RATE;

/// One timed MIDI message.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// Seconds from the start of the input.
    pub at: f64,
    /// Raw MIDI bytes (channel 1).
    pub bytes: Vec<u8>,
}

/// Parses an event list. Events keep their order within the same time and are sorted by time.
pub fn parse(spec: &str) -> Result<Vec<Event>> {
    let mut events = Vec::new();
    for item in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        events.push(parse_one(item).with_context(|| format!("bad --midi event {item:?}"))?);
    }
    events.sort_by(|a, b| a.at.total_cmp(&b.at)); // stable
    Ok(events)
}

/// Assigns each event to the 16-frame block it is sent before: the block containing sample
/// `round(at * 48000)`. Fails for an event at or after the end of `frames` frames (an event at
/// 0 is always accepted).
pub fn schedule(events: &[Event], frames: usize) -> Result<Vec<(usize, Vec<u8>)>> {
    let block_len = bfin_emu::audio::FRAMES;
    let blocks = frames.div_ceil(block_len).max(1);
    events
        .iter()
        .map(|e| {
            let block = (e.at * f64::from(SAMPLE_RATE)).round() as usize / block_len;
            ensure!(
                block < blocks,
                "--midi event at {} s is after the end of the render ({:.3} s)",
                e.at,
                frames as f64 / f64::from(SAMPLE_RATE)
            );
            Ok((block, e.bytes.clone()))
        })
        .collect()
}

fn parse_one(item: &str) -> Result<Event> {
    let (at, msg) = match item.strip_prefix('@') {
        Some(rest) => {
            let (t, msg) = rest
                .split_once(':')
                .ok_or_else(|| anyhow!("expected @<seconds>:<event>"))?;
            let t: f64 = t.trim().parse().context("time is not a number")?;
            ensure!(t.is_finite() && t >= 0.0, "time must be >= 0");
            (t, msg)
        }
        None => (0.0, item),
    };
    let (kind, args) = msg
        .split_once(':')
        .ok_or_else(|| anyhow!("expected pc:<program> or cc:<controller>=<value>"))?;
    let bytes = match kind.trim() {
        "pc" => vec![0xC0, data_byte(args, "program")?],
        "cc" => {
            let (num, val) = args
                .split_once('=')
                .ok_or_else(|| anyhow!("expected cc:<controller>=<value>"))?;
            vec![
                0xB0,
                data_byte(num, "controller")?,
                data_byte(val, "value")?,
            ]
        }
        k => bail!("unknown event type {k:?} (expected pc or cc)"),
    };
    Ok(Event { at, bytes })
}

fn data_byte(s: &str, what: &str) -> Result<u8> {
    let v: u32 = s
        .trim()
        .parse()
        .with_context(|| format!("{what} is not a number"))?;
    ensure!(v <= 127, "{what} {v} is out of range 0-127");
    Ok(v as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_events() {
        let e = parse("cc:9=0, @1.5:pc:36,pc:20,@0.25:cc:102=127").unwrap();
        let want = [
            (0.0, vec![0xB0, 9, 0]),
            (0.0, vec![0xC0, 20]),
            (0.25, vec![0xB0, 102, 127]),
            (1.5, vec![0xC0, 36]),
        ];
        let got: Vec<(f64, Vec<u8>)> = e.into_iter().map(|e| (e.at, e.bytes)).collect();
        assert_eq!(got, want);
        assert!(parse("").unwrap().is_empty());
    }

    #[test]
    fn schedules_at_block_granularity() {
        let e = parse("pc:1,@0.0003:cc:9=0,@0.00035:cc:9=1,@0.5:pc:2").unwrap();
        // 0.0003 s = 14.4 samples -> sample 14, block 0; 0.00035 s = 16.8 -> 17, block 1
        let s = schedule(&e, 48_000).unwrap();
        let blocks: Vec<usize> = s.iter().map(|x| x.0).collect();
        assert_eq!(blocks, [0, 0, 1, 1500]);
        assert_eq!(s[3].1, [0xC0, 2]);
        assert!(schedule(&parse("@1:pc:1").unwrap(), 48_000).is_err());
        assert!(schedule(&parse("@0.9999:pc:1").unwrap(), 48_000).is_ok());
        assert!(schedule(&parse("pc:1").unwrap(), 0).is_ok());
    }

    #[test]
    fn rejects_bad_events() {
        for bad in [
            "pc:128", "cc:9", "cc:9=200", "nrpn:1", "@x:pc:1", "@-1:pc:1", "@1pc:1", "pc",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
    }
}
