//! Writes `contracts/test-vectors/sync-batches.json`.
//! Run from app/backend:  cargo run -p bitmesh-app --bin gen_sync_vectors
use std::path::Path;

fn main() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../contracts/test-vectors/sync-batches.json");
    std::fs::write(&path, bitmesh_app::sync_vectors::sync_json()).expect("write sync-batches.json");
    println!("wrote {}", path.display());
}
