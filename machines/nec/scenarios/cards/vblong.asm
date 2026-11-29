; pce-vblong: a video controller frame longer than the colour encoder's. Sets Zero Wing's vertical registers (VPR $0F02,
; VDW $EF, VCR $F6: 3 + 17 + 240 + 246 = 506 lines) with the encoder at 263 lines, waits for a vertical blank, then counts
; status polls (LDA $0000 / AND / BNE, the flag cleared by the read) to each of the next four blanks: words at $40, $42,
; $44, $46. One blank per encoder frame gives about 5950 polls each; one per video controller frame about twice that.
    .include "common.inc"
    .org $E000
start:
    preamble
    lda #$04
    sta $0400               ; the encoder: 263 lines
    st0 #$0C
    st1 #$02
    st2 #$0F
    st0 #$0D
    st1 #$EF
    st2 #$00
    st0 #$0E
    st1 #$F6
    st2 #$00
    st0 #5
    st1 #8
    st2 #0
    ldx #$00
@sync:
    lda $0000
    and #$20
    beq @sync
@count:
    stz $40,x
    stz $41,x
@poll:
    lda $0000
    and #$20
    bne @next
    inc $40,x
    bne @poll
    inc $41,x
    bra @poll
@next:
    inx
    inx
    cpx #8
    bne @count
spin:
    bra spin
    .org $FFF6
    .word $EAEA,$EAEA,$EAEA,$EAEA,start
