#include "relayframe.h"

#include <string.h>

#define SLIP_END 0xC0u
#define SLIP_ESC 0xDBu
#define SLIP_ESC_END 0xDCu
#define SLIP_ESC_ESC 0xDDu

uint16_t rf_crc16(const uint8_t *data, size_t len) {
    uint16_t crc = 0xFFFF;
    for (size_t i = 0; i < len; i++) {
        crc ^= (uint16_t)((uint16_t)data[i] << 8);
        for (int b = 0; b < 8; b++) crc = (crc & 0x8000u) ? (uint16_t)((crc << 1) ^ 0x1021u) : (uint16_t)(crc << 1);
    }
    return crc;
}

static void put16(uint8_t *p, uint16_t v) {
    p[0] = (uint8_t)(v >> 8);
    p[1] = (uint8_t)v;
}

static void put32(uint8_t *p, uint32_t v) {
    p[0] = (uint8_t)(v >> 24);
    p[1] = (uint8_t)(v >> 16);
    p[2] = (uint8_t)(v >> 8);
    p[3] = (uint8_t)v;
}

static uint16_t get16(const uint8_t *p) { return (uint16_t)(((uint16_t)p[0] << 8) | p[1]); }

static uint32_t get32(const uint8_t *p) {
    return ((uint32_t)p[0] << 24) | ((uint32_t)p[1] << 16) | ((uint32_t)p[2] << 8) | p[3];
}

size_t rf_encode(const rf_frame_t *f, uint8_t *out, size_t cap) {
    if (f->len > RF_MAX_PAYLOAD) return 0;
    size_t total = RF_MIN_FRAME_LEN + f->len;
    if (cap < total) return 0;
    out[0] = RF_MAGIC;
    out[1] = RF_VERSION;
    out[2] = f->kind;
    out[3] = f->ttl;
    put32(out + 4, f->msg_id);
    put16(out + 8, f->src_relay);
    put16(out + 10, f->dst_relay);
    out[12] = f->frag_index;
    out[13] = f->frag_count;
    out[14] = f->len;
    if (f->len) memcpy(out + RF_HEADER_LEN, f->payload, f->len);
    put16(out + total - 2, rf_crc16(out, total - 2));
    return total;
}

rf_err_t rf_decode(const uint8_t *b, size_t len, rf_frame_t *out) {
    if (len < RF_MIN_FRAME_LEN) return RF_ERR_TRUNCATED;
    if (b[0] != RF_MAGIC) return RF_ERR_BAD_MAGIC;
    if (b[1] != RF_VERSION) return RF_ERR_BAD_VERSION;
    if (b[2] > RF_KIND_ACK) return RF_ERR_BAD_KIND;
    size_t plen = b[14];
    if (len != RF_MIN_FRAME_LEN + plen) return RF_ERR_BAD_LENGTH;
    if (plen > RF_MAX_PAYLOAD) return RF_ERR_BAD_LENGTH;
    if (rf_crc16(b, len - 2) != get16(b + len - 2)) return RF_ERR_BAD_CRC;
    if (b[13] == 0 || b[12] >= b[13]) return RF_ERR_BAD_FRAGMENT;
    out->kind = b[2];
    out->ttl = b[3];
    out->msg_id = get32(b + 4);
    out->src_relay = get16(b + 8);
    out->dst_relay = get16(b + 10);
    out->frag_index = b[12];
    out->frag_count = b[13];
    out->len = (uint8_t)plen;
    if (plen) memcpy(out->payload, b + RF_HEADER_LEN, plen);
    return RF_OK;
}

rf_err_t rf_fragment(uint32_t msg_id, uint16_t src, uint16_t dst, uint8_t ttl, const uint8_t *msg, size_t msg_len,
                     uint8_t index, rf_frame_t *out, uint8_t *count) {
    size_t n = (msg_len + RF_MAX_PAYLOAD - 1) / RF_MAX_PAYLOAD;
    if (n == 0) n = 1;
    if (n > 255) return RF_ERR_TOO_LONG;
    if (index >= n) return RF_ERR_BAD_FRAGMENT;
    size_t start = (size_t)index * RF_MAX_PAYLOAD;
    size_t end = start + RF_MAX_PAYLOAD;
    if (start > msg_len) start = msg_len;
    if (end > msg_len) end = msg_len;
    out->kind = RF_KIND_DATA;
    out->ttl = ttl;
    out->msg_id = msg_id;
    out->src_relay = src;
    out->dst_relay = dst;
    out->frag_index = index;
    out->frag_count = (uint8_t)n;
    out->len = (uint8_t)(end - start);
    if (out->len) memcpy(out->payload, msg + start, out->len);
    *count = (uint8_t)n;
    return RF_OK;
}

int rf_forwarded(const rf_frame_t *in, rf_frame_t *out) {
    if (in->ttl <= 1) return 0;
    *out = *in;
    out->ttl = (uint8_t)(in->ttl - 1);
    return 1;
}

void rf_ack_for(const rf_frame_t *in, uint16_t me, rf_frame_t *out) {
    out->kind = RF_KIND_ACK;
    out->ttl = RF_DEFAULT_TTL;
    out->msg_id = in->msg_id;
    out->src_relay = me;
    out->dst_relay = in->src_relay;
    out->frag_index = 0;
    out->frag_count = 1;
    out->len = 0;
}

/* ---------------------------------------------------------------- reassembly */
void rf_reasm_init(rf_reasm_t *r) { memset(r, 0, sizeof *r); }

size_t rf_reasm_pending(const rf_reasm_t *r) {
    size_t n = 0;
    for (size_t i = 0; i < RF_PARTIAL_SLOTS; i++) n += r->partial[i].used;
    return n;
}

size_t rf_reasm_expire(rf_reasm_t *r, uint32_t now_ms) {
    size_t dropped = 0;
    for (size_t i = 0; i < RF_PARTIAL_SLOTS; i++) {
        if (r->partial[i].used && (uint32_t)(now_ms - r->partial[i].first_ms) > RF_REASSEMBLY_TIMEOUT_MS) {
            r->partial[i].used = 0;
            dropped++;
        }
    }
    return dropped;
}

int rf_reasm_seen(const rf_reasm_t *r, uint16_t src, uint32_t msg_id) {
    for (uint16_t i = 0; i < r->done_used; i++)
        if (r->done_id[i] == msg_id && r->done_src[i] == src) return 1;
    return 0;
}

static void remember(rf_reasm_t *r, uint16_t src, uint32_t msg_id) {
    if (rf_reasm_seen(r, src, msg_id)) return;
    r->done_src[r->done_next] = src;
    r->done_id[r->done_next] = msg_id;
    r->done_next = (uint16_t)((r->done_next + 1u) % RF_DEDUP_CACHE);
    if (r->done_used < RF_DEDUP_CACHE) r->done_used++;
}

static rf_partial_t *find(rf_reasm_t *r, uint16_t src, uint32_t id) {
    for (size_t i = 0; i < RF_PARTIAL_SLOTS; i++)
        if (r->partial[i].used && r->partial[i].src == src && r->partial[i].msg_id == id) return &r->partial[i];
    return NULL;
}

static rf_partial_t *claim(rf_reasm_t *r, uint32_t now_ms) {
    rf_partial_t *oldest = &r->partial[0];
    uint32_t oldest_age = 0;
    for (size_t i = 0; i < RF_PARTIAL_SLOTS; i++) {
        if (!r->partial[i].used) return &r->partial[i];
        uint32_t age = (uint32_t)(now_ms - r->partial[i].first_ms);
        if (age >= oldest_age) {
            oldest_age = age;
            oldest = &r->partial[i];
        }
    }
    return oldest; /* every slot is busy: the oldest partial message is given up */
}

int rf_reasm_push(rf_reasm_t *r, const rf_frame_t *f, uint32_t now_ms, uint8_t *out, size_t cap, size_t *out_len) {
    if (f->kind != RF_KIND_DATA) return 0;
    rf_reasm_expire(r, now_ms);
    if (rf_reasm_seen(r, f->src_relay, f->msg_id)) return 0;
    if (f->frag_count == 0 || f->frag_index >= f->frag_count || f->len > RF_MAX_PAYLOAD) return 0;
    if (f->frag_count == 1) {
        rf_partial_t *old = find(r, f->src_relay, f->msg_id);
        if (old) old->used = 0;
        if (f->len > cap) return 0;
        if (f->len) memcpy(out, f->payload, f->len);
        *out_len = f->len;
        remember(r, f->src_relay, f->msg_id);
        return 1;
    }
    /* the message must fit the buffer; every fragment but the last is full */
    if ((size_t)(f->frag_count - 1u) * RF_MAX_PAYLOAD >= RF_MAX_MESSAGE) return 0;
    int last = f->frag_index == f->frag_count - 1;
    if (!last && f->len != RF_MAX_PAYLOAD) {
        rf_partial_t *p = find(r, f->src_relay, f->msg_id);
        if (p) p->used = 0;
        return 0;
    }
    size_t offset = (size_t)f->frag_index * RF_MAX_PAYLOAD;
    if (offset + f->len > RF_MAX_MESSAGE) {
        rf_partial_t *p = find(r, f->src_relay, f->msg_id);
        if (p) p->used = 0;
        return 0;
    }
    rf_partial_t *p = find(r, f->src_relay, f->msg_id);
    if (p && p->count != f->frag_count) {
        p->used = 0; /* the sender contradicts itself: forget the whole message */
        return 0;
    }
    if (!p) {
        p = claim(r, now_ms);
        memset(p->have, 0, sizeof p->have);
        p->used = 1;
        p->count = f->frag_count;
        p->received = 0;
        p->last_len = 0;
        p->src = f->src_relay;
        p->msg_id = f->msg_id;
        p->first_ms = now_ms;
    }
    uint8_t bit = (uint8_t)(1u << (f->frag_index & 7u));
    if (!(p->have[f->frag_index >> 3] & bit)) {
        p->have[f->frag_index >> 3] |= bit;
        p->received++;
        if (f->len) memcpy(p->data + offset, f->payload, f->len);
        if (last) p->last_len = f->len;
    }
    if (p->received < p->count) return 0;
    size_t total = (size_t)(p->count - 1u) * RF_MAX_PAYLOAD + p->last_len;
    p->used = 0;
    if (total > cap) return 0;
    memcpy(out, p->data, total);
    *out_len = total;
    remember(r, f->src_relay, f->msg_id);
    return 1;
}

/* ---------------------------------------------------------------- host link */
size_t rf_slip_encode(const uint8_t *data, size_t len, uint8_t *out, size_t cap) {
    size_t n = 0;
    if (cap < 2) return 0;
    out[n++] = SLIP_END;
    for (size_t i = 0; i < len; i++) {
        uint8_t b = data[i];
        if (b == SLIP_END || b == SLIP_ESC) {
            if (n + 2 > cap) return 0;
            out[n++] = SLIP_ESC;
            out[n++] = (b == SLIP_END) ? SLIP_ESC_END : SLIP_ESC_ESC;
        } else {
            if (n + 1 > cap) return 0;
            out[n++] = b;
        }
    }
    if (n + 1 > cap) return 0;
    out[n++] = SLIP_END;
    return n;
}

void rf_slip_dec_init(rf_slip_dec_t *d, uint8_t *buf, size_t cap) {
    d->buf = buf;
    d->cap = cap;
    d->len = 0;
    d->escaped = 0;
    d->bad = 0;
}

/* d->bad: 0 reading, 1 dropping until the next END, 2 a frame was just returned (reset on the next call) */
int rf_slip_push(rf_slip_dec_t *d, uint8_t byte) {
    if (d->bad == 2) {
        d->len = 0;
        d->escaped = 0;
        d->bad = 0;
    }
    if (byte == SLIP_END) {
        int complete = d->bad == 0 && !d->escaped && d->len > 0;
        d->escaped = 0;
        if (complete) {
            d->bad = 2;
            return 1;
        }
        d->len = 0;
        d->bad = 0;
        return 0;
    }
    if (d->bad) return 0;
    uint8_t value = byte;
    if (d->escaped) {
        d->escaped = 0;
        if (byte == SLIP_ESC_END) value = SLIP_END;
        else if (byte == SLIP_ESC_ESC) value = SLIP_ESC;
        else {
            d->bad = 1;
            return 0;
        }
    } else if (byte == SLIP_ESC) {
        d->escaped = 1;
        return 0;
    }
    if (d->len >= d->cap) {
        d->bad = 1;
        d->len = 0;
        return 0;
    }
    d->buf[d->len++] = value;
    return 0;
}

size_t rf_host_encode(uint8_t kind, uint16_t dst_relay, const uint8_t *data, size_t len, uint8_t *out, size_t cap) {
    if (cap < 3 + len) return 0;
    out[0] = kind;
    put16(out + 1, dst_relay);
    if (len) memcpy(out + 3, data, len);
    return 3 + len;
}

rf_err_t rf_host_decode(const uint8_t *bytes, size_t len, rf_host_frame_t *out) {
    if (len < 3 || bytes[0] > RF_HOST_STATUS) return RF_ERR_HOST_FRAME;
    out->kind = bytes[0];
    out->dst_relay = get16(bytes + 1);
    out->data = bytes + 3;
    out->len = len - 3;
    return RF_OK;
}
