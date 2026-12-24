; sprites.s: pairs of overlapping sprites, half over a background tile. The first one's priority (0 to 3) goes down the screen, the second one's
; across. Colours: first red, second green, background blue.
    .org $2000
start:
    bra.s   main
    nop
main:
    moveq   #$10,d0         ; _CRTMOD 4: 512 x 512, 31 kHz
    move.w  #4,d1
    trap    #15
    suba.l  a1,a1
    moveq   #-$7f,d0        ; _B_SUPER
    trap    #15
    move.w  #$07c0,$e82222  ; sprite colours, palette block 1
    move.w  #$f800,$e82224
    move.w  #$003e,$e82226
    lea     $eb8000,a0      ; patterns 0 to 3: clear, and all of colour 1, 2, 3
    moveq   #0,d0
    moveq   #3,d2
p1: moveq   #31,d1
p2: move.l  d0,(a0)+
    dbra    d1,p2
    add.l   #$11111111,d0
    dbra    d2,p1
    lea     $ebc000,a0      ; an empty background
    move.w  #4095,d1
m1: clr.w   (a0)+
    dbra    d1,m1
    lea     $eb0000,a0      ; no sprites
    move.w  #511,d1
s0: clr.w   (a0)+
    dbra    d1,s0
    lea     $eb0000,a0
    lea     $ebc000+128*4+8,a1  ; row 4, column 4
    moveq   #0,d6           ; the first one's priority
row:
    moveq   #0,d7           ; the second one's
col:
    move.w  #$0103,(a1)
    move.w  d7,d0
    lsl.w   #6,d0
    add.w   #64+16-8,d0
    move.w  d6,d1
    lsl.w   #6,d1
    add.w   #64+16-4,d1
    move.w  d0,(a0)+
    move.w  d1,(a0)+
    move.w  #$0101,(a0)+
    move.w  d6,(a0)+
    addq.w  #4,d0
    addq.w  #8,d1
    move.w  d0,(a0)+
    move.w  d1,(a0)+
    move.w  #$0102,(a0)+
    move.w  d7,(a0)+
    addq.l  #8,a1
    addq.w  #1,d7
    cmp.w   #4,d7
    bne.s   col
    lea     128*4-32(a1),a1
    addq.w  #1,d6
    cmp.w   #4,d6
    bne.s   row
    clr.l   $eb0800         ; no scroll
    move.w  #$0201,$eb0808  ; sprites and background 0 on
    move.w  #$06e4,$e82500
    move.w  #$0040,$e82600  ; only them
done:
    bra.s   done
