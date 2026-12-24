; What the SH-2 finds at addresses the manual leaves empty, how often FEN is up, and how the watchdog's flag is cleared.
        .org $06000000
        .repeat 256
        .long   trap
        .endrep
trap:   bra     trap
        nop
master: mov.l   stack,r15
        mov.l   ccr,r1
        mov     #$10,r0
        mov.b   r0,@r1
wait:   mov.l   comm,r1
        mov.l   @r1,r0
        tst     r0,r0
        bf      wait
        mov     #0,r14
        mov.l   system,r1               ; the SH-2s get the 32X's VDP
        mov     #-128,r0
        mov.b   r0,@r1
        mov.l   list,r8
next:   mov.l   @r8+,r9
        tst     r9,r9
        bt      fen
        mov.l   through,r0
        or      r9,r0
        mov     r0,r10
        bsr     send
        mov.l   @r10,r4
        mov.l   value,r0
        mov.l   r0,@r10
        nop
        bsr     send
        mov.l   @r10,r4
        mov.l   low,r1                  ; the same place 256 KB, 128 KB, ... lower: the first copy, if it is one
        mov     r10,r0
        and     r1,r0
        bsr     send
        mov.l   @r0,r4
        bsr     send
        mov.l   @r9,r4
        bra     next
        nop
fen:    mov.l   vdp,r9
        mov     #0,r10                  ; how many with FEN
        mov     #0,r12                  ; how many changes
        mov     #0,r13
        mov.l   many,r11
f1:     mov.w   @($A,r9),r0
        shll16  r0
        cmp/pz  r0                      ; bit 15: vertical blank
        bf      f1
        shlr16  r0
        and     #2,r0
        cmp/eq  r0,r13
        bt      f2
        mov     r0,r13
        add     #1,r12
f2:     shlr    r0
        add     r0,r10
        dt      r11
        bf      f1
        bsr     send
        mov     r10,r4
        mov     #0,r10
        mov.l   few,r11
f3:     mov.w   @($A,r9),r0
        shll16  r0
        cmp/pz  r0
        bt      f3
        shlr16  r0
        and     #2,r0
        shlr    r0
        add     r0,r10
        dt      r11
        bf      f3
        bsr     send
        mov     r10,r4
        bsr     send
        mov     r12,r4
        mov.l   wtcsr,r9                ; interval timer at clock / 2, $FF: over at once
        mov.w   count,r1
        mov.w   start,r2
        mov.w   clear,r3
        mov.w   r1,@r9
        mov.w   r2,@r9
        mov     #127,r11
d1:     dt      r11
        bf      d1
        mov.w   r3,@r9
        mov.b   @r9,r4
        extu.b  r4,r4
        bsr     send
        nop
        mov.w   count,r1
        mov.w   start,r2
        mov.w   clear,r3
        mov.w   r3,@r9
        mov.w   r1,@r9
        mov.w   r2,@r9
        mov     #127,r11
d2:     dt      r11
        bf      d2
        mov.b   @r9,r4
        extu.b  r4,r5
        mov.w   r3,@r9
        mov.b   @r9,r4
        extu.b  r4,r4
        shll8   r5
        bsr     send
        or      r5,r4
        bra     sd_end
        nop
count:  .word   $5AFF
start:  .word   $A538
clear:  .word   $A518
        .align 4
stack:  .long   $0603FF00
comm:   .long   $20004020
ccr:    .long   $FFFFFE92
system: .long   $20004000
vdp:    .long   $20004100
wtcsr:  .long   $FFFFFE80
through: .long  $20000000
low:    .long   $2603FFFF
value:  .long   $5A5A1234
many:   .long   65536
few:    .long   2048
list:   .long   addresses
        .include "send.inc"
slave:  bra     slave
        nop
        .align 4
addresses:
        .include "opens.inc"
