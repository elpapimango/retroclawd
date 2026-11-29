; cdadpcm: a program the System Card loads from a test disc (examples/mkdisc.rs) at $4000. It writes 1024 bytes into the
; ADPCM RAM from address 0 ($7F first, then 63 x $77 and 64 x $FF, the pair repeated), sets the read address 0 and the
; length 1024, the rate RATE (patched by the build: the byte after the label rate), plays with stop at the end ($180D =
; $60) and counts polls of $180C until bit 0 (end) is set: the count goes to $3E00-$3E02, $180C and $1803 when playback
; starts to $3E04/$3E05 and at its end to $3E06/$3E07; then $5A to $3DFF.
    .cpu huc6280
    .org $4000
start:
    sei
    stz $1802
    lda #$80                ; reset the ADPCM block
    sta $180D
    stz $180D
    stz $1808               ; write address 0
    stz $1809
    lda #$03
    sta $180D
    stz $180D
    ldy #8                  ; 8 x (64 + 64) bytes
blk:
    lda #$77
    ldx #64
    cpy #8
    bne up
    lda #$7F                ; the very first byte
    sta $180A
    lda #$77
    ldx #63
up:
    sta $180A
    dex
    bne up
    lda #$FF
    ldx #64
dn:
    sta $180A
    dex
    bne dn
    dey
    bne blk
    stz $1808               ; read address 0
    stz $1809
    lda #$08
    sta $180D
    stz $180D
    stz $1808               ; length $0400
    lda #$04
    sta $1809
    lda #$10
    sta $180D
    stz $180D
    lda rate
    sta $180E
    stz $3E00
    stz $3E01
    stz $3E02
    lda #$60                ; play, stop at the end
    sta $180D
    lda $180C
    sta $3E04
    lda $1803
    sta $3E05
wait:
    lda $180C
    lsr a
    bcs ended
    inc $3E00
    bne wait
    inc $3E01
    bne wait
    inc $3E02
    bra wait
ended:
    lda $180C
    sta $3E06
    lda $1803
    sta $3E07
    lda #$5A
    sta $3DFF
spin:
    bra spin
rate:
    .byte $0E
