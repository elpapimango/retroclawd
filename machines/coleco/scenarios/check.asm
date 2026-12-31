; Our own test cartridge for the ColecoVision (COLECO=1) and the MSX (COLECO=0): Graphics II colours, sprites (magnified, five on a line,
; one half off the left edge), three tones and the video interrupt, which moves a sprite one pixel a frame.
;   rcasm --cpu z80 -D COLECO=1 -o check-coleco.rom check.asm ; rcasm --cpu z80 -D COLECO=0 -o check-msx.rom check.asm
.if COLECO
DATA    = $BE
CTRL    = $BF
COUNT   = $7000
        .org $8000
        .byte $55,$AA                   ; start at once, no title
        .word 0,0,0,0
        .word start
        jp nothing                      ; RST 8 .. RST 38
        jp nothing
        jp nothing
        jp nothing
        jp nothing
        jp nothing
        jp nothing
        jp frame                        ; the video chip's NMI
nothing: ret
.else
DATA    = $98
CTRL    = $99
COUNT   = $E000
        .org $4000
        .byte "AB"
        .word start
        .word 0,0,0,0,0,0
.endif

start:  di
        ld sp,COUNT+$300
        xor a
        ld (COUNT),a
        ld hl,registers
        ld b,16
        ld c,CTRL
        otir
        ; pattern table: the byte is the line number and the character mixed
        ld de,$4000
        call address
        ld bc,$1800
patterns:
        ld a,c
        xor b
        out (DATA),a
        dec bc
        ld a,b
        or c
        jr nz,patterns
        ld de,$5800                     ; names 0..255 three times
        call address
        ld bc,$0300
names:  ld a,c
        neg
        out (DATA),a
        dec bc
        ld a,b
        or c
        jr nz,names
        ld de,$6000                     ; colours
        call address
        ld bc,$1800
colours:
        ld a,c
        rrca
        rrca
        add a,b
        out (DATA),a
        dec bc
        ld a,b
        or c
        jr nz,colours
        ld de,$7800                     ; sprite patterns
        call address
        ld b,0
shapes: ld a,b
        cpl
        out (DATA),a
        djnz shapes
        call sprites
.if COLECO
        ld hl,tones
        ld b,tones_end-tones
        ld c,$FF
        otir
.else
        ld hl,tones
        ld b,(tones_end-tones)/2
tone:   ld a,(hl)
        out ($A0),a
        inc hl
        ld a,(hl)
        out ($A1),a
        inc hl
        djnz tone
.endif
.if COLECO
        ld a,$E2                        ; display on, interrupt on, 16 x 16 sprites
        out (CTRL),a
        ld a,$81
        out (CTRL),a
wait:   jr wait
.else
        ld a,$C2                        ; no interrupt: the program looks at the status register
        out (CTRL),a
        ld a,$81
        out (CTRL),a
wait:   in a,(CTRL)
        and $80
        jr z,wait
        call move
        jr wait
.endif

frame:  push af
        push bc
        push de
        push hl
        in a,(CTRL)
        call move
        pop hl
        pop de
        pop bc
        pop af
        retn

move:   ld a,(COUNT)
        cp 100                          ; then it stands still, so that pictures can be compared
        ret z
        inc a
        ld (COUNT),a
        ld de,$5B01
        call address
        ld a,(COUNT)
        out (DATA),a
        ret

sprites:
        ld de,$5B00
        call address
        ld hl,table
        ld b,table_end-table
        ld c,DATA
one:    ld a,(hl)
        out (DATA),a
        inc hl
        djnz one
        ret

address:
        ld a,e
        out (CTRL),a
        ld a,d
        out (CTRL),a
        ret

registers:
        .byte $02,$80, $82,$81, $06,$82, $FF,$83, $03,$84, $36,$85, $07,$86, $F4,$87
table:  .byte 40,0,0,9, 44,60,4,15, 44,90,8,8, 44,120,12,6, 44,150,16,3, 44,180,20,11
        .byte 100,10,24,$8F, $F8,100,28,10, 150,248,32,13, 208,0,0,0
table_end:
.if COLECO
tones:  .byte $8E,$0F,$90, $AC,$1A,$94, $CA,$05,$98, $E4,$F6
tones_end:
.else
tones:  .byte 0,254, 1,0, 2,172, 3,1, 4,90, 5,0, 6,10, 7,$98, 8,12, 9,10, 10,8
tones_end:
.endif
