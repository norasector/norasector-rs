// SPDX-License-Identifier: GPL-3.0-or-later
// Phase I LDU signaling and IMBE codewords. See src/p25/fec.rs.
#include "layout.h"
.const
.p2align 3
Lstarts: .short 0,72,164,256,348,440,532,624,712
Lwidth: .byte 23,23,23,23,15,15,15,7
Lshort: .byte 1,2,4,8,12,3,7,11,13,14
Llong:  .byte 1,2,4,8,3,5,6,7,9,10,11,12,13,14,15
.text
.p2align 4
// w0 word, x1 reversed parity columns, w2 column count.
Lhamming:
    mov w3, #0
    mov w4, #0
1:  ldrb w5, [x1, x3]
    lsr w6, w0, w3
    tbz w6, #0, 2f
    eor w4, w4, w5
2:  add w3, w3, #1
    cmp w3, w2
    b.lo 1b
3:  sub w3, w3, #1
    ldrb w5, [x1, x3]
    cmp w5, w4
    b.eq 4f
    cbnz w3, 3b
    b 5f
4:  mov w5, #1
    lsl w5, w5, w3
    eor w0, w0, w5
5:  lsr w0, w0, #4
    ret

.globl _ldu
_ldu:
    stp x29, x30, [sp, #-48]!
    mov x29, sp
    stp x19, x20, [sp, #16]
    stp x21, x22, [sp, #32]
    sub sp, sp, #32
    mov x19, x0
    mov w20, w1
    addr(x22,_radio)
    mov w21, #0
1:  lsr w0, w21, #2
    mov w1, #92
    mul w0, w0, w1
    and w1, w21, #3
    add w1, w1, w1, lsl #2
    add w0, w0, w1
    add x1, x19, #144
    add x1, x1, x0
    mov w0, #0
    .rept 5
    ldrb w2, [x1], #1
    orr w0, w2, w0, lsl #2
    .endr
    addr(x1,Lshort)
    mov w2, #10
    bl Lhamming
    strb w0, [sp, x21]
    add w21, w21, #1
    cmp w21, #24
    b.lo 1b
    mov x0, sp
    cmp w20, #5
    mov w1, #12
    mov w2, #8
    csel w2, w1, w2, eq
    bl _ldu_correct
    cbz w0, Lend
    cmp w20, #5
    b.eq Llc
    // LDU2 must explicitly indicate clear voice.
    ldrb w0, [sp, #12]
    ldrb w1, [sp, #13]
    lsl w0, w0, #2
    orr w0, w0, w1, lsr #4
    cmp w0, #128
    b.ne Lend
    b Ldecode
Llc:
    ldrb w0, [sp]
    cbnz w0, Lend
    ldrb w0, [sp, #1]
    cmp w0, #16
    b.hs Lend
    ldrb w0, [sp, #2]
    tbnz w0, #0, Lend
    ldrb w0, [sp, #5]
    ldrb w1, [sp, #6]
    ldrb w2, [sp, #7]
    and w0, w0, #15
    orr w0, w1, w0, lsl #6
    orr w0, w2, w0, lsl #6
    ldr w1, [x22, #GROUP]
    cmp w0, w1
    b.ne Lend
Ldecode:
    addr(x20,Lstarts)
    mov w21, #0
1:  ldrh w0, [x20, x21, lsl #1]
    add x0, x19, x0
    bl _imbe
    add w21, w21, #1
    cmp w21, #9
    b.lo 1b
    ldp w0, w1, [x22, #SPEECH]
    add w0, w0, #1
    add w1, w1, #9
    stp w0, w1, [x22, #SPEECH]
Lend:
    add sp, sp, #32
    ldp x21, x22, [sp, #32]
    ldp x19, x20, [sp, #16]
    ldp x29, x30, [sp], #48
    ret

// Deinterleave 144 protected bits into 88 IMBE speech bits.
.globl _imbe
_imbe:
    stp x29, x30, [sp, #-16]!
    mov x29, sp
    sub sp, sp, #96
    mov x7, x0
    addr(x8,_interleave)
    addr(x9,Lwidth)
    mov w10, #0
    mov w11, #0
    mov w12, #0
    mov x13, sp
Lrow:
    ldrb w14, [x9, x10]
    mov w15, w14
    mov w0, #0
1:  ldrb w1, [x8], #1
    lsr w2, w1, #1
    ldrb w2, [x7, x2]
    eor w1, w1, #1
    and w1, w1, #1
    lsr w2, w2, w1
    and w2, w2, #1
    orr w0, w2, w0, lsl #1
    subs w15, w15, #1
    b.ne 1b
    cbz w10, Lgol
    cmp w10, #7
    b.eq Lbits
    mov w1, #173
    mov w2, #13849
    mov w3, w14
2:  madd w11, w11, w1, w2
    uxth w11, w11
    lsl w15, w15, #1
    orr w15, w15, w11, lsr #15
    subs w3, w3, #1
    b.ne 2b
    eor w0, w0, w15
    cmp w14, #23
    b.eq Lgol
    addr(x1,Llong)
    mov w2, #15
    bl Lhamming
    mov w14, #11
    b Lbits
Lgol:
    bl _golay_word
    mov w14, #12
    add w12, w12, w1
    cbnz w10, Lbits
    cmp w1, #2
    b.hs Lreject
    lsl w11, w0, #4
Lbits:
    sub w14, w14, #1
    lsr w1, w0, w14
    and w1, w1, #1
    strb w1, [x13], #1
    cbnz w14, Lbits
    add w10, w10, #1
    cmp w10, #8
    b.lo Lrow
    cmp w12, #10
    b.hs Lreject
    mov x0, sp
    mov w1, #0
    mov w2, #0
1:  ldrb w3, [x0, x2]
    orr w1, w3, w1, lsl #1
    add w2, w2, #1
    cmp w2, #6
    b.lo 1b
    ldrb w2, [x0, #86]
    ldrb w3, [x0, #87]
    orr w1, w2, w1, lsl #1
    orr w1, w3, w1, lsl #1
    cmp w1, #207
    b.hi Lreject
    bl _imbe_synth
    b 2f
Lreject:
    bl _silence
2:  add sp, sp, #96
    ldp x29, x30, [sp], #16
    ret
