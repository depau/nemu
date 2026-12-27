//! Gives this version of the translator and of the CPU it works for a number: saved host
//! code must never meet another one.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;

fn add(path: &Path, hasher: &mut DefaultHasher) {
    if path.is_dir() {
        let mut inside: Vec<_> = std::fs::read_dir(path).unwrap().map(|f| f.unwrap().path()).collect();
        inside.sort();
        inside.iter().for_each(|p| add(p, hasher));
    } else if let Ok(contents) = std::fs::read(path) {
        contents.hash(hasher);
    }
}

fn main() {
    let mut hasher = DefaultHasher::new();
    // the lock file names the versions of Cranelift's parts
    for path in ["src", "../nemu-cpu-arm926/src", "../../Cargo.lock"] {
        println!("cargo::rerun-if-changed={path}");
        add(Path::new(path), &mut hasher);
    }
    println!("cargo::rustc-env=NEMU_JIT_BUILD={:016x}", hasher.finish());
}
