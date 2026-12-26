//! ARP A–D against the firmware (re/findings/preset-arp.md). So far the oracle only: each
//! preset loads in the emulator, its step code FUN_080CAC9A(variant, trigger) runs every 1 ms
//! tick, the step counter advances every step period and on each onset, and the step code asks
//! voices to start. The port's comparisons (Plan 5) are added to this file as the port lands.
//!
//! Two things the first runs got wrong, kept here for the port's tests: with the power-on
//! subdivision a step is 2 s long, and a trigger (an onset) restarts the step period, so input
//! bursts on the step grid leave no step without a trigger; and on a trigger step with the Mix
//! law input above 0.1 the step code starts no voice (it only counts the note).
use bfin_emu::audio;
use bfin_emu::{Machine, Reg};
use mc_diff::{fixture, noise_block, Knobs};

/// The ARP step code FUN_080CAC9A(variant, trigger), called from each variant's per-tick
/// callback (0x8C040B56, 0x8C040CB2, 0x8C040E52, 0x8C040FAE).
const ARP_STEP: u32 = 0x080C_AC9A;
/// The grain engine and the count of playing voices its last process found.
const ENGINE: u32 = 0x0800_6450;
const ACTIVE_VOICES: u32 = ENGINE + 0x5FD4;
/// ARP's state words (the step code's globals, 0x11801230..0x118012FC).
const ARP_STATE: u32 = 0x1180_1230;
const ARP_STATE_WORDS: usize = 52;
/// The voice ARP plays (0x11801250; 0x472: none).
const ARP_VOICE: u32 = 0x1180_1250;

/// 4 s: the tick runs every 3 blocks (1 ms).
/// Places in the step code counted per run: the step entry, then the calls of the step counter
/// FUN_080D7490, the idle-voice search FUN_080BB0CE (two sites), the variation roll
/// FUN_080BF2FE, the start request FUN_080BA2F0 and the second launcher FUN_080BCD4A (two
/// sites).
const TRACE: [u32; 8] = [
    ARP_STEP,
    0x080C_AE0E,
    0x080C_B2E4,
    0x080C_B318,
    0x080C_B3CC,
    0x080C_B9FE,
    0x080C_B2A2,
    0x080C_BAC4,
];
const BLOCKS: usize = 24_000;
const SEED: u64 = 0x0A59_0001;

struct Seen {
    steps: usize,
    triggers: usize,
    variants: Vec<u32>,
    max_active: u32,
    voices: Vec<u32>,
    /// Bit k: voice k was seen active; and active on the live path (`no_window`).
    played: u32,
    live: u32,
    /// Bit s: some voice was seen in state s (voice+0x274).
    states: u32,
    /// Hits of each [`TRACE`] place.
    trace: [usize; 8],
    last: Vec<u32>,
    log: Vec<String>,
}

/// Runs `BLOCKS` blocks of noise bursts (0.2 s every 2 s: an onset each, then steps without one)
/// on preset `program`, Activity at CC 64 and Time at 4X (CC 10 = 105; the power-on
/// subdivision's step is 2 s long).
fn run(name: &str, program: u8) -> (Machine, Seen) {
    let mut m = fixture(name, program, &Knobs(vec![(9, 0), (6, 64), (10, 105)]), 32);
    let mut seed = SEED;
    let mut seen = Seen {
        steps: 0,
        triggers: 0,
        variants: Vec::new(),
        max_active: 0,
        voices: Vec::new(),
        played: 0,
        live: 0,
        states: 0,
        trace: [0; 8],
        last: Vec::new(),
        log: Vec::new(),
    };
    for b in 0..BLOCKS {
        let input = if b % 6000 < 600 {
            noise_block(&mut seed)
        } else {
            [[0; 2]; 16]
        };
        let blk = audio::begin_block(&mut m, &input).unwrap();
        audio::finish_block_observed(&mut m, blk, &TRACE, &mut |m, pc| {
            if pc != ARP_STEP {
                let i = TRACE.iter().position(|&t| t == pc).unwrap();
                seen.trace[i] += 1;
                return;
            }
            seen.steps += 1;
            let v = m.reg(Reg::R(0));
            if !seen.variants.contains(&v) {
                seen.variants.push(v);
            }
            if m.reg(Reg::R(1)) != 0 {
                seen.triggers += 1;
            }
        })
        .unwrap();
        seen.max_active = seen.max_active.max(m.read_u32(ACTIVE_VOICES));
        let w: Vec<u32> = [0x7C, 0x80, 0x84, 0x90, 0x94, 0x98, 0x50]
            .iter()
            .map(|o| m.read_u32(0x1180_1200 + o))
            .collect();
        if w != seen.last && seen.log.len() < 40 {
            seen.log.push(format!(
                "b{b} step {} applied {} left {} f90 {} n94 {} f98 {:x} voice {:x}",
                w[0],
                w[1],
                w[2],
                w[3],
                w[4],
                w[5] & 0xff,
                w[6]
            ));
            seen.last = w;
        }
        for k in 0..12u32 {
            let v = ENGINE + 0x1F0 + k * 0x748;
            let st = m.read_u32(v + 0x274);
            if st < 32 {
                seen.states |= 1 << st;
            }
            if m.read_bytes(v + 0x34D, 1)[0] == 1 {
                seen.played |= 1 << k;
                if m.read_bytes(v + 0x278, 1)[0] == 1 {
                    seen.live |= 1 << k;
                }
            }
        }
        let v = m.read_u32(ARP_VOICE);
        if v != 0x472 && !seen.voices.contains(&v) {
            seen.voices.push(v);
        }
    }
    (m, seen)
}

fn oracle(name: &str, program: u8, variant: u32) {
    let (m, s) = run(name, program);
    let state: Vec<String> = (0..ARP_STATE_WORDS)
        .map(|i| format!("{:08x}", m.read_u32(ARP_STATE + 4 * i as u32)))
        .collect();
    println!(
        "{name}: {} step calls, {} with a trigger, variants {:?}, at most {} voices counted, \
         ARP voices {:?}, voices seen active {:#05x} (on the live path {:#05x})\n  state {}",
        s.steps,
        s.triggers,
        s.variants,
        s.max_active,
        s.voices,
        s.played,
        s.live,
        state.join(" ")
    );
    println!("  trace {:?}", s.trace);
    for l in &s.log {
        println!("    {l}");
    }
    println!(
        "  voice states seen {:#x}; engine enabled {} initialized {} budget {} cleared_time {} clock {} mix-in {:08x}",
        s.states,
        m.read_bytes(ENGINE + 0x3D, 1)[0],
        m.read_bytes(ENGINE + 0x144, 1)[0],
        m.read_u32(ENGINE + 0x190),
        m.read_u32(ENGINE + 0x5958),
        m.read_u32(0x11B0_0968),
        m.read_u32(0x0800_4780 + 0x10),
    );
    assert!(s.steps >= 64, "{name}: only {} step calls", s.steps);
    assert_eq!(s.variants, [variant], "{name}: the step code's variant");
    assert!(
        s.trace[5] >= 16,
        "{name}: only {} start requests",
        s.trace[5]
    );
    assert!(s.played != 0, "{name}: no voice ever played");
}

#[test]
fn arp_a_runs_in_the_emulator() {
    oracle("arp-a-act64-4x", 0, 0);
}
#[test]
fn arp_b_runs_in_the_emulator() {
    oracle("arp-b-act64-4x", 1, 1);
}
#[test]
fn arp_c_runs_in_the_emulator() {
    oracle("arp-c-act64-4x", 2, 2);
}
#[test]
fn arp_d_runs_in_the_emulator() {
    oracle("arp-d-act64-4x", 3, 3);
}
