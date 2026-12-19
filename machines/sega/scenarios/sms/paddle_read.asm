; paddle_read: the routines a game uses for a Japanese Paddle Control in port A. Each frame: detect the paddle (read $DC 256
; times and count the reads with TR low; between $60 and $9F means a paddle), then read its position (wait for TR low, keep the
; low nibble; wait for TR high, keep the high nibble) and the fire button. Results of the last finished frame: detected flag at
; $C000 ($FF or 0), TR-low count at $C001, position at $C002, fire at $C003 (bit 4 of $DC, 0 = pressed).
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
main:   ld a,$FF
        out ($3F),a             ; all pins inputs
frame:  in a,($7E)
        cp 200
        jr nz,frame
        ; detection
        ld b,0                  ; 256 reads
        ld c,0                  ; count of reads with TR low
det:    in a,($DC)
        bit 5,a
        jr nz,det2
        inc c
det2:   djnz det
        ld a,c
        ld ($C001),a
        cp $60
        jr c,none
        cp $A0
        jr nc,none
        ld a,$FF
        jr stored
none:   xor a
stored: ld ($C000),a
        ; position
w0:     in a,($DC)
        bit 5,a
        jr nz,w0
        and $0F
        ld e,a
w1:     in a,($DC)
        bit 5,a
        jr z,w1
        ld d,a
        rrca
        rrca
        rrca
        rrca
        and $F0
        or e
        ld ($C002),a
        ld a,d
        and $10
        ld ($C003),a
wait2:  in a,($7E)
        cp 200
        jr z,wait2
        jr frame
