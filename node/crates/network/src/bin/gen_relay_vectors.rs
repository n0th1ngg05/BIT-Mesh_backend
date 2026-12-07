//! Writes `contracts/test-vectors/relay-frames.json`.
use std::path::Path;

fn main() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../contracts/test-vectors/relay-frames.json");
    std::fs::write(&path, bitmesh_network::relay::vectors::relay_json()).expect("write relay-frames.json");
}
