; Two tones of about 440 Hz to compare the loudness of: two seconds of the 32X's pulses (a square, 523 +- 300 of a cycle of 1046),
; then the console's own sound generator at full volume (tone_68k.s). Record the sound and compare the two levels.
        .org $06000000
        .repeat 256
        .long   trap
        .endrep
trap:   bra     trap
        nop
master: mov.l   stack,r15
wait:   mov.l   comm,r1
        mov.l   @r1,r0
        tst     r0,r0
        bf      wait
        mov     #0,r14
        mov.l   pwm,r1
        mov.w   cycle,r0
        mov.w   r0,@($2,r1)
        mov     #5,r0
        mov.w   r0,@($0,r1)
        mov.w   high,r4
        mov.w   low,r5
        mov.w   count,r7
half:   mov     #25,r6
one:    mov.w   @($4,r1),r0             ; full?
        shll16  r0
        cmp/pz  r0
        bf      one
        mov     r4,r0
        mov.w   r0,@($4,r1)
        mov.w   r0,@($6,r1)
        dt      r6
        bf      one
        mov     r4,r0                   ; the other half
        mov     r5,r4
        mov     r0,r5
        dt      r7
        bf      half
        bra     sd_end
        nop
cycle:  .word   1047
high:   .word   823
low:    .word   223
count:  .word   1760
        .align 4
stack:  .long   $0603FF00
comm:   .long   $20004020
pwm:    .long   $20004030
        .include "send.inc"
slave:  bra     slave
        nop
