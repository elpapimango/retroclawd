; Runs every opcode of `insns` on 64 sets of operands and sends four checksums for each: r0-r2; SR (M, Q, S, T), MACH, MACL;
; GBR, PR, VBR; the 128 bytes of memory around the pointers. The tested instruction may change r0-r2 only.
; `insns` holds pairs of words, the opcode and its kind (0: r0-r2 are values, 1: r1, r2 and GBR are pointers;
; +2: MACH is the sign of 16 bits, +4: MACH is 0), then a 0.
        .org $06000000
        .repeat 256
        .long   trap
        .endrep
trap:   bra     trap                    ; an exception ends the probe
        nop
master: mov.l   stack,r15
        mov.l   ccr,r1                  ; the cache off and empty: the tested instruction is written into the code
        mov     #$10,r0                 ; (MAME reads zeros where code runs from the cache-through area)
        mov.b   r0,@r1
wait:   mov.l   comm,r1                 ; until the 68000 clears the words
        mov.l   @r1,r0
        tst     r0,r0
        bf      wait
        mov     #0,r14
        mov.l   list,r8
        mov.l   results,r9
next:   mov.w   @r8+,r0
        extu.w  r0,r0
        tst     r0,r0
        bf      go
        bra     report
        nop
go:     mov.w   @r8+,r10
        mov.l   slot_at,r1
        mov.w   r0,@r1
        mov.l   seed,r7
        mov     #0,r11
        mov     #0,r12
        mov     #0,r13
        mov     #0,r6                   ; the checksum of the memory
        mov     #64,r5
case:   mov.l   r5,@-r15
        mov.l   r6,@-r15
        mov.l   buffer,r4
        mov     #32,r5
fill:   bsr     rnd
        nop
        mov.l   r3,@r4
        dt      r5
        bf/s    fill
        add     #4,r4
        bsr     rnd
        nop
        mov     r3,r4                   ; for MACH
        bsr     rnd
        nop
        mov     r3,r5                   ; for MACL
        mov     r10,r0
        tst     #2,r0
        bt      wide
        exts.w  r4,r4                   ; an accumulator of 48 bits
wide:   tst     #4,r0
        bt      full
        mov     #0,r4
full:
        tst     r10,r10
        bf      points
        bsr     rnd
        nop
        mov     r3,r0
        bsr     rnd
        nop
        mov     r3,r1
        bsr     rnd
        nop
        mov     r3,r2
        bsr     rnd
        nop
        ldc     r3,gbr
        bra     ready
        nop
points: bsr     rnd
        nop
        mov.l   middle,r6
        ldc     r6,gbr
        mov     r3,r0                   ; r0 = 0, 4, 8 or 12
        and     #12,r0
        mov     r0,r1                   ; r1, r2 = middle + the same from other bits
        shlr8   r3
        mov     r3,r0
        and     #12,r0
        mov     r0,r2
        shlr8   r3
        mov     r3,r0
        and     #12,r0
        add     r6,r1
        add     r6,r2
ready:  bsr     rnd                     ; for SR
        nop
        mov.l   run_at,r6
        jsr     @r6
        nop
        mov.l   sr_bits,r6              ; r3 = SR, r4 = MACH, r5 = MACL after it
        and     r6,r3
        rotl    r11
        add     r0,r11
        rotl    r11
        add     r1,r11
        rotl    r11
        add     r2,r11
        rotl    r12
        add     r3,r12
        rotl    r12
        add     r4,r12
        rotl    r12
        add     r5,r12
        mov.l   @r15+,r6
        mov.l   buffer,r4
        mov     #32,r5
sum:    mov.l   @r4+,r0
        rotl    r6
        dt      r5
        bf/s    sum
        add     r0,r6
        mov.l   @r15+,r5
        dt      r5
        bt      done
        bra     case
        nop
done:   mov.l   r11,@r9
        mov.l   r12,@($4,r9)
        mov.l   r13,@($8,r9)
        mov.l   r6,@($C,r9)
        add     #16,r9
        bra     next
        nop
        .align 4
comm:   .long   $20004020
ccr:    .long   $FFFFFE92
stack:  .long   $0603FF00
list:   .long   insns
results: .long  $06020000
slot_at: .long  slot
run_at: .long   run
seed:   .long   $1234567
buffer: .long   $06010000
middle: .long   $06010030
sr_bits: .long  $00000303

; r3 = a random long, one in four of them from a table of borders; r7 is the state
rnd:    mov.l   r0,@-r15
        mov.l   factor,r3
        mul.l   r3,r7
        sts     macl,r7
        add     #1,r7
        mov     r7,r3
        swap.w  r3,r3
        mov     r3,r0
        shlr8   r0
        tst     #$18,r0
        bf      rnd1
        and     #7,r0
        shll2   r0
        mov.l   border,r3
        mov.l   @(r0,r3),r3
rnd1:   rts
        mov.l   @r15+,r0
        .align 4
factor: .long   69069
border: .long   borders
borders: .long  0,1,$FFFFFFFF,$7FFFFFFF,$80000000,$0000FFFF,$00008000,$00010000

; the test itself
        .align 4
run:    sts.l   pr,@-r15
        lds     r4,mach
        lds     r5,macl
        mov.l   sr_mask,r6
        and     r6,r3
        mov     #-16,r6
        extu.b  r6,r6                   ; interrupts masked
        or      r6,r3
        mov.l   known,r6
        lds     r6,pr
        ldc     r3,sr
        nop
slot:   nop
        nop
        stc     sr,r3
        sts     mach,r4
        sts     macl,r5
        stc     gbr,r6
        rotl    r13
        add     r6,r13
        sts     pr,r6
        rotl    r13
        add     r6,r13
        stc     vbr,r6
        rotl    r13
        add     r6,r13
        mov.l   base,r6
        ldc     r6,vbr
        mov     #-16,r6
        extu.b  r6,r6
        ldc     r6,sr
        lds.l   @r15+,pr
        rts
        nop
        .align 4
sr_mask: .long  $00000303
known:  .long   $11223344
base:   .long   $06000000

report: mov.l   results_,r8
rep1:   mov.l   @r8+,r4
        bsr     send
        nop
        cmp/hs  r9,r8
        bf      rep1
        bra     sd_end
        nop
        .align 4
results_: .long $06020000
        .include "send.inc"
slave:  bra     slave
        nop
        .align 4
insns:
        .include "insns.inc"
        .word   0,0
