; pce-padphase: where in the frame a new pad state shows. Polls the video status (the vertical blank flag, cleared by the read)
; and the pad without a break: each blank clears the poll count and counts a frame; the first read that sees Run held stores
; the polls since the last blank at $40/$41 and the frames at $42/$43. An emulator that takes a new pad state at its frame
; boundary shows Run that many polls after a blank, which places its boundary in the frame.
    .include "common.inc"
cnt = $30
frames = $32
    .org $E000
start:
    preamble
    st0 #5
    st1 #8                  ; the vertical blank flag on
    st2 #0
    stz cnt
    stz cnt+1
    stz frames
    stz frames+1
loop:
    lda $0000
    and #$20
    beq @noblank
    stz cnt
    stz cnt+1
    inc frames
    bne @noblank
    inc frames+1
@noblank:
    stz $1000               ; SEL 0: the buttons
    lda $1000
    and #$08                ; Run, active low
    beq pressed
    inc cnt
    bne loop
    inc cnt+1
    bra loop
pressed:
    lda cnt
    sta $40
    lda cnt+1
    sta $41
    lda frames
    sta $42
    lda frames+1
    sta $43
spin:
    bra spin
    .org $FFF6
    .word $EAEA,$EAEA,$EAEA,$EAEA,start
