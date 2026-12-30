; Sends one of the 1571's burst commands and takes the answer over the fast serial bus, as the 1571 User's Guide has it.
; `crates/machines/c128/tests/drive.rs` holds the assembled bytes: rcasm burst.asm --cpu 6502 -f prg -o burst.prg
; In: $1400 the command's length, $1401 the command; $1420/$1421 how many bytes to take (to $2000).
; Out: $1430 = 1 when done.
* = $1300
        lda #0
        sta $1430
        sta $ff00           ; bank 15: kernal and I/O
        tax
        jsr $ff68           ; SETBNK
        lda #15
        ldx #8
        ldy #15
        jsr $ffba           ; SETLFS
        lda #0
        jsr $ffbd           ; SETNAM
        jsr $ffc0           ; OPEN
        ldx #15
        jsr $ffc9           ; CKOUT
        ldy #0
send:   lda $1401,y
        jsr $ffd2
        iny
        cpy $1400
        bne send
        jsr $ffcc           ; CLRCHN: the command runs
        lda $1420
        ora $1421
        beq done
        lda #<$2000
        sta $fb
        lda #>$2000
        sta $fc
        sei
        bit $dc0d           ; forget an old byte
        ldy #0
next:   lda $dd00           ; CLOCK changes: ready for a byte
        eor #$10
        sta $dd00
        lda #8
wait:   bit $dc0d
        beq wait
        lda $dc0c
        sta ($fb),y
        inc $fb
        bne same
        inc $fc
same:   lda $1420
        bne low
        dec $1421
low:    dec $1420
        lda $1420
        ora $1421
        bne next
        lda $dd00
        and #$ef
        sta $dd00
        cli
done:   lda #15
        jsr $ffc3           ; CLOSE
        lda #1
        sta $1430
end:    jmp end
