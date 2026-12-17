; irq_probe: where in a line the frame and line interrupts arrive. Each sample: H counter (latched on TH as soon as the
; handler starts), V counter, status. 64 frame samples at $C100, 64 line samples at $C200, $A5 at $C000 when done.
; 64 V counter samples at $C300 (H) : the H counter just after V was first seen to be 100 (interrupts off).
; The k-th sample runs (k mod 4) 7-cycle instructions before HALT, which moves HALT's 4-cycle grid.
.cpu z80
        .org $0000
        di
        im 1
        ld sp,$DFF0
        jp main

        .org $0038
        ld a,$DD                ; TH of port A: output, low
        out ($3F),a
        ld a,$FF                ; input again: it rises and latches H
        out ($3F),a
        in a,($7F)
        ld (hl),a
        inc hl
        in a,($7E)
        ld (hl),a
        inc hl
        in a,($BF)
        ld (hl),a
        inc hl
        ei
        ret

        .org $0066
        retn

        .org $0100
main:   ld hl,regs
        ld b,22
        ld c,$BF
        otir
        in a,($BF)
        ; frame interrupts
        ld hl,$C100
        ld d,64
        call collect
        ; line interrupts every 16 lines, the frame interrupt off
        ld a,$40
        out ($BF),a
        ld a,$81
        out ($BF),a
        ld a,$14
        out ($BF),a
        ld a,$80
        out ($BF),a
        in a,($BF)
        ld hl,$C200
        ld d,64
        call collect
        ; where the V counter changes
        ld a,$04
        out ($BF),a
        ld a,$80
        out ($BF),a
        in a,($BF)
        ld hl,$C300
        ld d,64
vnext:  ld a,d
        and 7
        jr z,v99
        ld b,a
vdith:  ld a,0
        djnz vdith
v99:    in a,($7E)
        cp 99
        jr nz,v99
v100:   in a,($7E)
        cp 100
        jr nz,v100
        ld a,$DD
        out ($3F),a
        ld a,$FF
        out ($3F),a
        in a,($7F)
        ld (hl),a
        inc hl
        dec d
        jr nz,vnext
        ld a,$A5
        ld ($C000),a
done:   di
        halt
        jr done

collect:
        ld a,d
        and 3
        jr z,aligned
        ld b,a
dither: ld a,0
        djnz dither
aligned:
        ei
        halt
        di
        dec d
        jr nz,collect
        ret

regs:   .byte $04,$80, $60,$81, $FF,$82, $FF,$83, $FF,$84, $FF,$85, $FB,$86, $00,$87, $00,$88, $00,$89, $0F,$8A
