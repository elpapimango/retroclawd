; Plays each of the YM2413's instruments, then each rhythm sound, half a second each, then a PSG tone, for comparison by ear
; and by fm_probe.py. rcasm --cpu z80 -f bin fm_probe.asm -o fm_probe.sms
        org 0
        di
        ld sp,$dff0
        ld a,1
        out ($f2),a
        ld hl,setup
        call writes
        ld b,15
        ld c,$10
melody: push bc
        ld d,$30
        ld e,c
        call reg
        ld de,$1020         ; A4
        call reg
        ld de,$2019
        call reg
        ld de,38000         ; 0.28 s
        call wait
        ld de,$2009
        call reg
        ld de,30000
        call wait
        pop bc
        ld a,c
        add a,$10
        ld c,a
        djnz melody
        ld hl,drums
        call writes
        ld b,5
        ld c,1
rhythm: push bc
        ld d,$0e
        ld a,c
        or $20
        ld e,a
        call reg
        ld de,38000
        call wait
        ld de,$0e20
        call reg
        ld de,30000
        call wait
        pop bc
        sla c
        djnz rhythm
        xor a
        out ($f2),a
        ld a,$8e            ; 440 Hz at full volume
        out ($7f),a
        ld a,$0f
        out ($7f),a
        ld a,$90
        out ($7f),a
done:   jr done

wait:   dec de              ; 26 clocks a turn
        ld a,d
        or e
        jr nz,wait
        ret

writes: ld a,(hl)
        inc a
        ret z
        ld d,(hl)
        inc hl
        ld e,(hl)
        inc hl
        call reg
        jr writes

reg:    ld a,d
        out ($f0),a
        push af
        pop af
        ld a,e
        out ($f1),a
        push hl
        pop hl
        push hl
        pop hl
        ret

setup:  defb $0e,$00,$30,$00,$ff
drums:  defb $16,$20,$26,$05,$17,$50,$27,$05,$18,$c0,$28,$01,$36,$00,$37,$00,$38,$00,$0e,$20,$ff
