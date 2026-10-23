use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn elf() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../re/build/mc_app.elf")
}

fn write_wav(path: &Path, rate: u32, channels: u16, frames: &[f32]) {
    let spec = hound::WavSpec {
        channels,
        sample_rate: rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut w = hound::WavWriter::create(path, spec).unwrap();
    for &s in frames {
        w.write_sample(s).unwrap();
    }
    w.finalize().unwrap();
}

fn read_wav(path: &Path) -> (hound::WavSpec, Vec<f32>) {
    let mut r = hound::WavReader::open(path).unwrap();
    (r.spec(), r.samples::<f32>().map(|s| s.unwrap()).collect())
}

fn render(input: &Path, out: &Path, extra: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mc-ref"))
        .args(["render", "--elf"])
        .arg(elf())
        .arg("--in")
        .arg(input)
        .arg("--out")
        .arg(out)
        .args(extra)
        .output()
        .unwrap()
}

/// A 220 Hz + 330 Hz tone with a pluck envelope every 250 ms, `secs` long, scaled by `gain`.
fn plucks(secs: f32, gain: f32) -> Vec<f32> {
    (0..(secs * 48_000.0) as usize)
        .map(|n| {
            let t = (n % 12_000) as f32 / 48_000.0;
            let w = |f: f32| (2.0 * std::f32::consts::PI * f * t).sin();
            gain * (0.6 * w(220.0) + 0.4 * w(330.0)) * (-t * 4.0).exp()
        })
        .collect()
}

/// Mix fully dry (also the power-up value; the pre-roll waits out the dry gain's fade-in).
const DRY: &[&str] = &["--midi", "cc:9=0", "--tail-secs", "0.25"];

/// Silent input gives exactly silent output (no dither, noise or DC), with the input length
/// plus the tail.
#[test]
fn silence_in_silence_out() {
    let d = tempfile::tempdir().unwrap();
    let (i, o) = (d.path().join("in.wav"), d.path().join("out.wav"));
    write_wav(&i, 48_000, 1, &vec![0.0; 24_000]);
    let r = render(&i, &o, &["--tail-secs", "0.5"]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let (spec, s) = read_wav(&o);
    assert_eq!((spec.channels, spec.sample_rate), (2, 48_000));
    assert_eq!(spec.sample_format, hound::SampleFormat::Float);
    assert_eq!(s.len(), 2 * 48_000);
    assert!(s.iter().all(|&x| x == 0.0));
}

/// A mono input feeds both firmware input words; the (dry) output is the same on both
/// channels, audible, and is the inverted, 17-sample-late input (re/findings/audio-io.md).
#[test]
fn mono_input_duplicated() {
    let d = tempfile::tempdir().unwrap();
    let (i, o) = (d.path().join("in.wav"), d.path().join("out.wav"));
    let x = plucks(1.0, 0.5);
    write_wav(&i, 48_000, 1, &x);
    let r = render(&i, &o, DRY);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let (spec, s) = read_wav(&o);
    assert_eq!((spec.channels, spec.sample_rate), (2, 48_000));
    assert_eq!(s.len(), 2 * 60_000);
    assert!(s.chunks(2).all(|f| f[0] == f[1]));
    let late: Vec<f32> = s
        .chunks(2)
        .map(|f| f[0])
        .skip(36_000)
        .take(12_000)
        .collect();
    assert!(late.iter().any(|v| v.abs() > 0.1), "inaudible");
    let corr: f32 = (0..12_000 - 17).map(|n| x[36_000 + n] * late[n + 17]).sum();
    let energy: f32 = (0..12_000 - 17).map(|n| x[36_000 + n].powi(2)).sum();
    assert!(
        corr < -0.9 * energy,
        "not -input delayed 17: {corr} vs {energy}"
    );
}

#[test]
fn rejects_44k1() {
    let d = tempfile::tempdir().unwrap();
    let (i, o) = (d.path().join("in.wav"), d.path().join("out.wav"));
    write_wav(&i, 44_100, 1, &[0.0; 100]);
    let r = render(&i, &o, &[]);
    assert!(!r.status.success());
    assert!(String::from_utf8_lossy(&r.stderr).contains("48000"));
}

#[test]
fn rejects_bad_midi() {
    let d = tempfile::tempdir().unwrap();
    let (i, o) = (d.path().join("in.wav"), d.path().join("out.wav"));
    write_wav(&i, 48_000, 1, &[0.0; 100]);
    for (bad, msg) in [("cc 1 2", "bad --midi event"), ("@5:pc:1", "after the end")] {
        let r = render(&i, &o, &["--midi", bad]);
        assert!(!r.status.success());
        assert!(String::from_utf8_lossy(&r.stderr).contains(msg), "{bad}");
    }
}

#[test]
fn help_explains_power_up_state() {
    let r = Command::new(env!("CARGO_BIN_EXE_mc-ref"))
        .args(["render", "--help"])
        .output()
        .unwrap();
    let help = String::from_utf8_lossy(&r.stdout);
    assert!(help.contains("Power-up state"), "{help}");
    assert!(help.contains("--midi"));
    assert!(help.contains("--no-preroll") && help.contains("pre-roll"));
    assert!(help.contains("summed to mono"), "{help}");
    assert!(help.contains("polarity"), "{help}");
    assert!(help.contains("CONFIDENCE low"), "{help}");
}

/// Two renders of an audible input are byte-identical.
#[test]
fn deterministic() {
    let d = tempfile::tempdir().unwrap();
    let i = d.path().join("in.wav");
    let mut x = plucks(1.0, 0.4);
    x[100] = 0.9;
    write_wav(&i, 48_000, 1, &x);
    let (o1, o2) = (d.path().join("o1.wav"), d.path().join("o2.wav"));
    assert!(render(&i, &o1, DRY).status.success());
    assert!(render(&i, &o2, DRY).status.success());
    assert_eq!(std::fs::read(&o1).unwrap(), std::fs::read(&o2).unwrap());
    assert!(read_wav(&o1).1.iter().any(|v| v.abs() > 0.1), "inaudible");
}

/// A stereo input beyond full scale is clipped to full scale on the way in (the firmware also
/// clamps its input at -0.3 dBFS); the output stays within [-1, 1] and is loud.
#[test]
fn saturation() {
    let d = tempfile::tempdir().unwrap();
    let (i, o) = (d.path().join("in.wav"), d.path().join("out.wav"));
    let x: Vec<f32> = plucks(1.0, 3.0).into_iter().flat_map(|v| [v, v]).collect();
    write_wav(&i, 48_000, 2, &x);
    let r = render(&i, &o, DRY);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let s = read_wav(&o).1;
    assert!(s.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
    let peak = s.iter().skip(2 * 36_000).fold(0f32, |a, v| a.max(v.abs()));
    assert!(peak > 0.9, "peak {peak}");
}

/// A preset render: fully wet, knobs at mid, program 20 (MOSAIC A, manual PC #21). The
/// automatic pre-roll lets the firmware's power-up load (which takes the PC sent at time 0)
/// finish before the input starts, so the preset is loaded at output sample 0; MOSAIC A then
/// records for ~0.5 s and plays. The effect's output is audible and stereo (the dry path is
/// identical on both channels).
#[test]
fn preset_render_is_audible() {
    let d = tempfile::tempdir().unwrap();
    let (i, o) = (d.path().join("in.wav"), d.path().join("out.wav"));
    write_wav(&i, 48_000, 1, &plucks(1.25, 0.5));
    let midi = "cc:9=127,cc:6=64,cc:7=64,cc:8=64,cc:10=64,cc:11=64,cc:12=64,pc:20";
    let r = render(&i, &o, &["--midi", midi, "--tail-secs", "0.25"]);
    let err = String::from_utf8_lossy(&r.stderr);
    assert!(r.status.success(), "{err}");
    // loaded before the first output sample
    assert!(
        err.contains("pre-roll: ") && err.contains("preset 20 loaded"),
        "{err}"
    );
    let s = read_wav(&o).1;
    assert_eq!(s.len(), 2 * 72_000);
    let last: Vec<&[f32]> = s.chunks(2).skip(36_000).collect();
    let energy: f32 = last.iter().map(|f| f[0] * f[0] + f[1] * f[1]).sum();
    assert!(energy > 1.0, "energy {energy}");
    assert!(last.iter().any(|f| f[0] != f[1]), "not stereo");
}

/// `--no-preroll` keeps the firmware's timing: no pre-roll, so the PC is still waiting for the
/// power-up load when the input starts.
#[test]
fn no_preroll_disables_preroll() {
    let d = tempfile::tempdir().unwrap();
    let (i, o) = (d.path().join("in.wav"), d.path().join("out.wav"));
    write_wav(&i, 48_000, 1, &plucks(0.1, 0.5));
    let r = render(
        &i,
        &o,
        &["--midi", "pc:20", "--tail-secs", "0", "--no-preroll"],
    );
    let err = String::from_utf8_lossy(&r.stderr);
    assert!(r.status.success(), "{err}");
    assert!(!err.contains("pre-roll"), "{err}");
}

/// Without any `--midi`, the pre-roll still runs: the power-up load of preset 20 has completed
/// and the dry gain's 0.5 s fade-in has settled before input sample 0, so the output is the
/// full-gain (inverted, 17-sample-late) dry signal from the start: no silence or fade beyond
/// the firmware's own latency.
#[test]
fn no_midi_render_starts_with_preset_loaded_and_full_dry() {
    let d = tempfile::tempdir().unwrap();
    let (i, o) = (d.path().join("in.wav"), d.path().join("out.wav"));
    let x = plucks(0.25, 0.5);
    write_wav(&i, 48_000, 1, &x);
    let r = render(&i, &o, &["--tail-secs", "0"]);
    let err = String::from_utf8_lossy(&r.stderr);
    assert!(r.status.success(), "{err}");
    assert!(
        err.contains("pre-roll: ") && err.contains("preset 20 loaded"),
        "{err}"
    );
    let s = read_wav(&o).1;
    let out: Vec<f32> = s.chunks(2).map(|f| f[1]).collect();
    let first = out.iter().position(|v| *v != 0.0).unwrap();
    assert!(first <= 18, "silent until sample {first}");
    let n = 4_800;
    let corr: f32 = (0..n).map(|k| x[k] * out[k + 17]).sum();
    let energy: f32 = (0..n).map(|k| x[k].powi(2)).sum();
    assert!(
        corr < -0.95 * energy,
        "not full-gain -input from the start: {corr} vs {energy}"
    );
}

/// Stereo input is summed to mono as (L + R) / 2 and fed to the firmware's mono input: L = x,
/// R = 0 renders exactly like a mono file of x / 2 (and so does L = 0, R = x).
#[test]
fn stereo_is_summed_to_mono() {
    let d = tempfile::tempdir().unwrap();
    let x = plucks(0.5, 0.8);
    let mono = d.path().join("mono.wav");
    write_wav(
        &mono,
        48_000,
        1,
        &x.iter().map(|v| v / 2.0).collect::<Vec<_>>(),
    );
    let om = d.path().join("om.wav");
    let r = render(&mono, &om, DRY);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let want = std::fs::read(&om).unwrap();
    assert!(read_wav(&om).1.iter().any(|v| v.abs() > 0.1), "inaudible");
    for (name, left) in [("left", true), ("right", false)] {
        let st = d.path().join(format!("{name}.wav"));
        let frames: Vec<f32> = x
            .iter()
            .flat_map(|&v| if left { [v, 0.0] } else { [0.0, v] })
            .collect();
        write_wav(&st, 48_000, 2, &frames);
        let os = d.path().join(format!("o{name}.wav"));
        let r = render(&st, &os, DRY);
        assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
        assert!(
            std::fs::read(&os).unwrap() == want,
            "{name}-only stereo != mono x/2"
        );
    }
}

/// Run in release: `cargo test --release -p mc-ref -- --ignored`
#[test]
#[ignore]
fn render_60s() {
    let d = tempfile::tempdir().unwrap();
    let (i, o) = (d.path().join("in.wav"), d.path().join("out.wav"));
    let x: Vec<f32> = (0..60 * 48_000)
        .map(|n| 0.25 * (n as f32 * 0.05).sin())
        .collect();
    write_wav(&i, 48_000, 1, &x);
    let r = render(&i, &o, &[]);
    let err = String::from_utf8_lossy(&r.stderr);
    assert!(r.status.success(), "{err}");
    assert!(err.contains("realtime factor"));
    eprintln!("{err}");
    assert_eq!(read_wav(&o).1.len(), 2 * 62 * 48_000);
}
