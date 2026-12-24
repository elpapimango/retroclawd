; sh2: `send` gives the long in r4 to the 68000 (uses r0-r3, r14: how many were sent so far)
send:   mov.l   sd_comm,r1
        mov.l   r4,@($8,r1)
        add     #1,r14
        mov     r14,r0
        mov.w   r0,@($0,r1)
sd_w:   mov.w   @($2,r1),r0
        extu.w  r0,r0
        extu.w  r14,r2
        cmp/eq  r0,r2
        bf      sd_w
        rts
        nop
sd_end: mov.l   sd_comm,r1              ; no more
        mov     #-1,r0
        mov.w   r0,@($0,r1)
sd_h:   bra     sd_h
        nop
        .align 4
sd_comm: .long  $20004020
