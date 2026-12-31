; How long a fixed piece of CPU work takes with the Lynx's display on and off, for lines of several lengths. Timers 1 and 3 are
; the clock (microseconds, 16 bits, counting down). Results at $3000: per case 2 bytes low/high of the time taken. $3FF0 = $A5 when done.
* = $0200
        sei
        cld
        ldx #$ff
        txs
        lda #0
        sta $fff9
        tay
        ldx #0
clear:  sta $3000,x
        inx
        bne clear
        lda #0
        sta $fd01           ; timers stopped
        sta $fd09
        sta $fd94
        lda #$20
        sta $fd95           ; screen at $2000
        ldx #0
case:   stx current
        txa
        asl
        asl
        tax
        lda cases,x
        sta $fd00           ; line length - 1
        lda cases+1,x
        sta $fd93           ; PBKUP
        lda #104
        sta $fd08
        lda #$1f
        sta $fd09
        lda #$18
        sta $fd01
        lda cases+2,x
        sta $fd92           ; DISPCTL
        lda cases+3,x
        sta kind
        ldy #40             ; let it settle
        ldx #0
settle: dex
        bne settle
        dey
        bne settle
        lda #0
        sta $fd05
        sta $fd0d
        lda #$ff
        sta $fd04
        sta $fd0c
        sta $fd06
        sta $fd0e
        lda #$1f
        sta $fd0d           ; timer 3 counts timer 1
        lda #$18
        sta $fd05
        lda kind
        bne stores
        ldy #100
work:   ldx #0
inner:  dex
        bne inner
        dey
        bne work
        jmp stop
stores: ldy #40
work2:  ldx #0
inner2: sta $2800,x
        lda $2800,x
        dex
        bne inner2
        dey
        bne work2
stop:   lda #0
        sta $fd05
        sta $fd0d
        lda current
        asl
        tax
        lda $fd06
        eor #$ff
        sta $3000,x
        lda $fd0e
        eor #$ff
        sta $3001,x
        ldx current
        inx
        cpx #10
        beq done
        jmp case
done:   lda #$a5
        sta $3ff0
hang:   jmp hang
current: .byte 0
kind:   .byte 0
cases:  .byte 158,41,0,0,   158,41,$0d,0,  158,41,0,1,   158,41,$0d,1
        .byte 120,41,$0d,0, 200,41,$0d,0,  158,60,$0d,0, 158,41,$09,0
        .byte 120,41,0,0,   250,41,$0d,1
