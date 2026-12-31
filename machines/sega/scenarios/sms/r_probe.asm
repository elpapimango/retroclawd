; r_probe: what the refresh register reads after each kind of instruction, after HALT and in the frame and line interrupts.
; Each answer goes to $C100 up; the interrupts' to $C140 up, one byte each, R being cleared at the end of the handler.
; Build: rcasm --cpu z80 r_probe.asm -o r_probe.sms (pad to 32 KB); compare with `cargo run -p sms --example phase`.
.cpu z80
.macro get
        ld a,r
        ld (de),a
        inc de
        xor a
        ld r,a
.endm
        .org $0000
        di
        im 1
        ld sp,$DFF0
        jp start
        .org $0038
        push af
        ld a,r
        ld (iy+0),a
        inc iy
        in a,($BF)
        xor a
        ld r,a
        pop af
        ei
        ret
        .org $0066
        retn
start:  ld de,$C100
        ld ix,$C000
        ld iy,$C140
        xor a
        ld r,a
        get
        nop
        get
        bit 0,b
        get
        neg
        get
        ld (ix+0),5
        get
        bit 0,(ix+1)
        get
        ld ix,$C010
        get
        push de
        ld hl,$C010
        ld de,$C020
        ld bc,7
        ldir
        pop de
        get
        ld hl,$C010
        ld bc,5
        cpir
        get
        ld bc,$05BE
        ld hl,$C010
        inir
        get
; the picture off, frame interrupt on
        ld hl,regs
        ld bc,$16BF
        otir
        get
        xor a
        ld r,a
        ei
        ld b,20
w1:     halt
        djnz w1
; the same with a loop in place of HALT
w2:     ld a,iyl
        cp $80
        jr c,w2
done:   di
        jr done
regs:   .byte $06,$80,$E0,$81,$FF,$82,$FF,$83,$FF,$84,$FF,$85,$FB,$86,$00,$87,$00,$88,$00,$89,$FF,$8A
