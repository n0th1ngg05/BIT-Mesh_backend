/* The two host links (USB serial and Bluetooth LE) carry the same SLIP-framed host frames (blueprint 10-relay.md).
 *
 * HostFrame bytes: kind u8 (0 send, 1 deliver, 2 status) | dst_relay u16 big-endian | data.
 *   send    host -> relay: transmit `data` (a BIT-Mesh frame) to relay `dst_relay` (0xFFFF all).
 *   deliver relay -> host: a complete message arrived; `dst_relay` carries the relay that SENT it.
 *   status  relay -> host: `dst_relay` is this relay's id; data[0] is the type:
 *             0 info   | bad_frames u32 | pending sends u8
 *             1 accepted | msg_id u32          (a send was taken)
 *             2 refused  | reason u8            (1 too long, 2 busy, 3 bad host frame)
 *             3 acked    | msg_id u32          (the destination relay acknowledged it)
 *             4 failed   | msg_id u32          (repeated once, still no ack: the peer is unreachable via relay)
 */
#ifndef HOST_LINK_H
#define HOST_LINK_H

#include <stddef.h>
#include <stdint.h>

#include "esp_err.h"

typedef void (*host_rx_cb_t)(const uint8_t *host_frame, size_t len);

esp_err_t serial_link_start(host_rx_cb_t cb);
void serial_link_send(const uint8_t *host_frame, size_t len);

esp_err_t ble_link_start(host_rx_cb_t cb, uint16_t relay_id);
void ble_link_send(const uint8_t *host_frame, size_t len);

#endif
