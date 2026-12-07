//! Phase 10, task 1: the relay frame codec (blueprint 10-relay.md): framing, CRC, fragmentation, reassembly, duplicate
//! suppression, timeout, SLIP and the host frame. The shared vectors are checked in `relay_vectors.rs`.
use bitmesh_network::relay::frame::*;
use bitmesh_network::relay::slip::*;

fn data(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i * 7 + 3) as u8).collect()
}

fn frame(index: u8, count: u8, payload: &[u8]) -> RelayFrame {
    RelayFrame { kind: Kind::Data, ttl: 3, msg_id: 0x01020304, src_relay: 0x0A0B, dst_relay: 0x0C0D, frag_index: index, frag_count: count, payload: payload.to_vec() }
}

#[test]
fn crc16_ccitt_false_of_the_check_string() {
    assert_eq!(crc16(b"123456789"), 0x29B1);
    assert_eq!(crc16(&[]), 0xFFFF);
}

#[test]
fn a_frame_has_the_locked_layout() {
    let bytes = frame(1, 2, &[0xAA, 0xBB]).encode();
    assert_eq!(&bytes[..15], &[0xB7, 1, 0, 3, 1, 2, 3, 4, 0x0A, 0x0B, 0x0C, 0x0D, 1, 2, 2]);
    assert_eq!(&bytes[15..17], &[0xAA, 0xBB]);
    let crc = crc16(&bytes[..17]);
    assert_eq!(&bytes[17..], &crc.to_be_bytes());
    assert_eq!(bytes.len(), 19);
}

#[test]
fn encode_decode_round_trips() {
    let f = frame(0, 1, &data(100));
    assert_eq!(RelayFrame::decode(&f.encode()).unwrap(), f);
    let ack = RelayFrame { kind: Kind::Ack, payload: vec![], frag_count: 1, ..frame(0, 1, &[]) };
    assert_eq!(RelayFrame::decode(&ack.encode()).unwrap(), ack);
}

#[test]
fn a_frame_fits_one_lora_packet() {
    let f = frame(0, 1, &data(MAX_PAYLOAD));
    assert!(f.encode().len() <= 255, "{}", f.encode().len());
    assert!(MAX_PAYLOAD <= 240, "the plan's limit");
}

#[test]
fn bad_frames_are_refused() {
    let good = frame(0, 1, &[1, 2, 3]).encode();
    let mut bad_crc = good.clone();
    *bad_crc.last_mut().unwrap() ^= 1;
    assert_eq!(RelayFrame::decode(&bad_crc), Err(FrameError::BadCrc));
    let mut flipped = good.clone();
    flipped[16] ^= 0x10; // a payload bit
    assert_eq!(RelayFrame::decode(&flipped), Err(FrameError::BadCrc));
    for (i, v, want) in [(0usize, 0xB6u8, FrameError::BadMagic), (1, 2, FrameError::BadVersion), (2, 2, FrameError::BadKind)] {
        let mut b = good.clone();
        b[i] = v;
        let n = b.len();
        let crc = crc16(&b[..n - 2]);
        b[n - 2..].copy_from_slice(&crc.to_be_bytes());
        assert_eq!(RelayFrame::decode(&b), Err(want), "byte {i}");
    }
    assert_eq!(RelayFrame::decode(&good[..10]), Err(FrameError::Truncated));
    assert_eq!(RelayFrame::decode(&good[..good.len() - 1]), Err(FrameError::BadLength));
    let mut long = good.clone();
    long.push(0);
    assert_eq!(RelayFrame::decode(&long), Err(FrameError::BadLength));
    for (idx, count) in [(1u8, 1u8), (0, 0)] {
        let b = frame(idx, count, &[1]).encode();
        assert_eq!(RelayFrame::decode(&b), Err(FrameError::BadFragment), "{idx}/{count}");
    }
}

#[test]
fn a_message_is_split_into_fragments_and_merged_back() {
    for size in [0usize, 1, MAX_PAYLOAD - 1, MAX_PAYLOAD, MAX_PAYLOAD + 1, 1000] {
        let msg = data(size);
        let frames = encode_message(9, 1, 2, 3, &msg).unwrap();
        assert_eq!(frames.len(), size.div_ceil(MAX_PAYLOAD).max(1), "size {size}");
        assert!(frames.iter().all(|f| f.frag_count as usize == frames.len() && f.msg_id == 9 && f.ttl == 3));
        let mut r = Reassembler::new();
        let mut out = None;
        for f in &frames {
            out = r.push(f.clone(), 0).or(out);
        }
        assert_eq!(out, Some(msg), "size {size}");
    }
}

#[test]
fn fragments_may_arrive_in_any_order() {
    let msg = data(3 * MAX_PAYLOAD + 5);
    let mut frames = encode_message(1, 1, 2, 3, &msg).unwrap();
    frames.reverse();
    frames.swap(1, 2);
    let mut r = Reassembler::new();
    let got: Vec<_> = frames.into_iter().filter_map(|f| r.push(f, 0)).collect();
    assert_eq!(got, vec![msg]);
}

#[test]
fn a_message_that_needs_more_than_255_fragments_is_refused() {
    assert!(encode_message(1, 1, 2, 3, &data(255 * MAX_PAYLOAD)).is_ok());
    assert_eq!(encode_message(1, 1, 2, 3, &data(255 * MAX_PAYLOAD + 1)), Err(FrameError::TooLong));
}

#[test]
fn a_lost_fragment_means_no_message_and_the_partial_is_dropped_after_the_timeout() {
    let msg = data(2 * MAX_PAYLOAD);
    let frames = encode_message(1, 1, 2, 3, &msg).unwrap();
    let mut r = Reassembler::new();
    assert_eq!(r.push(frames[0].clone(), 0), None);
    assert_eq!(r.pending(), 1);
    // the second fragment comes after the 30 s timeout: the first is gone, so this is the start of a new partial
    assert_eq!(r.push(frames[1].clone(), REASSEMBLY_TIMEOUT_MS + 1), None);
    assert_eq!(r.pending(), 1);
    assert_eq!(r.expire(REASSEMBLY_TIMEOUT_MS * 3), 1);
    assert_eq!(r.pending(), 0);
}

#[test]
fn the_same_message_heard_twice_is_delivered_once() {
    let frames = encode_message(5, 1, 0xFFFF, 3, &data(300)).unwrap();
    let mut r = Reassembler::new();
    let first: Vec<_> = frames.iter().filter_map(|f| r.push(f.clone(), 0)).collect();
    let again: Vec<_> = frames.iter().filter_map(|f| r.push(f.clone(), 10)).collect();
    assert_eq!((first.len(), again.len()), (1, 0));
    // a different message id from the same relay is a new message
    let other = encode_message(6, 1, 0xFFFF, 3, &data(300)).unwrap();
    assert_eq!(other.iter().filter_map(|f| r.push(f.clone(), 20)).count(), 1);
}

#[test]
fn the_duplicate_cache_holds_the_last_256_messages() {
    let mut r = Reassembler::new();
    for id in 0..256u32 {
        assert!(r.push(encode_message(id, 1, 2, 3, &[1]).unwrap().remove(0), 0).is_some());
    }
    assert!(r.push(encode_message(0, 1, 2, 3, &[1]).unwrap().remove(0), 1).is_none(), "still remembered");
    assert!(r.push(encode_message(256, 1, 2, 3, &[1]).unwrap().remove(0), 2).is_some());
    assert!(r.push(encode_message(0, 1, 2, 3, &[1]).unwrap().remove(0), 3).is_some(), "message 0 fell out of the cache");
}

#[test]
fn conflicting_fragment_counts_discard_the_partial_message() {
    let mut r = Reassembler::new();
    assert_eq!(r.push(frame(0, 3, &[1]), 0), None);
    assert_eq!(r.push(frame(1, 2, &[2]), 0), None, "a different count for the same message");
    assert_eq!(r.pending(), 0, "the partial message is dropped, nothing crashes");
}

#[test]
fn an_ack_is_never_reassembled_and_acks_the_sender() {
    let msg = encode_message(7, 0x0A0B, 0x0C0D, 3, &[1, 2]).unwrap();
    let ack = ack_for(&msg[0], 0x0C0D);
    assert_eq!((ack.kind, ack.msg_id, ack.src_relay, ack.dst_relay, ack.payload.len()), (Kind::Ack, 7, 0x0C0D, 0x0A0B, 0));
    assert_eq!(Reassembler::new().push(ack, 0), None);
}

#[test]
fn forwarding_never_goes_below_ttl_one() {
    let f = frame(0, 1, &[1]);
    assert_eq!(RelayFrame { ttl: 3, ..f.clone() }.forwarded().unwrap().ttl, 2);
    assert_eq!(RelayFrame { ttl: 2, ..f.clone() }.forwarded().unwrap().ttl, 1);
    assert!(RelayFrame { ttl: 1, ..f.clone() }.forwarded().is_none(), "a frame at TTL 1 is delivered but not forwarded again");
    assert!(RelayFrame { ttl: 0, ..f }.forwarded().is_none(), "TTL 0 is never forwarded");
}

#[test]
fn slip_escapes_and_round_trips() {
    let raw = vec![0x01, 0xC0, 0x02, 0xDB, 0x03, 0xDB, 0xDC, 0xC0];
    let enc = slip_encode(&raw);
    assert_eq!(enc.first(), Some(&0xC0));
    assert_eq!(enc.last(), Some(&0xC0));
    assert!(!enc[1..enc.len() - 1].contains(&0xC0));
    assert_eq!(slip_decode(&enc).unwrap(), raw);
    assert_eq!(slip_decode(&[0xC0, 0x01, 0xDB, 0x05, 0xC0]), Err(SlipError::BadEscape));
}

#[test]
fn the_slip_decoder_splits_a_stream_and_survives_garbage() {
    let a = slip_encode(&[1, 2, 3]);
    let b = slip_encode(&[0xC0, 0xDB]);
    let mut stream = vec![0x55, 0x66];
    stream.extend(&a);
    stream.extend(&b);
    stream.extend([0xC0, 0xC0]); // empty frames are ignored
    let mut d = SlipDecoder::new(64);
    let mut out = vec![];
    for chunk in stream.chunks(3) {
        out.extend(d.push(chunk));
    }
    // the two garbage bytes before the first END form a frame of their own, which the layer above will refuse
    assert_eq!(out, vec![vec![0x55, 0x66], vec![1, 2, 3], vec![0xC0, 0xDB]]);
    let mut small = SlipDecoder::new(4);
    let got = small.push(&[1, 2, 3, 4, 5, 6, 0xC0, 7, 0xC0]);
    assert_eq!(got, vec![vec![7]], "an oversized frame is dropped, the next one is fine");
}

#[test]
fn host_frames_round_trip() {
    let h = HostFrame { kind: HostKind::Send, dst_relay: 0x1234, data: vec![9, 8, 7] };
    assert_eq!(h.encode(), vec![0, 0x12, 0x34, 9, 8, 7]);
    assert_eq!(HostFrame::decode(&h.encode()).unwrap(), h);
    assert_eq!(HostFrame::decode(&[1, 0, 1]).unwrap().kind, HostKind::Deliver);
    assert_eq!(HostFrame::decode(&[2, 0, 0, 1]).unwrap().kind, HostKind::Status);
    assert_eq!(HostFrame::decode(&[3, 0, 0]), Err(SlipError::BadHostFrame));
    assert_eq!(HostFrame::decode(&[0, 1]), Err(SlipError::BadHostFrame));
}
