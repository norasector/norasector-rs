// SPDX-License-Identifier: GPL-3.0-or-later
// Phase II burst layout from OP25, Copyright 2013, 2014 Max H. Parke KA1RBI.
// Accept speech only after a CRC-valid clear PTT or verified clear ESS. Invalid or
// incomplete signaling loses audio. There is no encrypted speech path.
#include "layout.h"
#define MASK     32
#define FRAME  2192
#define ESS    2384
#define CLEAR  2432
#define SEEN   2436
#define LOCKED 2440
#define PIECES 2448
.zerofill __DATA,__bss,Ltd,2480,5
.const
.p2align 3
Lsync: .quad 0x575d57f7ff,0x0104015155,0xa8a2a80800,0xfefbfeaeaa
Lfeedback: .quad 0x10821000401
Lpositions: .byte 11,48,96,133
.text
.p2align 4
.globl _tdma_init
_tdma_init:
    addr(x1,Ltd)
    stp xzr, xzr, [x1]
    stp xzr, xzr, [x1, #16]
    str xzr, [x1, #CLEAR]
    str wzr, [x1, #LOCKED]
    mov w2, #-1
    str w2, [x1, #20]
    // Public downlink whitening sequence from network status and NAC.
    eor x2, x0, x0, lsr #4
    eor x2, x2, x0, lsr #9
    eor x2, x2, x0, lsr #15
    eor x2, x2, x0, lsr #20
    eor x2, x2, x0, lsr #34
    constant(x3,Lfeedback)
    add x1, x1, #MASK
    mov w4, #2160
1:  mov w5, #0
    .rept 2
    ubfx x6, x2, #43, #1
    orr w5, w6, w5, lsl #1
    neg x6, x6
    and x6, x6, x3
    eor x2, x6, x2, lsl #1
    .endr
    strb w5, [x1], #1
    subs w4, w4, #1
    b.ne 1b
    b _synth_reset

.globl _bursts
_bursts:
    stp x29, x30, [sp, #-96]!
    mov x29, sp
    stp x19, x20, [sp, #16]
    stp x21, x22, [sp, #32]
    stp x23, x24, [sp, #48]
    stp x25, x26, [sp, #64]
    stp x27, x28, [sp, #80]
    addr(x19,Ltd)
    mov x20, x0
    add x21, x0, x1
    add x22, x19, #FRAME
    addr(x23,_radio)
    addr(x24,Lsync)
Lscan:
    cmp x20, x21
    b.hs Ldone
    ldrb w0, [x20], #1
    ldr x1, [x19]
    orr x1, x0, x1, lsl #2
    and x1, x1, #0xffffffffff
    str x1, [x19]
    ldp w2, w3, [x19, #8]  // position, sync allowance
    ldr w4, [x19, #16]     // rotation
    cmp w3, #0
    csel w5, wzr, w4, eq
1:  ldr x6, [x24, x5, lsl #3]
    eor x6, x6, x1
    fmov d0, x6
    cnt v0.8b, v0.8b
    addv b0, v0.8b
    umov w6, v0.b[0]
    cmp w6, #4
    b.ls Lsyncfound
    cbnz w3, 2f
    add w5, w5, #1
    cmp w5, #4
    b.lo 1b
    b Lscan
2:  addr(x6,_rotations)
    add w0, w0, w4, lsl #2
    ldrb w0, [x6, x0]
    strb w0, [x22, x2]
    add w2, w2, #1
    cmp w2, #180
    csel w2, w2, wzr, lo
    str w2, [x19, #8]
    b.lo Lscan
    sub w3, w3, #1
    str w3, [x19, #12]
    b Lburst
Lsyncfound:
    str w5, [x19, #16]
    mov w0, #20
    mov w1, #10
    stp w0, w1, [x19, #8]
    sub w2, w2, #17
    cmp w2, #4
    b.hi 1f
    cbnz w3, Lscan
1:  mov w0, #-1
    stp w0, wzr, [x19, #20]
    str xzr, [x19, #CLEAR]
    b Lscan
Lburst:
    ldr w25, [x19, #20]
    cmn w25, #1
    b.eq 1f
    add w25, w25, #1
    cmp w25, #12
    csel w25, wzr, w25, eq
    str w25, [x19, #20]
1:  // A sync burst has no ISCH. On a non-sync burst the first 20
    // dibits carry a codeword identifying its superframe position.
    ldr w0, [x19, #12]
    cmp w0, #9
    b.eq Lslot
    mov x0, #0
    mov x1, #0
2:  ldrb w2, [x22, x1]
    orr x0, x2, x0, lsl #2
    add x1, x1, #1
    cmp x1, #20
    b.lo 2b
    addr(x1,_isch)
    mov w2, #0
    mov w3, #8
    mov w4, #-1
3:  ldr x5, [x1, x2, lsl #3]
    eor x5, x5, x0
    fmov d0, x5
    cnt v0.8b, v0.8b
    addv b0, v0.8b
    umov w5, v0.b[0]
    cmp w5, w3
    csel w3, w5, w3, lo
    csel w4, w2, w4, lo
    add w2, w2, #1
    cmp w2, #128
    b.lo 3b
    cmp w4, #64
    b.hs Lmiss
    ubfx w2, w4, #3, #2
    cmp w2, #3
    b.hs Lmiss
    lsr w4, w4, #5
    orr w25, w4, w2, lsl #2
    stp w25, wzr, [x19, #20]
    b Lslot
Lmiss:
    ldr w0, [x19, #24]
    add w0, w0, #1
    str w0, [x19, #24]
    cmp w0, #3
    b.ls Lslot
    str wzr, [x19, #12]
    str xzr, [x19, #CLEAR]
    b Lscan
Lslot:
    tbnz w25, #31, Lscan
    cmp w25, #10
    cset w0, hs
    eor w0, w0, w25
    and w0, w0, #1
    ldr w1, [x23, #SLOT]
    cmp w0, w1
    b.ne Lscan
    add x26, x22, #10
    ldrb w0, [x26, #10]
    ldrb w1, [x26, #47]
    ldrb w2, [x26, #132]
    ldrb w3, [x26, #169]
    orr w0, w1, w0, lsl #2
    orr w0, w2, w0, lsl #2
    orr w0, w3, w0, lsl #2
    addr(x1,_duid)
    ldrsb w27, [x1, x0]
    cmp w27, #12
    b.hs Lkind
    add x1, x19, #MASK
    mov w0, #180
    umaddl x1, w25, w0, x1
    mov w0, #10
    mov x2, x26
1:  ldr q0, [x1], #16
    ldr q1, [x2]
    eor v0.16b, v0.16b, v1.16b
    str q0, [x2], #16
    subs w0, w0, #1
    b.ne 1b
    ldr d0, [x1]
    ldr d1, [x2]
    eor v0.8b, v0.8b, v1.8b
    str d0, [x2]
    ldrh w0, [x1, #8]
    ldrh w3, [x2, #8]
    eor w0, w0, w3
    strh w0, [x2, #8]
Lkind:
    cmp w27, #9
    ccmp w27, #15, #4, ne
    b.eq Lfast
    cmp w27, #3
    ccmp w27, #12, #4, ne
    b.eq Lslow
    cmp w25, #10
    b.hs Lscan
    cbz w27, Lvoice
    cmp w27, #6
    b.ne Lscan
Lvoice:
    // Four 4V fragments plus the parity in the following 2V burst.
    // ESS describes the NEXT superframe, never the current samples.
    ldr w28, [x19, #CLEAR]
    add x0, x26, #84
    add x1, x19, #ESS
    ldr w2, [x19, #SEEN]
    cbnz w27, Llast
    // Keep the fragments by superframe position. An absent 4V must
    // not shift the next fragment into its place.
    lsr w3, w25, #1
    mov w4, #1
    lsl w4, w4, w3
    tst w2, w4
    b.ne Lmute
    add x1, x19, #PIECES
    add x1, x1, x3, lsl #2
    orr w2, w2, w4
    str w2, [x19, #SEEN]
    mov w2, #4
    bl Lhex
    mov w27, #4
    b Lemit
Llast:
    str xzr, [x19, #CLEAR]
    mov w27, #2
    // Rotate into ESS order. One missing fragment can be treated as
    // four unknown symbol errors within the RS decoder's budget.
    lsr w3, w25, #1
    mov w4, #4
    add x5, x19, #PIECES
    mov w6, #0
1:  add w3, w3, #1
    cmp w3, #5
    csel w3, wzr, w3, eq
    lsr w7, w2, w3
    ldr w8, [x5, x3, lsl #2]
    tst w7, #1
    cinc w6, w6, eq
    csel w8, wzr, w8, eq
    str w8, [x1], #4
    subs w4, w4, #1
    b.ne 1b
    cmp w6, #1
    b.hi Lemit
    mov w2, #16
    bl Lhex
    add x0, x0, #1
    mov w2, #12
    bl Lhex
    add x0, x19, #ESS
    bl _ess_correct
    cbz w0, Lemit
    add x0, x19, #ESS
    ldrb w1, [x0]
    ldrb w2, [x0, #1]
    lsl w1, w1, #2
    orr w1, w1, w2, lsr #4
    cmp w1, #128
    b.ne Lblocknext
    ldr w1, [x19, #LOCKED]
    cbnz w1, Lemit
    mov w1, #1
    str w1, [x19, #CLEAR]
    cbnz w28, Lemit
    bl _synth_reset
    b Lscan
Lblocknext:
    mov w1, #1
    str w1, [x19, #LOCKED]
Lemit:
    cbz w28, Lscan
    ldr w0, [x23, #SPEECH]
    add w0, w0, #1
    str w0, [x23, #SPEECH]
    mov w28, #0
1:  addr(x1,Lpositions)
    ldrb w0, [x1, x28]
    add x0, x26, x0
    bl _ambe
    ldr w0, [x23, #FRAMES]
    add w0, w0, #1
    str w0, [x23, #FRAMES]
    add w28, w28, #1
    cmp w28, w27
    b.lo 1b
    b Lscan
Lhex:
    ldrb w3, [x0], #1
    ldrb w4, [x0], #1
    ldrb w5, [x0], #1
    orr w3, w4, w3, lsl #2
    orr w3, w5, w3, lsl #2
    strb w3, [x1], #1
    subs w2, w2, #1
    b.ne Lhex
    ret

// Recover the systematic part of a punctured FACCH/SACCH and verify
// CRC-12. Only a clear PTT matching the requested group can unblock it.
Lfast:
    mov w0, #144
    b 1f
Lslow:
    mov w0, #168
1:  mov w1, #11
    mov w2, #0
    mov w3, #0
    mov w4, #0
    mov w5, #0x897
    mov x6, x22
2:  cmp w1, #47
    cinc w1, w1, eq
    cmp w0, #144
    b.ne 3f
    cmp w1, #79
    mov w7, #100
    csel w1, w7, w1, eq
3:  ldrb w7, [x26, x1]
    add w1, w1, #1
    mov w8, #2
4:  sub w8, w8, #1
    lsr w9, w7, w8
    and w9, w9, #1
    cmp w2, w0
    b.hs 5f
    lsr w10, w2, #3
    ldrb w11, [x6, x10]
    orr w11, w9, w11, lsl #1
    strb w11, [x6, x10]
    eor w9, w9, w3, lsr #11
    lsl w3, w3, #1
    and w3, w3, #4095
    cbz w9, 6f
    eor w3, w3, w5
    b 6f
5:  orr w4, w9, w4, lsl #1
6:  add w2, w2, #1
    cbnz w8, 4b
    add w9, w0, #12
    cmp w2, w9
    b.lo 2b
    eor w3, w3, w4
    cmp w3, #4095
    b.ne Lbadmac
    ldrb w0, [x6]
    lsr w0, w0, #5
    cmp w0, #1
    b.eq Lptt
    cmp w0, #4
    b.ne Lother
    ldrb w0, [x6, #1]
    cmp w0, #1
    b.eq 7f
    cmp w0, #0x21
    b.ne Lscan
7:  ldrb w0, [x6, #2]
    tbnz w0, #6, Lblocked
    ldurh w0, [x6, #3]
    rev16 w0, w0
    ldr w1, [x23, #GROUP]
    cmp w0, w1
    b.ne Lblocked
    b Lscan
Lptt:
    ldrb w0, [x6, #10]
    cmp w0, #128
    b.ne Lblocked
    ldrh w0, [x6, #16]
    rev16 w0, w0
    ldr w1, [x23, #GROUP]
    cmp w0, w1
    b.ne Lblocked
    mov w0, #1
    str x0, [x19, #CLEAR]
    str wzr, [x19, #LOCKED]
    bl _synth_reset
    b Lscan
Lother:
    cmp w0, #2
    ccmp w0, #3, #4, ne
    b.eq Lmute
    b Lscan
Lbadmac:
    // Invalid slow signaling cannot extend or cancel the last verified
    // voice superframe. It still needs a fresh ESS at the next 2V.
    cmp w25, #10
    b.hs Lscan
    str wzr, [x19, #CLEAR]
    b Lscan
Lblocked:
    mov w0, #1
    str w0, [x19, #LOCKED]
Lmute:
    str xzr, [x19, #CLEAR]
    b Lscan
Ldone:
    ldp x27, x28, [sp, #80]
    ldp x25, x26, [sp, #64]
    ldp x23, x24, [sp, #48]
    ldp x21, x22, [sp, #32]
    ldp x19, x20, [sp, #16]
    ldp x29, x30, [sp], #96
    ret
