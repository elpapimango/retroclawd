; mouse.s: the IOCS mouse pointer, and the buttons' bytes in hexadecimal whenever they change.
    .org $2000
start:
    bra.s   main
    nop
main:
    moveq   #$10,d0         ; _CRTMOD 16: 768 x 512
    move.w  #16,d1
    trap    #15
    moveq   #$70,d0         ; _MS_INIT
    trap    #15
    moveq   #$71,d0         ; _MS_CURON
    trap    #15
    lea     hello(pc),a1
    moveq   #$21,d0         ; _B_PRINT
    trap    #15
    moveq   #0,d4
loop:
    moveq   #$74,d0         ; _MS_GETDT: the buttons in the low word
    trap    #15
    cmp.w   d4,d0
    beq.s   loop
    move.w  d0,d4
    move.w  d0,d3
    moveq   #3,d5
digit:
    rol.w   #4,d3
    move.w  d3,d1
    and.w   #15,d1
    lea     hex(pc),a0
    move.b  0(a0,d1.w),d1
    and.w   #$ff,d1
    moveq   #$20,d0         ; _B_PUTC
    trap    #15
    dbra    d5,digit
    move.w  #' ',d1
    moveq   #$20,d0
    trap    #15
    bra.s   loop
hello:
    dc.b    "MOUSE",13,10,0
hex:
    dc.b    "0123456789ABCDEF"
