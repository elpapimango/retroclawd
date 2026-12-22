; MMC5 probe, written for this project: a vertical split (side, width, scroll: SPLIT, SCROLL, FINEX) and the two extra pulse
; channels plus the sample channel. The console's own sound stays silent. `mmc5_build.py` makes the cartridge.
        .cpu 6502
frame   = $00

        .org $E000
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
        stx $4015
        stx frame
        bit $2002
@w1:    bit $2002
        bpl @w1
@w2:    bit $2002
        bpl @w2
        lda #0
        sta $5101           ; one 8 KiB CHR bank, bank 0
        sta $5127
        sta $5204
        lda #2
        sta $5202           ; the split's 4 KiB bank
        sta $5104           ; ExRAM as plain memory while it is filled
        ldx #0
@ex:    txa
        sta $5C00,x
        eor #$55
        sta $5D00,x
        txa
        clc
        adc #7
        sta $5E00,x
        txa
        lsr a
        sta $5F00,x
        inx
        bne @ex
        ldx #0              ; attribute bytes of the split
@at:    txa
        asl a
        asl a
        ora #$1B
        sta $5FC0,x
        inx
        cpx #64
        bne @at
        lda #0
        sta $5104
        lda #$44
        sta $5105           ; vertical mirroring
        lda #$20            ; the ordinary screen: nametable 0
        sta $2006
        lda #0
        sta $2006
        ldy #4
        ldx #0
@nt:    txa
        lsr a
        sta $2007
        inx
        bne @nt
        dey
        bne @nt
        lda #$3F
        sta $2006
        lda #0
        sta $2006
        ldx #0
@pal:   lda colours,x
        sta $2007
        inx
        cpx #16
        bne @pal
        lda #$03            ; both extra pulses on
        sta $5015
        lda #$BF
        sta $5000
        lda #$FD
        sta $5002
        lda #$00
        sta $5003
        lda #$7A
        sta $5004
        lda #$7C
        sta $5006
        lda #$01
        sta $5007
main:   bit $2002
@v:     bit $2002
        bpl @v
        inc frame
        lda #SPLIT          ; fixed for this cartridge (mmc5_build.py)
        sta $5200
        lda #SCROLL
        sta $5201
        lda frame           ; the sample channel: a 30 Hz square wave
        and #1
        asl a
        asl a
        asl a
        asl a
        asl a
        asl a
        ora #$40
        sta $5011
        lda #0
        sta $2006
        sta $2006
        lda #FINEX          ; fine scroll: the split moves with it
        sta $2005
        lda #0
        sta $2005
        lda #$0A
        sta $2001
        jmp main
nmi:    rti
irq:    rti
colours:
        .byte $0F,$01,$21,$30, $0F,$06,$16,$26, $0F,$09,$19,$29, $0F,$04,$14,$24

        .org $FFFA
        .word nmi, reset, irq
