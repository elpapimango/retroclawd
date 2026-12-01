; pce-sprcoll: which sprites raise the collision flag (status bit 0, fact V10). Sprites are 32x32 dots of colour 1; the
; sprite table at $7F00 goes to the sprite memory every frame (DCR), CR enables background, sprites, the vertical-blank flag
; and the collision flag (V4: a flag is raised only while enabled); the CPU's interrupts stay off and the status is polled.
; Four phases, each the OR of every status read over three frames after two frames to settle, stored at $40-$43:
;   $40  sprites 1 and 2 overlap, sprite 0 alone
;   $41  sprite 0 overlaps sprite 1
;   $42  sprites 5 and 6 overlap, sprite 0 alone (sprite 1 out of the way)
;   $43  sprite 0 overlaps sprite 5 (sprite 6 out of the way)
; $4F = $5A at the end.
    .include "common.inc"
    .org $E000

.macro vreg reg,lo,hi
    st0 #reg
    lda #lo
    sta $0002
    lda #hi
    sta $0003
.endm

; point the write address at `addr` and select the VRAM data register
.macro vaddr addr
    vreg $00,(addr & $FF),(addr >> 8)
    st0 #$02
.endm

; sprite n at (x, y) on the screen: its first two table words (the pattern and attributes stay)
.macro spr n,x,y
    vaddr ($7F00 + 4 * n)
    lda #((y + 64) & $FF)
    sta $0002
    lda #((y + 64) >> 8)
    sta $0003
    lda #((x + 32) & $FF)
    sta $0002
    lda #((x + 32) >> 8)
    sta $0003
.endm

start:
    preamble
    ; palette: backdrop grey, sprite palette 0 colour 1 blue, border black
    stz $0402
    stz $0403
    lda #$92
    sta $0404
    stz $0405
    lda #$01
    sta $0402
    sta $0403
    lda #$07
    sta $0404
    stz $0405
    ; sprite pattern $100 (VRAM $2000): four 16x16 cells of colour 1
    vaddr $2000
    ldy #4
cell:
    ldx #16
plane0:
    lda #$FF
    sta $0002
    sta $0003
    dex
    bne plane0
    ldx #48
rest:
    stz $0002
    stz $0003
    dex
    bne rest
    dey
    bne cell
    ; the sprite table: 64 entries off screen (y 0), pattern $100, 32x32, in front, palette 0
    vaddr $7F00
    ldx #64
entry:
    stz $0002
    stz $0003
    stz $0002
    stz $0003
    lda #$00
    sta $0002
    lda #$01
    sta $0003
    lda #$80
    sta $0002
    lda #$11
    sta $0003
    dex
    bne entry
    ; display: 256 x 240, the values most games use
    vreg $0A,$02,$02
    vreg $0B,$1F,$04
    vreg $0C,$02,$0F
    vreg $0D,$EF,$00
    vreg $0E,$03,$00
    vreg $09,$00,$00
    vreg $0F,$10,$00        ; DCR: the sprite table DMA every frame
    vreg $13,$00,$7F        ; SATB
    vreg $05,$C9,$00        ; CR: background, sprites, vertical-blank and collision flags

    spr 0,10,10
    spr 1,100,100
    spr 2,110,110
    ldx #0
    jsr measure
    spr 0,105,105
    ldx #1
    jsr measure
    spr 0,10,10
    spr 1,200,180
    spr 2,200,10
    spr 5,100,100
    spr 6,110,110
    ldx #2
    jsr measure
    spr 6,200,100
    spr 0,105,105
    ldx #3
    jsr measure
    lda #$5A
    sta $4F
spin:
    bra spin

; two frames to settle, then the OR of every status read over three frames into $40 + X
measure:
    jsr blank
    jsr blank
    stz $50
    ldy #3
@read:
    lda $0000
    tsb $50
    and #$20
    beq @read
    dey
    bne @read
    lda $50
    sta $40,x
    rts

blank:
    lda $0000
    and #$20
    beq blank
    rts

    .org $FFF6
    .word $EAEA,$EAEA,$EAEA,$EAEA,start
