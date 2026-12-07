/* Host link over Bluetooth LE (NimBLE GATT server): the same SLIP stream as the serial link, written by the phone to the RX
 * characteristic and notified back on the TX characteristic. Service and characteristic UUIDs are fixed here and in the Android
 * `RelayBle.kt`; they are builder choices (OPEN-109).
 *   service  6f0b0001-b7e5-4c0f-9a3e-2d5c1f7a0001
 *   RX       6f0b0002-b7e5-4c0f-9a3e-2d5c1f7a0001  (phone writes, with or without response)
 *   TX       6f0b0003-b7e5-4c0f-9a3e-2d5c1f7a0001  (relay notifies)
 * Not built against ESP-IDF or run on hardware. */
#include <stdio.h>
#include <string.h>

#include "esp_log.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "host/ble_hs.h"
#include "host/util/util.h"
#include "host_link.h"
#include "nimble/nimble_port.h"
#include "nimble/nimble_port_freertos.h"
#include "relayframe.h"
#include "sdkconfig.h"
#include "services/gap/ble_svc_gap.h"
#include "services/gatt/ble_svc_gatt.h"

static const char *TAG = "ble_link";

/* UUIDs in NimBLE's little-endian byte order */
static const ble_uuid128_t SVC_UUID = BLE_UUID128_INIT(0x01, 0x00, 0x7a, 0x1f, 0x5c, 0x2d, 0x3e, 0x9a, 0x0f, 0x4c, 0xe5, 0xb7, 0x01, 0x00, 0x0b, 0x6f);
static const ble_uuid128_t RX_UUID = BLE_UUID128_INIT(0x01, 0x00, 0x7a, 0x1f, 0x5c, 0x2d, 0x3e, 0x9a, 0x0f, 0x4c, 0xe5, 0xb7, 0x02, 0x00, 0x0b, 0x6f);
static const ble_uuid128_t TX_UUID = BLE_UUID128_INIT(0x01, 0x00, 0x7a, 0x1f, 0x5c, 0x2d, 0x3e, 0x9a, 0x0f, 0x4c, 0xe5, 0xb7, 0x03, 0x00, 0x0b, 0x6f);

#define MAX_HOST_FRAME (3 + 2048 + 16)

static host_rx_cb_t g_cb;
static uint16_t g_tx_handle;
static uint16_t g_conn = BLE_HS_CONN_HANDLE_NONE;
static uint8_t g_own_addr_type;
static uint8_t g_name[32];
static rf_slip_dec_t g_dec;
static uint8_t g_frame[MAX_HOST_FRAME];

static int gap_event(struct ble_gap_event *event, void *arg);

static int chr_access(uint16_t conn, uint16_t attr, struct ble_gatt_access_ctxt *ctxt, void *arg) {
    (void)conn; (void)attr; (void)arg;
    if (ctxt->op != BLE_GATT_ACCESS_OP_WRITE_CHR) return BLE_ATT_ERR_UNLIKELY;
    uint8_t chunk[512];
    uint16_t len = OS_MBUF_PKTLEN(ctxt->om);
    if (len > sizeof chunk) return BLE_ATT_ERR_INVALID_ATTR_VALUE_LEN;
    if (os_mbuf_copydata(ctxt->om, 0, len, chunk) != 0) return BLE_ATT_ERR_UNLIKELY;
    for (uint16_t i = 0; i < len; i++)
        if (rf_slip_push(&g_dec, chunk[i]) && g_cb) g_cb(g_dec.buf, g_dec.len);
    return 0;
}

static const struct ble_gatt_svc_def g_svcs[] = {
    {.type = BLE_GATT_SVC_TYPE_PRIMARY,
     .uuid = &SVC_UUID.u,
     .characteristics = (struct ble_gatt_chr_def[]){
         {.uuid = &RX_UUID.u, .access_cb = chr_access, .flags = BLE_GATT_CHR_F_WRITE | BLE_GATT_CHR_F_WRITE_NO_RSP},
         {.uuid = &TX_UUID.u, .access_cb = chr_access, .val_handle = &g_tx_handle, .flags = BLE_GATT_CHR_F_NOTIFY},
         {0}}},
    {0}};

static void advertise(void) {
    struct ble_hs_adv_fields fields = {0};
    fields.flags = BLE_HS_ADV_F_DISC_GEN | BLE_HS_ADV_F_BREDR_UNSUP;
    fields.name = g_name;
    fields.name_len = (uint8_t)strlen((const char *)g_name);
    fields.name_is_complete = 1;
    if (ble_gap_adv_set_fields(&fields) != 0) return;
    struct ble_gap_adv_params params = {0};
    params.conn_mode = BLE_GAP_CONN_MODE_UND;
    params.disc_mode = BLE_GAP_DISC_MODE_GEN;
    int rc = ble_gap_adv_start(g_own_addr_type, NULL, BLE_HS_FOREVER, &params, gap_event, NULL);
    if (rc != 0) ESP_LOGE(TAG, "advertising failed: %d", rc);
}

static int gap_event(struct ble_gap_event *event, void *arg) {
    (void)arg;
    switch (event->type) {
    case BLE_GAP_EVENT_CONNECT:
        if (event->connect.status == 0) {
            g_conn = event->connect.conn_handle;
            rf_slip_dec_init(&g_dec, g_frame, sizeof g_frame);
        } else {
            advertise();
        }
        break;
    case BLE_GAP_EVENT_DISCONNECT:
        g_conn = BLE_HS_CONN_HANDLE_NONE;
        advertise();
        break;
    case BLE_GAP_EVENT_ADV_COMPLETE:
        advertise();
        break;
    default:
        break;
    }
    return 0;
}

static void on_sync(void) {
    if (ble_hs_id_infer_auto(0, &g_own_addr_type) != 0) {
        ESP_LOGE(TAG, "no Bluetooth address");
        return;
    }
    advertise();
}

static void host_task(void *arg) {
    (void)arg;
    nimble_port_run();
    nimble_port_freertos_deinit();
}

esp_err_t ble_link_start(host_rx_cb_t cb, uint16_t relay_id) {
    g_cb = cb;
    snprintf((char *)g_name, sizeof g_name, "%s-%04X", CONFIG_RELAY_BLE_NAME, relay_id);
    rf_slip_dec_init(&g_dec, g_frame, sizeof g_frame);
    if (nimble_port_init() != ESP_OK) return ESP_FAIL;
    ble_hs_cfg.sync_cb = on_sync;
    ble_svc_gap_init();
    ble_svc_gatt_init();
    if (ble_svc_gap_device_name_set((const char *)g_name) != 0) return ESP_FAIL;
    if (ble_gatts_count_cfg(g_svcs) != 0 || ble_gatts_add_svcs(g_svcs) != 0) return ESP_FAIL;
    nimble_port_freertos_init(host_task);
    return ESP_OK;
}

void ble_link_send(const uint8_t *host_frame, size_t len) {
    if (g_conn == BLE_HS_CONN_HANDLE_NONE) return;
    uint8_t slip[2 * MAX_HOST_FRAME + 2];
    size_t n = rf_slip_encode(host_frame, len, slip, sizeof slip);
    size_t chunk = ble_att_mtu(g_conn) > 3 ? (size_t)ble_att_mtu(g_conn) - 3 : 20;
    for (size_t off = 0; off < n; off += chunk) {
        size_t part = n - off < chunk ? n - off : chunk;
        struct os_mbuf *om = ble_hs_mbuf_from_flat(slip + off, (uint16_t)part);
        if (om == NULL || ble_gatts_notify_custom(g_conn, g_tx_handle, om) != 0) return; /* the host re-synchronises on the next END */
    }
}
