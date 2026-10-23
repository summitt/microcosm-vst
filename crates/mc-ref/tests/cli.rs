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

/// One boot covers silence-in/silence-out length, tail, and mono input.
#[test]
fn silence_and_mono() {
    let d = tempfile::tempdir().unwrap();
    let (i, o) = (d.path().join("in.wav"), d.path().join("out.wav"));
    write_wav(&i, 48_000, 1, &vec![0.0; 48_000]);
    let r = render(&i, &o, &[]);
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let (spec, s) = read_wav(&o);
    assert_eq!((spec.channels, spec.sample_rate), (2, 48_000));
    assert_eq!(spec.sample_format, hound::SampleFormat::Float);
    assert_eq!(s.len(), 2 * 3 * 48_000);
    assert!(s.iter().all(|&x| x == 0.0));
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
fn midi_not_yet_supported() {
    let d = tempfile::tempdir().unwrap();
    let (i, o) = (d.path().join("in.wav"), d.path().join("out.wav"));
    write_wav(&i, 48_000, 1, &[0.0; 100]);
    let r = render(&i, &o, &["--midi", "cc 1 2"]);
    assert!(!r.status.success());
    assert!(String::from_utf8_lossy(&r.stderr).contains("not yet supported"));
}

#[test]
fn deterministic() {
    let d = tempfile::tempdir().unwrap();
    let i = d.path().join("in.wav");
    let mut x = vec![0.0f32; 2 * 48_000];
    x[100] = 0.5;
    write_wav(&i, 48_000, 1, &x);
    let (o1, o2) = (d.path().join("o1.wav"), d.path().join("o2.wav"));
    assert!(render(&i, &o1, &[]).status.success());
    assert!(render(&i, &o2, &[]).status.success());
    assert_eq!(std::fs::read(&o1).unwrap(), std::fs::read(&o2).unwrap());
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
