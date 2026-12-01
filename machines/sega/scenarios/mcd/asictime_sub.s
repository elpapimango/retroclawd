; asictime_sub.s: the sub-CPU half of the `asictime` Mega-CD probe: how the graphics unit's busy time (fact G9) grows
; with the dots of a line, the lines and the dot offset. The set-up is asic_sub.s's (stamp 1, map, a trace table, here of 64
; lines). With interrupts off and word RAM in 2M mode (the BIOS boots a disc in 1M mode), once the main CPU has given
; it word RAM (RET reads 0), it writes stamp 1 (16x16 dots: the dot at (x, y) has the value x/4 + 4 (y/4), so each 4x4 block is
; Eight runs, each into its own image buffer (word RAM $10000 + n x $1000), with RT 0 and no flip:
;   n:     0   1   2    3   4   5   6          7
;   dots: 16  32  64  128  16  16  16 (offset 3) 128
;   lines:16  16  16   16  32  64  16           64
; Status words ($FF8020, the main CPU's $A12020): $20 + 2n the turns of the busy-bit loop run n took.
    .org $6000
    dc.b    "MAIN-RCPROB"
    dc.b    0
    dc.w    0,0
    dc.l    0,0
    dc.l    $20
    dc.l    0
uhead:
    dc.w    init-uhead,main-uhead,int2-uhead,0
init:
    rts
int2:
    rts
main:
    ; the loader: the flag $FC tells the main CPU's stub (stub_main.s) that this program runs; it takes this CPU's bus, copies
    ; the probe's main program from $7000 (run_mcd_probe.py puts it there) and answers $FE
    move.b  #$FC,$FF800F
@copied:
    cmpi.b  #$FE,$FF800E
    bne.s   @copied
probe:
    move.w  #$2700,sr
    bclr    #2,$FF8003              ; 2M mode (the BIOS boots a disc in 1M mode)
    move.b  #$01,$FF800F            ; ready: give me word RAM
@mine:
    btst    #0,$FF8003
    bne.s   @mine
    move.b  #$00,$FF8003            ; 2M mode, normal priority
; stamp 1 at word RAM $80 (sub $080080): byte (x/8) x 64 + y x 4 + (x mod 8)/2, the left dot in the high nibble
    lea     $080080,a0
    moveq   #0,d1                   ; y
@row:
    moveq   #0,d2                   ; x, two dots at a time
@pair:
    move.w  d2,d3
    lsr.w   #2,d3                   ; x/4
    move.w  d1,d4
    lsr.w   #2,d4
    lsl.w   #2,d4
    add.w   d4,d3                   ; value of the left dot
    move.w  d3,d5
    lsl.w   #4,d5
    or.w    d3,d5                   ; both dots of the pair share x/4
    move.w  d2,d6
    lsr.w   #3,d6
    lsl.w   #6,d6                   ; (x/8) x 64
    move.w  d1,d7
    lsl.w   #2,d7
    add.w   d7,d6                   ; + y x 4
    move.w  d2,d7
    andi.w  #7,d7
    lsr.w   #1,d7
    add.w   d7,d6                   ; + (x mod 8)/2
    move.b  d5,0(a0,d6.w)
    addq.w  #2,d2
    cmpi.w  #16,d2
    blo.s   @pair
    addq.w  #1,d1
    cmpi.w  #16,d1
    blo.s   @row
; the map at $8000 (512 entries cleared), the trace table at $9000
    lea     $088000,a0
    move.w  #255,d0
@clrmap:
    clr.w   (a0)+
    dbf     d0,@clrmap
    lea     $089000,a0
    moveq   #63,d0
    moveq   #0,d1
@trace:
    clr.w   (a0)+                   ; X 0
    move.w  d1,d2
    lsl.w   #3,d2
    move.w  d2,(a0)+                ; Y: the line, 3 fraction bits
    move.w  #$0800,(a0)+            ; DX 1.0
    clr.w   (a0)+                   ; DY 0
    addq.w  #1,d1
    dbf     d0,@trace
; the registers that stay
    move.w  #$0000,$FF8058          ; 16x16 stamps, 1x1 map, no repeat
    move.w  #$8000/4,$FF805A        ; map base
    move.w  #1,$088000              ; map entry (0, 0): stamp 1
    moveq   #0,d6                   ; n
    lea     $FF8020,a3
    lea     table(pc),a4
@run:
    move.w  (a4)+,$FF8062           ; dots
    move.w  (a4)+,d0                ; lines
    move.w  (a4)+,$FF8060           ; offset
    move.w  d0,d1
    lsr.w   #3,d1
    subq.w  #1,d1
    move.w  d1,$FF805C              ; cells high, minus one
    move.w  d6,d1
    lsl.w   #8,d1
    lsl.w   #2,d1                   ; n x $1000 / 4
    addi.w  #$4000,d1
    move.w  d1,$FF805E              ; image buffer start
    move.w  d0,$FF8064
    moveq   #0,d5
    move.w  #$9000/4,$FF8066        ; trace vector base: go
@busy:
    addq.w  #1,d5
    btst    #7,$FF8058
    bne.s   @busy
    move.w  d5,(a3)+
    addq.w  #1,d6
    cmpi.w  #8,d6
    blo.s   @run
    bset    #0,$FF8003              ; RET: word RAM to the main CPU
    move.b  #$AA,$FF800F
forever:
    bra.s   forever

table:                              ; dots, lines, offset
    dc.w    16,16,0
    dc.w    32,16,0
    dc.w    64,16,0
    dc.w    128,16,0
    dc.w    16,32,0
    dc.w    16,64,0
    dc.w    16,16,3
    dc.w    128,64,0
