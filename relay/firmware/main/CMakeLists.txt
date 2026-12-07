idf_component_register(
    SRCS "main.c" "config.c" "serial_link.c" "ble_link.c"
    INCLUDE_DIRS "."
    REQUIRES radio relayframe relayforward nvs_flash driver bt esp_timer esp_hw_support
)
