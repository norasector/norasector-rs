// SPDX-License-Identifier: GPL-3.0-or-later
// One CQPSK control carrier. Rotation permutes the two bits and XORs
// a constant, preserving Hamming distance. Compare the raw window with
// four inverse-rotated sync patterns instead of rotating four streams.
#include "layout.h"
.zerofill __DATA,__bss,Lfdma,864,4
.const
.p2align 4
.globl _rotations
_rotations: .byte 0,1,2,3, 1,3,0,2, 3,2,1,0, 2,0,3,1
Lsync: .quad 0x5575f5ff77ff,0x001050551155,0xaa8a0a008800,0xffefafaaeeaa
.cstring
Lassign: .asciz "grant hz=%llu group=%u slot=%u tdma=%u encrypted=%u\n"
.text
.p2align 4
.globl _control
_control:
    mov w2, #0
    b Lreceive
.globl _fdma
_fdma:
    mov w2, #1
Lreceive:
    stp x29, x30, [sp, #-80]!
    mov x29, sp
    stp x19, x20, [sp, #16]
    stp x21, x22, [sp, #32]
    stp x23, x24, [sp, #48]
    stp x25, x26, [sp, #64]
    addr(x19,_radio)
    add x20, x19, #CONTROL
    mov w26, w2
    cbz w26, 1f
    addr(x20,Lfdma)
1:  mov x21, x0
    add x22, x0, x1
    addr(x23,Lsync)
    addr(x24,_rotations)
    add x25, x20, #152
Lscan:
    cmp x21, x22
    b.hs Lreturn
    ldrb w0, [x21], #1
    ldr x1, [x20]
    orr x1, x0, x1, lsl #2
    and x1, x1, #0xffffffffffff
    str x1, [x20]
    mov w2, #0
1:  ldr x3, [x23, x2, lsl #3]
    eor x3, x3, x1
    fmov d0, x3
    cnt v0.8b, v0.8b
    addv b0, v0.8b
    umov w3, v0.b[0]
    cmp w3, #4
    b.ls Lfound
    add w2, w2, #1
    cmp w2, #4
    b.lo 1b
    ldp w1, w2, [x20, #8]
    cbz w1, Lscan
    add w1, w1, #1
    str w1, [x20, #8]
    mov w3, #36
    udiv w4, w1, w3
    msub w4, w4, w3, w1
    cbnz w4, 2f
    cbz w26, Lscan
    cmp w1, #864
    b.ne Lscan
    ldr w0, [x20, #16]
    cmp w0, #784
    b.ne Lreset
    add x0, x20, #32
    ldr w1, [x20, #24]
    bl _ldu
    b Lreset
2:
    add w2, w0, w2, lsl #2
    ldrb w0, [x24, x2]
    cmp w1, #57
    b.hi Ldata
    ldr x2, [x20, #24]
    orr x0, x0, x2, lsl #2
    str x0, [x20, #24]
    b.lo Lscan
    bl _turbine_nid
    and w1, w0, #15
    cbz w26, 1f
    cmp w1, #5
    ccmp w1, #10, #4, ne
    b.ne Lreset
    str w1, [x20, #24]
    b Lscan
1:  cmp w1, #7
    b.ne Lreset
    lsr w0, w0, #4
    str w0, [x19, #NAC]
    b Lscan
Lfound:
    mov w1, #24
    stp w1, w2, [x20, #8]
    stp xzr, xzr, [x20, #16]
    b Lscan
Ldata:
    ldr w1, [x20, #16]
    add x2, x20, #32
    strb w0, [x2, x1]
    add w1, w1, #1
    str w1, [x20, #16]
    cbnz w26, Lscan
    cmp w1, #98
    b.lo Lscan
    str wzr, [x20, #16]
    mov x0, x2
    mov x1, x25
    bl _turbine_tsbk
    cbz w0, Lanother
    ldr w1, [x19, #BLOCKS]
    add w1, w1, #1
    str w1, [x19, #BLOCKS]
    bl Lparse
    ldrb w0, [x25]
    tbnz w0, #7, Lreset
Lanother:
    ldr w1, [x20, #20]
    add w1, w1, #1
    str w1, [x20, #20]
    cmp w1, #3
    b.lo Lscan
Lreset:
    str wzr, [x20, #8]
    b Lscan
Lreturn:
    ldp x25, x26, [sp, #64]
    ldp x23, x24, [sp, #48]
    ldp x21, x22, [sp, #32]
    ldp x19, x20, [sp, #16]
    ldp x29, x30, [sp], #80
    ret

// x19 radio, x25 CRC-checked block. Channel identifiers have 16 entries.
Lparse:
    ldrb w0, [x25]
    tbnz w0, #6, 9f
    and w0, w0, #63
    ldrb w1, [x25, #1]
    cbz w1, 1f
    cmp w1, #0x90
    b.ne 9f
    cmp w0, #2
    b.eq Lsingle
    cmp w0, #3
    b.eq Ldouble
    ret
1:  cbz w0, Lsingle
    cmp w0, #2
    b.eq Ldouble
    cmp w0, #3
    b.eq Lexplicit
    cmp w0, #0x3b
    b.ne 2f
    ldur w1, [x25, #3]
    rev w1, w1
    ldr w2, [x19, #NAC]
    orr x1, x2, x1, lsl #12
    str x1, [x19, #NETWORK]
    ret
2:  ldrb w1, [x25, #2]
    mov w2, #0
    cmp w0, #0x33
    b.ne 3f
    and w3, w1, #15
    cmp w3, #5
    b.hi 9f
    cmp w3, #4
    b.eq 9f
    cmp w3, #3
    cset w2, hs
    b 4f
3:  cmp w0, #0x34
    b.eq 4f
    cmp w0, #0x3d
    b.ne 9f
4:  and w1, w1, #240
    add x1, x19, x1
    ldur w3, [x25, #6]
    rev w3, w3
    add x3, x3, x3, lsl #2
    ldrh w4, [x25, #4]
    rev16 w4, w4
    and w4, w4, #1023
    mov w5, #125
    mul w4, w4, w5
    str x3, [x1, #BANDS]
    stp w4, w2, [x1, #BANDS+8]
9:  ret
Lsingle:
    ldurh w0, [x25, #3]
    ldurh w1, [x25, #5]
    b 1f
Lexplicit:
    ldrh w0, [x25, #4]
    ldrh w1, [x25, #8]
1:  ldrb w2, [x25, #2]
    ubfx w2, w2, #6, #1
    b Lgrant
Ldouble:
    stp x29, x30, [sp, #-16]!
    mov x29, sp
    ldrh w0, [x25, #2]
    ldrh w1, [x25, #4]
    mov w2, #0
    bl Lgrant
    ldp x29, x30, [sp], #16
    ldrh w0, [x25, #6]
    ldrh w1, [x25, #8]
    mov w2, #0

Lgrant:
    rev16 w0, w0
    rev16 w1, w1
    cbz w1, 9f
    mov w3, #65535
    cmp w0, w3
    b.eq 9f
    lsr w3, w0, #12
    add x3, x19, x3, lsl #4
    ldr x4, [x3, #BANDS]
    cbz x4, 9f
    ldp w5, w6, [x3, #BANDS+8]
    cbz w6, 1f
    ldr x7, [x19, #NETWORK]
    cbz x7, 9f
    b 2f
1:  cbnz w2, 9f
2:  and w7, w0, w6
    and w0, w0, #4095
    lsr w0, w0, w6
    umaddl x4, w5, w0, x4
    ldr w3, [x19, #GRANTS]
    add w3, w3, #1
    str w3, [x19, #GRANTS]
    stp x29, x30, [sp, #-16]!
    mov x29, sp
    sub sp, sp, #48
    stp x4, x1, [sp]
    stp x7, x6, [sp, #16]
    str x2, [sp, #32]
    mov w0, #2
    addr(x1,Lassign)
    bl _dprintf
    ldp x4, x1, [sp]
    ldp x7, x6, [sp, #16]
    ldr x2, [sp, #32]
    add sp, sp, #48
    ldp x29, x30, [sp], #16
    ldr w3, [x19, #GROUP]
    cmp w3, w1
    b.eq 6f
    // A different talkgroup has taken over the slot. Retire any
    // matching voice assignment even if its deadline is still ahead.
    ldp w0, w1, [x19, #FREQ]
    cmp x0, x4
    ccmp w1, w7, #0, eq
    b.eq 8f
    ret
6:  cbnz w2, 8f
    ldp w1, w3, [x19, #RATE]
    subs x2, x4, x3
    cneg x5, x2, mi
    mov w3, #25000
    add x5, x5, x3
    cmp x5, x1, lsr #1
    b.hi 9f
    ldp x5, x9, [x19, #TIME]
    add x3, x5, x1, lsl #1
    cbnz w6, 3f
    add x3, x3, x1
3:
    str x3, [x19, #EXPIRES]
    ldp w0, w3, [x19, #FREQ]
    stp w4, w7, [x19, #FREQ]
    ldr w8, [x19, #IS_TDMA]
    str w6, [x19, #IS_TDMA]
    cmp w6, w8
    ccmp w0, w4, #0, eq
    ccmp w3, w7, #0, eq
    ccmp x5, x9, #2, eq
    b.lo 9f
    // Start a new modem only at a new carrier, slot or expired grant.
    stp x29, x30, [sp, #-16]!
    mov x29, sp
    addr(x0,_voice)
    mov w3, w6
    bl _turbine_init
    ldr w0, [x19, #IS_TDMA]
    cbz w0, 4f
    ldr x0, [x19, #NETWORK]
    bl _tdma_init
    b 5f
4:  addr(x0,Lfdma)
    stp xzr, xzr, [x0]
    bl _synth_reset
5:
    ldp x29, x30, [sp], #16
    ret
8:  str xzr, [x19, #EXPIRES]
9:  ret
