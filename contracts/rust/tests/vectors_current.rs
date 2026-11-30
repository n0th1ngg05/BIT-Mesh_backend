//! Phase 1, task 5: the committed vector file equals what the generator produces.
use std::path::Path;

#[test]
fn vectors_are_current() {
    let generated = bitmesh_contracts::vectors::phase1_json();
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../test-vectors/phase1.json");
    let committed = std::fs::read_to_string(&path).expect("contracts/test-vectors/phase1.json exists");
    assert_eq!(
        committed, generated,
        "phase1.json is stale: run `cargo run -p bitmesh-contracts --bin gen_vectors`"
    );
}

#[test]
fn vectors_cover_every_container_and_message_type() {
    let value: serde_json::Value = serde_json::from_str(&bitmesh_contracts::vectors::phase1_json()).unwrap();
    let cases = value["cases"].as_array().unwrap();
    let has = |kind: &str, name: &str| cases.iter().any(|c| c["kind"] == kind && c["name"] == name);
    for s in bitmesh_contracts::samples::containers() {
        assert!(has("container", s.name), "no container case for {}", s.name);
    }
    for t in bitmesh_contracts::MsgType::ALL {
        assert!(has("frame", &format!("frame/{}", t.name())), "no frame case for {}", t.name());
    }
    for n in 1..=5 {
        assert!(has("merkle", &format!("merkle/{n}")), "no merkle case for {n} leaves");
    }
}
