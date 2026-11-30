//! Phase 1, task 4: Rust contracts (master blueprint 5 and 6).
use bitmesh_contracts::samples::{addr, bl, containers, envelopes, h32, pk, sig};
use bitmesh_contracts::*;
use ssz::{Decode, Encode};
use ssz_types::typenum::U1048576;

#[test]
fn every_container_round_trips() {
    for s in containers() {
        assert!(s.roundtrip_ok, "{} did not round-trip", s.name);
    }
}

#[test]
fn every_message_type_has_a_container() {
    let names: Vec<_> = containers().iter().map(|s| s.name.to_string()).collect();
    for t in MsgType::ALL {
        assert!(names.contains(&t.name()), "{} has no container sample", t.name());
    }
}

#[test]
fn every_frame_round_trips_through_snappy() {
    for (name, env) in envelopes() {
        let back = decode_frame(&encode_frame(&env)).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(back, env, "{name}");
    }
}

#[test]
fn decode_frame_rejects_bad_snappy() {
    let err = decode_frame(b"this is not a snappy frame").unwrap_err();
    assert!(matches!(err, ContractError::Snappy(_)), "{err:?}");
    assert_eq!(err.code(), 1);
}

fn frame_with(env: &Envelope) -> Vec<u8> {
    encode_frame(env)
}

#[test]
fn decode_frame_rejects_version_other_than_1() {
    let (_, mut env) = envelopes().remove(0);
    env.version = 2; // signature stays "valid": version is checked by the decoder, not the signature
    let err = decode_frame(&frame_with(&env)).unwrap_err();
    assert_eq!(err, ContractError::BadVersion(2));
    assert_eq!(err.code(), 1);
}

#[test]
fn decode_frame_rejects_unknown_and_reserved_type() {
    for code in [0u8, 12, 35, 255] {
        let (_, mut env) = envelopes().remove(0);
        env.msg_type = code;
        let err = decode_frame(&frame_with(&env)).unwrap_err();
        assert_eq!(err, ContractError::UnknownMsgType(code));
    }
}

#[test]
fn oversize_payload_is_refused_not_truncated() {
    assert!(ByteList::<U1048576>::new(vec![0; 1_048_577]).is_err());
    // Raw SSZ whose payload is one byte over the limit must fail to decode.
    let (_, env) = envelopes().remove(0);
    let big = Envelope { payload: ByteList::new(vec![7u8; 1_048_576]).unwrap(), ..env };
    assert!(decode_frame(&encode_frame(&big)).is_ok(), "exactly at the limit is fine");
    let mut raw = big.as_ssz_bytes();
    // grow the payload by one byte: the payload ends 64 bytes before the end
    let at = raw.len() - 64;
    raw.insert(at, 9);
    assert!(Envelope::from_ssz_bytes(&raw).is_err());
}

#[test]
fn oversize_list_decoding_fails() {
    // PoolInfo-like list: MemberSetAnnounce.reports allows 64 reports; encode 65 offsets by hand.
    let one = containers().into_iter().find(|s| s.name == "SignedReport").unwrap().ssz;
    let n = 65usize;
    let mut buf = Vec::new();
    // outer container: single variable field -> 4-byte offset (4), then the list
    buf.extend_from_slice(&4u32.to_le_bytes());
    let table = n * 4;
    for i in 0..n {
        buf.extend_from_slice(&((table + i * one.len()) as u32).to_le_bytes());
    }
    for _ in 0..n {
        buf.extend_from_slice(&one);
    }
    assert!(MemberSetAnnounce::from_ssz_bytes(&buf).is_err());
    let ok_n = 64usize;
    let mut good = Vec::new();
    good.extend_from_slice(&4u32.to_le_bytes());
    for i in 0..ok_n {
        good.extend_from_slice(&((ok_n * 4 + i * one.len()) as u32).to_le_bytes());
    }
    for _ in 0..ok_n {
        good.extend_from_slice(&one);
    }
    assert!(MemberSetAnnounce::from_ssz_bytes(&good).is_ok());
}

#[test]
fn pool_id_is_order_independent() {
    let a = [addr(1), addr(2), addr(3)];
    let b = [addr(3), addr(1), addr(2)];
    assert_eq!(pool_id(&a), pool_id(&b));
    assert_ne!(pool_id(&a), pool_id(&[addr(1), addr(2)]));
}

#[test]
fn merkle_root_rules() {
    assert_eq!(merkle_root(&[]), None);
    let (a, b, c) = (h32(1), h32(2), h32(3));
    assert_eq!(merkle_root(&[a]), Some(a));
    let pair = |x: &Hash32, y: &Hash32| sha256(&[x.0, y.0].concat());
    assert_eq!(merkle_root(&[a, b]), Some(pair(&a, &b)));
    assert_eq!(merkle_root(&[a, b, c]), Some(pair(&pair(&a, &b), &pair(&c, &c))));
}

#[test]
fn signing_bytes_prefix() {
    assert_eq!(signing_bytes("tx", b"x"), b"BITMESH/v1/tx\x00x".to_vec());
}

#[test]
fn address_hex_round_trip_and_rejections() {
    let a = Address::from_hex(&format!("0x{}", "ab".repeat(20))).unwrap();
    assert_eq!(a.to_hex(), format!("0x{}", "ab".repeat(20)));
    assert!(Address::from_hex(&"ab".repeat(20)).is_err(), "missing prefix");
    assert!(Address::from_hex(&format!("0x{}", "ab".repeat(19))).is_err(), "too short");
    assert!(Address::from_hex(&format!("0x{}", "zz".repeat(20))).is_err(), "not hex");
    assert!(Address::from_hex("0xabc").is_err(), "odd length");
}

#[test]
fn address_comes_from_key_hash() {
    let key = pk(5);
    let digest = sha256(&key.0);
    assert_eq!(address_from_key(&key).0[..], digest.0[..20]);
}

#[test]
fn tx_id_is_hash_of_ssz_body() {
    let body = bitmesh_contracts::samples::tx_body(1);
    assert_eq!(tx_id(&body), sha256(&body.as_ssz_bytes()));
}

#[test]
fn enums_convert_and_reject_unknown() {
    assert_eq!(MsgType::try_from(14).unwrap(), MsgType::Block);
    assert!(MsgType::try_from(12).is_err());
    assert_eq!(Reason::try_from(12).unwrap(), Reason::ZeroAmount);
    assert!(Reason::try_from(13).is_err());
    assert_eq!(ErrorCode::try_from(6u16).unwrap(), ErrorCode::Conflict);
    assert!(ErrorCode::try_from(7u16).is_err());
    assert_eq!(Attestation::try_from(2).unwrap(), Attestation::Strongbox);
    assert_eq!(AuditKind::ALL.len(), 10);
    assert_eq!(Role::Backup.code(), 4);
    assert_eq!(ReplicaKind::MemberJoined.code(), 5);
    let _ = (bl::<ssz_types::typenum::U8>(1, 1), sig(1));
}
