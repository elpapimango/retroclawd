; Shows every colour of the 2C02 palette, with every emphasis setting, as the backdrop (rendering off), one per frame:
; frame n+1 shows colour (n mod 64) with emphasis bits (n div 64). Written for this project.
        .cpu 6502
color   = $00
mask    = $01

        .org $8000
reset:  sei
        cld
        ldx #$40
        stx $4017
        ldx #$FF
        txs
        inx
        stx $2000
        stx $2001
        stx $4010
        stx color
        stx mask
        bit $2002
@w1:    bit $2002
        bpl @w1
@w2:    bit $2002
        bpl @w2
main:   bit $2002
@w:     bit $2002
        bpl @w
        lda #$3F
        sta $2006
        lda #$00
        sta $2006
        lda color
        sta $2007
        lda #$3F
        sta $2006
        lda #$00
        sta $2006
        lda mask
        sta $2001
        inc color
        lda color
        cmp #64
        bne main
        lda #0
        sta color
        lda mask
        clc
        adc #$20
        sta mask
        jmp main
nmi:    rti
irq:    rti
