; gun_probe: what a Light Phaser on port A sees of a white picture. Each frame, while the picture is drawn, every time TH
; ($DD bit 6) reads 0 the V and H counters are recorded. The list of the last finished frame: count at $C000, port $DC at
; $C001, (V, H) pairs from $C100.
.cpu z80
        .org $0000
        di
        im 1
        ld sp,$DFF0
        jp main
        .org $0038
        ei
        ret
        .org $0066
        retn

        .org $0100
main:   ld hl,regs
        ld b,22
        ld c,$BF
        otir
        ; all 32 colours white
        ld a,$00
        out ($BF),a
        ld a,$C0
        out ($BF),a
        ld b,32
        ld a,$3F
white:  out ($BE),a
        djnz white
frame:  in a,($7E)              ; wait for the line after the picture, then for line 0
        cp 200
        jr nz,frame
top:    in a,($7E)
        or a
        jr nz,top
        ld hl,$C100
        ld d,0
poll:   in a,($7E)
        cp 192
        jr z,done
        in a,($DD)
        bit 6,a
        jr nz,poll
        ld a,d
        cp 120
        jr z,poll
        in a,($7E)
        ld (hl),a
        inc hl
        in a,($7F)
        ld (hl),a
        inc hl
        inc d
        jr poll
done:   ld a,d
        ld ($C000),a
        in a,($DC)
        ld ($C001),a
        jr frame

regs:   .byte $04,$80, $40,$81, $FF,$82, $FF,$83, $FF,$84, $FF,$85, $FB,$86, $00,$87, $00,$88, $00,$89, $FF,$8A
