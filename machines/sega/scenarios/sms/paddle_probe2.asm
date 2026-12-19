; paddle_probe2: does a controller in port A change what it answers with time, with the reads, or with TH? Part 1: TH output
; held low, 16 reads of $DC with growing waits. Part 2: the same with TH held high. Part 3: TH toggled between reads. Results
; (one byte each) at $C000, 16 + 16 + 16.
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
frame:  in a,($7E)
        cp 200
        jr nz,frame
        ld de,$C000
        ld a,$CD                ; TR input, TH output low
        out ($3F),a
        call series
        ld a,$ED                ; TH output high
        out ($3F),a
        call series
        ld hl,toggles
        call tseries
wait2:  in a,($7E)
        cp 200
        jr z,wait2
        jr frame

; sixteen reads with a wait of 0, 24, 48, ... loop turns before each
series: ld b,16
        ld c,0
s1:     ld a,c
        or a
        jr z,s3
s2:     dec a
        jr nz,s2
s3:     in a,($DC)
        ld (de),a
        inc de
        ld a,c
        add a,24
        ld c,a
        djnz s1
        ret

; sixteen reads, TH written before each from the table
tseries: ld b,16
t1:     ld a,(hl)
        inc hl
        out ($3F),a
        in a,($DC)
        ld (de),a
        inc de
        djnz t1
        ret

toggles: .byte $CD,$ED,$CD,$ED,$CD,$ED,$CD,$ED,$CD,$ED,$CD,$ED,$CD,$ED,$CD,$ED

regs:   .byte $04,$80, $40,$81, $FF,$82, $FF,$83, $FF,$84, $FF,$85, $FB,$86, $00,$87, $00,$88, $00,$89, $FF,$8A
