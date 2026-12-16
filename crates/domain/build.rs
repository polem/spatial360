// The build script runs on the build host; the purity rules are for the domain code.
#![allow(clippy::disallowed_types, clippy::disallowed_methods)]

use std::hash::{DefaultHasher, Hash, Hasher};

/// `BUILD` changes with the domain's sources, the dependencies, the compiler and the profile: the AVFoundation dylib shares
/// Rust types with its host, so a dylib from another build must be refused.
fn main() {
    let mut hasher = DefaultHasher::new();
    let rustc = std::env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    std::process::Command::new(rustc).arg("-vV").output().expect("rustc runs").stdout.hash(&mut hasher);
    ["PROFILE", "OPT_LEVEL", "DEBUG"].map(|name| std::env::var(name).ok()).hash(&mut hasher);
    std::fs::read("../../Cargo.lock").expect("the workspace has a lockfile").hash(&mut hasher);
    let mut files: Vec<_> = std::fs::read_dir("src").expect("src is readable").map(|e| e.expect("src entry").path()).collect();
    files.sort();
    for file in files {
        std::fs::read(&file).expect("source is readable").hash(&mut hasher);
    }
    println!("cargo::rustc-env=SPATIAL360_BUILD={:016x}", hasher.finish());
    println!("cargo::rerun-if-changed=src");
    println!("cargo::rerun-if-changed=../../Cargo.lock");
}
