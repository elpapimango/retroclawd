; MAC.W and MAC.L with S = 1 on the cases of a table: sends MACH and MACL after each.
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
        mov     #-14,r0                 ; $F2: masked, S = 1
        extu.b  r0,r0
        ldc     r0,sr
        mov.l   table,r8
next:   mov.l   @r8+,r5                 ; MACH, MACL, the two operands, 0 for MAC.W
        mov.l   @r8+,r6
        mov     r8,r1
        mov     r8,r2
        add     #4,r2
        add     #8,r8
        mov.l   @r8+,r4
        mov     #-1,r0
        cmp/eq  r0,r4
        bt      end
        lds     r5,mach
        lds     r6,macl
        tst     r4,r4
        bt      word
        mac.l   @r2+,@r1+
        bra     both
        nop
word:   add     #2,r1                   ; the operand's low word
        add     #2,r2
        mac.w   @r2+,@r1+
both:   sts     mach,r9
        sts     macl,r10
        bsr     send
        mov     r9,r4
        bsr     send
        mov     r10,r4
        bra     next
        nop
end:    bra     sd_end
        nop
        .align 4
stack:  .long   $0603FF00
comm:   .long   $20004020
table:  .long   cases
        .include "send.inc"
slave:  bra     slave
        nop
        .align 4
cases:
        .include "macs.inc"
