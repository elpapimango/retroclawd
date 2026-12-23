; noise_probe: the noise channel alone at full volume, white, fastest fixed rate (control $E4). The level is compared with
; tone_probe's one square wave.
.cpu z80
        .org $0000
        di
        ld a,$9F
        out ($7F),a
        ld a,$BF
        out ($7F),a
        ld a,$DF
        out ($7F),a
        ld a,$E4
        out ($7F),a
        ld a,$F0
        out ($7F),a
done:   jr done
