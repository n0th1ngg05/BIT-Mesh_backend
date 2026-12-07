/* BIT-Mesh LoRa relay firmware (phase 10). Frames, forwards and deduplicates; never reads the BIT-Mesh payload.
 * One core task owns all state (`rfw_t`): the radio, the host links and a 100 ms tick put events in its queue. A transmit task
 * waits out each frame's backoff and sends it. Not built against ESP-IDF or run on hardware. */
#include <string.h>

#include "config.h"
#include "esp_log.h"
#include "esp_random.h"
#include "esp_timer.h"
#include "freertos/FreeRTOS.h"
#include "freertos/queue.h"
#include "freertos/task.h"
#include "host_link.h"
#include "nvs_flash.h"
#include "radio.h"
#include "relayforward.h"
#include "relayframe.h"

static const char *TAG = "relay";

typedef struct {
    uint8_t kind; /* 0 radio frame, 1 host frame, 2 tick */
    uint16_t len;
    uint8_t data[3 + 2048 + 16];
} event_t;

static QueueHandle_t g_events, g_tx;
static rfw_t g_rfw;
static uint16_t g_id;
static uint8_t g_msg[RF_MAX_MESSAGE];

static uint32_t now_ms(void) { return (uint32_t)(esp_timer_get_time() / 1000); }
static uint32_t rnd(void) { return esp_random(); }

static void post(uint8_t kind, const uint8_t *data, size_t len) {
    static event_t e;
    if (len > sizeof e.data) return;
    e.kind = kind;
    e.len = (uint16_t)len;
    if (len) memcpy(e.data, data, len);
    xQueueSend(g_events, &e, 0); /* a full queue drops the event: the radio and the host retry */
}

static void on_radio(const uint8_t *d, size_t n, int8_t rssi, int8_t snr) {
    (void)rssi; (void)snr;
    post(0, d, n);
}

static void on_host(const uint8_t *d, size_t n) { post(1, d, n); }

static void to_hosts(uint8_t kind, uint16_t dst, const uint8_t *data, size_t len) {
    static uint8_t out[3 + 2048 + 16];
    size_t n = rf_host_encode(kind, dst, data, len, out, sizeof out);
    if (!n) return;
    serial_link_send(out, n);
    ble_link_send(out, n);
}

static void status(uint8_t type, const uint8_t *body, size_t len) {
    uint8_t d[16];
    d[0] = type;
    if (len > sizeof d - 1) return;
    if (len) memcpy(d + 1, body, len);
    to_hosts(RF_HOST_STATUS, g_id, d, 1 + len);
}

static void status_u32(uint8_t type, uint32_t v) {
    uint8_t b[4] = {(uint8_t)(v >> 24), (uint8_t)(v >> 16), (uint8_t)(v >> 8), (uint8_t)v};
    status(type, b, 4);
}

static void queue_tx(const rfw_tx_t *tx, size_t n) {
    for (size_t i = 0; i < n; i++) xQueueSend(g_tx, &tx[i], pdMS_TO_TICKS(50));
}

static void tx_task(void *arg) {
    rfw_tx_t t;
    uint8_t bytes[RF_MAX_FRAME_LEN];
    (void)arg;
    for (;;) {
        if (xQueueReceive(g_tx, &t, portMAX_DELAY) != pdTRUE) continue;
        if (t.delay_ms) vTaskDelay(pdMS_TO_TICKS(t.delay_ms));
        size_t n = rf_encode(&t.frame, bytes, sizeof bytes);
        if (n && radio_transmit(bytes, n) != ESP_OK) ESP_LOGW(TAG, "transmit failed");
    }
}

static void handle_host(const uint8_t *d, size_t n) {
    static rfw_tx_t tx[RFW_MAX_TX];
    rf_host_frame_t h;
    size_t n_tx = 0;
    if (rf_host_decode(d, n, &h) != RF_OK || h.kind != RF_HOST_SEND) {
        uint8_t reason = 3;
        status(2, &reason, 1);
        return;
    }
    uint32_t id = rfw_send(&g_rfw, h.dst_relay, h.data, h.len, now_ms(), tx, &n_tx);
    if (id == 0) {
        uint8_t reason = h.len > RF_MAX_MESSAGE ? 1 : 2;
        status(2, &reason, 1);
        return;
    }
    status_u32(1, id);
    queue_tx(tx, n_tx);
}

static void core_task(void *arg) {
    static event_t e;
    static rfw_tx_t tx[RFW_MAX_TX];
    uint32_t last_info = 0;
    (void)arg;
    for (;;) {
        BaseType_t got = xQueueReceive(g_events, &e, pdMS_TO_TICKS(100));
        uint32_t now = now_ms();
        if (got == pdTRUE && e.kind == 0) {
            rfw_result_t r;
            rfw_on_radio(&g_rfw, e.data, e.len, now, g_msg, sizeof g_msg, tx, &r);
            if (r.delivered) to_hosts(RF_HOST_DELIVER, r.from, g_msg, r.msg_len);
            if (r.acked) status_u32(3, r.acked_id);
            queue_tx(tx, r.n_tx);
        } else if (got == pdTRUE && e.kind == 1) {
            handle_host(e.data, e.len);
        }
        size_t n_tx, n_failed;
        uint32_t failed[4];
        rfw_poll(&g_rfw, now, tx, &n_tx, failed, 4, &n_failed);
        queue_tx(tx, n_tx);
        for (size_t i = 0; i < n_failed; i++) status_u32(4, failed[i]);
        rf_reasm_expire(&g_rfw.reasm, now);
        if (now - last_info >= 10000) {
            uint8_t body[5] = {(uint8_t)(g_rfw.bad_frames >> 24), (uint8_t)(g_rfw.bad_frames >> 16), (uint8_t)(g_rfw.bad_frames >> 8),
                               (uint8_t)g_rfw.bad_frames, 0};
            for (size_t i = 0; i < RFW_SEND_SLOTS; i++) body[4] = (uint8_t)(body[4] + g_rfw.pending[i].used);
            status(0, body, sizeof body);
            last_info = now;
        }
    }
}

void app_main(void) {
    esp_err_t e = nvs_flash_init();
    if (e == ESP_ERR_NVS_NO_FREE_PAGES || e == ESP_ERR_NVS_NEW_VERSION_FOUND) {
        nvs_flash_erase();
        e = nvs_flash_init();
    }
    if (e != ESP_OK) return;
    relay_config_t cfg;
    relay_config_load(&cfg);
    g_id = cfg.relay_id;
    rfw_init(&g_rfw, g_id, rnd);
    g_events = xQueueCreate(8, sizeof(event_t));
    g_tx = xQueueCreate(16, sizeof(rfw_tx_t));
    if (!g_events || !g_tx) return;
    xTaskCreate(core_task, "core", 8192, NULL, 5, NULL);
    xTaskCreate(tx_task, "tx", 4096, NULL, 4, NULL);
    serial_link_start(on_host);
    ble_link_start(on_host, g_id);
    if (radio_init(&cfg.radio, on_radio) != ESP_OK) ESP_LOGE(TAG, "the radio did not start: check the pins in menuconfig");
}
