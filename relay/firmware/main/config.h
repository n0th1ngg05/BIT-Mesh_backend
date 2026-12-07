/* The relay's settings in NVS (namespace "relay"): `id` u16, `freq` u32 Hz, `sf` u8, `bw` u16 kHz, `cr` u8, `pwr` i8 dBm.
 * Missing or invalid keys fall back to the defaults of the plan (866.0 MHz, SF7, BW125, CR4/5, 14 dBm). With no `id`
 * the relay id is the low 16 bits of its Wi-Fi MAC; two relays that end up with the same id must be given different ones. */
#ifndef CONFIG_H
#define CONFIG_H

#include <stdint.h>

#include "esp_err.h"
#include "radio.h"

typedef struct {
    uint16_t relay_id;
    radio_cfg_t radio;
} relay_config_t;

/* The pure part (testable): the id the relay would use for a MAC address. */
uint16_t relay_id_from_mac(const uint8_t mac[6]);

esp_err_t relay_config_load(relay_config_t *out);
#endif
