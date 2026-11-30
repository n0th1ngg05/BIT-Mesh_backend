//! Writes `contracts/test-vectors/phase2.json`.
//! Run from app/backend:  cargo run -p bitmesh-app --bin gen_phase2_vectors
use std::path::Path;

fn main() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../contracts/test-vectors/phase2.json");
    std::fs::write(&path, bitmesh_app::phase2_vectors::phase2_json()).expect("write phase2.json");
    println!("wrote {}", path.display());
}
