//! Hashes the code that produces fixtures (the emulator sources and this crate's `lib.rs`) so the
//! fixture cache is keyed on the emulator too (`EMU_HASH`).

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
    let entries = std::fs::read_dir(dir).unwrap_or_else(|e| panic!("reading {dir:?}: {e}"));
    for entry in entries {
        let path = entry.expect("directory entry").path();
        if path.is_dir() {
            collect(&path, out);
        } else {
            out.push(path);
        }
    }
}

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let emu = manifest.join("../bfin-emu");
    let dirs = [emu.join("src"), emu.join("sleigh")];
    let files = [emu.join("Cargo.toml"), manifest.join("src/lib.rs")];

    let mut paths = Vec::new();
    for dir in &dirs {
        println!("cargo:rerun-if-changed={}", dir.display());
        collect(dir, &mut paths);
    }
    for file in &files {
        println!("cargo:rerun-if-changed={}", file.display());
        paths.push(file.clone());
    }
    paths.sort();

    let mut hasher = Sha256::new();
    for path in &paths {
        // Relative path too, so renames change the hash.
        let rel = path.strip_prefix(&manifest).unwrap_or(path);
        hasher.update(rel.to_string_lossy().as_bytes());
        hasher.update([0]);
        hasher.update(std::fs::read(path).unwrap_or_else(|e| panic!("reading {path:?}: {e}")));
    }
    let digest = hasher.finalize();
    let hex: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    println!("cargo:rustc-env=MC_DIFF_EMU_HASH={hex}");
}
