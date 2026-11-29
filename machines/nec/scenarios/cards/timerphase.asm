; pce-timerphase (made by hand from a Python loop, kept as generated): the timer's first tick to one cycle. Round n
; (n = 0..18) starts the timer with reload 3, waits 4 + n cycles and then polls (19 cycles a poll) until the counter leaves
; 3, then until it leaves 2; the counts (words) are at $30 + 4n. Where a count steps as n grows tells where the tick falls
; inside a poll.
    .include "common.inc"
    .org $E000
start:
    preamble
    lda #$03
    sta $0C00
    lda #$01
; round 0: 4 cycles after the start
    stz $30
    stz $31
    stz $32
    stz $33
    sta $0C01
    nop
    nop
@f0:
    lda $0C00
    cmp #$03
    bne @s0
    inc $30
    bne @f0
    inc $31
    bra @f0
@s0:
    lda $0C00
    cmp #$02
    bne @n0
    inc $32
    bne @s0
    inc $33
    bra @s0
@n0:
    stz $0C01
    lda #$01
; round 1: 5 cycles after the start
    stz $34
    stz $35
    stz $36
    stz $37
    sta $0C01
    lda $0000
@f1:
    lda $0C00
    cmp #$03
    bne @s1
    inc $34
    bne @f1
    inc $35
    bra @f1
@s1:
    lda $0C00
    cmp #$02
    bne @n1
    inc $36
    bne @s1
    inc $37
    bra @s1
@n1:
    stz $0C01
    lda #$01
; round 2: 6 cycles after the start
    stz $38
    stz $39
    stz $3A
    stz $3B
    sta $0C01
    nop
    nop
    nop
@f2:
    lda $0C00
    cmp #$03
    bne @s2
    inc $38
    bne @f2
    inc $39
    bra @f2
@s2:
    lda $0C00
    cmp #$02
    bne @n2
    inc $3A
    bne @s2
    inc $3B
    bra @s2
@n2:
    stz $0C01
    lda #$01
; round 3: 7 cycles after the start
    stz $3C
    stz $3D
    stz $3E
    stz $3F
    sta $0C01
    nop
    lda $0000
@f3:
    lda $0C00
    cmp #$03
    bne @s3
    inc $3C
    bne @f3
    inc $3D
    bra @f3
@s3:
    lda $0C00
    cmp #$02
    bne @n3
    inc $3E
    bne @s3
    inc $3F
    bra @s3
@n3:
    stz $0C01
    lda #$01
; round 4: 8 cycles after the start
    stz $40
    stz $41
    stz $42
    stz $43
    sta $0C01
    nop
    nop
    nop
    nop
@f4:
    lda $0C00
    cmp #$03
    bne @s4
    inc $40
    bne @f4
    inc $41
    bra @f4
@s4:
    lda $0C00
    cmp #$02
    bne @n4
    inc $42
    bne @s4
    inc $43
    bra @s4
@n4:
    stz $0C01
    lda #$01
; round 5: 9 cycles after the start
    stz $44
    stz $45
    stz $46
    stz $47
    sta $0C01
    nop
    nop
    lda $0000
@f5:
    lda $0C00
    cmp #$03
    bne @s5
    inc $44
    bne @f5
    inc $45
    bra @f5
@s5:
    lda $0C00
    cmp #$02
    bne @n5
    inc $46
    bne @s5
    inc $47
    bra @s5
@n5:
    stz $0C01
    lda #$01
; round 6: 10 cycles after the start
    stz $48
    stz $49
    stz $4A
    stz $4B
    sta $0C01
    nop
    nop
    nop
    nop
    nop
@f6:
    lda $0C00
    cmp #$03
    bne @s6
    inc $48
    bne @f6
    inc $49
    bra @f6
@s6:
    lda $0C00
    cmp #$02
    bne @n6
    inc $4A
    bne @s6
    inc $4B
    bra @s6
@n6:
    stz $0C01
    lda #$01
; round 7: 11 cycles after the start
    stz $4C
    stz $4D
    stz $4E
    stz $4F
    sta $0C01
    nop
    nop
    nop
    lda $0000
@f7:
    lda $0C00
    cmp #$03
    bne @s7
    inc $4C
    bne @f7
    inc $4D
    bra @f7
@s7:
    lda $0C00
    cmp #$02
    bne @n7
    inc $4E
    bne @s7
    inc $4F
    bra @s7
@n7:
    stz $0C01
    lda #$01
; round 8: 12 cycles after the start
    stz $50
    stz $51
    stz $52
    stz $53
    sta $0C01
    nop
    nop
    nop
    nop
    nop
    nop
@f8:
    lda $0C00
    cmp #$03
    bne @s8
    inc $50
    bne @f8
    inc $51
    bra @f8
@s8:
    lda $0C00
    cmp #$02
    bne @n8
    inc $52
    bne @s8
    inc $53
    bra @s8
@n8:
    stz $0C01
    lda #$01
; round 9: 13 cycles after the start
    stz $54
    stz $55
    stz $56
    stz $57
    sta $0C01
    nop
    nop
    nop
    nop
    lda $0000
@f9:
    lda $0C00
    cmp #$03
    bne @s9
    inc $54
    bne @f9
    inc $55
    bra @f9
@s9:
    lda $0C00
    cmp #$02
    bne @n9
    inc $56
    bne @s9
    inc $57
    bra @s9
@n9:
    stz $0C01
    lda #$01
; round 10: 14 cycles after the start
    stz $58
    stz $59
    stz $5A
    stz $5B
    sta $0C01
    nop
    nop
    nop
    nop
    nop
    nop
    nop
@f10:
    lda $0C00
    cmp #$03
    bne @s10
    inc $58
    bne @f10
    inc $59
    bra @f10
@s10:
    lda $0C00
    cmp #$02
    bne @n10
    inc $5A
    bne @s10
    inc $5B
    bra @s10
@n10:
    stz $0C01
    lda #$01
; round 11: 15 cycles after the start
    stz $5C
    stz $5D
    stz $5E
    stz $5F
    sta $0C01
    nop
    nop
    nop
    nop
    nop
    lda $0000
@f11:
    lda $0C00
    cmp #$03
    bne @s11
    inc $5C
    bne @f11
    inc $5D
    bra @f11
@s11:
    lda $0C00
    cmp #$02
    bne @n11
    inc $5E
    bne @s11
    inc $5F
    bra @s11
@n11:
    stz $0C01
    lda #$01
; round 12: 16 cycles after the start
    stz $60
    stz $61
    stz $62
    stz $63
    sta $0C01
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
@f12:
    lda $0C00
    cmp #$03
    bne @s12
    inc $60
    bne @f12
    inc $61
    bra @f12
@s12:
    lda $0C00
    cmp #$02
    bne @n12
    inc $62
    bne @s12
    inc $63
    bra @s12
@n12:
    stz $0C01
    lda #$01
; round 13: 17 cycles after the start
    stz $64
    stz $65
    stz $66
    stz $67
    sta $0C01
    nop
    nop
    nop
    nop
    nop
    nop
    lda $0000
@f13:
    lda $0C00
    cmp #$03
    bne @s13
    inc $64
    bne @f13
    inc $65
    bra @f13
@s13:
    lda $0C00
    cmp #$02
    bne @n13
    inc $66
    bne @s13
    inc $67
    bra @s13
@n13:
    stz $0C01
    lda #$01
; round 14: 18 cycles after the start
    stz $68
    stz $69
    stz $6A
    stz $6B
    sta $0C01
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
@f14:
    lda $0C00
    cmp #$03
    bne @s14
    inc $68
    bne @f14
    inc $69
    bra @f14
@s14:
    lda $0C00
    cmp #$02
    bne @n14
    inc $6A
    bne @s14
    inc $6B
    bra @s14
@n14:
    stz $0C01
    lda #$01
; round 15: 19 cycles after the start
    stz $6C
    stz $6D
    stz $6E
    stz $6F
    sta $0C01
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    lda $0000
@f15:
    lda $0C00
    cmp #$03
    bne @s15
    inc $6C
    bne @f15
    inc $6D
    bra @f15
@s15:
    lda $0C00
    cmp #$02
    bne @n15
    inc $6E
    bne @s15
    inc $6F
    bra @s15
@n15:
    stz $0C01
    lda #$01
; round 16: 20 cycles after the start
    stz $70
    stz $71
    stz $72
    stz $73
    sta $0C01
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
@f16:
    lda $0C00
    cmp #$03
    bne @s16
    inc $70
    bne @f16
    inc $71
    bra @f16
@s16:
    lda $0C00
    cmp #$02
    bne @n16
    inc $72
    bne @s16
    inc $73
    bra @s16
@n16:
    stz $0C01
    lda #$01
; round 17: 21 cycles after the start
    stz $74
    stz $75
    stz $76
    stz $77
    sta $0C01
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    lda $0000
@f17:
    lda $0C00
    cmp #$03
    bne @s17
    inc $74
    bne @f17
    inc $75
    bra @f17
@s17:
    lda $0C00
    cmp #$02
    bne @n17
    inc $76
    bne @s17
    inc $77
    bra @s17
@n17:
    stz $0C01
    lda #$01
; round 18: 22 cycles after the start
    stz $78
    stz $79
    stz $7A
    stz $7B
    sta $0C01
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
    nop
@f18:
    lda $0C00
    cmp #$03
    bne @s18
    inc $78
    bne @f18
    inc $79
    bra @f18
@s18:
    lda $0C00
    cmp #$02
    bne @n18
    inc $7A
    bne @s18
    inc $7B
    bra @s18
@n18:
    stz $0C01
    lda #$01

spin:
    bra spin
isr:
    rti
    .org $FFF6
    .word $EAEA,$EAEA,isr,$EAEA,start
