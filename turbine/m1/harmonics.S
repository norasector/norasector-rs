// SPDX-License-Identifier: GPL-3.0-or-later
// AArch64, Darwin. Evaluate sum_k a[k]*cos(k*phase) using Clenshaw's
// recurrence. Each vector holds two time samples. Keep eight independent
// chains in flight, consuming two adjacent coefficients per iteration.
// x0: 2*cos(phase), x1: a[1..n], x2: positive even n,
// x3: output, x4: positive count of 16-sample blocks.
.text
.globl _turbine_harmonics
.p2align 5
_turbine_harmonics:
    stp d8, d9, [sp, #-16]!
    add x1, x1, x2, lsl #3
    sub x1, x1, #16
1:  ldp q0, q1, [x0], #32
    ldp q2, q3, [x0], #32
    ldp q4, q5, [x0], #32
    ldp q6, q7, [x0], #32
    mov x5, x1
    mov x6, x2
    .irp r, v16.2d,v17.2d,v18.2d,v19.2d,v20.2d,v21.2d,v22.2d,v23.2d,v24.2d,v25.2d,v26.2d,v27.2d,v28.2d,v29.2d,v30.2d,v31.2d
    movi \r, #0
    .endr
.p2align 5
2:  ldp d8, d9, [x5], #-16
    dup v9.2d, v9.d[0]
    dup v8.2d, v8.d[0]
    // b[k] = a[k] - b[k+2] + 2*cos(phase)*b[k+1].
    .irp r, v24.2d,v25.2d,v26.2d,v27.2d,v28.2d,v29.2d,v30.2d,v31.2d
    fsub \r, v9.2d, \r
    .endr
    fmla v24.2d, v0.2d, v16.2d
    fmla v25.2d, v1.2d, v17.2d
    fmla v26.2d, v2.2d, v18.2d
    fmla v27.2d, v3.2d, v19.2d
    fmla v28.2d, v4.2d, v20.2d
    fmla v29.2d, v5.2d, v21.2d
    fmla v30.2d, v6.2d, v22.2d
    fmla v31.2d, v7.2d, v23.2d
    .irp r, v16.2d,v17.2d,v18.2d,v19.2d,v20.2d,v21.2d,v22.2d,v23.2d
    fsub \r, v8.2d, \r
    .endr
    fmla v16.2d, v0.2d, v24.2d
    fmla v17.2d, v1.2d, v25.2d
    fmla v18.2d, v2.2d, v26.2d
    fmla v19.2d, v3.2d, v27.2d
    fmla v20.2d, v4.2d, v28.2d
    fmla v21.2d, v5.2d, v29.2d
    fmla v22.2d, v6.2d, v30.2d
    fmla v23.2d, v7.2d, v31.2d
    subs x6, x6, #2
    b.ne 2b
    // Finish with cos(phase)*b[1] - b[2]. There is no DC term.
    fmov v8.2d, #0.5
    .irp r, v0.2d,v1.2d,v2.2d,v3.2d,v4.2d,v5.2d,v6.2d,v7.2d
    fmul \r, \r, v8.2d
    .endr
    .macro finish_series z, b, c
    fmul \z, \z, \b
    fsub \z, \z, \c
    .endm
    finish_series v0.2d,v16.2d,v24.2d
    finish_series v1.2d,v17.2d,v25.2d
    finish_series v2.2d,v18.2d,v26.2d
    finish_series v3.2d,v19.2d,v27.2d
    finish_series v4.2d,v20.2d,v28.2d
    finish_series v5.2d,v21.2d,v29.2d
    finish_series v6.2d,v22.2d,v30.2d
    finish_series v7.2d,v23.2d,v31.2d
    stp q0, q1, [x3], #32
    stp q2, q3, [x3], #32
    stp q4, q5, [x3], #32
    stp q6, q7, [x3], #32
    subs x4, x4, #1
    b.ne 1b
    ldp d8, d9, [sp], #16
    ret
