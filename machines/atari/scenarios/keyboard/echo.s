; echo.s: reads keys with GEMDOS Crawcin (function 7: a character without echo, its code in the low byte of d0) and
; stores each character from $60000 on, so that a memory dump shows what the keys typed. A program from AUTO runs in
; user mode, and $60000 is far above it on a 1 MB machine.

    .text
start:
    movea.l #$60000,a3
next:
    move.w  #7,-(sp)            ; Crawcin
    trap    #1                  ; GEMDOS keeps d3-d7 and a3-a7
    addq.l  #2,sp
    move.b  d0,(a3)+
    bra.s   next
