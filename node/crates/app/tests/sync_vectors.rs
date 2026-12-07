//! The committed `sync-batches.json` is exactly what the generator writes now (and Rust agrees with every case:
//! generating panics otherwise).
use std::path::Path;

#[test]
fn sync_vectors_are_current() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../contracts/test-vectors/sync-batches.json");
    let on_disk = std::fs::read_to_string(&path).expect("sync-batches.json exists; run gen_sync_vectors");
    assert_eq!(on_disk, bitmesh_app::sync_vectors::sync_json(), "sync-batches.json is stale: run gen_sync_vectors");
}

#[test]
fn sync_vectors_cover_a_valid_chain_a_broken_root_and_a_forged_vote() {
    let text = serde_json::to_string(&bitmesh_app::sync_vectors::sync_cases()).unwrap();
    for needle in ["sync/valid_chain", "BadMerkleRoot", "BadVoteSignature"] {
        assert!(text.contains(needle), "no vector for {needle}");
    }
}
