; The code of layers.s and blend.s, which add FRAMES and the table `scenes`.
    .org $2000
start:
    bra.s   main
    nop
main:
    moveq   #$10,d0         ; _CRTMOD 4: 512 x 512, 31 kHz, four pages of 16 colours
    move.w  #4,d1
    trap    #15
    moveq   #-$70,d0        ; _G_CLR_ON
    trap    #15
    suba.l  a1,a1
    moveq   #-$7f,d0        ; _B_SUPER
    trap    #15
    lea     $e82000,a0      ; graphic colours: a walk through the cube with both parities
    moveq   #0,d0
    move.w  #255,d1
gpal:
    move.w  d0,(a0)+
    add.w   #$1353,d0
    dbra    d1,gpal
    lea     $e82220,a0      ; sprite colours, palette block 1
    move.w  #$0842,d0
    moveq   #15,d1
spal:
    move.w  d0,(a0)+
    add.w   #$1a65,d0
    dbra    d1,spal
    move.w  #$ffc0,$e82202  ; text colours 1 to 3
    move.w  #$07ff,$e82204
    move.w  #$f83f,$e82206
    lea     $c00000,a0      ; page 0: vertical bars of 32 dots, lines 0 to 255
    move.w  #255,d2
v1: moveq   #0,d0
    move.w  #511,d1
v2: move.w  d0,d3
    lsr.w   #5,d3
    move.w  d3,(a0)+
    addq.w  #1,d0
    dbra    d1,v2
    dbra    d2,v1
    lea     $c80000+128*1024,a0 ; page 1: horizontal bars of 16 lines, lines 128 to 383
    moveq   #0,d2
h1: move.w  d2,d3
    lsr.w   #4,d3
    and.w   #15,d3
    move.w  #511,d1
h2: move.w  d3,(a0)+
    dbra    d1,h2
    addq.w  #1,d2
    cmp.w   #256,d2
    bne.s   h1
    lea     text(pc),a1
    moveq   #$21,d0
    trap    #15
    lea     $e00000+128*80,a0   ; text plane 0: a block of 128 dots by 160 lines
    lea     $e20000+128*80,a3 ; and plane 1
    move.w  #159,d1
t1: move.l  #$ffff0ff0,16(a0)
    move.l  #$ff00ffff,20(a0)
    move.l  #$ffff3333,16(a3)
    lea     128(a0),a0
    lea     128(a3),a3
    dbra    d1,t1
    lea     $eb8080,a0      ; pattern 1: diagonal colours, colour 0 left clear
    moveq   #0,d0
    move.w  #31,d1
p1: move.l  #$01234567,d2
    rol.l   d0,d2
    move.l  d2,(a0)+
    addq.w  #4,d0
    dbra    d1,p1
    lea     $eb0000,a0      ; 32 sprites in a row that crosses everything
    moveq   #0,d0
s1: move.w  d0,d1
    mulu.w  #14,d1
    add.w   #24,d1
    move.w  d1,(a0)+
    move.w  d0,d1
    mulu.w  #11,d1
    add.w   #40,d1
    move.w  d1,(a0)+
    move.w  #$0101,(a0)+    ; colours 1, pattern 1
    move.w  d0,d1
    and.w   #3,d1
    move.w  d1,(a0)+
    addq.w  #1,d0
    cmp.w   #32,d0
    bne.s   s1
    move.w  #$0200,$eb0808  ; sprites on
again:
    lea     scenes(pc),a2
scene:
    move.w  (a2)+,d0
    bmi.s   again
    move.w  d0,$e82400
    move.w  (a2)+,$e82500
    move.w  (a2)+,$e82600
    move.w  #FRAMES-1,d1
f1: btst    #4,$e88001      ; a frame: the vertical display period ends and begins
    bne.s   f1
f2: btst    #4,$e88001
    beq.s   f2
    dbra    d1,f1
    bra.s   scene
text:
    dc.b    "LAYERS",0
    .even
