/* Host link over the serial port (UART0 / the board's USB bridge): SLIP frames in both directions. The console is turned off in
 * sdkconfig.defaults so log lines never mix with the frames. */
#include "driver/uart.h"
#include "esp_log.h"
#include "freertos/FreeRTOS.h"
#include "freertos/task.h"
#include "host_link.h"
#include "relayframe.h"
#include "sdkconfig.h"

#define UART_NUM UART_NUM_0
#define RX_BUF 1024
#define MAX_HOST_FRAME (3 + 2048 + 16)

static host_rx_cb_t g_cb;

static void rx_task(void *arg) {
    static uint8_t frame[MAX_HOST_FRAME];
    rf_slip_dec_t dec;
    uint8_t chunk[128];
    (void)arg;
    rf_slip_dec_init(&dec, frame, sizeof frame);
    for (;;) {
        int n = uart_read_bytes(UART_NUM, chunk, sizeof chunk, pdMS_TO_TICKS(100));
        for (int i = 0; i < n; i++)
            if (rf_slip_push(&dec, chunk[i]) && g_cb) g_cb(dec.buf, dec.len);
    }
}

esp_err_t serial_link_start(host_rx_cb_t cb) {
    uart_config_t cfg = {.baud_rate = CONFIG_RELAY_SERIAL_BAUD, .data_bits = UART_DATA_8_BITS, .parity = UART_PARITY_DISABLE,
                         .stop_bits = UART_STOP_BITS_1, .flow_ctrl = UART_HW_FLOWCTRL_DISABLE, .source_clk = UART_SCLK_DEFAULT};
    g_cb = cb;
    esp_err_t e = uart_driver_install(UART_NUM, RX_BUF, RX_BUF, 0, NULL, 0);
    if (e != ESP_OK) return e;
    e = uart_param_config(UART_NUM, &cfg);
    if (e != ESP_OK) return e;
    return xTaskCreate(rx_task, "serial_rx", 4096, NULL, 5, NULL) == pdPASS ? ESP_OK : ESP_ERR_NO_MEM;
}

void serial_link_send(const uint8_t *host_frame, size_t len) {
    uint8_t out[2 * MAX_HOST_FRAME + 2];
    size_t n = rf_slip_encode(host_frame, len, out, sizeof out);
    if (n) uart_write_bytes(UART_NUM, out, n);
}
