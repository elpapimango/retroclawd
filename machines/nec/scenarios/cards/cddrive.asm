; cddrive: a program the System Card loads from a test disc (examples/mkdisc.rs) at $4000. It sends each drive command of
; the table below over the SCSI interface (facts D2, D4, D5) and records what came back, 32 bytes a command from $3800:
;   +0 command byte, +1 status byte, +2 message byte, +3/+4 data-in bytes received (low, high),
;   +5/+6 polls of $1800 from the last command byte to the drive's first answer (low, high),
;   +7 the phases seen, one bit each: 0 command, 1 data in, 2 status, 3 message in, 4 anything else,
;   +8..+23 the first 16 data-in bytes, +24/+25 polls from select until BSY (low, high),
;   +26/+27/+28 passes of the phase loop from select to the end (low, middle, high), +29 $1803 at the first data-in byte,
;   +30 $1803 at the status byte
; then sets $3DFF to $5A and waits. The disc made by mkdisc has track 1 audio (300 sectors) and track 2 data from LBA 450.
    .cpu huc6280
    .org $4000

LOG = $3800
ptr = $E0          ; zero page: log record pointer (2 bytes)
cmdp = $E2         ; command pointer (2 bytes)
cnt = $E4          ; data byte count (2)
pol = $E6          ; poll count (2)
ph = $E8           ; phases seen
len = $E9
tot = $EA          ; phase loop passes (3 bytes)          ; command length

start:
    sei
    stz $1802              ; no CD interrupts, ACK low
    lda #<LOG
    sta ptr
    lda #>LOG
    sta ptr+1
    lda #<cmds
    sta cmdp
    lda #>cmds
    sta cmdp+1
next:
    lda (cmdp)             ; length byte, 0 = end
    beq done
    sta len
    jsr run
    ; advance the command pointer past length + bytes
    lda len
    sec
    adc cmdp
    sta cmdp
    bcc nocarry
    inc cmdp+1
nocarry:
    lda ptr
    clc
    adc #32
    sta ptr
    bcc next
    inc ptr+1
    bra next
done:
    lda #$5A
    sta $3DFF
spin:
    bra spin

; runs the command at cmdp+1 (len bytes), logging to (ptr)
run:
    ldy #31
    cla
clr:
    sta (ptr),y
    dey
    bpl clr
    ldy #1
    lda (cmdp),y
    sta (ptr)              ; +0 command byte
    stz cnt
    stz cnt+1
    stz ph
    stz tot
    stz tot+1
    stz tot+2
    ; select: $81 on the data bus and on the control lines, then wait for BSY
    lda #$81
    sta $1801
    sta $1800
    stz pol
    stz pol+1
wbsy:
    lda $1800
    bmi gotbsy
    inc pol
    bne wbsy
    inc pol+1
    bne wbsy
    rts                    ; no BSY after 65536 polls: give up (log shows phases 0)
gotbsy:
    ldy #24
    lda pol
    sta (ptr),y
    iny
    lda pol+1
    sta (ptr),y
    ldx #0                 ; command byte index
loop:
    inc tot
    bne tot_ok
    inc tot+1
    bne tot_ok
    inc tot+2
tot_ok:
    lda $1800
    bmi busy
    jmp finished           ; BSY dropped: the bus is free again
busy:
    and #$40
    beq loop               ; wait for REQ
    lda $1800
    and #$38
    cmp #$10
    beq c_cmd
    cmp #$08
    beq c_din
    cmp #$18
    bne notstat
    jmp c_stat
notstat:
    cmp #$38
    bne other
    jmp c_msg
other:
    lda #$10
    tsb ph
    jsr ack
    bra loop
c_cmd:
    lda #$01
    tsb ph
    inx
    phx
    txa
    tay
    lda (cmdp),y
    sta $1801
    jsr ack
    plx
    cpx len
    bne loop
    ; the last command byte is out: count polls until the drive asks for the next phase
    stz pol
    stz pol+1
wans:
    lda $1800
    and #$40
    bne answered
    inc pol
    bne wans
    inc pol+1
    bne wans
answered:
    ldy #5
    lda pol
    sta (ptr),y
    iny
    lda pol+1
    sta (ptr),y
    bra loop
c_din:
    lda cnt
    ora cnt+1
    bne notfirst
    lda $1803
    ldy #29
    sta (ptr),y
notfirst:
    lda #$02
    tsb ph
    lda $1801
    pha
    lda cnt+1
    bne nostore
    lda cnt
    cmp #16
    bcs nostore
    clc
    adc #8
    tay
    pla
    pha
    sta (ptr),y
nostore:
    pla
    inc cnt
    bne cntok
    inc cnt+1
cntok:
    jsr ack
    jmp loop
c_stat:
    lda $1803
    ldy #30
    sta (ptr),y
    lda #$04
    tsb ph
    lda $1801
    ldy #1
    sta (ptr),y
    jsr ack
    jmp loop
c_msg:
    lda #$08
    tsb ph
    lda $1801
    ldy #2
    sta (ptr),y
    jsr ack
    jmp loop
finished:
    ldy #3
    lda cnt
    sta (ptr),y
    iny
    lda cnt+1
    sta (ptr),y
    ldy #7
    lda ph
    sta (ptr),y
    ldy #26
    lda tot
    sta (ptr),y
    iny
    lda tot+1
    sta (ptr),y
    iny
    lda tot+2
    sta (ptr),y
    rts

; the REQ/ACK handshake: ACK up, wait for REQ to drop, ACK down (fact D4)
ack:
    lda #$80
    tsb $1802
wreq:
    lda $1800
    and #$40
    bne wreq
    lda #$80
    trb $1802
    rts

; the commands: a length byte, then the bytes
cmds:
    .byte 6, $00,0,0,0,0,0                 ; test unit ready
    .byte 6, $03,0,0,0,10,0                ; request sense, 10 bytes
    .byte 10, $DE,0,0,0,0,0,0,0,0,0        ; TOC: first and last track
    .byte 10, $DE,1,0,0,0,0,0,0,0,0        ; TOC: lead-out
    .byte 10, $DE,2,$01,0,0,0,0,0,0,0      ; TOC: track 1
    .byte 10, $DE,2,$02,0,0,0,0,0,0,0      ; TOC: track 2
    .byte 6, $08,$00,$01,$C2,1,0           ; read 1 record at LBA 450 (track 2's first)
    .byte 6, $08,$00,$01,$C3,2,0           ; read 2 records at LBA 451
    .byte 6, $08,$00,$01,$C5,8,0           ; read 8 records at LBA 453 (follows on)
    .byte 6, $08,$00,$01,$C2,8,0           ; read 8 records at LBA 450 (back again)
    .byte 10, $DD,10,0,0,0,0,0,0,0,0       ; subcode-Q
    .byte 6, $08,$0F,$FF,$00,1,0           ; read past the lead-out
    .byte 6, $03,0,0,0,10,0                ; request sense after it
    .byte 6, $12,0,0,0,0,0                 ; a command the drive does not know
    .byte 6, $03,0,0,0,10,0                ; request sense after it
    .byte 6, $00,0,0,0,0,0                 ; test unit ready again
    .byte 10, $D8,$00,$00,$00,$10,0,0,0,0,$00   ; search LBA 16, byte 1 = 0
    .byte 10, $DD,10,0,0,0,0,0,0,0,0       ; subcode-Q
    .byte 10, $D8,$01,$00,$00,$20,0,0,0,0,$00   ; search LBA 32, byte 1 = 1
    .byte 10, $DD,10,0,0,0,0,0,0,0,0       ; subcode-Q
    .byte 10, $DA,0,0,0,0,0,0,0,0,0        ; pause
    .byte 10, $DD,10,0,0,0,0,0,0,0,0       ; subcode-Q
    .byte 10, $D8,$00,$00,$00,$03,0,0,0,0,$40   ; search MSF 00:00:03 (BCD), type $40
    .byte 10, $DD,10,0,0,0,0,0,0,0,0       ; subcode-Q
    .byte 10, $D8,$00,$01,0,0,0,0,0,0,$80  ; search track 1, type $80
    .byte 10, $DD,10,0,0,0,0,0,0,0,0       ; subcode-Q
    .byte 10, $D9,$02,$00,$03,$00,0,0,0,0,$40   ; play to MSF 00:03:00, mode 2
    .byte 10, $DD,10,0,0,0,0,0,0,0,0       ; subcode-Q
    .byte 0
