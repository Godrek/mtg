// Fingerprint the rules and card sources at build time so the web binary only
// carries the compatibility tag. This is a build identifier, not a signature.
use std::{fs, io, path::Path};

fn hash_bytes(hash: &mut u64, bytes: &[u8]) {
    for &byte in bytes {
        *hash = (*hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
    }
}

fn hash_path(hash: &mut u64, path: &Path) -> io::Result<()> {
    if path.is_dir() {
        let mut children = fs::read_dir(path)?
            .map(|entry| entry.map(|entry| entry.path()))
            .collect::<io::Result<Vec<_>>>()?;
        children.sort();
        for child in children {
            hash_path(hash, &child)?;
        }
    } else {
        hash_bytes(hash, path.to_string_lossy().replace('\\', "/").as_bytes());
        hash_bytes(hash, &[0]);
        hash_bytes(hash, &fs::read(path)?);
        hash_bytes(hash, &[0]);
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let mut hash = 0xcbf29ce484222325;
    for input in [
        "../../src/card",
        "../../src/rules",
        "../../src/game",
        "../../src/action",
        "../../src/events",
        "../../src/layers",
        "../../src/mana",
        "../../src/replacement",
        "../../src/session.rs",
        "Cargo.lock",
        "src/play/saves.rs",
    ] {
        println!("cargo:rerun-if-changed={input}");
        hash_path(&mut hash, Path::new(input))?;
    }
    println!("cargo:rustc-env=RULES_FINGERPRINT=r2-{hash:016x}");
    Ok(())
}
