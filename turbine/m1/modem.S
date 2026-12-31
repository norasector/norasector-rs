// SPDX-License-Identifier: GPL-3.0-or-later
// P25 CQPSK modem. See src/p25/modem.rs for the scalar reference.
// Build the oscillator once before starting any receiver workers.
#include "layout.h"

.zerofill __DATA,__bss,Losc,262144,6
.const
.p2align 3
Ltau:       .double 6.283185307179586
Lturn:      .double 4294967296.0
Lscale:     .double 0.0003834951969714103
Langle:     .double 0.07853981633974483
Lblackman:  .double 0.42, 0.08
Lcutoff:    .double 30159.289474462013
Lepsilon:   .double 1.0e-12
Lsmooth:    .double 0.04
Lfdma:      .double 0.08, 0.00008
Ltdma:      .double 0.025, 0.0000625
Llimit:     .double 0.002
Lcarrier:   .double 0.035
.text
.p2align 4
.globl _turbine_osc
_turbine_osc:
    stp x29, x30, [sp, #-32]!
    mov x29, sp
    stp x19, x20, [sp, #16]
    addr(x19,Losc)
    mov w20, #0
1:  ucvtf d0, w20
    constant(d1,Lscale)
    fmul d0, d0, d1
    bl ___sincos_stret
    // Preserve f32 table rounding, then widen once for complex products.
    fcvt s0, d0
    fcvt s1, d1
    fcvt d0, s0
    fcvt d1, s1
    stp d1, d0, [x19], #16
    add w20, w20, #1
    cmp w20, #4, lsl #12
    b.lo 1b
    ldp x19, x20, [sp, #16]
    ldp x29, x30, [sp], #32
    ret

// Keep the Rust allocation and the assembly layout in sync.
.globl _turbine_state_words
_turbine_state_words:
    mov x0, #(MODEM_SIZE / 8)
    ret

// init(state, rate, signed offset in Hz, tdma). Valid range 200 kS/s–20 MS/s.
.globl _turbine_init
_turbine_init:
    stp x29, x30, [sp, #-80]!
    mov x29, sp
    stp x19, x20, [sp, #16]
    stp d8, d9, [sp, #32]
    stp d10, d11, [sp, #48]
    mov x19, x0
    mov w20, w3
    ucvtf d8, w1
    scvtf d9, w2
    mov w1, #(MODEM_SIZE / 16)
    lsl w1, w1, #4
    bl _bzero
    str w20, [x19, #TDMA]
    constant(d0,Lturn)
    fmul d0, d9, d0
    fdiv d0, d0, d8
    fcvtas w1, d0
    str w1, [x19, #STEP]
    fcvtzu w2, d8
    mov w3, #0xd40  // 200,000
    movk w3, #3, lsl #16
    udiv w2, w2, w3
    str w2, [x19, #DECIM]

    // Keep up to 32 whole windows of rotations, with signed phase slip.
    cmp w2, #4
    b.lo 3f
    mov w3, #0
    mov w4, #32
1:  add w3, w3, w2
    cmp w3, #2048
    b.hi 3f
    mul w5, w3, w1
    cmp w5, #0
    cneg w6, w5, mi
    cmp w6, w3, lsr #1
    b.ls 2f
    subs w4, w4, #1
    b.ne 1b
    b 3f
2:  str w3, [x19, #CYCLE]
    str w5, [x19, #SLIP]
3:  add w2, w2, w2, lsl #2
    ucvtf d1, w2
    fdiv d8, d8, d1
    mov w1, #4800
    mov w2, #6000
    cmp w20, #0
    csel w1, w1, w2, eq
    ucvtf d1, w1
    fdiv d1, d8, d1
    str d1, [x19, #SPS]
    constant(d0,Lcutoff)
    fdiv d8, d0, d8
    // Symmetric 81-tap Blackman-windowed sinc. Store just the left half.
    mov w20, #0
4:  sub w1, w20, #40
    scvtf d9, w1
    constant(d0,Langle)
    fmul d10, d0, d9
    fmov d0, d10
    bl _cos
    fmov d1, #0.5
    fmul d11, d0, d1
    fadd d0, d10, d10
    bl _cos
    addr(x1,Lblackman)
    ldp d1, d2, [x1]
    fadd d11, d11, d1
    fmul d0, d0, d2
    fadd d11, d11, d0
    fmul d10, d8, d9
    fmov d0, d10
    bl _sin
    fdiv d0, d0, d10
    fmul d0, d11, d0
    fcvt s0, d0
    add x1, x19, #FIR
    str s0, [x1, x20, lsl #2]
    add w20, w20, #1
    cmp w20, #40
    b.lo 4b
    ldp d10, d11, [sp, #48]
    ldp d8, d9, [sp, #32]
    ldp x19, x20, [sp, #16]
    ldp x29, x30, [sp], #80
    ret

// size_t demod(state, input, pair_count, output). One byte per dibit.
// x19 state, x20 input, x21 end, x22 output, x23 start, x24 oscillator.
// w25 step, w26 phase, w27 decimation, w28 count. d8/d9 sum/ramp.
.macro save_modem
    stp x29, x30, [sp, #-112]!
    mov x29, sp
    stp x19, x20, [sp, #16]
    stp x21, x22, [sp, #32]
    stp x23, x24, [sp, #48]
    stp x25, x26, [sp, #64]
    stp x27, x28, [sp, #80]
    stp d8, d9, [sp, #96]
    mov x19, x0
    mov x20, x1
    mov x22, x3
    mov x23, x3
.endm

#ifdef CHANNELIZER
// Four mirrored complex pairs per step. Each accumulator holds two
// independent taps. Reduce after the loop, only on the bank path.
.macro filter4 a, b
    ldp q1, q2, [x1], #32
    ldp q4, q5, [x2], #-32
    ldr q3, [x3], #16
    ext v4.16b, v4.16b, v4.16b, #8
    ext v5.16b, v5.16b, v5.16b, #8
    zip1 v6.4s, v3.4s, v3.4s
    zip2 v7.4s, v3.4s, v3.4s
    fadd v1.4s, v1.4s, v5.4s
    fadd v2.4s, v2.4s, v4.4s
    fmla \a, v1.4s, v6.4s
    fmla \b, v2.4s, v7.4s
.endm

.const
.p2align 4
Lboxes: .float 1,1,3,3, 6,6,10,10, 15,15,18,18
.text
// Baseband input has eight history samples followed by five new samples
// per 40 kHz output. w27=0 distinguishes this path across calls to atan2.
.globl _turbine_baseband
.p2align 5
_turbine_baseband:
    save_modem
    add x2, x2, x2, lsl #2
    add x21, x1, x2, lsl #3
    addr(x24,Lboxes)
    mov w27, #0
    cbz x2, Lreturn
Lbaseband:
    // Convolve with (1+z+z^2+z^3+z^4)^3 at every fifth sample.
    // No running sums, so a rounding error cannot persist indefinitely.
    ldp q0, q1, [x20]
    ldr q2, [x20, #32]
    ldr d6, [x20, #48]
    add x0, x20, #56
    ldp q3, q4, [x0]
    ldr q5, [x0, #32]
    add x20, x20, #40
    ldp q16, q17, [x24]
    ldr q18, [x24, #32]
    ext v3.16b, v3.16b, v3.16b, #8
    ext v4.16b, v4.16b, v4.16b, #8
    ext v5.16b, v5.16b, v5.16b, #8
    fmov s7, #19.0
    fadd v0.4s, v0.4s, v5.4s
    fadd v1.4s, v1.4s, v4.4s
    fadd v2.4s, v2.4s, v3.4s
    fmul v0.4s, v0.4s, v16.4s
    fmla v0.4s, v1.4s, v17.4s
    fmla v0.4s, v2.4s, v18.4s
    mov d1, v0.d[1]
    fadd v0.2s, v0.2s, v1.2s
    fmla v0.2s, v6.2s, v7.s[0]
    mov v6.8b, v0.8b
    b Lfilter
#endif

.globl _turbine_demod
.p2align 5
_turbine_demod:
    save_modem
    add x21, x1, x2, lsl #1
    addr(x24,Losc)
    ldp w25, w26, [x19, #STEP]
    ldp w27, w28, [x19, #DECIM]
    ldp d8, d9, [x19, #SUM]
    cbz x2, Ldone
.p2align 4
Lwindow:
    mov w17, #0
    sub x0, x21, x20
    sub w1, w27, w28
    cmp x1, x0, lsr #1
    lsr x0, x0, #1
    csel x0, x0, x1, hi
    add w28, w28, w0
    ldr w1, [x19, #CYCLE]
    ldr w2, [x19, #SLIP]
    cbz w1, Ldirect
    ldr w3, [x19, #REPEATS]
    ldr w4, [x19, #CURSOR]
    add x5, x19, #ROT
    cbnz w3, Lcached
    // Rebuild just before the first change to any of the 14 high bits.
    mov w6, w26
    mov w7, #0x3ffff
    mov w10, w1
    mov x11, x5
    cmp w2, #0
    csetm w12, ge
1:  lsr w13, w6, #18
    eor w14, w6, w12
    ldr q0, [x24, x13, lsl #4]
    and w14, w14, #0x3ffff
    cmp w14, w7
    mov d1, v0.d[1]
    fneg d1, d1
    mov v1.d[1], v0.d[0]
    csel w7, w14, w7, lo
    stp q0, q1, [x11], #32
    add w6, w6, w25
    subs w10, w10, #1
    b.ne 1b
    cmp w2, #0
    cneg w6, w2, mi
    udiv w3, w7, w6
    add w3, w3, #1
    csinv w3, w3, wzr, ne
Lcached:
    add x5, x5, x4, lsl #5
    add w4, w4, w0
    // Pair complete, four-sample-aligned windows only. Stay inside
    // this oscillator cycle, input slice and five-window filter group.
    // w17 flags a pending second value that Lbox must consume in order.
    cmp w0, w27
    b.ne Lsingle
    tst w27, #3
    b.ne Lsingle
    add w6, w4, w27
    cmp w6, w1
    b.hi Lsingle
    sub x7, x21, x20
    cmp x7, x27, lsl #2
    b.lo Lsingle
    ldr w7, [x19, #STAGE]
    cmp w7, #4
    b.eq Lsingle
    mov w17, #1
    mov w4, w6
    madd w26, w27, w25, w26
Lsingle:
    cmp w4, w1
    csel w4, wzr, w4, eq
    sub w6, w3, #1
    csel w3, w6, w3, eq
    str w3, [x19, #REPEATS]
    str w4, [x19, #CURSOR]
    madd w26, w0, w25, w26
    cbnz w17, Lpair
    cmp w0, #4
    b.lo Ltail
    // Four independent complex products. Add in order to preserve both
    // f32 recurrences exactly, including across a partial USB transfer.
.p2align 5
Lfour:
    ldr d0, [x20], #8
    ldp q16, q17, [x5]
    ldp q18, q19, [x5, #32]
    sshll v0.8h, v0.8b, #0
    ldp q20, q21, [x5, #64]
    ldp q22, q23, [x5, #96]
    sshll v1.4s, v0.4h, #0
    sshll2 v2.4s, v0.8h, #0
    scvtf v1.4s, v1.4s
    scvtf v2.4s, v2.4s
    fcvtl v3.2d, v1.2s
    fcvtl2 v4.2d, v1.4s
    fcvtl v5.2d, v2.2s
    fcvtl2 v6.2d, v2.4s
    fmul v16.2d, v16.2d, v3.d[1]
    fmul v18.2d, v18.2d, v4.d[1]
    fmul v20.2d, v20.2d, v5.d[1]
    fmul v22.2d, v22.2d, v6.d[1]
    fmla v16.2d, v17.2d, v3.d[0]
    fmla v18.2d, v19.2d, v4.d[0]
    fmla v20.2d, v21.2d, v5.d[0]
    fmla v22.2d, v23.2d, v6.d[0]
    fcvtn v16.2s, v16.2d
    fcvtn v18.2s, v18.2d
    fcvtn v20.2s, v20.2d
    fcvtn v22.2s, v22.2d
    fadd v8.2s, v8.2s, v16.2s
    fadd v9.2s, v9.2s, v8.2s
    fadd v8.2s, v8.2s, v18.2s
    fadd v9.2s, v9.2s, v8.2s
    fadd v8.2s, v8.2s, v20.2s
    fadd v9.2s, v9.2s, v8.2s
    fadd v8.2s, v8.2s, v22.2s
    fadd v9.2s, v9.2s, v8.2s
    add x5, x5, #128
    sub w0, w0, #4
    cmp w0, #4
    b.hs Lfour
    cbz w0, Lintegrated
Ltail:
    ldp q0, q1, [x5], #32
    b Lone
Ldirect:
    lsr w1, w26, #18
    ldr q0, [x24, x1, lsl #4]
    add w26, w26, w25
    mov d1, v0.d[1]
    fneg d1, d1
    mov v1.d[1], v0.d[0]
Lone:
    ldrsb w1, [x20]
    ldrsb w2, [x20, #1]
    add x20, x20, #2
    scvtf d2, w1
    scvtf d3, w2
    fmul v0.2d, v0.2d, v3.d[0]
    fmla v0.2d, v1.2d, v2.d[0]
    fcvtn v0.2s, v0.2d
    fadd v8.2s, v8.2s, v0.2s
    fadd v9.2s, v9.2s, v8.2s
    subs w0, w0, #1
    b.eq Lintegrated
    ldr w1, [x19, #CYCLE]
    cbnz w1, Ltail
    b Ldirect
Lintegrated:
    cmp w28, w27
    b.lo Ldone
    mov w28, #0
    ucvtf s2, w27
    ldr d0, [x19, #CARRY]
    fmul v1.2s, v8.2s, v2.s[0]
    fadd v0.2s, v0.2s, v9.2s
    fsub v1.2s, v1.2s, v9.2s
    str d1, [x19, #CARRY]
    movi v8.2s, #0
    movi v9.2s, #0
Lbox:
    ldr w1, [x19, #STAGE]
    add x2, x19, x1, lsl #3
    ldr d1, [x2, #BOX]
    ldr d2, [x2, #BOX+40]
    ldr d3, [x2, #BOX+80]
    ldp d4, d5, [x19, #SUMS]
    ldr d6, [x19, #SUMS+16]
    str d0, [x2, #BOX]
    fsub v0.2s, v0.2s, v1.2s
    fadd v4.2s, v4.2s, v0.2s
    str d4, [x2, #BOX+40]
    fsub v0.2s, v4.2s, v2.2s
    fadd v5.2s, v5.2s, v0.2s
    str d5, [x2, #BOX+80]
    fsub v0.2s, v5.2s, v3.2s
    fadd v6.2s, v6.2s, v0.2s
    stp d4, d5, [x19, #SUMS]
    str d6, [x19, #SUMS+16]
    add w1, w1, #1
    cmp w1, #5
    csel w1, w1, wzr, lo
    str w1, [x19, #STAGE]
    b.hs Lfilter
    cbz w17, Lnext
    mov w17, #0
    mov v0.8b, v24.8b
    b Lbox
Lfilter:
    ldr w0, [x19, #HEAD]
    add x1, x19, #HIST
    add x2, x1, x0, lsl #3
    str d6, [x2]
    str d6, [x2, #648]
    add w0, w0, #1
    cmp w0, #81
    csel w0, w0, wzr, lo
    str w0, [x19, #HEAD]
    add x1, x1, x0, lsl #3
    add x2, x1, #632
    add x3, x19, #FIR
#ifdef CHANNELIZER
    cbnz w27, Lordered
    sub x2, x2, #16
    mov w4, #5
    movi v0.4s, #0
    movi v16.4s, #0
    movi v17.4s, #0
    movi v18.4s, #0
1:  filter4 v0.4s, v16.4s
    filter4 v17.4s, v18.4s
    subs w4, w4, #1
    b.ne 1b
    fadd v0.4s, v0.4s, v16.4s
    fadd v17.4s, v17.4s, v18.4s
    fadd v0.4s, v0.4s, v17.4s
    mov d1, v0.d[1]
    fadd v0.2s, v0.2s, v1.2s
    b Lcenter
Lordered:
#endif
    mov w4, #20
    movi v0.2s, #0
1:  ldr q1, [x1], #16
    ldr q2, [x2], #-16
    ld1r {v3.2d}, [x3], #8
    ext v2.16b, v2.16b, v2.16b, #8
    zip1 v3.4s, v3.4s, v3.4s
    fadd v1.4s, v1.4s, v2.4s
    fmul v1.4s, v1.4s, v3.4s
    fadd v0.2s, v0.2s, v1.2s
    mov d1, v1.d[1]
    fadd v0.2s, v0.2s, v1.2s
    subs w4, w4, #1
    b.ne 1b
Lcenter:
    ldr d1, [x1]
    fadd v0.2s, v0.2s, v1.2s
    rev64 v0.2s, v0.2s

    // Gardner timing loop, two interpolated samples per symbol.
    ldr d1, [x19, #CLOCK]
    fmov d2, #1.0
    ldr d3, [x19, #LAST]
    str d0, [x19, #LAST]
    fsub d1, d1, d2
    str d1, [x19, #CLOCK]
    fcmp d1, #0.0
    b.gt Lnext
    fneg d2, d1
    fcvt s2, d2
    fsub v3.2s, v3.2s, v0.2s
    fmul v3.2s, v3.2s, v2.s[0]
    fadd v0.2s, v0.2s, v3.2s
    ldr d2, [x19, #SPS]
    ldr d3, [x19, #DRIFT]
    fadd d4, d2, d3
    fmov d5, #0.5
    fmul d4, d4, d5
    fadd d1, d1, d4
    ldr w0, [x19, #HALF]
    eor w1, w0, #1
    str w1, [x19, #HALF]
    cbz w0, Lsymbol
    str d1, [x19, #CLOCK]
    str d0, [x19, #MID]
    b Lnext

Lsymbol:
    ldp d4, d5, [x19, #PREV]
    str d0, [x19, #PREV]
    fsub v6.2s, v4.2s, v0.2s
    fmul v7.2s, v6.2s, v5.2s
    mov s7, v7.s[1]
    fmadd s7, s6, s5, s7
    fcvt d7, s7
    fmul v16.2s, v0.2s, v0.2s
    fmul v17.2s, v4.2s, v4.2s
    mov s16, v16.s[1]
    mov s17, v17.s[1]
    fmadd s16, s0, s0, s16
    fmadd s17, s4, s4, s17
    fcvt d16, s16
    fcvt d17, s17
    fadd d16, d16, d17
    ldr w0, [x19, #TDMA]
    addr(x1,Lfdma)
    cbz w0, 2f
    addr(x1,Ltdma)
    constant(d6,Lsmooth)
    ldr d5, [x19, #POWER]
    fsub d16, d16, d5
    fmadd d16, d6, d16, d5
    str d16, [x19, #POWER]
2:  constant(d6,Lepsilon)
    fadd d16, d16, d6
    fdiv d7, d7, d16
    fmov d5, #1.0
    fneg d6, d5
    fmin d7, d7, d5
    fmax d7, d7, d6
    ldp d5, d6, [x1]
    fmadd d1, d5, d7, d1
    fmadd d3, d6, d7, d3
    constant(d6,Llimit)
    fmul d2, d2, d6
    fmin d3, d3, d2
    fneg d2, d2
    fmax d3, d3, d2
    stp d1, d3, [x19, #CLOCK]

    // Differential phase x * conj(prev), with a single f32 rounding.
    fcvtl v0.2d, v0.2s
    fcvtl v4.2d, v4.2s
    fmul v5.2d, v0.2d, v4.d[0]
    ext v6.16b, v0.16b, v0.16b, #8
    fneg v7.2d, v6.2d
    mov v6.d[1], v7.d[1]
    fmla v5.2d, v6.2d, v4.d[1]
    fcvtn v5.2s, v5.2d
    fcvt d1, s5
    mov s0, v5.s[1]
    fcvt d0, s0
    bl _atan2
    ldr d1, [x19, #OFFSET]
    constant(d2,Ltau)
    fmov d3, #0.25
    fmul d2, d2, d3
    fsub d0, d0, d1
    fdiv d3, d0, d2
    frintm d3, d3
    fcvtzs w0, d3
    fmov d4, #0.5
    fadd d3, d3, d4
    fmul d3, d3, d2
    fsub d0, d0, d3
    constant(d4,Lcarrier)
    fmul d0, d0, d4
    fadd d1, d1, d0
    str d1, [x19, #OFFSET]
    and w0, w0, #3
    eor w0, w0, w0, lsr #1
    strb w0, [x22], #1
Lnext:
    cmp x20, x21
#ifdef CHANNELIZER
    cbnz w27, 1f
    b.lo Lbaseband
    b Lreturn
1:
#endif
    b.lo Lwindow
Ldone:
    str w26, [x19, #PHASE]
    str w28, [x19, #COUNT]
    stp d8, d9, [x19, #SUM]
Lreturn:
    sub x0, x22, x23
    ldp d8, d9, [sp, #96]
    ldp x27, x28, [sp, #80]
    ldp x25, x26, [sp, #64]
    ldp x23, x24, [sp, #48]
    ldp x21, x22, [sp, #32]
    ldp x19, x20, [sp, #16]
    ldp x29, x30, [sp], #112
    ret

// The two sums reset at every decimation boundary. Pack the same
// instant of two independent windows into [Q0,I0,Q1,I1]. Neither
// running sum is reassociated. Only the final carry crosses windows.
.macro pair_step off, widen, a, b
    ldp q16, q17, [x5, #\off]
    ldp q24, q25, [x7, #\off]
    \widen v6.2d, \a
    \widen v7.2d, \b
    fmul v16.2d, v16.2d, v6.d[1]
    fmul v24.2d, v24.2d, v7.d[1]
    fmla v16.2d, v17.2d, v6.d[0]
    fmla v24.2d, v25.2d, v7.d[0]
    fcvtn v16.2s, v16.2d
    fcvtn2 v16.4s, v24.2d
    fadd v8.4s, v8.4s, v16.4s
    fadd v9.4s, v9.4s, v8.4s
.endm

Lpair:
    add x6, x20, x27, lsl #1
    add x7, x5, x27, lsl #5
.p2align 5
1:  ldr d0, [x20], #8
    ldr d1, [x6], #8
    sshll v0.8h, v0.8b, #0
    sshll v1.8h, v1.8b, #0
    sshll v2.4s, v0.4h, #0
    sshll2 v3.4s, v0.8h, #0
    sshll v4.4s, v1.4h, #0
    sshll2 v5.4s, v1.8h, #0
    scvtf v2.4s, v2.4s
    scvtf v3.4s, v3.4s
    scvtf v4.4s, v4.4s
    scvtf v5.4s, v5.4s
    pair_step 0,  fcvtl,  v2.2s, v4.2s
    pair_step 32, fcvtl2, v2.4s, v4.4s
    pair_step 64, fcvtl,  v3.2s, v5.2s
    pair_step 96, fcvtl2, v3.4s, v5.4s
    add x5, x5, #128
    add x7, x7, #128
    subs w0, w0, #4
    b.ne 1b
    mov x20, x6
    mov w28, #0
    ucvtf s2, w27
    ldr d0, [x19, #CARRY]
    fmul v1.4s, v8.4s, v2.s[0]
    fadd v0.2s, v0.2s, v9.2s
    fsub v1.4s, v1.4s, v9.4s
    mov d24, v9.d[1]
    fadd v24.2s, v24.2s, v1.2s
    mov d1, v1.d[1]
    str d1, [x19, #CARRY]
    movi v8.2s, #0
    movi v9.2s, #0
    b Lbox
