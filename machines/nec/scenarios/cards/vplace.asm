; pce-vplace: where the picture sits when its registers run past the colour encoder's frame. Colour 0 white and the border
; (entry $100) black, the background on with empty VRAM: the active area is a white rectangle, so the first and last white
; rows of a screenshot give the picture's place. -D ENC (the encoder's $0400 value: 0 = 262 lines, 4 = 263), VPRL/VPRH
; (VPR: sync width, display start), VCR.
    .include "common.inc"
    .ifndef ENC
ENC = 0
    .endif
    .ifndef VPRL
VPRL = $02
    .endif
    .ifndef VPRH
VPRH = $0F
    .endif
    .ifndef VCR
VCR = 3
    .endif
    .org $E000
start:
    preamble
    lda #ENC
    sta $0400
    stz $0402               ; colour 0: white
    stz $0403
    lda #$FF
    sta $0404
    lda #$01
    sta $0405
    stz $0402               ; colour $100 (the border): black
    lda #$01
    sta $0403
    stz $0404
    stz $0405
    vdc $0A,$02,$02         ; HSR
    vdc $0B,$1F,$04         ; HDR: 256 dots
    vdc $0C,VPRL,VPRH
    vdc $0D,$EF,$00         ; VDW: 240 lines
    vdc $0E,VCR,$00
    vdc $05,$80,$00         ; CR: background on, no interrupts
spin:
    bra spin
    .org $FFF6
    .word $EAEA,$EAEA,$EAEA,$EAEA,start
