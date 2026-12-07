/*
 * SX1262 LoRa radio of the relay (phase 10 task 3): configuration, receive callback and blocking transmit.
 * Written for ESP-IDF 5.x; it has not been built against ESP-IDF or run on hardware (see docs/build-log/phase-10.md).
 */
#ifndef RADIO_H
#define RADIO_H

#include <stddef.h>
#include <stdint.h>

#include "esp_err.h"

#ifdef __cplusplus
extern "C" {
#endif

/* Defaults of the plan: 866.0 MHz, SF7, BW 125 kHz, CR 4/5, 14 dBm. Operators must check the current Indian rules for the
 * 865-867 MHz band before field use. They can be changed in the relay's NVS (see config.h). */
#define RADIO_DEFAULT_FREQ_HZ 866000000u
#define RADIO_DEFAULT_SF 7u
#define RADIO_DEFAULT_BW_KHZ 125u
#define RADIO_DEFAULT_CR 5u /* the denominator of 4/x: 5..8 */
#define RADIO_DEFAULT_POWER_DBM 14

typedef struct {
    uint32_t freq_hz;
    uint8_t sf;       /* 5..12 */
    uint16_t bw_khz;  /* 125, 250 or 500 */
    uint8_t cr;       /* 5..8 */
    int8_t power_dbm; /* -9..22 */
} radio_cfg_t;

typedef void (*radio_rx_cb_t)(const uint8_t *data, size_t len, int8_t rssi_dbm, int8_t snr_db);

/* Checks the configuration, sets up SPI and the chip, and starts receiving. `cb` runs on the radio task: keep it short. */
esp_err_t radio_init(const radio_cfg_t *cfg, radio_rx_cb_t cb);

/* Transmits one packet (at most 255 bytes) and returns to receiving. Blocks until the chip reports TX done or 5 s pass. */
esp_err_t radio_transmit(const uint8_t *data, size_t len);

/* Pure checks, usable without hardware. */
esp_err_t radio_cfg_validate(const radio_cfg_t *cfg);

#ifdef __cplusplus
}
#endif

#endif
