//! Fingerprints the shader translator, so that cached translations
//! (`src/shader_cache.rs`) last until the translator itself changes and not
//! only until the next build of anything.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// One `[[package]]` of `Cargo.lock`.
#[derive(Default)]
struct Package {
    name: String,
    version: String,
    checksum: String,
    needs: Vec<String>,
}

fn quoted(line: &str, key: &str) -> Option<String> {
    let rest = line.strip_prefix(key)?.trim_start().strip_prefix('=')?.trim();
    Some(rest.trim_matches('"').to_owned())
}

/// The packages of the lock file that `root` is built from, itself included,
/// each as "name version checksum", in order: the part of the lock file that
/// can change a translation. The whole file was hashed before, and one line
/// added to another crate's dependencies (2026-11-27: `victory-formats` in a
/// crate the translator does not use) gave the translator a new identity:
/// every cached translation was made again and a warm-up of 83,579 pipelines
/// counted for nothing. `None` when the file does not read as expected: the
/// caller then hashes all of it, as before.
fn built_from(lock: &str, root: &str) -> Option<Vec<String>> {
    let mut packages: Vec<Package> = Vec::new();
    let mut listing = false;
    for line in lock.lines().map(str::trim) {
        if line == "[[package]]" {
            packages.push(Package::default());
            listing = false;
            continue;
        }
        let Some(package) = packages.last_mut() else { continue };
        if listing {
            if line.starts_with(']') {
                listing = false;
            } else {
                package.needs.push(line.trim_matches(|c| c == '"' || c == ',').to_owned());
            }
        } else if let Some(v) = quoted(line, "name") {
            package.name = v;
        } else if let Some(v) = quoted(line, "version") {
            package.version = v;
        } else if let Some(v) = quoted(line, "checksum") {
            package.checksum = v;
        } else if let Some(rest) = line.strip_prefix("dependencies") {
            let rest = rest.trim_start().strip_prefix('=')?.trim();
            if let Some(inner) = rest.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
                package.needs.extend(inner.split(',').map(|s| s.trim().trim_matches('"').to_owned()).filter(|s| !s.is_empty()));
            } else {
                listing = rest == "[";
            }
        }
    }
    // A dependency is "name", "name version" or "name version (source)".
    let find = |need: &str| -> Vec<usize> {
        let mut words = need.split_whitespace();
        let (name, version) = (words.next().unwrap_or_default(), words.next());
        (0..packages.len()).filter(|&n| packages[n].name == name && version.map_or(true, |v| packages[n].version == v)).collect()
    };
    let mut seen = BTreeSet::new();
    let mut open = find(root);
    if open.is_empty() {
        return None;
    }
    while let Some(n) = open.pop() {
        if !seen.insert(n) {
            continue;
        }
        for need in &packages[n].needs {
            let found = find(need);
            if found.is_empty() {
                return None;
            }
            open.extend(found);
        }
    }
    let mut lines: Vec<String> = seen.into_iter().map(|n| format!("{} {} {}", packages[n].name, packages[n].version, packages[n].checksum)).collect();
    lines.sort();
    Some(lines)
}

fn main() {
    let here = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap_or_default());
    let crates = here.join("..");
    let root = crates.join("..");
    // The translator, what it is built from, and the form entries are kept in.
    let mut all = vec![
        crates.join("victory-shader/Cargo.toml"),
        here.join("src/shader_cache.rs"),
        root.join("rust-toolchain.toml"),
    ];
    let source = crates.join("victory-shader/src");
    println!("cargo:rerun-if-changed={}", source.display());
    files(&source, &mut all);
    all.sort();
    let mut hash = blake3::Hasher::new();
    for path in &all {
        println!("cargo:rerun-if-changed={}", path.display());
        // Names and line endings as they are in every checkout.
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let bytes: Vec<u8> = std::fs::read(path).unwrap_or_default().into_iter().filter(|&b| b != 13).collect();
        hash.update(name.as_bytes());
        hash.update(&(bytes.len() as u64).to_le_bytes());
        hash.update(&bytes);
    }
    // Of the lock file, only the packages the translator is built from.
    let lock_path = root.join("Cargo.lock");
    println!("cargo:rerun-if-changed={}", lock_path.display());
    let lock: String = std::fs::read_to_string(&lock_path).unwrap_or_default().replace('\r', "");
    let part = match built_from(&lock, "victory-shader") {
        Some(lines) => lines.join("\n"),
        None => {
            println!("cargo:warning=translator identity: Cargo.lock did not read as expected, all of it counts");
            lock
        }
    };
    hash.update(b"Cargo.lock");
    hash.update(&(part.len() as u64).to_le_bytes());
    hash.update(part.as_bytes());
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-env=VICTORY_TRANSLATOR={}", hash.finalize().to_hex());
    // What describes and makes the host pipelines: a saved pipeline library is kept until this or
    // the translator changes (`pipeline/library.rs`, `stamp`).
    let mut made_by = vec![here.join("src/pipeline.rs")];
    let folder = here.join("src/pipeline");
    println!("cargo:rerun-if-changed={}", folder.display());
    files(&folder, &mut made_by);
    made_by.sort();
    let mut hash = blake3::Hasher::new();
    for path in &made_by {
        println!("cargo:rerun-if-changed={}", path.display());
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let bytes: Vec<u8> = std::fs::read(path).unwrap_or_default().into_iter().filter(|&b| b != 13).collect();
        hash.update(name.as_bytes());
        hash.update(&(bytes.len() as u64).to_le_bytes());
        hash.update(&bytes);
    }
    println!("cargo:rustc-env=VICTORY_PIPELINES={}", hash.finalize().to_hex());
}
