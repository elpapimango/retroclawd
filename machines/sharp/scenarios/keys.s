; keys.s: echoes typed characters and prints the first joystick port's byte in hexadecimal whenever it changes. IOCS calls only.
    .org $2000
start:
    bra.s   main
    nop
main:
    moveq   #$10,d0         ; _CRTMOD 16: 768 x 512, clear
    move.w  #16,d1
    trap    #15
    st      last
    lea     hello(pc),a1
    moveq   #$21,d0         ; _B_PRINT
    trap    #15
loop:
    moveq   #1,d0           ; _B_KEYSNS
    trap    #15
    tst.l   d0
    beq.s   pad
    moveq   #0,d0           ; _B_KEYINP
    trap    #15
    move.w  d0,d1
    and.w   #$ff,d1
    beq.s   pad
    moveq   #$20,d0         ; _B_PUTC
    trap    #15
pad:
    moveq   #$3b,d0         ; _JOYGET, port 0
    moveq   #0,d1
    trap    #15
    cmp.b   last,d0
    beq.s   loop
    move.b  d0,last
    move.b  d0,d3
    lsr.b   #4,d0
    bsr.s   digit
    move.b  d3,d0
    bsr.s   digit
    move.w  #' ',d1
    moveq   #$20,d0
    trap    #15
    bra.s   loop
digit:
    and.w   #15,d0
    lea     hex(pc),a0
    move.b  0(a0,d0.w),d1
    and.w   #$ff,d1
    moveq   #$20,d0
    trap    #15
    rts
hello:
    dc.b    "KEYS AND JOYSTICK",13,10,0
hex:
    dc.b    "0123456789ABCDEF"
last:
    dc.b    0
