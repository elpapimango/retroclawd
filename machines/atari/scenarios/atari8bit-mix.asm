; POKEY's mixer: a square wave between silence and a volume-only level, for every sum of the four volumes from 1 to 60,
; separated by gaps. The volumes are shared out from channel 1 on (15, 15, ...); then 15 = 15+0+0+0 and 4+4+4+3 to see that only the sum counts.
* = $2000
        sei
        lda #0
        sta $d40e
        sta $d400
        sta $d208
        lda #3
        sta $d20f
        lda #1
        sta sum
next:   lda sum
        ldx #0
share:  cmp #16
        bcc last
        pha
        lda #15
        sta vol,x
        pla
        sec
        sbc #15
        inx
        bne share
last:   sta vol,x
        inx
        lda #0
rest:   cpx #4
        bcs play
        sta vol,x
        inx
        bne rest
play:   jsr tone
        inc sum
        lda sum
        cmp #61
        bne next
        ldx #3
even:   lda four,x
        sta vol,x
        dex
        bpl even
        jsr tone
hang:   jmp hang
tone:   lda #8              ; frames
        sta frames
wave:   ldx #3
        lda vol
        ora #$10
        sta $d201
        lda vol+1
        ora #$10
        sta $d203
        lda vol+2
        ora #$10
        sta $d205
        lda vol+3
        ora #$10
        sta $d207
        jsr wait
        lda #$10
        sta $d201
        sta $d203
        sta $d205
        sta $d207
        jsr wait
        lda $d40b
        cmp #100
        bcs wave
low:    jsr wait
        lda $d40b
        cmp #100
        bcc wave2
        jmp low
wave2:  dec frames
        beq out
        jmp wave
out:    ldx #60             ; a gap
gap:    jsr wait
        dex
        bne gap
        rts
wait:   ldy #0
w1:     dey
        bne w1
        rts
sum:    .byte 0
frames: .byte 0
vol:    .byte 0,0,0,0
four:   .byte 4,4,4,3
