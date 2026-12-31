// SPDX-License-Identifier: GPL-3.0-or-later
// IMBE and AMBE-2250 speech synthesis after OP25 (Steve Glass) and mbelib.
// Source tables and notices in ../src/p25/vocoder/tables.rs.
#include "layout.h"
#include "synth.h"

.zerofill __DATA,__bss,Lstate,STATE_BYTES,6
.const
.p2align 3
Ltau: .double 6.283185307179586
Lroot: .double 2.8284271247461903
Lpredict: .double 0.65
Lln: .double 0.693
Lnoise: .double 0.2046
Lband: .double 3.015928947446201
Lupper: .double 1.2
Lcap: .double 20480.0
Lsil: .double 0.03125
Lpitch: .double 39.5, 12.566370614359172
Lharmonics: .double 0.9254
Lprediction: .double 0.03, 0.05, 0.4, 0.7
.text
.p2align 4
.globl _synth_reset
_synth_reset:
    stp x29, x30, [sp, #-16]!
    mov x29, sp
    addr(x0,Lstate)
    mov x1, #STATE_BYTES
    bl _bzero
    addr(x0,Lstate)
    mov w1, #3147
    ucvtf d0, w1
    str d0, [x0, #NOISE]
    add x0, x0, #NOISE
    mov w1, #210
    bl _fill
    ldp x29, x30, [sp], #16
    ret

// Unvoiced source sequence. x0 points to the last value already present.
.globl _fill
_fill:
    ldr d0, [x0]
    fcvtzu w2, d0
    mov w3, #171
    mov w4, #11213
    mov w5, #53125
1:  madd w2, w2, w3, w4
    udiv w6, w2, w5
    msub w2, w6, w5, w2
    ucvtf d0, w2
    str d0, [x0, #8]!
    subs w1, w1, #1
    b.ne 1b
    ret

// Inverse cosine transform of x0, output index w1, length w2.
// w5 is the number of coefficients stored for this transform.
Lidct:
    sub w3, w2, #1
    mul w3, w2, w3
    add w3, w1, w3, lsr #1
    addr(x4,_idct)
    add x3, x3, x3, lsl #2
    add x4, x4, x3, lsl #4
    mov w3, #0
    fmov d0, xzr
1:  ldr d1, [x0, x3, lsl #3]
    ldr d2, [x4, x3, lsl #3]
    fmadd d0, d1, d2, d0
    add w3, w3, #1
    cmp w3, w5
    b.lo 1b
    ret

.globl _imbe_synth
_imbe_synth:
    add w1, w1, #1
    b Lstart
.globl _synth
_synth:
    mov w1, #0
Lstart:
    stp x29, x30, [sp, #-160]!
    mov x29, sp
    stp x19, x20, [sp, #16]
    stp x21, x22, [sp, #32]
    stp x23, x24, [sp, #48]
    stp x25, x26, [sp, #64]
    stp x27, x28, [sp, #80]
    stp d8, d9, [sp, #96]
    stp d10, d11, [sp, #112]
    stp d12, d13, [sp, #128]
    stp d14, d15, [sp, #144]
    sub sp, sp, #640
    addr(x19,Lstate)
    add x20, x19, #SPECTRUM
    mov x21, x0
    mov w23, w1
    mov x0, x20
    mov x1, #SPECTRUM
    bl _bzero
    cbnz w23, Limbe
    ldrh w0, [x21]
    cmp w0, #120
    b.lo 1f
    constant(d8,Lsil)
    mov w22, #14
    b 2f
1:  addr(x1,_AMBE_W0TABLE)
    ldr d8, [x1, x0, lsl #3]
    addr(x1,_AMBE_LTABLE)
    ldrb w22, [x1, x0]
2:  str w22, [x20, #HARMONICS]
    constant(d0,Ltau)
    fmul d0, d0, d8
    str d0, [x20, #OMEGA]
    ldrh w0, [x21, #4]
    addr(x1,_AMBE_DG)
    ldr d0, [x1, x0, lsl #3]
    ldr d1, [x19, #GAMMA]
    fmov d2, #0.5
    fmadd d9, d1, d2, d0
    str d9, [x20, #GAMMA]
    // Coarse gains, then the four sets of higher-order coefficients.
    str xzr, [sp]
    ldrh w0, [x21, #6]
    addr(x1,_AMBE_PRBA24)
    add x0, x0, x0, lsl #1
    add x1, x1, x0, lsl #3
    ldp d0, d1, [x1]
    ldr d2, [x1, #16]
    stp d0, d1, [sp, #8]
    str d2, [sp, #24]
    ldrh w0, [x21, #8]
    addr(x1,_AMBE_PRBA58)
    add x1, x1, x0, lsl #5
    ldp q0, q1, [x1]
    stp q0, q1, [sp, #32]
    addr(x0,_AMBE_HOCB5)
    addr(x1,_AMBE_HOCB6)
    addr(x2,_AMBE_HOCB7)
    addr(x3,_AMBE_HOCB8)
    stp x0, x1, [sp, #128]
    stp x2, x3, [sp, #144]
    stp xzr, xzr, [sp, #112]
    ldr d0, [x19, #LOGAMP+8]
    str d0, [x19, #LOGAMP]
    ucvtf d10, w22
    fmov d11, xzr
    mov w23, #0
    mov w24, #1
Lgroup:
    add x0, sp, #128
    ldr x0, [x0, x23, lsl #3]
    add x1, x21, #10
    ldrh w1, [x1, x23, lsl #1]
    add x0, x0, x1, lsl #5
    ldp q0, q1, [x0]
    stp q0, q1, [sp, #80]
    mov x0, sp
    lsl w1, w23, #1
    mov w2, #8
    mov w5, #8
    bl Lidct
    fmov d12, d0
    add w1, w1, #1
    bl Lidct
    fadd d1, d12, d0
    fsub d2, d12, d0
    fmov d3, #0.5
    fmul d1, d1, d3
    constant(d3,Lroot)
    fdiv d2, d2, d3
    stp d1, d2, [sp, #64]
    addr(x1,_AMBE_LMPRBL)
    add x1, x1, x22, lsl #2
    ldrb w25, [x1, x23]
    mov w26, #0
Lharmonic:
    add x0, sp, #64
    mov w1, w26
    mov w2, w25
    mov w5, #6
    bl Lidct
    ldr w0, [x19, #HARMONICS]
    mul w0, w0, w24
    ucvtf d1, w0
    fdiv d1, d1, d10
    fcvtzu w0, d1
    ucvtf d2, w0
    fsub d1, d1, d2
    add x1, x19, x0, lsl #3
    ldp d2, d3, [x1, #LOGAMP]
    fsub d3, d3, d2
    fmadd d2, d1, d3, d2
    constant(d1,Lpredict)
    fmadd d0, d2, d1, d0
    fadd d11, d11, d0
    add x1, x20, x24, lsl #3
    str d0, [x1, #LOGAMP]
    add w24, w24, #1
    add w26, w26, #1
    cmp w26, w25
    b.lo Lharmonic
    add w23, w23, #1
    cmp w23, #4
    b.lo Lgroup

    fmov d0, d10
    bl _log2
    fmov d1, #0.5
    fmsub d9, d0, d1, d9  // gamma - 0.5 * log2(n)
    fdiv d11, d11, d10
    fsub d9, d9, d11
    mov w24, #1
    ldrh w23, [x21]
    ldrh w0, [x21, #2]
    addr(x25,_AMBE_VUV)
    add x25, x25, x0, lsl #3
    add x26, x20, #VOICED
    ldr d14, [x20, #OMEGA]
Lamp:
    mov w27, #0
    cmp w23, #120
    b.hs 1f
    lsl w0, w24, #4
    ucvtf d0, w0
    fmul d0, d0, d8
    fcvtzu w0, d0
    ldrb w27, [x25, x0]
1:  strb w27, [x26, x24]
    add x21, x20, x24, lsl #3
    ldr d0, [x21, #LOGAMP]
    fadd d0, d0, d9
    str d0, [x21, #LOGAMP]
    constant(d1,Lln)
    fmul d0, d0, d1
    bl _exp
    cbnz w27, 2f
    constant(d1,Lnoise)
    fsqrt d2, d14
    fmul d0, d0, d1
    fdiv d0, d0, d2
2:  str d0, [x21, #AMP]
    add w24, w24, #1
    cmp w24, w22
    b.ls Lamp
Lenergy:
    add x28, sp, #160
    fmov d12, xzr
    fmov d13, xzr
    mov w24, #1
    add x21, x20, #AMP
1:  ldr d0, [x21, x24, lsl #3]
    fmul d15, d0, d0
    ucvtf d0, w24
    fmul d0, d0, d14
    bl _cos
    str d0, [x28, x24, lsl #3]
    fadd d12, d12, d15
    fmadd d13, d15, d0, d13
    add w24, w24, #1
    cmp w24, w22
    b.ls 1b

    // Enhance spectral peaks and renormalize the energy.
    fmul d0, d12, d12
    fmul d1, d13, d13
    fadd d2, d0, d1
    fsub d3, d0, d1
    fmul d3, d3, d12
    fmul d3, d3, d14
    constant(d0,Lband)
    fdiv d3, d0, d3
    fmul d4, d12, d13
    fadd d4, d4, d4
    fmov d5, xzr
    fmov d6, xzr
    mov w1, #1
    add x2, x20, #AMP
    constant(d7,Lupper)
    fmov d16, #0.5
1:  ldr d0, [x2, x1, lsl #3]
    cmp w1, w22, lsr #3
    b.ls 2f
    ldr d1, [x28, x1, lsl #3]
    fmsub d1, d1, d4, d2
    fmul d1, d1, d3
    fsqrt d1, d1
    fmul d1, d1, d0
    fsqrt d1, d1
    fmax d1, d1, d16
    fmin d1, d1, d7
    fmul d0, d0, d1
    str d0, [x2, x1, lsl #3]
2:  fmadd d5, d0, d0, d5
    fadd d6, d6, d0
    add w1, w1, #1
    cmp w1, w22
    b.ls 1b
    fdiv d5, d12, d5
    fsqrt d5, d5
    constant(d0,Lcap)
    fdiv d6, d0, d6
    fmin d5, d5, d6
    mov w1, w22
3:  ldr d0, [x2, x1, lsl #3]
    fmul d0, d0, d5
    str d0, [x2, x1, lsl #3]
    subs w1, w1, #1
    b.ne 3b
    mov x0, x19
    bl _render
    mov x0, x19
    mov x1, x20
    mov x2, #SPECTRUM
    bl _memcpy
    add sp, sp, #640
    ldp d14, d15, [sp, #144]
    ldp d12, d13, [sp, #128]
    ldp d10, d11, [sp, #112]
    ldp d8, d9, [sp, #96]
    ldp x27, x28, [sp, #80]
    ldp x25, x26, [sp, #64]
    ldp x23, x24, [sp, #48]
    ldp x21, x22, [sp, #32]
    ldp x19, x20, [sp, #16]
    ldp x29, x30, [sp], #160
    ret
// IMBE front end. Same state, spectrum enhancement and rendering as AMBE.
// The 640-byte scratch area holds quantizers[58], gains[6], then c[57].
Limbe:
    sub w23, w23, #1
    ucvtf d0, w23
    addr(x0,Lpitch)
    ldp d1, d2, [x0]
    fadd d0, d0, d1
    fdiv d14, d2, d0
    str d14, [x20, #OMEGA]
    fmov d1, #0.25
    fmadd d0, d0, d1, d1
    frintm d0, d0
    constant(d1,Lharmonics)
    fmul d0, d0, d1
    fcvtzu w22, d0
    str w22, [x20, #HARMONICS]
    ucvtf d10, w22

    movi v0.16b, #0
    stp q0, q0, [sp]
    stp q0, q0, [sp, #32]
    stp q0, q0, [sp, #64]
    stp q0, q0, [sp, #96]
    ldrb w0, [x21, #6]
    ldrb w1, [x21, #7]
    ldrb w2, [x21, #8]
    ldrb w3, [x21, #85]
    orr w0, w1, w0, lsl #1
    orr w0, w2, w0, lsl #1
    orr w0, w3, w0, lsl #3
    strh w0, [sp, #4]
    addr(x1,_BIT_COLUMN)
    addr(x2,_BIT_WEIGHT)
    sub w3, w22, #9
    mov w4, #75
    mul w3, w3, w4
    add x21, x21, #9
1:  ldrb w0, [x21], #1
    cbz w0, 2f
    ldrb w5, [x1, x3]
    ldrh w6, [x2, x3, lsl #1]
    ldrh w7, [sp, x5, lsl #1]
    add w7, w7, w6
    strh w7, [sp, x5, lsl #1]
2:  add w3, w3, #1
    subs w4, w4, #1
    b.ne 1b

    // One voicing flag per three harmonics, with the last flag extended.
    ldrh w0, [sp, #2]
    add x1, x20, #VOICED
    mov w2, #1
    mov w3, #3
    mov w4, #12
    add w5, w22, #2
    udiv w5, w5, w3
    cmp w5, w4
    csel w5, w5, w4, lo
1:  add w6, w2, #2
    udiv w6, w6, w3
    cmp w6, w4
    csel w6, w6, w4, lo
    sub w6, w5, w6
    lsr w6, w0, w6
    and w6, w6, #1
    strb w6, [x1, x2]
    add w2, w2, #1
    cmp w2, w22
    b.ls 1b

    addr(x0,_ANNEX_E)
    ldrh w1, [sp, #4]
    ldr d0, [x0, x1, lsl #3]
    add x23, sp, #176
    str d0, [x23]
    sub w0, w22, #1
    sub w1, w22, #2
    mul w0, w0, w1
    lsr w0, w0, #1
    sub w0, w0, #28
    addr(x1,_STEP_SIZE)
    addr(x2,_BIAS)
    add x3, sp, #4
    mov w4, #1
1:  ldrh w5, [x3, x4, lsl #1]
    ucvtf d0, w5
    ldr d1, [x2, x0, lsl #3]
    ldr d2, [x1, x0, lsl #3]
    fadd d0, d0, d1
    fmul d0, d0, d2
    str d0, [x23, x4, lsl #3]
    add w0, w0, #1
    add w4, w4, #1
    cmp w4, w22
    b.lo 1b
    ldp q0, q1, [x23]
    ldr q2, [x23, #32]
    stp q0, q1, [sp, #128]
    str q2, [sp, #160]
    add x23, x23, #40
    add x24, x20, #LOGAMP+8
    mov w25, #0
Lsubband:
    add x0, sp, #128
    mov w1, w25
    mov w2, #6
    mov w5, #6
    bl Lidct
    str d0, [x23]
    add w26, w22, w25
    mov w0, #6
    udiv w26, w26, w0
    mov w27, #0
1:  mov x0, x23
    mov w1, w27
    mov w2, w26
    mov w5, w26
    bl Lidct
    str d0, [x24], #8
    add w27, w27, #1
    cmp w27, w26
    b.lo 1b
    sub w26, w26, #1
    add x23, x23, x26, lsl #3
    add w25, w25, #1
    cmp w25, #6
    b.lo Lsubband

    // Interpolate the last log spectrum and subtract its predicted mean.
    addr(x0,Lprediction)
    ldp d0, d1, [x0]
    ldp d2, d3, [x0, #16]
    fmul d0, d0, d10
    fsub d0, d0, d1
    fmax d0, d0, d2
    fmin d0, d0, d3
    ldr w0, [x19, #HARMONICS]
    mov w1, #1
    fmov d8, xzr
    add x23, x20, #AMP
1:  mul w2, w0, w1
    ucvtf d1, w2
    fdiv d1, d1, d10
    fcvtzu w2, d1
    ucvtf d2, w2
    fsub d1, d1, d2
    add x2, x19, x2, lsl #3
    ldp d2, d3, [x2, #LOGAMP]
    fsub d3, d3, d2
    fmadd d1, d1, d3, d2
    fmul d1, d1, d0
    fadd d8, d8, d1
    str d1, [x23, x1, lsl #3]
    add w1, w1, #1
    cmp w1, w22
    b.ls 1b
    fdiv d8, d8, d10
    add x24, x20, #LOGAMP
    mov w25, #1
2:  ldr d0, [x23, x25, lsl #3]
    ldr d1, [x24, x25, lsl #3]
    fsub d0, d0, d8
    fadd d0, d0, d1
    str d0, [x24, x25, lsl #3]
    bl _exp2
    str d0, [x23, x25, lsl #3]
    add w25, w25, #1
    cmp w25, w22
    b.ls 2b
    b Lenergy
