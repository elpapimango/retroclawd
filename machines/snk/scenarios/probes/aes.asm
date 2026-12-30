; assemble: rcasm --cpu 68000 aes.asm
; aes: what the console (AES) and the board (MVS) answer at the registers that differ, run by run_probe.py with `--aes` and
; without. It records, in work RAM at $100000:
;   $00.w  $AAAA when done
;   $02.b  REG_STATUS_B ($380000)      $03.b  REG_STATUS_A ($320001), both ORed over 200000 reads
;   $04.b  the same two ANDed ($04, $05)
;   $06.b  REG_DIPSW ($300001)         $07.b  $300081
;   $08.w  $D00000 read, $0A.w after $1234 was written there (unlocked), $0C.w $D08000 read
    .opt autobranch

WD      = $300001
SWPROM  = $3A0013
SRAMUNLOCK = $3A001D
LSPC    = $3C0006
IRQACK  = $3C000C
RES     = $100000

    .org $7C000
start:
    move.w  #$2700,sr
    lea     $10F300,sp
    move.b  d0,SWPROM
    lea     RES,a0
    move.w  #63,d0
@clear:
    clr.l   (a0)+
    dbf     d0,@clear
    move.w  #0,LSPC
    move.w  #7,IRQACK
    moveq   #0,d1
    moveq   #0,d2
    moveq   #-1,d3
    moveq   #-1,d4
    move.l  #200000,d5
@reads:
    move.b  d0,WD
    move.b  $380000,d0
    or.b    d0,d1
    and.b   d0,d3
    move.b  $320001,d0
    or.b    d0,d2
    and.b   d0,d4
    subq.l  #1,d5
    bne.s   @reads
    move.b  d1,RES+2
    move.b  d2,RES+3
    move.b  d3,RES+4
    move.b  d4,RES+5
    move.b  WD,RES+6
    move.b  $300081,RES+7
    move.b  d0,SRAMUNLOCK
    move.w  $D00000,RES+8
    move.w  #$1234,$D00000
    move.w  $D00000,RES+10
    move.w  $D08000,RES+12
    move.w  #$AAAA,RES
@done:
    move.b  d0,WD
    bra.s   @done

vblank:
    move.w  #4,IRQACK
    rte
timer:
    move.w  #2,IRQACK
    rte
