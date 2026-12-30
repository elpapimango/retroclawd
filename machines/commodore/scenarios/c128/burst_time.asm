; Loads the program X from drive 8 twice and counts the cycles each takes in CIA 2's timers: $1400-$1403 and $1404-$1407,
; inverted, then 1 in $1408.
* = $1300
        ldx #0
        stx again+1
again:  ldx #0
        stx put+1
        lda #0
        sta $ff00
        ldx #0
        jsr $ff68           ; SETBNK
        lda #1
        ldx #<name
        ldy #>name
        jsr $ffbd           ; SETNAM
        lda #1
        ldx #8
        ldy #1
        jsr $ffba           ; SETLFS
        lda #$ff
        sta $dd04
        sta $dd05
        sta $dd06
        sta $dd07
        lda #$51            ; B counts A
        sta $dd0f
        lda #$11
        sta $dd0e
        lda #0
        jsr $ffd5           ; LOAD
        lda #0
        sta $dd0e
        ldx #3
copy:   lda $dd04,x
put:    sta $1400,x
        dex
        bpl copy
        lda again+1
        bne out
        lda #4
        sta again+1
        jmp again
out:    lda #1
        sta $1408
end:    jmp end
name:   .byte "X"
