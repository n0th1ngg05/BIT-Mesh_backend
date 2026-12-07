idf_component_register(
    SRCS "radio.c" "radio_hal.c" "sx126x/sx126x.c"
    INCLUDE_DIRS "include" "sx126x"
    REQUIRES driver esp_rom
)
