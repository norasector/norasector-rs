// SPDX-License-Identifier: GPL-3.0-or-later
// Standalone, unpaced monitor. No driver, networking or Rust runtime.
#include "layout.h"
.zerofill __DATA,__bss,_radio,RADIO_SIZE,6
.zerofill __DATA,__bss,Linput,BLOCK,6
.zerofill __DATA,__bss,Ldibits,8192,6
.zerofill __DATA,__bss,Lcontrol,MODEM_SIZE,6
.zerofill __DATA,__bss,_voice,MODEM_SIZE,6
.globl _radio, _voice
.cstring
Lusage: .asciz "usage: turbine-m1 RATE CENTER_HZ CONTROL_HZ [GROUP] < iq.cs8 > mono.s16le\n"
Lstats: .asciz "pairs=%llu blocks=%u grants=%u bursts=%u pcm_samples=%u\n"
Lerror: .asciz "input error or incomplete I/Q pair\n"
.text
.p2align 4
// Parse non-negative decimal arguments with an inclusive limit in x1.
Lnumber:
    mov x2, #0
    ldrb w3, [x0], #1
1:  sub w3, w3, #48
    cmp w3, #9
    b.hi 2f
    mov x4, #10
    madd x2, x2, x4, x3
    cmp x2, x1
    b.hi 2f
    ldrb w3, [x0], #1
    cbnz w3, 1b
    mov x0, x2
    ret
2:  mov x0, #0
    ret

.globl _main
_main:
    stp x29, x30, [sp, #-64]!
    mov x29, sp
    stp x19, x20, [sp, #16]
    stp x21, x22, [sp, #32]
    stp x23, x24, [sp, #48]
    sub sp, sp, #48
    mov x19, x1
    addr(x20,_radio)
    cmp w0, #4
    b.eq 1f
    cmp w0, #5
    b.ne Lbad
    ldr x0, [x19, #32]
    mov w1, #65535
    bl Lnumber
    cbz w0, Lbad
    str w0, [x20, #GROUP]
1:  ldr x0, [x19, #8]
    mov w1, #0x2d00  // 20,000,000
    movk w1, #0x131, lsl #16
    bl Lnumber
    mov w1, #0xd40   // 200,000
    movk w1, #3, lsl #16
    cmp w0, w1
    b.lo Lbad
    str w0, [x20, #RATE]
    ldr x0, [x19, #16]
    mov w1, #-1
    bl Lnumber
    cbz w0, Lbad
    str w0, [x20, #CENTER]
    ldr x0, [x19, #24]
    mov w1, #-1
    bl Lnumber
    cbz w0, Lbad
    ldr w1, [x20, #CENTER]
    subs x21, x0, x1
    cneg x2, x21, mi
    ldr w1, [x20, #RATE]
    mov w3, #25000
    add x2, x2, x3
    cmp x2, x1, lsr #1
    b.hi Lbad
    bl _turbine_osc
    bl _turbine_bch_init
    addr(x0,Lcontrol)
    ldr w1, [x20, #RATE]
    mov w2, w21
    mov w3, #0
    bl _turbine_init
    addr(x21,Linput)
    addr(x22,Ldibits)
    adrp x24, ___stdinp@GOTPAGE
    ldr x24, [x24, ___stdinp@GOTPAGEOFF]
    ldr x24, [x24]
Lread:
    mov x0, x21
    mov x1, #1
    mov x2, #BLOCK
    mov x3, x24
    bl _fread
    cbz x0, Leof
    tbnz x0, #0, Lshort
    lsr x23, x0, #1
    ldp x0, x1, [x20, #TIME]
    add x0, x0, x23
    str x0, [x20, #TIME]
    // Grants decoded in this transfer take effect on the next one.
    cmp x0, x1
    b.hs 1f
    addr(x0,_voice)
    mov x1, x21
    mov x2, x23
    mov x3, x22
    bl _turbine_demod
    mov x1, x0
    mov x0, x22
    ldr w2, [x20, #IS_TDMA]
    cbz w2, 2f
    bl _bursts
    b 1f
2:  bl _fdma
1:  addr(x0,Lcontrol)
    mov x1, x21
    mov x2, x23
    mov x3, x22
    bl _turbine_demod
    mov x1, x0
    mov x0, x22
    bl _control
    b Lread
Leof:
    mov x0, x24
    bl _ferror
    cbnz w0, Lshort
    ldr x2, [x20, #TIME]
    ldp w3, w4, [x20, #BLOCKS]
    ldp w5, w6, [x20, #SPEECH]
    mov w7, #160
    mul w6, w6, w7
    stp x2, x3, [sp]
    stp x4, x5, [sp, #16]
    str x6, [sp, #32]
    mov w0, #2
    addr(x1,Lstats)
    bl _dprintf
    mov w0, #0
    b Lexit
Lshort:
    addr(x1,Lerror)
    b 1f
Lbad:
    addr(x1,Lusage)
1:  mov w0, #2
    bl _dprintf
    mov w0, #1
Lexit:
    add sp, sp, #48
    ldp x19, x20, [sp, #16]
    ldp x21, x22, [sp, #32]
    ldp x23, x24, [sp, #48]
    ldp x29, x30, [sp], #64
    ret
