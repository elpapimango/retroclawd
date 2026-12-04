; p02_map.s: what a word read returns at the addresses of the memory map (OS off). Results: $40000 = $600DF00D when done, then one
; word per table entry from $40004. Reads of unmapped areas are recorded as they come.
    .org $0
    move.w  #$7fff,$dff09a
    move.w  #$7fff,$dff096
    lea     table(pc),a0
    lea     $40004,a2
loop:
    move.l  (a0)+,d0
    beq.s   done
    move.l  d0,a1
    move.w  (a1),(a2)+
    bra.s   loop
done:
    move.l  #$600df00d,$40000
halt:
    bra.s   halt
table:
    dc.l    $f80000,$f80002,$fc0000,$fc0002,$ffffe0,$e00000,$e80000,$e80002,$e90000
    dc.l    $dc0000,$dc0002,$dc0038,$d80000,$da0000,$a00000,$b80000,$bf0000
    dc.l    $c00000,$c80000,$d00000,$d7fffe,$c00002,$200000,$1fffe0,$400000,$f00000,$f40000
    dc.l    $080000,$07fffe,$0ffffe,$100000,$1ffffe
    dc.l    0
