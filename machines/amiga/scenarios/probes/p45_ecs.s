; p45_ecs.s: ECS identification and 1 MiB chip RAM. Results from $40000: $600DF00D, VPOSR, DENISEID($7C), then
; $40010 = word read back at $80000 after writing $1234 there, $40014 = the same at $0 (is $80000 a mirror of $0?),
; $40018 = the word at $100000 after writing $5678 (is $100000 a mirror of $0?).
    .org $30000
    .opt autobranch
    move.w  #$7fff,$dff09a
    move.w  #$7fff,$dff096
    move.w  $dff004,$40004
    move.w  $dff07c,$40008
    move.w  $0,d3
    move.w  #$0aaa,$0
    move.w  #$1234,$80000
    move.w  $80000,$40010
    move.w  $0,$40014
    move.w  d3,$0
    move.w  #$5678,$100000
    move.w  $0,$40018
    move.w  $100000,$4001c
    move.w  d3,$0
    move.l  #$600df00d,$40000
fin: bra.s fin
