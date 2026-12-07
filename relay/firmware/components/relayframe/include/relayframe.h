/*
 * BIT-Mesh relay frame codec (phase 10, blueprint 10-relay.md). Same operations and byte layout as
 * node/crates/network/src/relay/{frame,slip}.rs; the two are tied together by contracts/test-vectors/relay-frames.json.
 * Portable C99, no allocation, no ESP-IDF calls: it builds on the host for the unit tests.
 *
 * Layout, big-endian: magic 0xB7 | version 1 | kind (0 data, 1 ack) | ttl | msg_id u32 | src_relay u16 | dst_relay u16
 * | frag_index u8 | frag_count u8 | len u8 | payload[len] | crc16 (CRC-16/CCITT-FALSE) over all previous bytes.
 */
#ifndef RELAYFRAME_H
#define RELAYFRAME_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define RF_MAGIC 0xB7u
#define RF_VERSION 1u
#define RF_BROADCAST 0xFFFFu
#define RF_DEFAULT_TTL 3u
#define RF_HEADER_LEN 15u
#define RF_MIN_FRAME_LEN 17u
/* 255 bytes of LoRa packet minus header and CRC [OPEN-108]; the plan's "<= 240" would not fit */
#define RF_MAX_PAYLOAD 238u
#define RF_MAX_FRAME_LEN (RF_MIN_FRAME_LEN + RF_MAX_PAYLOAD)
#define RF_REASSEMBLY_TIMEOUT_MS 30000u
#define RF_DEDUP_CACHE 256u
/* the largest BIT-Mesh message the relay reassembles (compile-time; the carried message types are far smaller) */
#ifndef RF_MAX_MESSAGE
#define RF_MAX_MESSAGE 2048u
#endif
#ifndef RF_PARTIAL_SLOTS
#define RF_PARTIAL_SLOTS 4u
#endif

typedef enum {
    RF_OK = 0,
    RF_ERR_TRUNCATED,
    RF_ERR_BAD_MAGIC,
    RF_ERR_BAD_VERSION,
    RF_ERR_BAD_KIND,
    RF_ERR_BAD_LENGTH,
    RF_ERR_BAD_CRC,
    RF_ERR_BAD_FRAGMENT,
    RF_ERR_TOO_LONG,
    RF_ERR_BUFFER,
    RF_ERR_ESCAPE,
    RF_ERR_HOST_FRAME
} rf_err_t;

typedef enum { RF_KIND_DATA = 0, RF_KIND_ACK = 1 } rf_kind_t;

typedef struct {
    uint8_t kind;
    uint8_t ttl;
    uint32_t msg_id;
    uint16_t src_relay;
    uint16_t dst_relay;
    uint8_t frag_index;
    uint8_t frag_count;
    uint8_t len;
    uint8_t payload[RF_MAX_PAYLOAD];
} rf_frame_t;

uint16_t rf_crc16(const uint8_t *data, size_t len);

/* Writes the frame to `out` (capacity `cap`); returns its length, or 0 when it does not fit or has len > RF_MAX_PAYLOAD. */
size_t rf_encode(const rf_frame_t *f, uint8_t *out, size_t cap);
rf_err_t rf_decode(const uint8_t *bytes, size_t len, rf_frame_t *out);

/* Fragment number `index` of a message; `*count` receives the number of fragments. RF_ERR_TOO_LONG above 255 fragments. */
rf_err_t rf_fragment(uint32_t msg_id, uint16_t src, uint16_t dst, uint8_t ttl, const uint8_t *msg, size_t msg_len,
                     uint8_t index, rf_frame_t *out, uint8_t *count);

/* The frame to retransmit (ttl - 1). Returns 0 when it must not be forwarded: ttl 1 ends here, ttl 0 is never forwarded. */
int rf_forwarded(const rf_frame_t *in, rf_frame_t *out);

/* The acknowledgement relay `me` sends back for a complete message. */
void rf_ack_for(const rf_frame_t *in, uint16_t me, rf_frame_t *out);

/* ---- reassembly and duplicate suppression ---- */
typedef struct {
    uint8_t used;
    uint8_t count;
    uint8_t received;
    uint8_t last_len;
    uint8_t have[32]; /* bitmap of fragment indexes */
    uint16_t src;
    uint32_t msg_id;
    uint32_t first_ms;
    uint8_t data[RF_MAX_MESSAGE];
} rf_partial_t;

typedef struct {
    rf_partial_t partial[RF_PARTIAL_SLOTS];
    uint16_t done_src[RF_DEDUP_CACHE];
    uint32_t done_id[RF_DEDUP_CACHE];
    uint16_t done_used; /* number of valid entries, up to RF_DEDUP_CACHE */
    uint16_t done_next; /* where the next entry goes (oldest is overwritten) */
} rf_reasm_t;

void rf_reasm_init(rf_reasm_t *r);

/* Drops partial messages older than the timeout; returns how many. Times are milliseconds, wrap-safe. */
size_t rf_reasm_expire(rf_reasm_t *r, uint32_t now_ms);

/* Number of messages still waiting for fragments. */
size_t rf_reasm_pending(const rf_reasm_t *r);

/* 1 when `f` completed a message (copied to `out`, its length in `*out_len`), 0 otherwise: more fragments needed, an ack,
 * a message already delivered, a contradiction (different fragment count) or a message larger than RF_MAX_MESSAGE.
 * With every slot busy the oldest partial message is dropped. */
int rf_reasm_push(rf_reasm_t *r, const rf_frame_t *f, uint32_t now_ms, uint8_t *out, size_t cap, size_t *out_len);

/* 1 when (src, msg_id) is a message already delivered (the last RF_DEDUP_CACHE are remembered). */
int rf_reasm_seen(const rf_reasm_t *r, uint16_t src, uint32_t msg_id);

/* ---- host link: SLIP and the host frame ---- */
/* END data END with escapes; returns the length, or 0 if `cap` is too small. Worst case 2 * len + 2. */
size_t rf_slip_encode(const uint8_t *data, size_t len, uint8_t *out, size_t cap);

typedef struct {
    uint8_t *buf;
    size_t cap;
    size_t len;
    uint8_t escaped;
    uint8_t bad;
} rf_slip_dec_t;

void rf_slip_dec_init(rf_slip_dec_t *d, uint8_t *buf, size_t cap);
/* Feed one byte; returns 1 when a frame is complete (`d->buf`, `d->len`), valid until the next call. Empty, oversized and
 * badly escaped frames are dropped. */
int rf_slip_push(rf_slip_dec_t *d, uint8_t byte);

typedef enum { RF_HOST_SEND = 0, RF_HOST_DELIVER = 1, RF_HOST_STATUS = 2 } rf_host_kind_t;

typedef struct {
    uint8_t kind;
    uint16_t dst_relay;
    const uint8_t *data; /* points into the decoded buffer */
    size_t len;
} rf_host_frame_t;

size_t rf_host_encode(uint8_t kind, uint16_t dst_relay, const uint8_t *data, size_t len, uint8_t *out, size_t cap);
rf_err_t rf_host_decode(const uint8_t *bytes, size_t len, rf_host_frame_t *out);

#ifdef __cplusplus
}
#endif

#endif
