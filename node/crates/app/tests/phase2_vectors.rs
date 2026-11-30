//! The committed `phase2.json` is exactly what the generator writes now (and Rust agrees with every case:
//! generating panics otherwise).
use std::path::Path;

#[test]
fn phase2_vectors_are_current() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../contracts/test-vectors/phase2.json");
    let on_disk = std::fs::read_to_string(&path).expect("phase2.json exists; run gen_phase2_vectors");
    assert_eq!(on_disk, bitmesh_app::phase2_vectors::phase2_json(), "phase2.json is stale: run gen_phase2_vectors");
}

#[test]
fn phase2_vectors_cover_every_error_the_rules_can_return() {
    let cases = bitmesh_app::phase2_vectors::phase2_cases();
    let text = serde_json::to_string(&cases).unwrap();
    for needle in [
        "BadSignature", "Expired", "NotYetValid", "Revoked", "WrongIssuer", "AddressMismatch", "OutcomeMismatch",
        "VoteMismatch", "PoolMismatch", "BadVoteSignature", "UnknownValidatorKey", "EmptyBlock", "BadPrevHash",
        "BadMerkleRoot", "BadBlockSignature", "high_s",
    ] {
        assert!(text.contains(needle), "no vector for {needle}");
    }
}
