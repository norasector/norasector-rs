// SPDX-License-Identifier: GPL-3.0-or-later
// Darwin arm64, Apple Silicon. Process all selected carriers while a
// complete 120-pair window is resident in v16-v30. No padded IQ reads.
.arch armv8.4-a
.text
.macro dot8 input, off
    ldp q4, q5, [x7, #\off]
    ldp q6, q7, [x7, #(\off+32)]
    sdot v0.4s, \input, v4.16b
    sdot v1.4s, \input, v5.16b
    sdot v2.4s, \input, v6.16b
    sdot v3.4s, \input, v7.16b
.endm

// bank(iq, descriptors, carrier_count, window_count, first_phase)
// Both counts are nonzero. Advance the output pointers in place so the
// prefix spanning USB transfers can be processed separately from the body.
.globl _turbine_bank
.p2align 5
_turbine_bank:
    add x5, x1, x2, lsl #4
    lsl x4, x4, #4
.p2align 5
Ltime:
    ldp q16, q17, [x0]
    ldp q18, q19, [x0, #32]
    ldp q20, q21, [x0, #64]
    ldp q22, q23, [x0, #96]
    ldp q24, q25, [x0, #128]
    ldp q26, q27, [x0, #160]
    ldp q28, q29, [x0, #192]
    ldr q30, [x0, #224]
    add x0, x0, #120
    mov x6, x1
Lcarrier:
    ldp x7, x8, [x6]
    movi v0.4s, #0
    movi v1.4s, #0
    movi v2.4s, #0
    movi v3.4s, #0
    dot8 v16.16b, 0
    dot8 v17.16b, 64
    dot8 v18.16b, 128
    dot8 v19.16b, 192
    dot8 v20.16b, 256
    dot8 v21.16b, 320
    dot8 v22.16b, 384
    add x7, x7, #448
    dot8 v23.16b, 0
    dot8 v24.16b, 64
    dot8 v25.16b, 128
    dot8 v26.16b, 192
    dot8 v27.16b, 256
    dot8 v28.16b, 320
    dot8 v29.16b, 384
    dot8 v30.16b, 448
    add x7, x7, #512
    ldr q4, [x7, x4]
    addp v0.4s, v0.4s, v1.4s
    addp v2.4s, v2.4s, v3.4s
    addp v0.4s, v0.4s, v2.4s
    // [real_hi, imag_hi, real_lo, imag_lo]. Recombine the two
    // signed digits in base 255 before rounding once to float.
    mov d1, v0.d[1]
    shl v2.2s, v0.2s, #8
    sub v1.2s, v1.2s, v0.2s
    add v0.2s, v1.2s, v2.2s
    scvtf v0.2s, v0.2s
    mov d5, v4.d[1]
    fmul v1.2s, v4.2s, v0.s[0]
    fmla v1.2s, v5.2s, v0.s[1]
    str d1, [x8], #8
    str x8, [x6, #8]
    add x6, x6, #16
    cmp x6, x5
    b.lo Lcarrier
    add x4, x4, #16
    and x4, x4, #511
    subs x3, x3, #1
    b.ne Ltime
    ret
