#ifndef RADIO_HAL_H
#define RADIO_HAL_H

#include "driver/spi_master.h"

typedef struct {
    spi_device_handle_t spi;
    int nss, reset, busy, dio1;
} radio_hal_ctx_t;

#endif
