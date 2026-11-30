//! Writes `contracts/test-vectors/phase1.json`.
//! Run from app/backend:  cargo run -p bitmesh-contracts --bin gen_vectors
use std::path::Path;

fn main() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../test-vectors/phase1.json");
    std::fs::write(&path, bitmesh_contracts::vectors::phase1_json()).expect("write phase1.json");
    println!("wrote {}", path.display());
}
