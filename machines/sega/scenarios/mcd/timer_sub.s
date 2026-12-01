; timer_sub.s: the sub-CPU half of the `timer` Mega-CD probe: the general purpose timer ($FF8030) against the stopwatch
; ($FF800C), both counted in the same 30.72 us units. Its own level 3 handler counts the timer's interrupts; level 3 is
; enabled in $FF8032 next to what the BIOS enabled. The handler goes where the level 3 vector leads: if the long word at $6C
; points at a JMP abs.l (a jump table entry in program RAM) its target is replaced, else $6C itself.
; Status words ($FF8020, the main CPU's $A12020):
;   $20, $22  the long word at $6C as the BIOS leaves it
;   $24       the word it points at
;   $26, $28  n = 255: interrupts counted (8 expected) and the stopwatch when the 8th came (cleared at the timer write)
;   $2A, $2C  n = 15: 64 interrupts and the stopwatch then
;   $2E       n = 0: interrupts counted while the stopwatch runs to 2000
; A wait gives up after 400000 polls, so the probe always ends (the counts then show how far it got).
COUNT   = $7F00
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
timer:
    addq.w  #1,COUNT
    rte
main:
    ; the loader: the flag $FC tells the main CPU's stub (stub_main.s) that this program runs; it takes this CPU's bus, copies
    ; the probe's main program from $7000 (run_mcd_probe.py puts it there) and answers $FE
    move.b  #$FC,$FF800F
@copied:
    cmpi.b  #$FE,$FF800E
    bne.s   @copied
probe:
    move.l  $6C,a1
    move.l  a1,d0
    move.w  d0,$FF8022
    swap    d0
    move.w  d0,$FF8020
    move.w  (a1),$FF8024
    lea     timer(pc),a0
    cmpi.w  #$4EF9,(a1)
    bne.s   vector
    move.l  a0,2(a1)
    bra.s   enable
vector:
    move.l  a0,$6C
enable:
    ori.w   #$0008,$FF8032
    move.w  #$2000,sr
; n = 255, 8 interrupts
    move.w  #255,d0
    moveq   #8,d1
    bsr.w   measure
    move.w  d2,$FF8026
    move.w  d3,$FF8028
; n = 15, 64 interrupts
    move.w  #15,d0
    moveq   #64,d1
    bsr.w   measure
    move.w  d2,$FF802A
    move.w  d3,$FF802C
; n = 0, for 2000 stopwatch counts
    clr.w   COUNT
    move.w  #0,$FF800C
    move.w  #0,$FF8030
    move.l  #400000,d4
idle:
    subq.l  #1,d4
    beq.s   idled
    move.w  $FF800C,d3
    andi.w  #$0FFF,d3
    cmpi.w  #2000,d3
    blo.s   idle
idled:
    move.w  COUNT,$FF802E
    move.b  #$AA,$FF800F
forever:
    bra.s   forever

; d0 the timer value, d1 the interrupts to wait for; returns d2 the count, d3 the stopwatch
measure:
    move.w  #0,$FF8030
    clr.w   COUNT
    move.w  #0,$FF800C
    move.w  d0,$FF8030
    move.l  #400000,d4
wait:
    subq.l  #1,d4
    beq.s   gave_up
    cmp.w   COUNT,d1
    bhi.s   wait
gave_up:
    move.w  $FF800C,d3
    move.w  COUNT,d2
    andi.w  #$0FFF,d3
    move.w  #0,$FF8030
    rts
