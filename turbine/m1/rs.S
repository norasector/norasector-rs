// SPDX-License-Identifier: GPL-3.0-or-later
// Shortened RS(44,16), RS(24,16) and RS(24,12) over GF(64), x^6+x+1.
// Correct up to parity/2 symbols and verify every syndrome.
#include "layout.h"
.macro prod dst, a, b
    orr w17, \b, \a, lsl #6
    ldrb \dst, [x1, x17]
.endm
.text
.p2align 4
.globl _ess_correct
_ess_correct:
    mov w1, #44
    mov w2, #28
    b Lcorrect
.globl _ldu_correct
_ldu_correct:
    mov w1, #24
Lcorrect:
    stp x19, x20, [sp, #-16]!
    mov w19, w1
    mov w20, w2
    sub sp, sp, #128
    addr(x1,_gfmul)
    addr(x2,_gfinv)
    mov x3, sp             // syndromes
    add x4, sp, #32        // locator C
    add x5, sp, #64        // previous locator B
    add x6, sp, #96        // evaluator
    mov w16, #0
Lcheck:
    addr(x7,_field)
    mov w8, #0
    mov w9, #0
1:  mov w10, #0
    mov w11, #0
2:  ldrb w11, [x7, x11]
    ldrb w12, [x0, x10]
    eor w11, w11, w12
    add w10, w10, #1
    cmp w10, w19
    b.lo 2b
    strb w11, [x3, x8]
    orr w9, w9, w11
    add x7, x7, #64
    add w8, w8, #1
    cmp w8, w20
    b.lo 1b
    cbz w9, Lgood
    cbnz w16, Lbad
    movi v0.16b, #0
    stp q0, q0, [x4]
    stp q0, q0, [x5]
    mov w7, #1
    strb w7, [x4]
    strb w7, [x5]
    mov w8, #0             // degree
    mov w9, #1             // shift
    mov w10, #1            // inverse of last nonzero discrepancy
    mov w11, #0
    // Berlekamp-Massey. The current degree never exceeds i.
Lbm:
    ldrb w12, [x3, x11]
    mov w13, w8
    cbz w13, 2f
1:  sub w14, w11, w13
    ldrb w14, [x3, x14]
    ldrb w15, [x4, x13]
    prod w14, w14, w15
    eor w12, w12, w14
    subs w13, w13, #1
    b.ne 1b
2:  cbz w12, 4f
    ldp q0, q1, [x4]
    prod w13, w12, w10
    mov w14, w9
3:  sub w7, w14, w9
    ldrb w7, [x5, x7]
    prod w7, w7, w13
    ldrb w15, [x4, x14]
    eor w7, w7, w15
    strb w7, [x4, x14]
    add w14, w14, #1
    cmp w14, w20
    b.ls 3b
    cmp w11, w8, lsl #1
    b.lo 4f
    sub w8, w11, w8
    add w8, w8, #1
    cmp w8, w20, lsr #1
    b.hi Lbad
    stp q0, q1, [x5]
    ldrb w10, [x2, x12]
    mov w9, #0
4:  add w9, w9, #1
    add w11, w11, #1
    cmp w11, w20
    b.lo Lbm

    // Evaluator = syndrome polynomial times C, truncated at degree.
    cbz w8, Lbad
    mov w9, #0
1:  mov w10, w9
    mov w11, #0
2:  sub w12, w9, w10
    ldrb w12, [x3, x12]
    ldrb w13, [x4, x10]
    prod w12, w12, w13
    eor w11, w11, w12
    subs w10, w10, #1
    b.ge 2b
    strb w11, [x6, x9]
    add w9, w9, #1
    cmp w9, w8
    b.lo 1b

    // Chien search at successive inverse powers of alpha. Horner's
    // rule also evaluates C' for the Forney error magnitude.
    mov w9, #1
    sub w10, w19, #1
    mov w11, w8
Lroot:
    mov w12, w8
    mov w13, #0
    mov w14, #0
1:  prod w14, w14, w9
    eor w14, w14, w13
    prod w13, w13, w9
    ldrb w15, [x4, x12]
    eor w13, w13, w15
    subs w12, w12, #1
    b.ge 1b
    cbnz w13, 3f
    cbz w14, Lbad
    sub w12, w8, #1
2:  prod w13, w13, w9
    ldrb w15, [x6, x12]
    eor w13, w13, w15
    subs w12, w12, #1
    b.ge 2b
    ldrb w14, [x2, x14]
    prod w13, w13, w14
    ldrb w15, [x0, x10]
    eor w15, w15, w13
    strb w15, [x0, x10]
    sub w11, w11, #1
3:  mov w15, #33
    prod w9, w9, w15
    subs w10, w10, #1
    b.ge Lroot
    cbnz w11, Lbad
    mov w16, #1
    b Lcheck
Lgood:
    mov w0, #1
    add sp, sp, #128
    ldp x19, x20, [sp], #16
    ret
Lbad:
    mov w0, #0
    add sp, sp, #128
    ldp x19, x20, [sp], #16
    ret
