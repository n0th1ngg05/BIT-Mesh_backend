#include <string.h>
#include "unity.h"
#include "relayforward.h"

static uint32_t rnd_value;
static uint32_t fake_rnd(void) { return rnd_value; }

static rfw_t w;
static uint8_t msg[RF_MAX_MESSAGE];
static rfw_tx_t tx[RFW_MAX_TX];

void setUp(void) {
    rnd_value = 0;
    rfw_init(&w, 0x0010, fake_rnd);
}
void tearDown(void) {}

/* the radio bytes of fragment `k` of a message */
static size_t air(uint32_t id, uint16_t src, uint16_t dst, uint8_t ttl, const uint8_t *m, size_t n, uint8_t k, uint8_t *out) {
    rf_frame_t f;
    uint8_t count;
    TEST_ASSERT_EQUAL(RF_OK, rf_fragment(id, src, dst, ttl, m, n, k, &f, &count));
    return rf_encode(&f, out, RF_MAX_FRAME_LEN);
}

static rfw_result_t on(const uint8_t *b, size_t n, uint32_t now) {
    rfw_result_t r;
    memset(&r, 0, sizeof r);
    rfw_on_radio(&w, b, n, now, msg, sizeof msg, tx, &r);
    return r;
}

void test_a_unicast_message_for_this_relay_is_delivered_acked_and_not_forwarded(void) {
    uint8_t m[] = {1, 2, 3}, b[RF_MAX_FRAME_LEN];
    size_t n = air(77, 0x0001, 0x0010, 3, m, 3, 0, b);
    rfw_result_t r = on(b, n, 0);
    TEST_ASSERT_EQUAL(1, r.delivered);
    TEST_ASSERT_EQUAL_HEX16(0x0001, r.from);
    TEST_ASSERT_EQUAL(3, r.msg_len);
    TEST_ASSERT_EQUAL_MEMORY(m, msg, 3);
    TEST_ASSERT_EQUAL_MESSAGE(1, r.n_tx, "only the ack");
    TEST_ASSERT_EQUAL(RF_KIND_ACK, tx[0].frame.kind);
    TEST_ASSERT_EQUAL_UINT32(77, tx[0].frame.msg_id);
    TEST_ASSERT_EQUAL_HEX16(0x0010, tx[0].frame.src_relay);
    TEST_ASSERT_EQUAL_HEX16(0x0001, tx[0].frame.dst_relay);
}

void test_a_fragmented_message_gets_one_ack_when_complete(void) {
    uint8_t big[RF_MAX_PAYLOAD * 2 + 10], b[RF_MAX_FRAME_LEN];
    for (size_t i = 0; i < sizeof big; i++) big[i] = (uint8_t)i;
    int acks = 0, delivered = 0;
    for (uint8_t k = 0; k < 3; k++) {
        size_t n = air(5, 0x0002, 0x0010, 3, big, sizeof big, k, b);
        rfw_result_t r = on(b, n, k);
        delivered += r.delivered;
        acks += (int)r.n_tx;
    }
    TEST_ASSERT_EQUAL(1, delivered);
    TEST_ASSERT_EQUAL(1, acks);
    TEST_ASSERT_EQUAL_MEMORY(big, msg, sizeof big);
}

void test_a_frame_for_another_relay_is_forwarded_with_ttl_minus_one_after_a_backoff(void) {
    uint8_t m[] = {9}, b[RF_MAX_FRAME_LEN];
    size_t n = air(1, 0x0001, 0x0020, 3, m, 1, 0, b);
    rfw_result_t r = on(b, n, 0);
    TEST_ASSERT_EQUAL(0, r.delivered);
    TEST_ASSERT_EQUAL(1, r.n_tx);
    TEST_ASSERT_EQUAL(2, tx[0].frame.ttl);
    TEST_ASSERT_EQUAL_HEX16(0x0020, tx[0].frame.dst_relay);
    TEST_ASSERT_EQUAL_HEX16(0x0001, tx[0].frame.src_relay);
}

void test_the_backoff_stays_between_20_and_120_ms(void) {
    uint8_t m[] = {9}, b[RF_MAX_FRAME_LEN];
    uint32_t values[] = {0, 1, 99, 100, 101, 0x7FFFFFFFu, 0xFFFFFFFFu};
    for (size_t i = 0; i < sizeof values / sizeof values[0]; i++) {
        rfw_init(&w, 0x0010, fake_rnd);
        rnd_value = values[i];
        size_t n = air(100 + (uint32_t)i, 1, 0x0020, 3, m, 1, 0, b);
        on(b, n, 0);
        TEST_ASSERT_TRUE(tx[0].delay_ms >= RFW_BACKOFF_MIN_MS);
        TEST_ASSERT_TRUE(tx[0].delay_ms <= RFW_BACKOFF_MAX_MS);
    }
}

void test_ttl_one_and_zero_are_never_forwarded(void) {
    uint8_t m[] = {9}, b[RF_MAX_FRAME_LEN];
    for (uint8_t ttl = 0; ttl <= 1; ttl++) {
        rfw_init(&w, 0x0010, fake_rnd);
        size_t n = air(1, 1, 0x0020, ttl, m, 1, 0, b);
        rfw_result_t r = on(b, n, 0);
        TEST_ASSERT_EQUAL_MESSAGE(0, r.n_tx, "not forwarded");
    }
}

void test_ttl_one_is_still_delivered_to_this_relay(void) {
    uint8_t m[] = {9}, b[RF_MAX_FRAME_LEN];
    size_t n = air(1, 1, 0x0010, 1, m, 1, 0, b);
    TEST_ASSERT_EQUAL(1, on(b, n, 0).delivered);
}

void test_the_same_frame_heard_twice_is_handled_once(void) {
    uint8_t m[] = {9}, b[RF_MAX_FRAME_LEN];
    size_t n = air(1, 1, 0x0020, 3, m, 1, 0, b);
    TEST_ASSERT_EQUAL(1, on(b, n, 0).n_tx);
    TEST_ASSERT_EQUAL_MESSAGE(0, on(b, n, 5).n_tx, "not forwarded a second time");
    uint8_t c[RF_MAX_FRAME_LEN];
    size_t k = air(2, 1, 0x0010, 3, m, 1, 0, c);
    TEST_ASSERT_EQUAL(1, on(c, k, 10).delivered);
    TEST_ASSERT_EQUAL_MESSAGE(0, on(c, k, 11).delivered, "delivered once");
}

void test_a_broadcast_is_delivered_and_forwarded_but_not_acked(void) {
    uint8_t m[] = {4, 5}, b[RF_MAX_FRAME_LEN];
    size_t n = air(3, 0x0003, RF_BROADCAST, 3, m, 2, 0, b);
    rfw_result_t r = on(b, n, 0);
    TEST_ASSERT_EQUAL(1, r.delivered);
    TEST_ASSERT_EQUAL(1, r.n_tx);
    TEST_ASSERT_EQUAL(RF_KIND_DATA, tx[0].frame.kind);
    TEST_ASSERT_EQUAL(2, tx[0].frame.ttl);
}

void test_own_frames_heard_back_are_ignored(void) {
    uint8_t m[] = {1}, b[RF_MAX_FRAME_LEN];
    size_t n = air(1, 0x0010, 0x0020, 3, m, 1, 0, b);
    rfw_result_t r = on(b, n, 0);
    TEST_ASSERT_EQUAL(0, r.n_tx);
    TEST_ASSERT_EQUAL(0, r.delivered);
}

void test_bad_frames_are_dropped_and_counted(void) {
    uint8_t m[] = {1}, b[RF_MAX_FRAME_LEN];
    size_t n = air(1, 1, 0x0010, 3, m, 1, 0, b);
    b[n - 1] ^= 1;
    rfw_result_t r = on(b, n, 0);
    TEST_ASSERT_EQUAL(0, r.delivered + (int)r.n_tx);
    TEST_ASSERT_EQUAL_UINT32(1, w.bad_frames);
    uint8_t junk[] = {1, 2, 3};
    on(junk, 3, 0);
    TEST_ASSERT_EQUAL_UINT32(2, w.bad_frames);
}

void test_an_ack_for_another_relay_is_forwarded_and_an_ack_for_us_is_reported(void) {
    rf_frame_t other = {0};
    other.kind = RF_KIND_ACK; other.ttl = 3; other.msg_id = 9; other.src_relay = 0x0002; other.dst_relay = 0x0030; other.frag_count = 1;
    uint8_t b[RF_MAX_FRAME_LEN];
    size_t n = rf_encode(&other, b, sizeof b);
    rfw_result_t r = on(b, n, 0);
    TEST_ASSERT_EQUAL(1, r.n_tx);
    TEST_ASSERT_EQUAL(RF_KIND_ACK, tx[0].frame.kind);
    TEST_ASSERT_EQUAL(0, r.acked);
    /* an ack for a message we sent */
    uint8_t m[] = {7};
    size_t nt = 0;
    uint32_t id = rfw_send(&w, 0x0002, m, 1, 0, tx, &nt);
    TEST_ASSERT_NOT_EQUAL(0, id);
    rf_frame_t ack = {0};
    ack.kind = RF_KIND_ACK; ack.ttl = 3; ack.msg_id = id; ack.src_relay = 0x0002; ack.dst_relay = 0x0010; ack.frag_count = 1;
    n = rf_encode(&ack, b, sizeof b);
    r = on(b, n, 100);
    TEST_ASSERT_EQUAL(1, r.acked);
    TEST_ASSERT_EQUAL_UINT32(id, r.acked_id);
    TEST_ASSERT_EQUAL(0, r.n_tx);
}

void test_a_sent_message_is_repeated_once_after_5_seconds_then_reported_failed(void) {
    uint8_t m[] = {1, 2, 3};
    size_t n = 0, nf = 0;
    uint32_t failed[4];
    uint32_t id = rfw_send(&w, 0x0002, m, 3, 1000, tx, &n);
    TEST_ASSERT_NOT_EQUAL(0, id);
    TEST_ASSERT_EQUAL(1, n);
    TEST_ASSERT_EQUAL_HEX16(0x0002, tx[0].frame.dst_relay);
    TEST_ASSERT_EQUAL(RF_DEFAULT_TTL, tx[0].frame.ttl);
    rfw_poll(&w, 1000 + RFW_ACK_TIMEOUT_MS - 1, tx, &n, failed, 4, &nf);
    TEST_ASSERT_EQUAL(0, n);
    rfw_poll(&w, 1000 + RFW_ACK_TIMEOUT_MS, tx, &n, failed, 4, &nf);
    TEST_ASSERT_EQUAL_MESSAGE(1, n, "one retry");
    TEST_ASSERT_EQUAL(0, nf);
    TEST_ASSERT_EQUAL_UINT32(id, tx[0].frame.msg_id);
    rfw_poll(&w, 1000 + 2 * RFW_ACK_TIMEOUT_MS, tx, &n, failed, 4, &nf);
    TEST_ASSERT_EQUAL(0, n);
    TEST_ASSERT_EQUAL(1, nf);
    TEST_ASSERT_EQUAL_UINT32(id, failed[0]);
    rfw_poll(&w, 1000 + 5 * RFW_ACK_TIMEOUT_MS, tx, &n, failed, 4, &nf);
    TEST_ASSERT_EQUAL_MESSAGE(0, nf, "reported once");
}

void test_an_ack_cancels_the_retry(void) {
    uint8_t m[] = {1};
    size_t n = 0, nf = 0;
    uint32_t failed[2];
    uint32_t id = rfw_send(&w, 0x0002, m, 1, 0, tx, &n);
    rf_frame_t ack = {0};
    ack.kind = RF_KIND_ACK; ack.ttl = 3; ack.msg_id = id; ack.src_relay = 0x0002; ack.dst_relay = 0x0010; ack.frag_count = 1;
    uint8_t b[RF_MAX_FRAME_LEN];
    size_t len = rf_encode(&ack, b, sizeof b);
    on(b, len, 100);
    rfw_poll(&w, 99999, tx, &n, failed, 2, &nf);
    TEST_ASSERT_EQUAL(0, n);
    TEST_ASSERT_EQUAL(0, nf);
}

void test_a_broadcast_is_sent_once_and_not_tracked(void) {
    uint8_t m[] = {1};
    size_t n = 0, nf = 0;
    uint32_t failed[2];
    TEST_ASSERT_NOT_EQUAL(0, rfw_send(&w, RF_BROADCAST, m, 1, 0, tx, &n));
    rfw_poll(&w, 99999, tx, &n, failed, 2, &nf);
    TEST_ASSERT_EQUAL(0, n + nf);
}

void test_sending_is_refused_when_too_long_or_busy(void) {
    static uint8_t big[RF_MAX_MESSAGE + 1];
    size_t n = 0;
    TEST_ASSERT_EQUAL_UINT32(0, rfw_send(&w, 2, big, sizeof big, 0, tx, &n));
    uint8_t m[] = {1};
    TEST_ASSERT_NOT_EQUAL(0, rfw_send(&w, 2, m, 1, 0, tx, &n));
    TEST_ASSERT_NOT_EQUAL(0, rfw_send(&w, 3, m, 1, 0, tx, &n));
    TEST_ASSERT_EQUAL_UINT32_MESSAGE(0, rfw_send(&w, 4, m, 1, 0, tx, &n), "both send slots are busy");
}

void test_message_ids_are_not_reused_soon(void) {
    uint8_t m[] = {1};
    size_t n;
    uint32_t a = rfw_send(&w, RF_BROADCAST, m, 1, 0, tx, &n);
    uint32_t b = rfw_send(&w, RF_BROADCAST, m, 1, 0, tx, &n);
    TEST_ASSERT_NOT_EQUAL(a, b);
    TEST_ASSERT_NOT_EQUAL(0, a);
}

void test_a_reboot_in_the_middle_of_reassembly_discards_the_partial_message(void) {
    uint8_t big[RF_MAX_PAYLOAD * 2 + 10], b[RF_MAX_FRAME_LEN];
    memset(big, 1, sizeof big);
    size_t n = air(5, 0x0002, 0x0010, 3, big, sizeof big, 0, b);
    on(b, n, 0);
    TEST_ASSERT_EQUAL(1, rf_reasm_pending(&w.reasm));
    rfw_init(&w, 0x0010, fake_rnd); /* reboot */
    TEST_ASSERT_EQUAL(0, rf_reasm_pending(&w.reasm));
    n = air(5, 0x0002, 0x0010, 3, big, sizeof big, 2, b);
    TEST_ASSERT_EQUAL_MESSAGE(0, on(b, n, 10).delivered, "the last fragment alone is not a message");
}

void test_the_frame_cache_holds_the_last_256_frames(void) {
    uint8_t m[] = {1}, b[RF_MAX_FRAME_LEN];
    for (uint32_t id = 0; id < RFW_SEEN_CACHE; id++) {
        size_t n = air(id, 1, 0x0020, 3, m, 1, 0, b);
        TEST_ASSERT_EQUAL(1, on(b, n, 0).n_tx);
    }
    size_t n = air(0, 1, 0x0020, 3, m, 1, 0, b);
    TEST_ASSERT_EQUAL(0, on(b, n, 1).n_tx);
    n = air(RFW_SEEN_CACHE, 1, 0x0020, 3, m, 1, 0, b);
    TEST_ASSERT_EQUAL(1, on(b, n, 2).n_tx);
    n = air(0, 1, 0x0020, 3, m, 1, 0, b);
    TEST_ASSERT_EQUAL_MESSAGE(1, on(b, n, 3).n_tx, "frame 0 fell out of the cache");
}

int main(void) {
    UNITY_BEGIN();
    RUN_TEST(test_a_unicast_message_for_this_relay_is_delivered_acked_and_not_forwarded);
    RUN_TEST(test_a_fragmented_message_gets_one_ack_when_complete);
    RUN_TEST(test_a_frame_for_another_relay_is_forwarded_with_ttl_minus_one_after_a_backoff);
    RUN_TEST(test_the_backoff_stays_between_20_and_120_ms);
    RUN_TEST(test_ttl_one_and_zero_are_never_forwarded);
    RUN_TEST(test_ttl_one_is_still_delivered_to_this_relay);
    RUN_TEST(test_the_same_frame_heard_twice_is_handled_once);
    RUN_TEST(test_a_broadcast_is_delivered_and_forwarded_but_not_acked);
    RUN_TEST(test_own_frames_heard_back_are_ignored);
    RUN_TEST(test_bad_frames_are_dropped_and_counted);
    RUN_TEST(test_an_ack_for_another_relay_is_forwarded_and_an_ack_for_us_is_reported);
    RUN_TEST(test_a_sent_message_is_repeated_once_after_5_seconds_then_reported_failed);
    RUN_TEST(test_an_ack_cancels_the_retry);
    RUN_TEST(test_a_broadcast_is_sent_once_and_not_tracked);
    RUN_TEST(test_sending_is_refused_when_too_long_or_busy);
    RUN_TEST(test_message_ids_are_not_reused_soon);
    RUN_TEST(test_a_reboot_in_the_middle_of_reassembly_discards_the_partial_message);
    RUN_TEST(test_the_frame_cache_holds_the_last_256_frames);
    return UNITY_END();
}
