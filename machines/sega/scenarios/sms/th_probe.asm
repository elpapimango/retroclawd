; th_probe: what port $DD reads for the two TH lines as port $3F is written. Each value of the table is written to $3F and the
; read back goes to $C100 up. th_probe.py gives the cartridge a Japanese or an export header.
.cpu z80
        .org $0000
        di
        ld sp,$DFF0
        ld hl,values
        ld de,$C100
        ld b,8
next:   ld a,(hl)
        out ($3F),a
        in a,($DD)
        ld (de),a
        inc hl
        inc de
        djnz next
done:   jr done
values: .byte $F5,$55,$FF,$0F,$A5,$05,$75,$D5
