/* Hardware abstraction layer of the vendored Semtech SX126x driver for ESP-IDF: SPI transfers with the BUSY handshake, reset
 * and wake-up. The context pointer is a `radio_hal_ctx_t`. */
#include "radio_hal.h"

#include "driver/gpio.h"
#include "esp_rom_sys.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "sx126x_hal.h"

#define BUSY_TIMEOUT_US 50000

static int wait_busy(const radio_hal_ctx_t *c) {
    int64_t waited = 0;
    while (gpio_get_level((gpio_num_t)c->busy) && waited < BUSY_TIMEOUT_US) {
        esp_rom_delay_us(10);
        waited += 10;
    }
    return waited < BUSY_TIMEOUT_US ? 0 : -1;
}

static sx126x_hal_status_t transfer(const radio_hal_ctx_t *c, const uint8_t *cmd, uint16_t cmd_len, const uint8_t *wr,
                                    uint8_t *rd, uint16_t data_len) {
    if (wait_busy(c) != 0) return SX126X_HAL_STATUS_ERROR;
    spi_transaction_t t = {0};
    uint8_t tx[1 + 255 + 8];
    uint8_t rx[sizeof tx];
    size_t total = (size_t)cmd_len + data_len;
    if (total > sizeof tx) return SX126X_HAL_STATUS_ERROR;
    for (uint16_t i = 0; i < cmd_len; i++) tx[i] = cmd[i];
    for (uint16_t i = 0; i < data_len; i++) tx[cmd_len + i] = wr ? wr[i] : 0;
    t.length = total * 8;
    t.tx_buffer = tx;
    t.rx_buffer = rx;
    if (spi_device_transmit(c->spi, &t) != ESP_OK) return SX126X_HAL_STATUS_ERROR;
    if (rd) for (uint16_t i = 0; i < data_len; i++) rd[i] = rx[cmd_len + i];
    return SX126X_HAL_STATUS_OK;
}

sx126x_hal_status_t sx126x_hal_write(const void *context, const uint8_t *command, const uint16_t command_length,
                                     const uint8_t *data, const uint16_t data_length) {
    return transfer((const radio_hal_ctx_t *)context, command, command_length, data, NULL, data_length);
}

sx126x_hal_status_t sx126x_hal_read(const void *context, const uint8_t *command, const uint16_t command_length,
                                    uint8_t *data, const uint16_t data_length) {
    return transfer((const radio_hal_ctx_t *)context, command, command_length, NULL, data, data_length);
}

sx126x_hal_status_t sx126x_hal_reset(const void *context) {
    const radio_hal_ctx_t *c = (const radio_hal_ctx_t *)context;
    gpio_set_level((gpio_num_t)c->reset, 0);
    vTaskDelay(pdMS_TO_TICKS(2));
    gpio_set_level((gpio_num_t)c->reset, 1);
    vTaskDelay(pdMS_TO_TICKS(10));
    return wait_busy(c) == 0 ? SX126X_HAL_STATUS_OK : SX126X_HAL_STATUS_ERROR;
}

sx126x_hal_status_t sx126x_hal_wakeup(const void *context) {
    const radio_hal_ctx_t *c = (const radio_hal_ctx_t *)context;
    gpio_set_level((gpio_num_t)c->nss, 0);
    esp_rom_delay_us(100);
    gpio_set_level((gpio_num_t)c->nss, 1);
    return wait_busy(c) == 0 ? SX126X_HAL_STATUS_OK : SX126X_HAL_STATUS_ERROR;
}
