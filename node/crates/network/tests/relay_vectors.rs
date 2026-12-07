//! Phase 10, task 1: the committed `relay-frames.json` is exactly what the generator writes now, and the Rust codec
//! agrees with every case in it (the C codec in the firmware checks the same file).
use std::path::Path;

use bitmesh_network::relay::frame::*;
use bitmesh_network::relay::slip::*;
use bitmesh_network::relay::vectors::relay_json;
use serde_json::Value;

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len() / 2).map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap()).collect()
}

fn committed() -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../contracts/test-vectors/relay-frames.json"))
        .expect("run `cargo run -p bitmesh-network --bin gen_relay_vectors` first")
}

#[test]
fn the_committed_vectors_are_what_the_generator_writes() {
    assert_eq!(committed(), relay_json());
}

#[test]
fn rust_agrees_with_every_vector() {
    let v: Value = serde_json::from_str(&committed()).unwrap();
    assert_eq!(v["max_payload"], MAX_PAYLOAD);
    for f in v["frames"].as_array().unwrap() {
        let bytes = unhex(f["hex"].as_str().unwrap());
        let d = RelayFrame::decode(&bytes).unwrap_or_else(|e| panic!("{}: {e}", f["name"]));
        assert_eq!(d.kind as u64, f["kind"].as_u64().unwrap());
        assert_eq!((d.ttl as u64, d.msg_id as u64, d.src_relay as u64, d.dst_relay as u64), (f["ttl"].as_u64().unwrap(), f["msg_id"].as_u64().unwrap(), f["src_relay"].as_u64().unwrap(), f["dst_relay"].as_u64().unwrap()));
        assert_eq!(d.payload, unhex(f["payload_hex"].as_str().unwrap()));
        assert_eq!(d.encode(), bytes);
    }
    for f in v["invalid"].as_array().unwrap() {
        let err = RelayFrame::decode(&unhex(f["hex"].as_str().unwrap())).unwrap_err();
        let name = format!("{err:?}");
        let want: String = f["error"].as_str().unwrap().split('_').map(|w| w[..1].to_uppercase() + &w[1..]).collect();
        assert_eq!(name, want, "{}", f["name"]);
    }
    for m in v["messages"].as_array().unwrap() {
        let msg = unhex(m["message_hex"].as_str().unwrap());
        let frames = encode_message(m["msg_id"].as_u64().unwrap() as u32, m["src_relay"].as_u64().unwrap() as u16, m["dst_relay"].as_u64().unwrap() as u16, m["ttl"].as_u64().unwrap() as u8, &msg).unwrap();
        let want: Vec<String> = m["frames_hex"].as_array().unwrap().iter().map(|x| x.as_str().unwrap().to_string()).collect();
        let got: Vec<String> = frames.iter().map(|f| f.encode().iter().map(|b| format!("{b:02x}")).collect()).collect();
        assert_eq!(got, want, "{}", m["name"]);
        let mut r = Reassembler::new();
        let out: Vec<_> = frames.into_iter().filter_map(|f| r.push(f, 0)).collect();
        assert_eq!(out, vec![msg]);
    }
    for c in v["crc16"].as_array().unwrap() {
        assert_eq!(crc16(&unhex(c["data_hex"].as_str().unwrap())) as u64, c["crc16"].as_u64().unwrap());
    }
    for s in v["slip"].as_array().unwrap() {
        let data = unhex(s["data_hex"].as_str().unwrap());
        let enc = unhex(s["encoded_hex"].as_str().unwrap());
        assert_eq!(slip_encode(&data), enc);
        assert_eq!(slip_decode(&enc).unwrap(), data);
    }
    for h in v["host_frames"].as_array().unwrap() {
        let bytes = unhex(h["hex"].as_str().unwrap());
        let f = HostFrame::decode(&bytes).unwrap();
        assert_eq!((f.kind as u64, f.dst_relay as u64, f.data), (h["kind"].as_u64().unwrap(), h["dst_relay"].as_u64().unwrap(), unhex(h["data_hex"].as_str().unwrap())));
        assert_eq!(slip_encode(&bytes), unhex(h["slip_hex"].as_str().unwrap()));
    }
}
