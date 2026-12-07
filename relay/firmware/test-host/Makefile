# Host unit tests of the portable firmware components (no ESP-IDF needed): `make -C relay/firmware/test-host test`.
CC ?= gcc
CFLAGS = -std=c99 -Wall -Wextra -Werror -g -O1 -fsanitize=address,undefined
ROOT = ..
VECTORS = $(ROOT)/../../contracts/test-vectors/relay-frames.json
INC = -Iunity -I$(ROOT)/components/relayframe/include -I$(ROOT)/components/relayforward/include -Ibuild
BUILD = build

$(BUILD)/relay_vectors.h: $(VECTORS) $(ROOT)/tools/vectors_to_header.py
	mkdir -p $(BUILD)
	python3 $(ROOT)/tools/vectors_to_header.py $(VECTORS) $@

$(BUILD)/test_relayframe: $(ROOT)/components/relayframe/test/test_relayframe.c $(ROOT)/components/relayframe/relayframe.c unity/unity.c $(BUILD)/relay_vectors.h
	$(CC) $(CFLAGS) $(INC) -o $@ $(ROOT)/components/relayframe/test/test_relayframe.c $(ROOT)/components/relayframe/relayframe.c unity/unity.c

$(BUILD)/test_relayforward: $(ROOT)/components/relayforward/test/test_relayforward.c $(ROOT)/components/relayforward/relayforward.c $(ROOT)/components/relayframe/relayframe.c unity/unity.c
	mkdir -p $(BUILD)
	$(CC) $(CFLAGS) $(INC) -o $@ $^

test: $(BUILD)/test_relayframe $(BUILD)/test_relayforward
	$(BUILD)/test_relayframe
	$(BUILD)/test_relayforward

clean:
	rm -rf $(BUILD)
.PHONY: test clean
