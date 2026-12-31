// SPDX-License-Identifier: GPL-3.0-or-later
// OP25 synthesis. 256-point complex FFT, noise-band normalization,
// overlap-add and phase-continuous voiced harmonics. 8 kHz mono S16LE.
#include "layout.h"
#include "synth.h"
.const
.p2align 4
Lsign: .quad 0, 0x8000000000000000
Ledge: .double 40.74366543152521
Lgain: .double 0.91652
Ltau: .double 6.283185307179586
Ltol: .double 0.1
.text
.p2align 4
// In-place, unnormalized radix-2 DIT. w1=0 forward, 1 inverse.
// Complex pairs occupy the two lanes of a vector.
Lfft:
    addr(x2,_twiddle)
    mov w3, #0
1:  rbit w4, w3
    lsr w4, w4, #24
    cmp w4, w3
    b.ls 2f
    ldr q0, [x0, x3, lsl #4]
    ldr q1, [x0, x4, lsl #4]
    str q0, [x0, x4, lsl #4]
    str q1, [x0, x3, lsl #4]
2:  add w3, w3, #1
    cmp w3, #256
    b.lo 1b
    constant(q6,Lsign)
    cbz w1, 3f
    ext v6.16b, v6.16b, v6.16b, #8
3:  mov x3, #1
    mov x4, #128
4:  mov x5, #0
5:  mov x6, #0
    mov x7, #0
    add x8, x0, x5, lsl #4
    add x9, x8, x3, lsl #4
6:  ldr q0, [x8, x6, lsl #4]
    ldr q1, [x9, x6, lsl #4]
    ldr q2, [x2, x7, lsl #4]
    ext v3.16b, v1.16b, v1.16b, #8
    eor v3.16b, v3.16b, v6.16b
    fmul v1.2d, v1.2d, v2.d[0]
    fmla v1.2d, v3.2d, v2.d[1]
    fadd v4.2d, v0.2d, v1.2d
    fsub v5.2d, v0.2d, v1.2d
    str q4, [x8, x6, lsl #4]
    str q5, [x9, x6, lsl #4]
    add x7, x7, x4
    add x6, x6, #1
    cmp x6, x3
    b.lo 6b
    add x5, x5, x3, lsl #1
    cmp x5, #256
    b.lo 5b
    lsl x3, x3, #1
    lsr x4, x4, #1
    cbnz x4, 4b
    ret

// Private convention shared with _render. x19 state, x20 current
// spectrum, x21 synthesis window, x22 output doubles, x23 bin buffer.
Lunvoiced:
    stp x29, x30, [sp, #-16]!
    mov x29, sp
    add x0, x19, #NOISE
    add x1, x0, #1280
    mov x2, #408
    bl _memcpy
    add x0, x19, #NOISE+400
    mov w1, #160
    bl _fill
    mov x0, x23
    mov x1, #4096
    bl _bzero
    mov w0, #0
    add x1, x19, #NOISE
1:  add w2, w0, #151
    and w2, w2, #255
    ldr d0, [x1, x0, lsl #3]
    ldr d1, [x21, x0, lsl #3]
    fmul d0, d0, d1
    str q0, [x23, x2, lsl #4]
    add w0, w0, #1
    cmp w0, #211
    b.lo 1b
    mov x0, x23
    mov w1, #0
    bl Lfft
    ldr w0, [x20, #HARMONICS]
    add x1, x20, #AMP
    add x2, x20, #VOICED
    ldr d0, [x20, #OMEGA]
    constant(d1,Ledge)
    fmov d2, #0.5
    constant(d3,Lgain)
    constant(q4,Lsign)
    mov w3, #0
    mov w4, #0
Lband:
    ucvtf d5, w3
    fadd d5, d5, d2
    fmul d5, d5, d1
    fmul d5, d5, d0
    fcvt s5, d5
    fcvtpu w5, s5
    fmov d6, xzr
    cbz w3, Lapply
    ldrb w6, [x2, x3]
    cbnz w6, Lapply
    mov w6, w4
2:  ldr q7, [x23, x6, lsl #4]
    fmul v7.2d, v7.2d, v7.2d
    faddp d7, v7.2d
    fadd d6, d6, d7
    add w6, w6, #1
    cmp w6, w5
    b.lo 2b
    fcmp d6, #0.0
    b.le Lapply
    sub w6, w5, w4
    ucvtf d7, w6
    fdiv d6, d7, d6
    fsqrt d6, d6
    ldr d7, [x1, x3, lsl #3]
    fmul d7, d7, d3
    fmul d6, d6, d7
Lapply:
    ldr q7, [x23, x4, lsl #4]
    eor v7.16b, v7.16b, v4.16b
    fmul v7.2d, v7.2d, v6.d[0]
    str q7, [x23, x4, lsl #4]
    add w4, w4, #1
    cmp w4, w5
    b.lo Lapply
    add w3, w3, #1
    cmp w3, w0
    b.ls Lband
    movi v7.16b, #0
3:  cmp w4, #129
    b.hs 4f
    str q7, [x23, x4, lsl #4]
    add w4, w4, #1
    b 3b
4:  mov w4, #1
    mov w5, #255
5:  ldr q7, [x23, x4, lsl #4]
    eor v7.16b, v7.16b, v4.16b
    str q7, [x23, x5, lsl #4]
    sub w5, w5, #1
    add w4, w4, #1
    cmp w4, #128
    b.lo 5b
    mov x0, x23
    mov w1, #1
    bl Lfft
    add x0, x19, #TAIL
    addr(x1,_WOAA)
    mov w2, #0
6:  add x3, x23, x2, lsl #4
    ldr d0, [x3, #1536]
    cmp w2, #105
    b.hs 8f
    ldr d1, [x0, x2, lsl #3]
    ldr d2, [x3]
    str d2, [x0, x2, lsl #3]
    cmp w2, #56
    b.hs 7f
    fmov d0, d1
    b 8f
7:  add x4, x21, x2, lsl #3
    sub x5, x4, #440
    ldr d2, [x4, #840]
    ldr d3, [x5]
    ldr d4, [x1, x2, lsl #3]
    fmul d0, d0, d3
    fmadd d0, d1, d2, d0
    fmul d0, d0, d4
8:  str d0, [x22, x2, lsl #3]
    add w2, w2, #1
    cmp w2, #160
    b.lo 6b
    ldp x29, x30, [sp], #16
    ret

.globl _render
_render:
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
    sub sp, sp, #4096
    mov x19, x0
    add x20, x0, #SPECTRUM
    addr(x21,_WS)
    mov x22, #SAMPLES
    add x22, x19, x22
    mov x23, sp
    bl Lunvoiced
    ldp d8, d9, [x19, #OMEGA]
    ldr d10, [x20, #OMEGA]
    fadd d0, d8, d10
    mov w0, #80
    ucvtf d1, w0
    fmadd d0, d0, d1, d9
    constant(d1,Ltau)
    fdiv d2, d0, d1
    frintn d2, d2
    fmsub d11, d2, d1, d0
    str d11, [x20, #ANGLE]
    ldr w1, [x19, #HARMONICS]
    ldr w2, [x20, #HARMONICS]
    cmp w1, w2
    csel w24, w1, w2, hi
    mov w25, #1
Lharm:
    add x0, x19, x25
    add x1, x20, x25
    ldrb w27, [x0, #VOICED]
    ldrb w28, [x1, #VOICED]
    ucvtf d12, w25
    add x0, x19, x25, lsl #3
    add x1, x20, x25, lsl #3
    ldr d13, [x0, #AMP]
    ldr d14, [x1, #AMP]
    cbz w27, Lnew
    cbz w28, Lold
    cmp w25, #8
    b.hs Lold
    fsub d0, d10, d8
    fabs d0, d0
    constant(d1,Ltol)
    fmul d1, d1, d10
    fcmp d0, d1
    b.hs Lold
    // Interpolate amplitude and instantaneous frequency on close pitches.
    mov w26, #0
1:  ucvtf d0, w26
    mov w0, #160
    ucvtf d1, w0
    fdiv d1, d0, d1
    fsub d2, d14, d13
    fmadd d15, d2, d1, d13
    fmov d2, #0.5
    fmul d1, d1, d2
    fsub d2, d10, d8
    fmadd d1, d1, d2, d8
    fmadd d0, d0, d1, d9
    bl Lcosine
    cmp w26, #160
    b.lo 1b
    b Lnext
Lold:
    mov w26, #0
2:  ucvtf d0, w26
    fmadd d0, d0, d8, d9
    add w0, w26, #105
    ldr d15, [x21, x0, lsl #3]
    fmul d15, d15, d13
    bl Lcosine
    cmp w26, #106
    b.lo 2b
Lnew:
    cbz w28, Lnext
    mov w26, #56
3:  sub w0, w26, #160
    scvtf d0, w0
    fmadd d0, d0, d10, d11
    sub w0, w26, #55
    ldr d15, [x21, x0, lsl #3]
    fmul d15, d15, d14
    bl Lcosine
    cmp w26, #160
    b.lo 3b
Lnext:
    add w25, w25, #1
    cmp w25, w24
    b.ls Lharm
    mov w0, #0
    mov w1, #32767
    scvtf d1, w1
    fneg d2, d1
4:  ldr d0, [x22, x0, lsl #3]
    fmin d0, d0, d1
    fmax d0, d0, d2
    fcvtns w2, d0
    strh w2, [x23, x0, lsl #1]
    add w0, w0, #1
    cmp w0, #160
    b.lo 4b
    mov x0, x23
    bl Lwrite
    add sp, sp, #4096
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

Lcosine:
    stp x29, x30, [sp, #-16]!
    mov x29, sp
    fmul d0, d0, d12
    bl _cos
    fmov d1, #4.0
    fmul d0, d0, d1
    ldr d1, [x22, x26, lsl #3]
    fmadd d0, d0, d15, d1
    str d0, [x22, x26, lsl #3]
    add w26, w26, #1
    ldp x29, x30, [sp], #16
    ret

.zerofill __DATA,__bss,Lzero,320,4
.globl _silence
_silence:
    addr(x0,Lzero)
Lwrite:
    stp x29, x30, [sp, #-32]!
    mov x29, sp
    stp x19, x20, [sp, #16]
    mov x19, x0
    mov x20, #320
1:  mov x1, x19
    mov x2, x20
    mov w0, #1
    bl _write
    cmp x0, #0
    b.le 2f
    add x19, x19, x0
    subs x20, x20, x0
    b.ne 1b
    ldp x19, x20, [sp, #16]
    ldp x29, x30, [sp], #32
    ret
2:  mov w0, #1
    bl _exit
