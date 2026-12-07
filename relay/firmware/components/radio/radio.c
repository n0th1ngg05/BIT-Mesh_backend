#include "radio.h"

#include <string.h>

#include "driver/gpio.h"
#include "driver/spi_master.h"
#include "esp_log.h"
#include "freertos/FreeRTOS.h"
#include "freertos/semphr.h"
#include "freertos/task.h"
#include "radio_hal.h"
#include "sdkconfig.h"
#include "sx126x.h"

static const char *TAG = "radio";

static radio_hal_ctx_t g_ctx;
static radio_rx_cb_t g_cb;
static SemaphoreHandle_t g_irq;      /* given by the DIO1 interrupt */
static SemaphoreHandle_t g_tx_done;  /* given by the radio task when TX is done */
static SemaphoreHandle_t g_lock;     /* one transmitter at a time */
static volatile int g_transmitting;

esp_err_t radio_cfg_validate(const radio_cfg_t *c) {
    if (c == NULL) return ESP_ERR_INVALID_ARG;
    if (c->freq_hz < 150000000u || c->freq_hz > 960000000u) return ESP_ERR_INVALID_ARG;
    if (c->sf < 5 || c->sf > 12) return ESP_ERR_INVALID_ARG;
    if (c->bw_khz != 125 && c->bw_khz != 250 && c->bw_khz != 500) return ESP_ERR_INVALID_ARG;
    if (c->cr < 5 || c->cr > 8) return ESP_ERR_INVALID_ARG;
    if (c->power_dbm < -9 || c->power_dbm > 22) return ESP_ERR_INVALID_ARG;
    return ESP_OK;
}

static int pins_set(void) {
    return CONFIG_RELAY_PIN_SCK >= 0 && CONFIG_RELAY_PIN_MOSI >= 0 && CONFIG_RELAY_PIN_MISO >= 0 && CONFIG_RELAY_PIN_NSS >= 0 &&
           CONFIG_RELAY_PIN_RESET >= 0 && CONFIG_RELAY_PIN_BUSY >= 0 && CONFIG_RELAY_PIN_DIO1 >= 0;
}

static void IRAM_ATTR dio1_isr(void *arg) {
    BaseType_t woken = pdFALSE;
    (void)arg;
    xSemaphoreGiveFromISR(g_irq, &woken);
    if (woken) portYIELD_FROM_ISR();
}

static int ok(sx126x_status_t s) { return s == SX126X_STATUS_OK; }

static sx126x_lora_bw_t bw_of(uint16_t khz) {
    return khz == 500 ? SX126X_LORA_BW_500 : khz == 250 ? SX126X_LORA_BW_250 : SX126X_LORA_BW_125;
}

static esp_err_t start_rx(void) {
    return ok(sx126x_set_rx(&g_ctx, SX126X_RX_CONTINUOUS)) ? ESP_OK : ESP_FAIL;
}

static void handle_irq(void) {
    sx126x_irq_mask_t irq = 0;
    if (!ok(sx126x_get_irq_status(&g_ctx, &irq))) return;
    sx126x_clear_irq_status(&g_ctx, irq);
    if (irq & SX126X_IRQ_TX_DONE) {
        g_transmitting = 0;
        xSemaphoreGive(g_tx_done);
        start_rx();
    }
    if (irq & SX126X_IRQ_RX_DONE) {
        if (irq & SX126X_IRQ_CRC_ERROR) {
            ESP_LOGW(TAG, "packet with a bad radio CRC dropped");
        } else {
            sx126x_rx_buffer_status_t st;
            sx126x_pkt_status_lora_t ps = {0};
            uint8_t buf[255];
            if (ok(sx126x_get_rx_buffer_status(&g_ctx, &st)) && ok(sx126x_get_lora_pkt_status(&g_ctx, &ps)) && st.pld_len_in_bytes > 0 &&
                ok(sx126x_read_buffer(&g_ctx, st.buffer_start_pointer, buf, st.pld_len_in_bytes)) && g_cb) {
                g_cb(buf, st.pld_len_in_bytes, ps.rssi_pkt_in_dbm, ps.snr_pkt_in_db);
            }
        }
    }
    if (irq & SX126X_IRQ_TIMEOUT && !g_transmitting) start_rx();
}

static void radio_task(void *arg) {
    (void)arg;
    for (;;) {
        if (xSemaphoreTake(g_irq, pdMS_TO_TICKS(1000)) == pdTRUE) {
            handle_irq();
        } else if (!g_transmitting) {
            handle_irq(); /* a missed edge must not stall the receiver */
        }
    }
}

esp_err_t radio_init(const radio_cfg_t *cfg, radio_rx_cb_t cb) {
    esp_err_t e = radio_cfg_validate(cfg);
    if (e != ESP_OK) return e;
    if (!pins_set()) {
        ESP_LOGE(TAG, "the SPI and control pins are not set: run idf.py menuconfig, \"BIT-Mesh relay radio\"");
        return ESP_ERR_INVALID_STATE;
    }
    g_cb = cb;
    g_irq = xSemaphoreCreateBinary();
    g_tx_done = xSemaphoreCreateBinary();
    g_lock = xSemaphoreCreateMutex();
    if (!g_irq || !g_tx_done || !g_lock) return ESP_ERR_NO_MEM;

    spi_bus_config_t bus = {.mosi_io_num = CONFIG_RELAY_PIN_MOSI, .miso_io_num = CONFIG_RELAY_PIN_MISO, .sclk_io_num = CONFIG_RELAY_PIN_SCK,
                            .quadwp_io_num = -1, .quadhd_io_num = -1, .max_transfer_sz = 300};
    e = spi_bus_initialize(SPI2_HOST, &bus, SPI_DMA_CH_AUTO);
    if (e != ESP_OK) return e;
    spi_device_interface_config_t dev = {.clock_speed_hz = 8 * 1000 * 1000, .mode = 0, .spics_io_num = CONFIG_RELAY_PIN_NSS, .queue_size = 1};
    g_ctx.nss = CONFIG_RELAY_PIN_NSS;
    g_ctx.reset = CONFIG_RELAY_PIN_RESET;
    g_ctx.busy = CONFIG_RELAY_PIN_BUSY;
    g_ctx.dio1 = CONFIG_RELAY_PIN_DIO1;
    e = spi_bus_add_device(SPI2_HOST, &dev, &g_ctx.spi);
    if (e != ESP_OK) return e;

    gpio_config_t out = {.pin_bit_mask = 1ULL << CONFIG_RELAY_PIN_RESET, .mode = GPIO_MODE_OUTPUT};
    gpio_config(&out);
    gpio_config_t in = {.pin_bit_mask = 1ULL << CONFIG_RELAY_PIN_BUSY, .mode = GPIO_MODE_INPUT};
    gpio_config(&in);
    gpio_config_t irq = {.pin_bit_mask = 1ULL << CONFIG_RELAY_PIN_DIO1, .mode = GPIO_MODE_INPUT, .intr_type = GPIO_INTR_POSEDGE};
    gpio_config(&irq);
    gpio_install_isr_service(0);
    gpio_isr_handler_add((gpio_num_t)CONFIG_RELAY_PIN_DIO1, dio1_isr, NULL);

    if (!ok(sx126x_reset(&g_ctx)) || !ok(sx126x_set_standby(&g_ctx, SX126X_STANDBY_CFG_RC))) return ESP_FAIL;
#if CONFIG_RELAY_TCXO_DIO3
    if (!ok(sx126x_set_dio3_as_tcxo_ctrl(&g_ctx, SX126X_TCXO_CTRL_1_8V, 320))) return ESP_FAIL;
#endif
#if CONFIG_RELAY_DIO2_RF_SWITCH
    if (!ok(sx126x_set_dio2_as_rf_sw_ctrl(&g_ctx, true))) return ESP_FAIL;
#endif
    if (!ok(sx126x_set_pkt_type(&g_ctx, SX126X_PKT_TYPE_LORA))) return ESP_FAIL;
    if (!ok(sx126x_set_rf_freq(&g_ctx, cfg->freq_hz))) return ESP_FAIL;
    sx126x_pa_cfg_params_t pa = {.pa_duty_cycle = 0x04, .hp_max = 0x07, .device_sel = 0x00, .pa_lut = 0x01}; /* SX1262 up to +22 dBm */
    if (!ok(sx126x_set_pa_cfg(&g_ctx, &pa)) || !ok(sx126x_set_tx_params(&g_ctx, cfg->power_dbm, SX126X_RAMP_200_US))) return ESP_FAIL;
    /* low data rate optimisation when a symbol lasts 16 ms or more */
    uint32_t symbol_us = ((1u << cfg->sf) * 1000u) / cfg->bw_khz; /* symbol time in microseconds */
    sx126x_mod_params_lora_t mod = {.sf = (sx126x_lora_sf_t)cfg->sf, .bw = bw_of(cfg->bw_khz), .cr = (sx126x_lora_cr_t)(cfg->cr - 4),
                                    .ldro = symbol_us >= 16000 ? 1 : 0};
    if (!ok(sx126x_set_lora_mod_params(&g_ctx, &mod))) return ESP_FAIL;
    sx126x_pkt_params_lora_t pkt = {.preamble_len_in_symb = 8, .header_type = SX126X_LORA_PKT_EXPLICIT, .pld_len_in_bytes = 255,
                                    .crc_is_on = true, .invert_iq_is_on = false};
    if (!ok(sx126x_set_lora_pkt_params(&g_ctx, &pkt))) return ESP_FAIL;
    if (!ok(sx126x_set_buffer_base_address(&g_ctx, 0, 0))) return ESP_FAIL;
    sx126x_irq_mask_t mask = SX126X_IRQ_TX_DONE | SX126X_IRQ_RX_DONE | SX126X_IRQ_CRC_ERROR | SX126X_IRQ_TIMEOUT;
    if (!ok(sx126x_set_dio_irq_params(&g_ctx, mask, mask, SX126X_IRQ_NONE, SX126X_IRQ_NONE))) return ESP_FAIL;
    if (xTaskCreate(radio_task, "radio", 4096, NULL, 6, NULL) != pdPASS) return ESP_ERR_NO_MEM;
    return start_rx();
}

esp_err_t radio_transmit(const uint8_t *data, size_t len) {
    if (data == NULL || len == 0 || len > 255) return ESP_ERR_INVALID_ARG;
    if (xSemaphoreTake(g_lock, pdMS_TO_TICKS(6000)) != pdTRUE) return ESP_ERR_TIMEOUT;
    esp_err_t result = ESP_FAIL;
    sx126x_pkt_params_lora_t pkt = {.preamble_len_in_symb = 8, .header_type = SX126X_LORA_PKT_EXPLICIT, .pld_len_in_bytes = (uint8_t)len,
                                    .crc_is_on = true, .invert_iq_is_on = false};
    g_transmitting = 1;
    xSemaphoreTake(g_tx_done, 0);
    if (ok(sx126x_set_standby(&g_ctx, SX126X_STANDBY_CFG_RC)) && ok(sx126x_set_lora_pkt_params(&g_ctx, &pkt)) &&
        ok(sx126x_write_buffer(&g_ctx, 0, data, (uint8_t)len)) && ok(sx126x_set_tx(&g_ctx, 0))) {
        result = xSemaphoreTake(g_tx_done, pdMS_TO_TICKS(5000)) == pdTRUE ? ESP_OK : ESP_ERR_TIMEOUT;
    }
    if (result != ESP_OK) {
        g_transmitting = 0;
        start_rx();
    }
    pkt.pld_len_in_bytes = 255;
    sx126x_set_lora_pkt_params(&g_ctx, &pkt);
    xSemaphoreGive(g_lock);
    return result;
}
