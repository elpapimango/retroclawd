; p20_cpu_id.s: which CPU the reference runs. The boot block runs in user mode, so exec's Supervisor() (A6 = SysBase,
; LVO -30, routine in A5) runs the body. It points the illegal-instruction vector (4) at a stub, writes CACR
; $80008000, reads CACR back to $40000, then reads the 68040's TC (MOVEC $003; illegal on a 68030) to $40004
; ($EEEEEEEE when it trapped). Markers at $40010.. show how far it got.
    .org $0
    lea     sup(pc),a5
    jsr     -30(a6)
sup:
    move.w  #$7fff,$dff09a
    move.w  #$7fff,$dff096
    move.l  #$11111111,$40010
    lea     bad(pc),a0
    move.l  a0,$10
    move.l  #$80008000,d0
    dc.w    $4e7b,$0002         ; movec d0,cacr
    move.l  #$33333333,$40018
    dc.w    $4e7a,$1002         ; movec cacr,d1
    move.l  d1,$40000
    moveq   #0,d2
    dc.w    $4e7a,$2003         ; movec tc,d2 (68040)
    move.l  d2,$40004
done:
    bra.s   done
bad:
    move.l  #$eeeeeeee,$40004
    bra.s   done
