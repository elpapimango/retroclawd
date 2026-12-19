; paddle_probe: what a controller in port A answers when TH and TR are driven in turn. Every frame it writes twelve values to the
; I/O control port ($3F), reads $DC and $DD after each and stores the pairs at $C000 (the last finished frame).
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
frame:  in a,($7E)              ; once a frame: wait for the line after the picture
        cp 200
        jr nz,frame
        ld hl,table
        ld de,$C000
        ld b,12
next:   ld a,(hl)
        inc hl
        out ($3F),a
        ld c,40                 ; a short wait, in case the controller needs time
wait:   dec c
        jr nz,wait
        in a,($DC)
        ld (de),a
        inc de
        in a,($DD)
        ld (de),a
        inc de
        djnz next
        ld a,$FF
        out ($3F),a
wait2:  in a,($7E)              ; leave the line of the frame (the next one is a new frame)
        cp 200
        jr z,wait2
        jr frame

; port B pins stay inputs with their level high; port A: bit 0 TR direction, bit 1 TH direction (1 = input), bit 4 TR level, bit 5 TH level
table:  .byte $CD,$ED,$CD,$ED,$CD,$ED   ; TR input, TH output: low, high, low, high, low, high
        .byte $ED,$CD,$ED,$CD,$ED,$CD   ; and the other way round

regs:   .byte $04,$80, $40,$81, $FF,$82, $FF,$83, $FF,$84, $FF,$85, $FB,$86, $00,$87, $00,$88, $00,$89, $FF,$8A
