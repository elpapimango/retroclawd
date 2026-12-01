; wram_sub.s: the sub-CPU half of the `wram` Mega-CD probe: what a main-CPU write of DMNA does in 1M mode (fact C8). The sub
; switches word RAM to 1M mode (MODE, bit 2 of $FF8003) and the two CPUs take turns through their flags ($FF800E is the main
; CPU's, $FF800F the sub's): after each of the main CPU's DMNA writes the sub reads $FF8003, toggles RET (bit 0) and reads
; it again. Status words ($FF8020, the main CPU's $A12020), low bytes:
;   $20  $FF8003 in 1M mode before anything
;   $22  $FF8003 after the main CPU wrote DMNA = 0      $24  after the sub toggled RET
;   $26  $FF8003 after the main CPU wrote DMNA = 1      $28  after the sub toggled RET
; A wait gives up after 2000000 polls.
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
    move.b  $FF8003,d0
    bset    #2,d0
    move.b  d0,$FF8003
    moveq   #0,d0
    move.b  $FF8003,d0
    move.w  d0,$FF8020
    move.b  #$01,$FF800F            ; 1M mode is on
    moveq   #$01,d1
    bsr.w   await
    moveq   #0,d0
    move.b  $FF8003,d0
    move.w  d0,$FF8022
    bchg    #0,$FF8003
    moveq   #0,d0
    move.b  $FF8003,d0
    move.w  d0,$FF8024
    move.b  #$02,$FF800F
    moveq   #$02,d1
    bsr.w   await
    moveq   #0,d0
    move.b  $FF8003,d0
    move.w  d0,$FF8026
    bchg    #0,$FF8003
    moveq   #0,d0
    move.b  $FF8003,d0
    move.w  d0,$FF8028
    move.b  #$AA,$FF800F
forever:
    bra.s   forever

; waits until the main CPU's flag is d1
await:
    move.l  #2000000,d4
@poll:
    cmp.b   $FF800E,d1
    beq.s   @done
    subq.l  #1,d4
    bne.s   @poll
@done:
    rts
