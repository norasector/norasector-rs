// SPDX-License-Identifier: GPL-3.0-or-later
// Control-channel FEC. The NID is systematic. Split the BCH generator
// into two 8-bit tables, then search only words within four bit errors.
// The extended parity bit (voice vs signaling) must match exactly.
#include "layout.h"

.zerofill __DATA,__bss,Lnid,4096,5
.const
.p2align 4
Lbranches: .byte 2,12,1,15,14,0,13,3,9,7,10,4,5,11,6,8
Lpred:     .byte 0,0,0,0,1,1,1,1,2,2,2,2,3,3,3,3
Linterleave: .byte 0,26,50,74
.p2align 3
Lpoly:     .quad 0xcd930bdd3b2b
.text
.p2align 4
.globl _turbine_bch_init
_turbine_bch_init:
    addr(x0,Lnid)
    constant(x1,Lpoly)
    mov w2, #0
1:  and x3, x2, #255
    lsl x4, x3, #8
    tst w2, #256
    csel x3, x3, x4, eq
    lsl x3, x3, #47
    mov x4, x3
    mov x5, #15
2:  lsl x6, x1, x5
    add x7, x5, #47
    lsr x7, x4, x7
    tbz x7, #0, 3f
    eor x4, x4, x6
3:  subs x5, x5, #1
    b.ge 2b
    orr x4, x4, x3
    str x4, [x0, x2, lsl #3]
    add w2, w2, #1
    cmp w2, #512
    b.lo 1b
    ret

// nid(packed bits) -> NAC << 4 | DUID, or -1.
.globl _turbine_nid
_turbine_nid:
    lsr x1, x0, #1
    cbz x1, Lbadnid
    addr(x2,Lnid)
    add x3, x2, #2048
    // Visit the received high and low bytes first (usually a direct hit).
    lsr x4, x1, #55
    ubfx x5, x1, #47, #8
    mov w6, #0
1:  eor w7, w4, w6
    ldr x8, [x3, x7, lsl #3]
    eor x8, x8, x1
    mov w9, #0
2:  eor w10, w5, w9
    ldr x11, [x2, x10, lsl #3]
    eor x11, x11, x8
    fmov d0, x11
    cnt v0.8b, v0.8b
    addv b0, v0.8b
    umov w11, v0.b[0]
    cmp w11, #4
    b.ls 3f
    add w9, w9, #1
    cmp w9, #256
    b.lo 2b
    add w6, w6, #1
    cmp w6, #256
    b.lo 1b
Lbadnid:
    mov w0, #-1
    ret
3:  and w11, w10, #15
    cmp w11, #5
    ccmp w11, #10, #4, ne
    cset w11, eq
    eor w11, w11, w0
    tbnz w11, #0, Lbadnid
    orr w0, w10, w7, lsl #8
    ret
// tsbk(dibits[98], out[12]) -> 1 only for trellis cost < 40 and valid CRC.
// Each byte encodes (cost << 2) | predecessor. Saturation above 63 is
// harmless because costs never decrease. Unsigned min breaks ties by
// lowest predecessor, including the last transition back to state zero.
.globl _turbine_tsbk
.p2align 4
_turbine_tsbk:
    sub sp, sp, #208
    mov x2, sp
    addr(x3,Lbranches)
    ldp q0, q1, [x3]
    addr(x3,Linterleave)
    movi v2.16b, #252
    mov v2.b[0], wzr
    mov w4, #0
1:  and w5, w4, #3
    ldrb w5, [x3, x5]
    lsr w6, w4, #2
    add w5, w5, w6, lsl #1
    ldrh w6, [x0, x5]
    lsl w5, w6, #2
    orr w5, w5, w6, lsr #8
    dup v3.16b, w5
    eor v3.16b, v3.16b, v0.16b
    cnt v3.16b, v3.16b
    shl v3.16b, v3.16b, #2
    tbl v4.16b, {v2.16b}, v1.16b
    uqadd v4.16b, v4.16b, v3.16b
    orr v4.16b, v4.16b, v1.16b
    ext v5.16b, v4.16b, v4.16b, #8
    umin v4.8b, v4.8b, v5.8b
    ext v5.8b, v4.8b, v4.8b, #4
    umin v4.8b, v4.8b, v5.8b
    str s4, [x2], #4
    movi v2.8b, #252
    and v2.8b, v4.8b, v2.8b
    add w4, w4, #1
    cmp w4, #49
    b.lo 1b
    umov w4, v2.b[0]
    cmp w4, #160
    b.hs 5f
    mov w4, #48
    mov w5, #0
    mov w6, #0
2:  sub x2, x2, #4
    ldrb w5, [x2, x5]
    and w5, w5, #3
    lsr w6, w6, #2
    orr w6, w6, w5, lsl #6
    sub w4, w4, #1
    lsr w7, w4, #2
    strb w6, [x1, x7]
    cbnz w4, 2b
    mov w5, #0x1021
    mov w6, #0
3:  ldrb w7, [x1, x4]
    eor w6, w6, w7, lsl #8
    mov w8, #8
4:  lsl w7, w6, #1
    eor w6, w7, w5
    tst w7, #65536
    csel w6, w7, w6, eq
    subs w8, w8, #1
    b.ne 4b
    add w4, w4, #1
    cmp w4, #10
    b.lo 3b
    ldrh w7, [x1, #10]
    rev16 w7, w7
    mvn w6, w6
    uxth w6, w6
    cmp w6, w7
    cset w0, eq
    add sp, sp, #208
    ret
5:  mov w0, #0
    add sp, sp, #208
    ret
