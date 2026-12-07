/*
 * Forwarding decisions of the relay (phase 10 task 3), as portable C so they can be tested on the host. The radio and the
 * host link feed it frames and time; it says what to transmit, what to hand to the host and what to forget.
 *
 * Received frame: CRC check, frame dedup, then
 *   - for this relay (unicast) or broadcast: reassemble; a complete message goes to the host, once;
 *     a complete unicast message is acknowledged (one ack per message);
 *   - not for this relay, or broadcast: forwarded with ttl - 1 after a random 20..120 ms backoff, if ttl > 1.
 * Sent message: fragmented, remembered until acknowledged, repeated once after 5 s, then reported as failed.
 * The relay never looks inside the message.
 */
#ifndef RELAYFORWARD_H
#define RELAYFORWARD_H

#include "relayframe.h"

#ifdef __cplusplus
extern "C" {
#endif

#define RFW_BACKOFF_MIN_MS 20u
#define RFW_BACKOFF_MAX_MS 120u
#define RFW_ACK_TIMEOUT_MS 5000u
#define RFW_SEEN_CACHE 256u
#define RFW_SEND_SLOTS 2u
#define RFW_MAX_TX 16u /* frames one call can ask to transmit (a message of RF_MAX_MESSAGE bytes is 9 fragments) */

typedef uint32_t (*rfw_rand_fn)(void);

typedef struct {
    rf_frame_t frame;
    uint32_t delay_ms; /* wait this long before transmitting */
} rfw_tx_t;

typedef struct {
    uint8_t used;
    uint8_t retried;
    uint16_t dst;
    uint32_t msg_id;
    uint32_t deadline_ms;
    size_t len;
    uint8_t data[RF_MAX_MESSAGE];
} rfw_pending_t;

typedef struct {
    uint16_t me;
    rfw_rand_fn rnd;
    uint32_t next_msg_id;
    rf_reasm_t reasm;
    uint16_t seen_src[RFW_SEEN_CACHE];
    uint32_t seen_id[RFW_SEEN_CACHE];
    uint16_t seen_idx[RFW_SEEN_CACHE]; /* (kind << 8) | fragment index */
    uint16_t seen_used, seen_next;
    rfw_pending_t pending[RFW_SEND_SLOTS];
    uint32_t bad_frames; /* frames dropped for a bad format or CRC */
} rfw_t;

/* A reboot is `rfw_init` again: partial messages and pending sends are gone, nothing else is needed. */
void rfw_init(rfw_t *w, uint16_t my_id, rfw_rand_fn rnd);

typedef struct {
    int delivered;      /* a complete message is in msg[0..msg_len) for the host */
    uint16_t from;      /* the relay it came from */
    size_t msg_len;
    int acked;          /* an ack for one of our messages arrived */
    uint32_t acked_id;
    size_t n_tx;        /* frames to transmit, in tx[0..n_tx) */
} rfw_result_t;

/* A frame came from the radio. `msg` (capacity `cap`) receives a delivered message; `tx` has room for RFW_MAX_TX frames. */
void rfw_on_radio(rfw_t *w, const uint8_t *bytes, size_t len, uint32_t now_ms, uint8_t *msg, size_t cap, rfw_tx_t *tx,
                  rfw_result_t *res);

/* The host asks to send `msg` to relay `dst` (RF_BROADCAST for all). Returns the message id, or 0 when it cannot be sent
 * (too long, or every send slot is busy). The fragments are in tx[0..*n_tx). Unicast messages are kept for one retry. */
uint32_t rfw_send(rfw_t *w, uint16_t dst, const uint8_t *msg, size_t len, uint32_t now_ms, rfw_tx_t *tx, size_t *n_tx);

/* Time passed: fragments to repeat (a message not acknowledged after 5 s is sent once more) in tx, and the ids of messages
 * that were repeated and still got no ack in failed[0..*n_failed) (the host marks the peer unreachable via relay). */
void rfw_poll(rfw_t *w, uint32_t now_ms, rfw_tx_t *tx, size_t *n_tx, uint32_t *failed, size_t max_failed, size_t *n_failed);

#ifdef __cplusplus
}
#endif

#endif
