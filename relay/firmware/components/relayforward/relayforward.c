#include "relayforward.h"

#include <string.h>

static uint32_t backoff(rfw_t *w) {
    return RFW_BACKOFF_MIN_MS + w->rnd() % (RFW_BACKOFF_MAX_MS - RFW_BACKOFF_MIN_MS + 1u);
}

static int seen(const rfw_t *w, uint16_t src, uint32_t id, uint16_t idx) {
    for (uint16_t i = 0; i < w->seen_used; i++)
        if (w->seen_id[i] == id && w->seen_src[i] == src && w->seen_idx[i] == idx) return 1;
    return 0;
}

static void remember(rfw_t *w, uint16_t src, uint32_t id, uint16_t idx) {
    w->seen_src[w->seen_next] = src;
    w->seen_id[w->seen_next] = id;
    w->seen_idx[w->seen_next] = idx;
    w->seen_next = (uint16_t)((w->seen_next + 1u) % RFW_SEEN_CACHE);
    if (w->seen_used < RFW_SEEN_CACHE) w->seen_used++;
}

void rfw_init(rfw_t *w, uint16_t my_id, rfw_rand_fn rnd) {
    memset(w, 0, sizeof *w);
    w->me = my_id;
    w->rnd = rnd;
    w->next_msg_id = rnd();
    rf_reasm_init(&w->reasm);
}

void rfw_on_radio(rfw_t *w, const uint8_t *bytes, size_t len, uint32_t now_ms, uint8_t *msg, size_t cap, rfw_tx_t *tx,
                  rfw_result_t *res) {
    rf_frame_t f, fwd;
    memset(res, 0, sizeof *res);
    if (rf_decode(bytes, len, &f) != RF_OK) {
        w->bad_frames++;
        return;
    }
    if (f.src_relay == w->me) return; /* our own transmission heard back */
    uint16_t key = (uint16_t)(((uint16_t)f.kind << 8) | f.frag_index);
    if (seen(w, f.src_relay, f.msg_id, key)) return;
    remember(w, f.src_relay, f.msg_id, key);

    if (f.kind == RF_KIND_ACK) {
        if (f.dst_relay == w->me) {
            for (size_t i = 0; i < RFW_SEND_SLOTS; i++) {
                rfw_pending_t *p = &w->pending[i];
                if (p->used && p->msg_id == f.msg_id && p->dst == f.src_relay) {
                    p->used = 0;
                    res->acked = 1;
                    res->acked_id = f.msg_id;
                }
            }
            return;
        }
        if (rf_forwarded(&f, &fwd)) {
            tx[res->n_tx].frame = fwd;
            tx[res->n_tx++].delay_ms = backoff(w);
        }
        return;
    }

    int for_me = f.dst_relay == w->me || f.dst_relay == RF_BROADCAST;
    if (for_me) {
        size_t out_len = 0;
        if (rf_reasm_push(&w->reasm, &f, now_ms, msg, cap, &out_len)) {
            res->delivered = 1;
            res->from = f.src_relay;
            res->msg_len = out_len;
            if (f.dst_relay == w->me) { /* one ack per complete unicast message */
                rf_ack_for(&f, w->me, &tx[res->n_tx].frame);
                tx[res->n_tx++].delay_ms = 0;
            }
        }
    }
    if (f.dst_relay != w->me && rf_forwarded(&f, &fwd)) {
        tx[res->n_tx].frame = fwd;
        tx[res->n_tx++].delay_ms = backoff(w);
    }
}

uint32_t rfw_send(rfw_t *w, uint16_t dst, const uint8_t *msg, size_t len, uint32_t now_ms, rfw_tx_t *tx, size_t *n_tx) {
    *n_tx = 0;
    if (len > RF_MAX_MESSAGE) return 0;
    rfw_pending_t *slot = NULL;
    if (dst != RF_BROADCAST) {
        for (size_t i = 0; i < RFW_SEND_SLOTS && !slot; i++)
            if (!w->pending[i].used) slot = &w->pending[i];
        if (!slot) return 0;
    }
    uint32_t id = ++w->next_msg_id;
    if (id == 0) id = ++w->next_msg_id;
    uint8_t count = 0;
    for (uint8_t k = 0;; k++) {
        if (rf_fragment(id, w->me, dst, RF_DEFAULT_TTL, msg, len, k, &tx[k].frame, &count) != RF_OK) return 0;
        tx[k].delay_ms = 0;
        if (k + 1u >= count) break;
    }
    *n_tx = count;
    if (slot) {
        slot->used = 1;
        slot->retried = 0;
        slot->dst = dst;
        slot->msg_id = id;
        slot->deadline_ms = now_ms + RFW_ACK_TIMEOUT_MS;
        slot->len = len;
        if (len) memcpy(slot->data, msg, len);
    }
    return id;
}

void rfw_poll(rfw_t *w, uint32_t now_ms, rfw_tx_t *tx, size_t *n_tx, uint32_t *failed, size_t max_failed, size_t *n_failed) {
    *n_tx = 0;
    *n_failed = 0;
    for (size_t i = 0; i < RFW_SEND_SLOTS; i++) {
        rfw_pending_t *p = &w->pending[i];
        if (!p->used || (int32_t)(now_ms - p->deadline_ms) < 0) continue;
        if (!p->retried) {
            uint8_t count = 0;
            rf_frame_t f;
            if (rf_fragment(p->msg_id, w->me, p->dst, RF_DEFAULT_TTL, p->data, p->len, 0, &f, &count) != RF_OK) {
                p->used = 0;
                continue;
            }
            if (*n_tx + count > RFW_MAX_TX) continue; /* no room now: the next poll repeats it */
            for (uint8_t k = 0; k < count; k++) {
                rf_fragment(p->msg_id, w->me, p->dst, RF_DEFAULT_TTL, p->data, p->len, k, &tx[*n_tx].frame, &count);
                tx[(*n_tx)++].delay_ms = 0;
            }
            p->retried = 1;
            p->deadline_ms = now_ms + RFW_ACK_TIMEOUT_MS;
        } else if (*n_failed < max_failed) {
            failed[(*n_failed)++] = p->msg_id;
            p->used = 0;
        }
    }
}
