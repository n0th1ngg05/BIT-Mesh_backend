#include "config.h"

#include "esp_mac.h"
#include "nvs.h"

uint16_t relay_id_from_mac(const uint8_t mac[6]) {
    uint16_t id = (uint16_t)(((uint16_t)mac[4] << 8) | mac[5]);
    return id == 0 || id == 0xFFFF ? 1 : id; /* 0xFFFF is the broadcast address */
}

esp_err_t relay_config_load(relay_config_t *out) {
    uint8_t mac[6] = {0};
    esp_read_mac(mac, ESP_MAC_WIFI_STA);
    out->relay_id = relay_id_from_mac(mac);
    out->radio = (radio_cfg_t){.freq_hz = RADIO_DEFAULT_FREQ_HZ, .sf = RADIO_DEFAULT_SF, .bw_khz = RADIO_DEFAULT_BW_KHZ,
                               .cr = RADIO_DEFAULT_CR, .power_dbm = RADIO_DEFAULT_POWER_DBM};
    nvs_handle_t h;
    if (nvs_open("relay", NVS_READONLY, &h) != ESP_OK) return ESP_OK; /* nothing stored: defaults */
    uint16_t id;
    if (nvs_get_u16(h, "id", &id) == ESP_OK && id != 0 && id != 0xFFFF) out->relay_id = id;
    radio_cfg_t c = out->radio;
    nvs_get_u32(h, "freq", &c.freq_hz);
    nvs_get_u8(h, "sf", &c.sf);
    nvs_get_u16(h, "bw", &c.bw_khz);
    nvs_get_u8(h, "cr", &c.cr);
    nvs_get_i8(h, "pwr", &c.power_dbm);
    nvs_close(h);
    if (radio_cfg_validate(&c) == ESP_OK) out->radio = c; /* an invalid stored value never reaches the radio */
    return ESP_OK;
}
