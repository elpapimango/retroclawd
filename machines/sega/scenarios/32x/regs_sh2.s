; The master SH-2 does what the 68000's list asks (regs_68k.s) and counts its interrupts: longs from $0603E000, by level / 2.
; The list writes the program of the interrupt test itself.
        .org $06000000
        .repeat 64
        .long   trap
        .endrep
        .long   trap, trap, trap, i6, i8, i10, i12, i14
        .repeat 184
        .long   trap
        .endrep
trap:   bra     trap
        nop
i6:     mov.l   r0,@-r15
        mov     #6,r0
        bra     count
        nop
i8:     mov.l   r0,@-r15
        mov     #8,r0
        bra     count
        nop
i10:    mov.l   r0,@-r15
        mov     #10,r0
        bra     count
        nop
i12:    mov.l   r0,@-r15
        mov     #12,r0
        bra     count
        nop
i14:    mov.l   r0,@-r15
        mov     #14,r0
count:  mov.l   r1,@-r15
        mov.l   r2,@-r15
        mov.l   counts,r1
        shll    r0
        add     r0,r1
        mov.l   @r1,r2
        add     #1,r2
        mov.l   r2,@r1
        shlr    r0                      ; the clear register: $14 for 14, $16 for 12, ... $1C for 6
        neg     r0,r0
        add     #34,r0
        mov.l   system,r1
        mov.w   r0,@(r0,r1)
        mov.w   @(r0,r1),r0             ; let it get there before the end
        nop
        nop
        mov.l   @r15+,r2
        mov.l   @r15+,r1
        mov.l   @r15+,r0
        rte
        nop
        .align 4
counts: .long   $2603E000
system: .long   $20004000
master: mov.l   stack,r15
        mov.l   ccr,r1
        mov     #$10,r0
        mov.b   r0,@r1
wait:   mov.l   comm,r14
        mov.l   @r14,r0
        tst     r0,r0
        bf      wait
        mov     #0,r13
next:   mov.w   @r14,r0
        cmp/eq  r0,r13
        bt      next
        mov     r0,r13
        mov.w   @($E,r14),r0
        mov.l   @($4,r14),r4
        mov.l   @($8,r14),r5
        extu.b  r0,r1                   ; size
        shlr8   r0
        cmp/eq  #5,r0
        bt      read
        cmp/eq  #6,r0
        bt      write
        ldc     r5,sr
        bra     done
        nop
read:   mov     r1,r0
        cmp/eq  #1,r0
        bt      r1b
        cmp/eq  #2,r0
        bt      r2b
        mov.l   @r4,r5
        bra     give
        nop
r1b:    mov.b   @r4,r5
        bra     give
        extu.b  r5,r5
r2b:    mov.w   @r4,r5
        extu.w  r5,r5
give:   bra     done
        mov.l   r5,@($8,r14)
write:  mov     r1,r0
        cmp/eq  #1,r0
        bt      w1b
        cmp/eq  #2,r0
        bt      w2b
        bra     done
        mov.l   r5,@r4
w1b:    bra     done
        mov.b   r5,@r4
w2b:    mov.w   r5,@r4
done:   mov     r13,r0
        mov.w   r0,@($2,r14)
        bra     next
        nop
        .align 4
stack:  .long   $0603FF00
comm:   .long   $20004020
ccr:    .long   $FFFFFE92
slave:  bra     slave
        nop
