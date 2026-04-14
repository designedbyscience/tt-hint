CC      ?= cc
CFLAGS  ?= -O2 -Wall -Wextra -std=c11
CFLAGS  += $(shell pkg-config --cflags freetype2)
LDFLAGS += $(shell pkg-config --libs freetype2)

all: ft-render ft-bench

ft-render: ft-render.c
	$(CC) $(CFLAGS) $< -o $@ $(LDFLAGS)

ft-bench: ft-bench.c
	$(CC) $(CFLAGS) $< -o $@ $(LDFLAGS)

.PHONY: clean
clean:
	rm -f ft-render ft-bench
