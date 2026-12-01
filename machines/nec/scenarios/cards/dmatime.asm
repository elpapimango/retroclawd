; pce-dmatime: how long the video controller's DMAs take, counted in status polls (a poll: lda $0000, the test and the
; branch). Display on (256 x 240), CR enables the vertical-blank flag; stores, 16-bit little-endian:
;   $40  VRAM to VRAM DMA of $100 words started right after a vertical blank: polls until DV (status bit 4, DCR bit 1)
;   $42  the same with $800 words
;   $44  the sprite table DMA: polls from the vertical-blank flag (VD) to the sprite DMA's end flag (DS, status bit 3, DCR
;        bit 0), in the frame after DCR asked for one transfer (fact V15)
;   $46  the same in the next frame (DCR bit 4 clear: no transfer, so it gives up after $FFFF polls: shows FFFF)
; $4F = $5A at the end. A wait gives up after $FFFF polls.
    .include "common.inc"
    .org $E000

.macro vreg reg,lo,hi
    st0 #reg
    lda #lo
    sta $0002
    lda #hi
    sta $0003
.endm

start:
    preamble
    vreg $0A,$02,$02
    vreg $0B,$1F,$04
    vreg $0C,$02,$0F
    vreg $0D,$EF,$00
    vreg $0E,$03,$00
    vreg $05,$C8,$00        ; CR: background and sprites on, the vertical-blank flag
    jsr blank
    jsr blank
; VRAM to VRAM, $100 words: $0000 -> $4000
    vreg $0F,$02,$00        ; DCR: the VRAM DMA's end flag
    jsr blank
    vreg $10,$00,$00        ; SOUR
    vreg $11,$00,$40        ; DESR
    st0 #$12
    lda #$FF
    sta $0002
    stz $0003               ; LENR $00FF: $100 words, the high byte starts it
    lda #$10
    jsr count
    lda $50
    sta $40
    lda $51
    sta $41
; $800 words
    jsr blank
    vreg $10,$00,$00
    vreg $11,$00,$40
    st0 #$12
    lda #$FF
    sta $0002
    lda #$07
    sta $0003               ; LENR $07FF
    lda #$10
    jsr count
    lda $50
    sta $42
    lda $51
    sta $43
; the sprite table DMA: one transfer at the next vertical blank (DCR bit 4 clear), its end flag enabled
    vreg $13,$00,$7F        ; SATB
    vreg $0F,$01,$00        ; DCR: the sprite DMA's end flag, one transfer
    jsr blank
    lda #$08
    jsr count
    lda $50
    sta $44
    lda $51
    sta $45
    jsr blank
    lda #$08
    jsr count
    lda $50
    sta $46
    lda $51
    sta $47
    lda #$5A
    sta $4F
spin:
    bra spin

; polls the status until a bit of A is set: the count (16 bits, $FFFF at most) in $50-$51, every status read ORed into $52
count:
    sta $53
    stz $50
    stz $51
@poll:
    lda $0000
    tsb $52
    and $53
    bne @done
    inc $50
    bne @poll
    inc $51
    bne @poll
    dec $50
    dec $51
@done:
    rts

blank:
    lda $0000
    and #$20
    beq blank
    rts

    .org $FFF6
    .word $EAEA,$EAEA,$EAEA,$EAEA,start
