/* Unity tests of the relay frame codec. They run on the host (test-host/Makefile) and, with the same file, under
 * ESP-IDF's Linux target. The vectors are contracts/test-vectors/relay-frames.json, written by the Rust generator. */
#include <string.h>
#include "unity.h"
#include "relayframe.h"
#include "relay_vectors.h"

static void fill(uint8_t *p, size_t n, uint8_t seed) {
    for (size_t i = 0; i < n; i++) p[i] = (uint8_t)(i * 7u + seed);
}

void setUp(void) {}
void tearDown(void) {}

void test_crc_of_the_check_string(void) {
    TEST_ASSERT_EQUAL_HEX16(0x29B1, rf_crc16((const uint8_t *)"123456789", 9));
    TEST_ASSERT_EQUAL_HEX16(0xFFFF, rf_crc16(NULL, 0));
}

void test_crc_vectors(void) {
    for (size_t i = 0; i < V_CRCS; i++) TEST_ASSERT_EQUAL_HEX16(v_crcs[i].crc, rf_crc16(v_crcs[i].data, v_crcs[i].len));
}

void test_valid_frame_vectors_decode_and_re_encode(void) {
    for (size_t i = 0; i < V_FRAMES; i++) {
        rf_frame_t f;
        TEST_ASSERT_EQUAL_MESSAGE(RF_OK, rf_decode(v_frames[i].bytes, v_frame_bytes_len[i], &f), v_frames[i].name);
        TEST_ASSERT_EQUAL(v_frames[i].kind, f.kind);
        TEST_ASSERT_EQUAL(v_frames[i].ttl, f.ttl);
        TEST_ASSERT_EQUAL_UINT32(v_frames[i].msg_id, f.msg_id);
        TEST_ASSERT_EQUAL_UINT16(v_frames[i].src, f.src_relay);
        TEST_ASSERT_EQUAL_UINT16(v_frames[i].dst, f.dst_relay);
        TEST_ASSERT_EQUAL(v_frames[i].idx, f.frag_index);
        TEST_ASSERT_EQUAL(v_frames[i].count, f.frag_count);
        TEST_ASSERT_EQUAL(v_frame_payload_len[i], f.len);
        if (f.len) TEST_ASSERT_EQUAL_MEMORY(v_frames[i].payload, f.payload, f.len);
        uint8_t out[RF_MAX_FRAME_LEN];
        size_t n = rf_encode(&f, out, sizeof out);
        TEST_ASSERT_EQUAL_MESSAGE(v_frame_bytes_len[i], n, v_frames[i].name);
        TEST_ASSERT_EQUAL_MEMORY(v_frames[i].bytes, out, n);
    }
}

void test_invalid_frame_vectors_are_refused_with_the_same_error(void) {
    for (size_t i = 0; i < V_INVALID; i++) {
        rf_frame_t f;
        TEST_ASSERT_EQUAL_MESSAGE(v_invalid[i].error, rf_decode(v_invalid[i].bytes, v_invalid[i].len, &f), v_invalid[i].name);
    }
}

void test_a_full_frame_fits_one_lora_packet(void) {
    TEST_ASSERT_TRUE(RF_MAX_FRAME_LEN <= 255);
    TEST_ASSERT_TRUE(RF_MAX_PAYLOAD <= 240);
    TEST_ASSERT_EQUAL(V_MAX_PAYLOAD, RF_MAX_PAYLOAD);
}

void test_encode_refuses_a_small_buffer(void) {
    rf_frame_t f = {0};
    f.frag_count = 1;
    f.len = 4;
    uint8_t out[21];
    TEST_ASSERT_EQUAL(0, rf_encode(&f, out, 20)); /* needs 21 */
    TEST_ASSERT_EQUAL(21, rf_encode(&f, out, 21));
}

void test_message_vectors_fragment_exactly_as_the_generator_did(void) {
    for (size_t i = 0; i < V_MESSAGES; i++) {
        const v_message_t *m = &v_messages[i];
        uint8_t count = 0;
        rf_frame_t f;
        TEST_ASSERT_EQUAL(RF_OK, rf_fragment(m->msg_id, m->src, m->dst, m->ttl, m->msg, m->msg_len, 0, &f, &count));
        TEST_ASSERT_EQUAL_MESSAGE(m->n_frames, count, m->name);
        for (uint8_t k = 0; k < count; k++) {
            TEST_ASSERT_EQUAL(RF_OK, rf_fragment(m->msg_id, m->src, m->dst, m->ttl, m->msg, m->msg_len, k, &f, &count));
            uint8_t out[RF_MAX_FRAME_LEN];
            size_t n = rf_encode(&f, out, sizeof out);
            TEST_ASSERT_EQUAL_MESSAGE(m->frame_lens[k], n, m->name);
            TEST_ASSERT_EQUAL_MEMORY(m->frames[k], out, n);
        }
    }
}

void test_message_vectors_reassemble(void) {
    for (size_t i = 0; i < V_MESSAGES; i++) {
        const v_message_t *m = &v_messages[i];
        static rf_reasm_t r;
        rf_reasm_init(&r);
        uint8_t out[RF_MAX_MESSAGE];
        size_t out_len = 0;
        int done = 0;
        for (size_t k = 0; k < m->n_frames; k++) {
            rf_frame_t f;
            TEST_ASSERT_EQUAL(RF_OK, rf_decode(m->frames[k], m->frame_lens[k], &f));
            done += rf_reasm_push(&r, &f, 0, out, sizeof out, &out_len);
        }
        TEST_ASSERT_EQUAL_MESSAGE(1, done, m->name);
        TEST_ASSERT_EQUAL(m->msg_len, out_len);
        if (out_len) TEST_ASSERT_EQUAL_MEMORY(m->msg, out, out_len);
    }
}

void test_more_than_255_fragments_are_refused(void) {
    static uint8_t big[255 * RF_MAX_PAYLOAD + 1];
    uint8_t count;
    rf_frame_t f;
    TEST_ASSERT_EQUAL(RF_ERR_TOO_LONG, rf_fragment(1, 1, 2, 3, big, sizeof big, 0, &f, &count));
    TEST_ASSERT_EQUAL(RF_OK, rf_fragment(1, 1, 2, 3, big, sizeof big - 1, 254, &f, &count));
    TEST_ASSERT_EQUAL(255, count);
}

void test_fragments_in_any_order(void) {
    uint8_t msg[3 * RF_MAX_PAYLOAD + 5];
    fill(msg, sizeof msg, 9);
    static rf_reasm_t r;
    rf_reasm_init(&r);
    uint8_t order[] = {3, 1, 0, 2};
    uint8_t out[RF_MAX_MESSAGE];
    size_t out_len = 0;
    int done = 0;
    for (size_t i = 0; i < 4; i++) {
        rf_frame_t f;
        uint8_t count;
        TEST_ASSERT_EQUAL(RF_OK, rf_fragment(1, 1, 2, 3, msg, sizeof msg, order[i], &f, &count));
        done += rf_reasm_push(&r, &f, 0, out, sizeof out, &out_len);
    }
    TEST_ASSERT_EQUAL(1, done);
    TEST_ASSERT_EQUAL(sizeof msg, out_len);
    TEST_ASSERT_EQUAL_MEMORY(msg, out, out_len);
}

void test_a_lost_fragment_is_dropped_after_the_timeout(void) {
    uint8_t msg[2 * RF_MAX_PAYLOAD];
    fill(msg, sizeof msg, 1);
    static rf_reasm_t r;
    rf_reasm_init(&r);
    rf_frame_t f;
    uint8_t count, out[RF_MAX_MESSAGE];
    size_t n;
    rf_fragment(1, 1, 2, 3, msg, sizeof msg, 0, &f, &count);
    TEST_ASSERT_EQUAL(0, rf_reasm_push(&r, &f, 0, out, sizeof out, &n));
    TEST_ASSERT_EQUAL(1, rf_reasm_pending(&r));
    rf_fragment(1, 1, 2, 3, msg, sizeof msg, 1, &f, &count);
    TEST_ASSERT_EQUAL(0, rf_reasm_push(&r, &f, RF_REASSEMBLY_TIMEOUT_MS + 1, out, sizeof out, &n));
    TEST_ASSERT_EQUAL_MESSAGE(1, rf_reasm_pending(&r), "the first fragment expired, the second starts a new partial");
    TEST_ASSERT_EQUAL(1, rf_reasm_expire(&r, 3 * RF_REASSEMBLY_TIMEOUT_MS));
    TEST_ASSERT_EQUAL(0, rf_reasm_pending(&r));
}

void test_the_timeout_survives_a_clock_wrap(void) {
    uint8_t msg[2 * RF_MAX_PAYLOAD] = {0};
    static rf_reasm_t r;
    rf_reasm_init(&r);
    rf_frame_t f;
    uint8_t count, out[RF_MAX_MESSAGE];
    size_t n;
    rf_fragment(1, 1, 2, 3, msg, sizeof msg, 0, &f, &count);
    rf_reasm_push(&r, &f, 0xFFFFFF00u, out, sizeof out, &n);
    TEST_ASSERT_EQUAL(0, rf_reasm_expire(&r, 100)); /* 356 ms later, across the wrap */
    TEST_ASSERT_EQUAL(1, rf_reasm_pending(&r));
}

void test_the_same_message_heard_twice_is_delivered_once(void) {
    uint8_t msg[300];
    fill(msg, sizeof msg, 4);
    static rf_reasm_t r;
    rf_reasm_init(&r);
    uint8_t out[RF_MAX_MESSAGE];
    size_t n;
    int first = 0, again = 0;
    for (int pass = 0; pass < 2; pass++)
        for (uint8_t k = 0; k < 2; k++) {
            rf_frame_t f;
            uint8_t count;
            rf_fragment(5, 1, RF_BROADCAST, 3, msg, sizeof msg, k, &f, &count);
            int d = rf_reasm_push(&r, &f, 10u * pass, out, sizeof out, &n);
            if (pass == 0) first += d; else again += d;
        }
    TEST_ASSERT_EQUAL(1, first);
    TEST_ASSERT_EQUAL(0, again);
    TEST_ASSERT_TRUE(rf_reasm_seen(&r, 1, 5));
    TEST_ASSERT_FALSE(rf_reasm_seen(&r, 1, 6));
}

void test_the_duplicate_cache_holds_the_last_256_messages(void) {
    static rf_reasm_t r;
    rf_reasm_init(&r);
    uint8_t out[RF_MAX_MESSAGE], m = 1;
    size_t n;
    rf_frame_t f;
    uint8_t count;
    for (uint32_t id = 0; id < 256; id++) {
        rf_fragment(id, 1, 2, 3, &m, 1, 0, &f, &count);
        TEST_ASSERT_EQUAL(1, rf_reasm_push(&r, &f, 0, out, sizeof out, &n));
    }
    rf_fragment(0, 1, 2, 3, &m, 1, 0, &f, &count);
    TEST_ASSERT_EQUAL_MESSAGE(0, rf_reasm_push(&r, &f, 1, out, sizeof out, &n), "still remembered");
    rf_fragment(256, 1, 2, 3, &m, 1, 0, &f, &count);
    TEST_ASSERT_EQUAL(1, rf_reasm_push(&r, &f, 2, out, sizeof out, &n));
    rf_fragment(0, 1, 2, 3, &m, 1, 0, &f, &count);
    TEST_ASSERT_EQUAL_MESSAGE(1, rf_reasm_push(&r, &f, 3, out, sizeof out, &n), "message 0 fell out of the cache");
}

void test_conflicting_fragment_counts_drop_the_partial(void) {
    static rf_reasm_t r;
    rf_reasm_init(&r);
    rf_frame_t a = {0}, b = {0};
    a.ttl = b.ttl = 3; a.msg_id = b.msg_id = 1; a.src_relay = b.src_relay = 1;
    a.frag_index = 0; a.frag_count = 3; a.len = RF_MAX_PAYLOAD;
    b.frag_index = 1; b.frag_count = 2; b.len = 1;
    uint8_t out[RF_MAX_MESSAGE];
    size_t n;
    TEST_ASSERT_EQUAL(0, rf_reasm_push(&r, &a, 0, out, sizeof out, &n));
    TEST_ASSERT_EQUAL(0, rf_reasm_push(&r, &b, 0, out, sizeof out, &n));
    TEST_ASSERT_EQUAL(0, rf_reasm_pending(&r));
}

void test_a_message_larger_than_the_buffer_is_dropped_not_overrun(void) {
    static rf_reasm_t r;
    rf_reasm_init(&r);
    rf_frame_t f = {0};
    f.ttl = 3; f.msg_id = 1; f.src_relay = 1; f.frag_count = 255; f.frag_index = 254; f.len = 10;
    uint8_t out[RF_MAX_MESSAGE];
    size_t n;
    TEST_ASSERT_EQUAL(0, rf_reasm_push(&r, &f, 0, out, sizeof out, &n));
    TEST_ASSERT_EQUAL(0, rf_reasm_pending(&r));
}

void test_a_busy_table_drops_the_oldest_partial(void) {
    static rf_reasm_t r;
    rf_reasm_init(&r);
    uint8_t out[RF_MAX_MESSAGE];
    size_t n;
    for (uint32_t id = 1; id <= RF_PARTIAL_SLOTS + 1; id++) {
        rf_frame_t f = {0};
        f.ttl = 3; f.msg_id = id; f.src_relay = 1; f.frag_count = 2; f.frag_index = 0; f.len = RF_MAX_PAYLOAD;
        TEST_ASSERT_EQUAL(0, rf_reasm_push(&r, &f, id, out, sizeof out, &n));
    }
    TEST_ASSERT_EQUAL(RF_PARTIAL_SLOTS, rf_reasm_pending(&r));
}

void test_an_ack_is_never_reassembled_and_goes_back_to_the_sender(void) {
    uint8_t m = 1;
    rf_frame_t f, ack;
    uint8_t count;
    rf_fragment(7, 0x0A0B, 0x0C0D, 3, &m, 1, 0, &f, &count);
    rf_ack_for(&f, 0x0C0D, &ack);
    TEST_ASSERT_EQUAL(RF_KIND_ACK, ack.kind);
    TEST_ASSERT_EQUAL_UINT32(7, ack.msg_id);
    TEST_ASSERT_EQUAL_HEX16(0x0C0D, ack.src_relay);
    TEST_ASSERT_EQUAL_HEX16(0x0A0B, ack.dst_relay);
    TEST_ASSERT_EQUAL(0, ack.len);
    static rf_reasm_t r;
    rf_reasm_init(&r);
    uint8_t out[RF_MAX_MESSAGE];
    size_t n;
    TEST_ASSERT_EQUAL(0, rf_reasm_push(&r, &ack, 0, out, sizeof out, &n));
}

void test_forwarding_decrements_ttl_and_stops_at_one(void) {
    rf_frame_t f = {0}, g;
    f.frag_count = 1;
    f.ttl = 3;
    TEST_ASSERT_EQUAL(1, rf_forwarded(&f, &g));
    TEST_ASSERT_EQUAL(2, g.ttl);
    f.ttl = 2;
    TEST_ASSERT_EQUAL(1, rf_forwarded(&f, &g));
    TEST_ASSERT_EQUAL(1, g.ttl);
    f.ttl = 1;
    TEST_ASSERT_EQUAL(0, rf_forwarded(&f, &g));
    f.ttl = 0;
    TEST_ASSERT_EQUAL(0, rf_forwarded(&f, &g));
}

void test_slip_vectors(void) {
    for (size_t i = 0; i < V_SLIPS; i++) {
        uint8_t out[64];
        size_t n = rf_slip_encode(v_slips[i].data, v_slips[i].len, out, sizeof out);
        TEST_ASSERT_EQUAL(v_slips[i].enc_len, n);
        TEST_ASSERT_EQUAL_MEMORY(v_slips[i].enc, out, n);
    }
    uint8_t tiny[2];
    TEST_ASSERT_EQUAL(0, rf_slip_encode((const uint8_t *)"ab", 2, tiny, sizeof tiny));
}

void test_the_slip_decoder_splits_a_stream_and_survives_garbage(void) {
    uint8_t buf[8], stream[64], a[8], b[8];
    size_t na = rf_slip_encode((const uint8_t[]){1, 2, 3}, 3, a, sizeof a);
    size_t nb = rf_slip_encode((const uint8_t[]){0xC0, 0xDB}, 2, b, sizeof b);
    size_t n = 0;
    stream[n++] = 0x55; stream[n++] = 0x66;
    memcpy(stream + n, a, na); n += na;
    memcpy(stream + n, b, nb); n += nb;
    stream[n++] = 0xC0; stream[n++] = 0xC0;
    rf_slip_dec_t d;
    rf_slip_dec_init(&d, buf, sizeof buf);
    int frames = 0;
    size_t lens[4] = {0};
    uint8_t firsts[4] = {0};
    for (size_t i = 0; i < n; i++)
        if (rf_slip_push(&d, stream[i])) { lens[frames] = d.len; firsts[frames] = d.buf[0]; frames++; }
    TEST_ASSERT_EQUAL(3, frames);
    TEST_ASSERT_EQUAL(2, lens[0]); TEST_ASSERT_EQUAL(0x55, firsts[0]);
    TEST_ASSERT_EQUAL(3, lens[1]); TEST_ASSERT_EQUAL(1, firsts[1]);
    TEST_ASSERT_EQUAL(2, lens[2]); TEST_ASSERT_EQUAL(0xC0, firsts[2]);
}

void test_the_slip_decoder_drops_oversized_and_badly_escaped_frames(void) {
    uint8_t buf[4];
    rf_slip_dec_t d;
    rf_slip_dec_init(&d, buf, sizeof buf);
    const uint8_t in[] = {1, 2, 3, 4, 5, 6, 0xC0, 7, 0xC0, 0xDB, 0x05, 0xC0, 8, 0xC0};
    int frames = 0;
    uint8_t seen[4];
    for (size_t i = 0; i < sizeof in; i++)
        if (rf_slip_push(&d, in[i])) { seen[frames++] = d.buf[0]; }
    TEST_ASSERT_EQUAL(2, frames);
    TEST_ASSERT_EQUAL(7, seen[0]);
    TEST_ASSERT_EQUAL(8, seen[1]);
}

void test_host_frame_vectors(void) {
    for (size_t i = 0; i < V_HOSTS; i++) {
        uint8_t out[64];
        size_t n = rf_host_encode(v_hosts[i].kind, v_hosts[i].dst, v_hosts[i].data, v_hosts[i].data_len, out, sizeof out);
        TEST_ASSERT_EQUAL(v_hosts[i].bytes_len, n);
        TEST_ASSERT_EQUAL_MEMORY(v_hosts[i].bytes, out, n);
        rf_host_frame_t h;
        TEST_ASSERT_EQUAL(RF_OK, rf_host_decode(out, n, &h));
        TEST_ASSERT_EQUAL(v_hosts[i].kind, h.kind);
        TEST_ASSERT_EQUAL_HEX16(v_hosts[i].dst, h.dst_relay);
        TEST_ASSERT_EQUAL(v_hosts[i].data_len, h.len);
        uint8_t slip[64];
        size_t ns = rf_slip_encode(out, n, slip, sizeof slip);
        TEST_ASSERT_EQUAL(v_hosts[i].slip_len, ns);
        TEST_ASSERT_EQUAL_MEMORY(v_hosts[i].slip, slip, ns);
    }
    rf_host_frame_t h;
    TEST_ASSERT_EQUAL(RF_ERR_HOST_FRAME, rf_host_decode((const uint8_t[]){3, 0, 0}, 3, &h));
    TEST_ASSERT_EQUAL(RF_ERR_HOST_FRAME, rf_host_decode((const uint8_t[]){0, 1}, 2, &h));
}

int main(void) {
    UNITY_BEGIN();
    RUN_TEST(test_crc_of_the_check_string);
    RUN_TEST(test_crc_vectors);
    RUN_TEST(test_valid_frame_vectors_decode_and_re_encode);
    RUN_TEST(test_invalid_frame_vectors_are_refused_with_the_same_error);
    RUN_TEST(test_a_full_frame_fits_one_lora_packet);
    RUN_TEST(test_encode_refuses_a_small_buffer);
    RUN_TEST(test_message_vectors_fragment_exactly_as_the_generator_did);
    RUN_TEST(test_message_vectors_reassemble);
    RUN_TEST(test_more_than_255_fragments_are_refused);
    RUN_TEST(test_fragments_in_any_order);
    RUN_TEST(test_a_lost_fragment_is_dropped_after_the_timeout);
    RUN_TEST(test_the_timeout_survives_a_clock_wrap);
    RUN_TEST(test_the_same_message_heard_twice_is_delivered_once);
    RUN_TEST(test_the_duplicate_cache_holds_the_last_256_messages);
    RUN_TEST(test_conflicting_fragment_counts_drop_the_partial);
    RUN_TEST(test_a_message_larger_than_the_buffer_is_dropped_not_overrun);
    RUN_TEST(test_a_busy_table_drops_the_oldest_partial);
    RUN_TEST(test_an_ack_is_never_reassembled_and_goes_back_to_the_sender);
    RUN_TEST(test_forwarding_decrements_ttl_and_stops_at_one);
    RUN_TEST(test_slip_vectors);
    RUN_TEST(test_the_slip_decoder_splits_a_stream_and_survives_garbage);
    RUN_TEST(test_the_slip_decoder_drops_oversized_and_badly_escaped_frames);
    RUN_TEST(test_host_frame_vectors);
    return UNITY_END();
}
