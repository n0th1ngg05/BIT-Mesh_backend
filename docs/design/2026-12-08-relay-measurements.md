# Relay field measurements (phase 10, task 5)

**Status: NOT PERFORMED.** This needs two relay boards, two laptops (or a laptop and a phone) and a place to walk. No number below is a result.

## What to record
Delay, loss and throughput at increasing distance between two relays, with the nodes on the two hosts exchanging requests through the relay transport (`RelayTransport::serial`, or the phone link). Default radio settings: 866.0 MHz, SF7, BW 125 kHz, CR 4/5, 14 dBm (check current Indian rules for 865 to 867 MHz first).

## Procedure
1. Flash both boards (`idf.py build flash`), set distinct relay ids and the pins in menuconfig.
2. Put the boards 1 m apart; run 100 requests of 100 bytes and of 1500 bytes; record per request the time to reply or timeout. `RelayStats` of each side gives bytes, messages and acks.
3. Repeat at 10, 50, 100, 250, 500 and 1000 m with line of sight, then once without. Note the weather, antennas and heights.
4. For each distance report: delivery rate, median and 95th-percentile reply time, bytes per second.
5. Put the runs under a run folder the way `docs/reference/evaluation.md` describes and summarise them here.

## Results
None yet.
