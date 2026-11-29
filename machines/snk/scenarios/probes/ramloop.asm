; assemble: rcasm --cpu 68000 ramloop.asm
; ramloop: times the BIOS's RAM test loops (`sp-s3` at $C12114/$C12122) and variants of the read loop with one instruction
; left out, over 2048 words of work RAM, in this machine and in FinalBurn Neo (run_probe.py). Work RAM at $100000:
;   $00.w  $AAAA when done        $02.w vertical blank interrupts taken
;   $10    per case 7 words: start vblank count, start REG_LSPCMODE, end vblank count, end REG_LSPCMODE, final d7, final a0
;          cases: write, read, read without bne.w, then the watchdog write and dbf with only move.w (a0),d1,
;          addq.l #2,a0, cmp.w d0,d1, addq.w #2,a0, lea 2(a0),a0
; Each loop fits in one frame (both counts equal): its length in lines is the end line minus the start line, plus 264 when
; negative (line = REG_LSPCMODE >> 7). FinalBurn Neo, 2026-11-29: write 69, read 133, read without bne.w 101, addq.l 69,
; addq.w 59, the others 69 or 59 as the 68000 manual gives; addq.l #,An at 8 clocks matches (fact: rc-mc68000 0.1.1).
    .opt autobranch

WD      = $300001
SWPROM  = $3A0013
LSPC    = $3C0006
IRQACK  = $3C000C
RES     = $100000
MARK    = $10F000
GAMEVBL = $2296
GAMETIM = $2408
AREA    = $102000
COUNT   = 2047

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
    move.w  #$5AA5,MARK
    move.w  #$2000,sr
    lea     RES+$10,a3
    lea     WD,a2
    move.w  #$5555,d0
    lea     cwrite,a4
    bsr     timed
    lea     cread,a4
    bsr     timed
    lea     cnobne,a4
    bsr     timed
    lea     conlyread,a4
    bsr     timed
    lea     conlyaddql,a4
    bsr     timed
    lea     conlycmp,a4
    bsr     timed
    lea     conlyaddqw,a4
    bsr     timed
    lea     conlylea,a4
    bsr     timed
    move.w  #$AAAA,RES
@done:
    move.b  d0,WD
    bra.s   @done

timed:
    bsr     waitvbl
    move.w  RES+2,(a3)+
    move.w  LSPC,(a3)+
    lea     AREA,a0
    move.w  #COUNT,d7
    jsr     (a4)
    move.w  LSPC,d2
    move.w  RES+2,(a3)+
    move.w  d2,(a3)+
    move.w  d7,(a3)+
    move.l  a0,(a3)+
    rts

cwrite:
    move.b  d0,(a2)
    move.w  d0,(a0)+
    dbf     d7,cwrite
    rts
cread:
    move.b  d0,(a2)
    move.w  (a0),d1
    cmp.w   d0,d1
    bne.w   fail
    addq.l  #2,a0
    dbf     d7,cread
    rts
cnobne:
    move.b  d0,(a2)
    move.w  (a0),d1
    cmp.w   d0,d1
    addq.l  #2,a0
    dbf     d7,cnobne
    rts
conlyread:
    move.b  d0,(a2)
    move.w  (a0),d1
    dbf     d7,conlyread
    rts
conlyaddql:
    move.b  d0,(a2)
    addq.l  #2,a0
    dbf     d7,conlyaddql
    rts
conlycmp:
    move.b  d0,(a2)
    cmp.w   d0,d1
    dbf     d7,conlycmp
    rts
conlyaddqw:
    move.b  d0,(a2)
    addq.w  #2,a0
    dbf     d7,conlyaddqw
    rts
conlylea:
    move.b  d0,(a2)
    lea     2(a0),a0
    dbf     d7,conlylea
    rts
fail:
    move.w  #$DEAD,RES+4
    rts

waitvbl:
    move.w  RES+2,d1
@w:
    move.b  d0,WD
    cmp.w   RES+2,d1
    beq.s   @w
    rts

vblank:
    cmpi.w  #$5AA5,MARK
    bne     gamevbl
    addq.w  #1,RES+2
    move.w  #4,IRQACK
    rte
timer:
    cmpi.w  #$5AA5,MARK
    bne     gametim
    move.w  #2,IRQACK
    rte
gamevbl:
    jmp     GAMEVBL
gametim:
    jmp     GAMETIM
