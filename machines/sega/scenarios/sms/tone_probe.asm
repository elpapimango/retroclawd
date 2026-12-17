; tone_probe: one square wave for level and pitch: channel 0, period $0FE (3579545 / 32 / 254 = 440.4 Hz), full volume.
.cpu z80
        .org $0000
        di
        ld a,$9F
        out ($7F),a
        ld a,$BF
        out ($7F),a
        ld a,$DF
        out ($7F),a
        ld a,$FF
        out ($7F),a
        ld a,$8E
        out ($7F),a
        ld a,$0F
        out ($7F),a
        ld a,$90
        out ($7F),a
done:   jr done
