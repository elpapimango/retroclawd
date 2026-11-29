; cdregs: a program the System Card loads from a test disc (examples/mkdisc.rs, fact D7) at $4000. It stores what the CD unit's
; registers, the Super System Card's ID locations and the joypad port read once the BIOS has started it, and whether the CD
; and Super RAM banks hold a byte, and what the ID locations read after a write of $12 to each, in RAM at $3E00 (bank $F8 offset $1E00), then sets $3E3F to $5A and waits.
; Not read: $1808 (a read clocks a SCSI byte) and $180A (a read steps the ADPCM read address).
    .cpu huc6280
    .org $4000
start:
    sei
    lda $1800
    sta $3E00
    lda $1801
    sta $3E01
    lda $1802
    sta $3E02
    lda $1803
    sta $3E03
    lda $1804
    sta $3E04
    lda $1805
    sta $3E05
    lda $1806
    sta $3E06
    lda $1807
    sta $3E07
    lda $1809
    sta $3E09
    lda $180B
    sta $3E0B
    lda $180C
    sta $3E0C
    lda $180D
    sta $3E0D
    lda $180E
    sta $3E0E
    lda $180F
    sta $3E0F
    ldx #0
ids:
    lda $18C0,x
    sta $3E10,x
    inx
    cpx #8
    bne ids
    ; write $12 to each ID location, then read them again into $3E18-$3E1F
    ldx #0
idw:
    lda #$12
    sta $18C0,x
    inx
    cpx #8
    bne idw
    ldx #0
idr:
    lda $18C0,x
    sta $3E18,x
    inx
    cpx #8
    bne idr
    lda $1000
    sta $3E20
    ; the RAM banks: $68 and $7F (Super System Card), $87 (CD RAM), $88 (none): write $A5, read back, through MPR3
    lda #$68
    jsr probe
    sta $3E30
    lda #$7F
    jsr probe
    sta $3E31
    lda #$87
    jsr probe
    sta $3E32
    lda #$88
    jsr probe
    sta $3E33
    lda #$81
    tam #$08
    lda #$5A
    sta $3E3F
spin:
    bra spin

; maps bank A at $6000, writes $A5 to $6100 and returns what $6100 reads
probe:
    tam #$08
    lda #$A5
    sta $6100
    lda $6100
    rts
