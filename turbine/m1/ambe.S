// SPDX-License-Identifier: GPL-3.0-or-later
// AMBE+2 72-bit voice codewords, layout from OP25 p25p2_vf.cc.
// This monitor renders speech. Lost frames and tone codes are silent.
#include "layout.h"
.const
Lrows:
    .byte 0,4,8,12,16,20,24,28,32,36,40,44,48,52,56,60,64,68,1,5,9,13,17,21
    .byte 25,29,33,37,41,45,49,53,57,61,65,69,2,6,10,14,18,22,26,30,34,38,42
    .byte 46,50,54,58,62,66,70,3,7,11,15
    .byte 19,23,27,31,35,39,43,47,51,55,59,63,67,71
.text
.p2align 4
// Extract w2 bits, advancing the index table in x1.
Lunpack:
    mov w3, #0
1:  ldrb w4, [x1], #1
    lsr w5, w4, #1
    ldrb w5, [x0, x5]
    eor w4, w4, #1
    and w4, w4, #1
    lsr w5, w5, w4
    and w5, w5, #1
    orr w3, w5, w3, lsl #1
    subs w2, w2, #1
    b.ne 1b
    ret
// w0 -> corrected 12-bit word w0, error weight w1.
.globl _golay_word
_golay_word:
    mov w1, w0
    mov w2, #11
    mov w3, #0xc75
1:  add w4, w2, #11
    lsr w4, w1, w4
    tbz w4, #0, 2f
    lsl w4, w3, w2
    eor w1, w1, w4
2:  subs w2, w2, #1
    b.ge 1b
    addr(x2,_golay)
    ldr w1, [x2, x1, lsl #2]
    eor w0, w0, w1
    lsr w0, w0, #11
    fmov s0, w1
    cnt v0.8b, v0.8b
    addv b0, v0.8b
    umov w1, v0.b[0]
    ret

.globl _ambe
_ambe:
    stp x29, x30, [sp, #-16]!
    mov x29, sp
    sub sp, sp, #32
    addr(x1,Lrows)
    mov w2, #24
    bl Lunpack
    mov w6, w3
    mov w2, #23
    bl Lunpack
    mov w7, w3
    mov w2, #11
    bl Lunpack
    mov w8, w3
    mov w2, #14
    bl Lunpack
    mov w9, w3
    lsr w0, w6, #1
    bl _golay_word
    mov w10, w0
    fmov s0, w6
    cnt v0.8b, v0.8b
    addv b0, v0.8b
    umov w2, v0.b[0]
    eor w2, w2, w1
    and w2, w2, #1
    add w11, w1, w2
    cmp w11, #3
    b.hi Lreject
    lsl w1, w0, #4
    mov w2, #173
    mov w3, #13849
    mov w4, #23
    mov w5, #0
1:  madd w1, w1, w2, w3
    uxth w1, w1
    lsl w5, w5, #1
    orr w5, w5, w1, lsr #15
    subs w4, w4, #1
    b.ne 1b
    eor w0, w7, w5
    bl _golay_word
    add w11, w11, w1
    cmp w11, #6
    b.hs Lreject
    // a=w10, b=w0, c=w8, d=w9. Store the nine parameter indices as u16.
    ubfx w1, w9, #9, #3
    lsr w2, w10, #8
    bfi w1, w2, #3, #4
    cmp w1, #120
    b.lo 2f
    sub w2, w1, #124
    cmp w2, #1
    b.hi Lreject
2:  strh w1, [sp]
    ubfx w1, w9, #13, #1
    lsr w2, w10, #4
    bfi w1, w2, #1, #4
    strh w1, [sp, #2]
    ubfx w1, w9, #12, #1
    bfi w1, w10, #1, #4
    strh w1, [sp, #4]
    ubfx w1, w9, #8, #1
    lsr w2, w0, #4
    bfi w1, w2, #1, #8
    strh w1, [sp, #6]
    ubfx w1, w9, #5, #3
    bfi w1, w0, #3, #4
    strh w1, [sp, #8]
    ubfx w1, w9, #4, #1
    lsr w2, w8, #7
    bfi w1, w2, #1, #4
    strh w1, [sp, #10]
    ubfx w1, w9, #3, #1
    lsr w2, w8, #4
    bfi w1, w2, #1, #3
    strh w1, [sp, #12]
    ubfx w1, w9, #2, #1
    lsr w2, w8, #1
    bfi w1, w2, #1, #3
    strh w1, [sp, #14]
    and w1, w9, #3
    bfi w1, w8, #2, #1
    strh w1, [sp, #16]
    mov x0, sp
    bl _synth
    b 3f
Lreject:
    bl _silence
3:  add sp, sp, #32
    ldp x29, x30, [sp], #16
    ret
