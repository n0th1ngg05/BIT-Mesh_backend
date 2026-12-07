//! Test vectors for the relay frame codec: `contracts/test-vectors/relay-frames.json`, written by `gen_relay_vectors` and
//! checked by Rust (`tests/relay_vectors.rs`) and by the C codec in the firmware (`relay/firmware`, task 2).
use serde_json::{json, Value};

use super::frame::*;
use super::slip::*;

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn pattern(n: usize, seed: u8) -> Vec<u8> {
    (0..n).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect()
}

fn error_name(e: &FrameError) -> &'static str {
    match e {
        FrameError::Truncated => "truncated",
        FrameError::BadMagic => "bad_magic",
        FrameError::BadVersion => "bad_version",
        FrameError::BadKind => "bad_kind",
        FrameError::BadLength => "bad_length",
        FrameError::BadCrc => "bad_crc",
        FrameError::BadFragment => "bad_fragment",
        FrameError::TooLong => "too_long",
    }
}

fn with_crc(mut body: Vec<u8>) -> Vec<u8> {
    let crc = crc16(&body);
    body.extend(crc.to_be_bytes());
    body
}

pub fn relay_json() -> String {
    let frame_of = |kind: Kind, ttl: u8, msg_id: u32, src: u16, dst: u16, idx: u8, count: u8, payload: Vec<u8>| RelayFrame {
        kind,
        ttl,
        msg_id,
        src_relay: src,
        dst_relay: dst,
        frag_index: idx,
        frag_count: count,
        payload,
    };
    let valid = [
        ("single data frame", frame_of(Kind::Data, 3, 0x01020304, 0x0A0B, 0x0C0D, 0, 1, vec![1, 2, 3])),
        ("broadcast, last fragment", frame_of(Kind::Data, 1, 0xFFFFFFFF, 1, BROADCAST, 4, 5, pattern(40, 1))),
        ("ttl zero", frame_of(Kind::Data, 0, 7, 2, 3, 0, 1, vec![9])),
        ("ack", frame_of(Kind::Ack, 3, 0x01020304, 0x0C0D, 0x0A0B, 0, 1, vec![])),
        ("full payload", frame_of(Kind::Data, 3, 42, 5, 6, 0, 1, pattern(MAX_PAYLOAD, 7))),
    ];
    let frames: Vec<Value> = valid
        .iter()
        .map(|(name, f)| {
            json!({"name": name, "hex": hex(&f.encode()), "kind": f.kind as u8, "ttl": f.ttl, "msg_id": f.msg_id, "src_relay": f.src_relay,
                   "dst_relay": f.dst_relay, "frag_index": f.frag_index, "frag_count": f.frag_count, "payload_hex": hex(&f.payload)})
        })
        .collect();

    let good = frame_of(Kind::Data, 3, 1, 2, 3, 0, 1, vec![1, 2, 3]).encode();
    let mut bad_crc = good.clone();
    *bad_crc.last_mut().unwrap() ^= 1;
    let mut payload_flip = good.clone();
    payload_flip[16] ^= 0x10;
    let fix = |mut b: Vec<u8>, i: usize, v: u8| {
        b[i] = v;
        let n = b.len() - 2;
        let crc = crc16(&b[..n]);
        b[n..].copy_from_slice(&crc.to_be_bytes());
        b
    };
    let mut long = good.clone();
    long.push(0);
    let invalid: Vec<(&str, Vec<u8>)> = vec![
        ("crc wrong", bad_crc),
        ("payload bit flipped", payload_flip),
        ("bad magic", fix(good.clone(), 0, 0xB6)),
        ("bad version", fix(good.clone(), 1, 2)),
        ("bad kind", fix(good.clone(), 2, 2)),
        ("truncated", good[..10].to_vec()),
        ("one byte short", good[..good.len() - 1].to_vec()),
        ("one byte long", long),
        ("index not below count", frame_of(Kind::Data, 3, 1, 2, 3, 1, 1, vec![1]).encode()),
        ("fragment count zero", with_crc(vec![0xB7, 1, 0, 3, 0, 0, 0, 1, 0, 2, 0, 3, 0, 0, 0])),
    ];
    let invalid: Vec<Value> = invalid
        .iter()
        .map(|(name, b)| json!({"name": name, "hex": hex(b), "error": error_name(&RelayFrame::decode(b).unwrap_err())}))
        .collect();

    let messages: Vec<Value> = [("empty", 0usize), ("one fragment", 100), ("exactly one full fragment", MAX_PAYLOAD), ("two fragments", MAX_PAYLOAD + 1), ("five fragments", 4 * MAX_PAYLOAD + 17)]
        .iter()
        .enumerate()
        .map(|(i, (name, size))| {
            let msg = pattern(*size, i as u8);
            let frames = encode_message(1000 + i as u32, 0x0102, 0x0304, DEFAULT_TTL, &msg).unwrap();
            json!({"name": name, "msg_id": 1000 + i as u32, "src_relay": 0x0102, "dst_relay": 0x0304, "ttl": DEFAULT_TTL, "message_hex": hex(&msg),
                   "frames_hex": frames.iter().map(|f| hex(&f.encode())).collect::<Vec<_>>()})
        })
        .collect();

    let crcs: Vec<Value> = [b"123456789".to_vec(), vec![], vec![0], vec![0xFF; 10]].iter().map(|d| json!({"data_hex": hex(d), "crc16": crc16(d)})).collect();
    let slips: Vec<Value> = [vec![], vec![1, 2, 3], vec![0xC0], vec![0xDB], vec![0xDB, 0xDC, 0xC0, 0xDD], vec![0xC0, 0xDB, 0xC0]]
        .iter()
        .map(|d| json!({"data_hex": hex(d), "encoded_hex": hex(&slip_encode(d))}))
        .collect();
    let host: Vec<Value> = [(HostKind::Send, 0x1234u16, vec![9, 8, 7]), (HostKind::Deliver, 0xFFFF, vec![]), (HostKind::Status, 1, vec![0xC0])]
        .iter()
        .map(|(k, dst, data)| {
            let f = HostFrame { kind: *k, dst_relay: *dst, data: data.clone() };
            json!({"kind": *k as u8, "dst_relay": dst, "data_hex": hex(data), "hex": hex(&f.encode()), "slip_hex": hex(&slip_encode(&f.encode()))})
        })
        .collect();

    let doc = json!({
        "note": "Generated by `cargo run -p bitmesh-network --bin gen_relay_vectors`; checked by Rust and by the firmware C codec. Multi-byte fields big-endian, CRC-16/CCITT-FALSE.",
        "max_payload": MAX_PAYLOAD,
        "frames": frames,
        "invalid": invalid,
        "messages": messages,
        "crc16": crcs,
        "slip": slips,
        "host_frames": host,
    });
    serde_json::to_string_pretty(&doc).unwrap() + "\n"
}
