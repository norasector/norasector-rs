# Build the standalone monitor separately from the Cargo receiver.
OUT := ../target/m1
FLAGS := -arch arm64 -mmacosx-version-min=11.0
CORE := modem.S fec.S control.S tdma.S fdma.S rs.S ambe.S synth.S render.S
TABLES := $(OUT)/tables.S
MONITOR := $(OUT)/turbine-m1

.PHONY: all test
all: $(MONITOR)

$(OUT):
	mkdir -p $@

$(TABLES): tables.py ../src/p25/tdma.rs ../src/p25/vocoder/tables.rs | $(OUT)
	python3 $< > $@.tmp
	mv $@.tmp $@

$(MONITOR): main.S $(CORE) layout.h synth.h $(TABLES)
	clang $(FLAGS) -o $@ main.S $(CORE) $(TABLES)

$(OUT)/vectors: tests/vectors.c $(CORE) layout.h synth.h $(TABLES)
	clang $(FLAGS) -std=c11 -Wall -Wextra -Werror -o $@ $< $(CORE) $(TABLES)

test: $(MONITOR) $(OUT)/vectors
	python3 tests/replay.py $(MONITOR) $(OUT)/vectors
