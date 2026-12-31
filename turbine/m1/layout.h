// SPDX-License-Identifier: GPL-3.0-or-later
// Darwin arm64. x18 belongs to the platform. All lengths are in bytes
// unless marked as samples (one signed I,Q pair) or dibits.
#ifdef __ASSEMBLER__
#define addr(reg,name) load_address reg, name
#define constant(reg,name) load_constant reg, name
.macro load_address reg, name
    adrp \reg, \name@PAGE
    add \reg, \reg, \name@PAGEOFF
.endm
.macro load_constant reg, name
    adrp x16, \name@PAGE
    ldr \reg, [x16, \name@PAGEOFF]
.endm

#endif

#define BLOCK       262144
#define MODEM_SIZE  (2048 + 2048*32)

// Modem layout. The oldest 81 samples are mirrored to avoid wrap checks.
#define STEP       0
#define PHASE      4
#define DECIM      8
#define COUNT     12
#define SUM       16
#define RAMP      24
#define CARRY     32
#define STAGE     40
#define HEAD      44
#define BOX       48
#define SUMS     168
#define SPS      192
#define CLOCK    200
#define DRIFT    208
#define POWER    216
#define OFFSET   224
#define PREV     232
#define MID      240
#define LAST     248
#define HALF     256
#define TDMA     260
#define CYCLE    264
#define SLIP     268
#define REPEATS  272
#define CURSOR   276
#define FIR      288
#define HIST     464
#define ROT     2048
// Single-talker monitor. The sample time and deadlines count IQ pairs.
#define RATE       0
#define CENTER     4
#define GROUP      8
#define NAC       12
#define TIME      16
#define EXPIRES   24
#define NETWORK   32
#define FREQ      40
#define SLOT      44
#define BLOCKS    48
#define GRANTS    52
#define SPEECH    56
#define FRAMES    60
#define BANDS     64
#define CONTROL  320
#define IS_TDMA  496
#define RADIO_SIZE 512
