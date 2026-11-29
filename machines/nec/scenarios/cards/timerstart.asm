; pce-timerstart: the timer's prescaler at the start. Eight rounds; each waits a different number of cycles, starts the
; timer with reload 3 and counts polls (LDA $0C00 / CMP / BNE: 19 cycles a poll) until the counter leaves 3, then until it
; leaves 2. Results: round n at $30 + 4n: the first count (word), the second count (word). A prescaler that starts with the
; timer gives the same first count in every round; one that runs free gives counts spread over a whole period.
    .include "common.inc"
    .org $E000
start:
    preamble
    lda #$03
    sta $0C00
    ldx #$00
round:
    ; a delay of 64 x round + a few cycles, so the rounds start at different points of a free-running prescaler
    txa
    asl a
    asl a
    asl a
    tay
    iny
@delay:
    nop
    nop
    dey
    bne @delay
    stz $30,x
    stz $31,x
    stz $32,x
    stz $33,x
    lda #$01
    sta $0C01
@first:
    lda $0C00
    cmp #$03
    bne @second
    inc $30,x
    bne @first
    inc $31,x
    bra @first
@second:
    lda $0C00
    cmp #$02
    bne @next
    inc $32,x
    bne @second
    inc $33,x
    bra @second
@next:
    stz $0C01
    inx
    inx
    inx
    inx
    cpx #$20
    bne round
spin:
    bra spin
isr:
    rti
    .org $FFF6
    .word $EAEA,$EAEA,isr,$EAEA,start
