; Hi-res patterns for the colour artifacts of composite video: 16 bands of 6 lines of ANTIC mode F, each band one byte repeated,
; white on black. Writes the shadows and the registers, so that it runs without an operating system too.
* = $2000
        lda #0
        sta $022f           ; SDMCTL
        ldx #0
        ldy #0
fill:   lda patterns,y
        ldx #0
        sta byte+1
byte:   lda #0
put:    sta $4000,x
        inx
        bne put
        inc put+2
        ldx #63
put2:   lda byte+1
        sta $5000,x
        dex
        bpl put2
        iny
        cpy #16
        bne fill
        lda #<dlist
        sta $0230
        sta $d402
        lda #>dlist
        sta $0231
        sta $d403
        lda #$0e
        sta $02c5           ; COLOR1
        sta $d017
        lda #0
        sta $02c6           ; COLOR2
        sta $02c8
        sta $d018
        sta $d01a
        sta $d01b
        lda #$22
        sta $022f
        sta $d400
hang:   jmp hang
patterns: .byte $ff,$aa,$55,$cc,$33,$66,$99,$88,$44,$22,$11,$ee,$dd,$bb,$77,$c0
dlist:
        .byte $70,$70,$70
.macro band at
        .byte $4f
        .word at
        .byte $4f
        .word at
        .byte $4f
        .word at
        .byte $4f
        .word at
        .byte $4f
        .word at
        .byte $4f
        .word at
.endm
        band $4000
        band $4100
        band $4200
        band $4300
        band $4400
        band $4500
        band $4600
        band $4700
        band $4800
        band $4900
        band $4a00
        band $4b00
        band $4c00
        band $4d00
        band $4e00
        band $4f00
        .byte $41
        .word dlist
