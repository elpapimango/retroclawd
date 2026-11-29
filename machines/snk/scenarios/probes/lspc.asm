; assemble: rcasm --cpu 68000 lspc.asm
; lspc: a measuring program for the Neo Geo, run in this machine and in FinalBurn Neo (a patched Cyber-Lip, built by
; build_probe.py: USER at $122 and the level 1/2 vectors point here). It records, in work RAM at $100000:
;   $00.w  $AAAA when done
;   $02.w  vertical blank interrupts taken      $04.w timer interrupts taken     $06.w timer phase (0, 1, 2)
;   $10    16 words: REG_LSPCMODE read first thing in the vertical blank handler (raster line in bits 15-7)
;   $3E.w  REG_LSPCMODE just before the REG_TIMERLOW write of phase 1
;   $40    16 words: the timer handler's REG_LSPCMODE, phase 1 (enable, load on the low write, repeat; 30 lines)
;   $80    16 words: phase 2 (enable, reload at the vertical blank, no repeat; 10 lines)
;   $C0    4 x 4 words: the BIOS checksum loop (20000 bytes), each as start vblank count, start REG_LSPCMODE, end count,
;          end REG_LSPCMODE: (a) code in P ROM reading the BIOS ROM, (b) code in P ROM reading P ROM, (c) code in P ROM
;          reading work RAM, (d) code in work RAM reading the BIOS ROM
    .opt autobranch

WD      = $300001
SWPROM  = $3A0013
LSPC    = $3C0006
TIMERHI = $3C0008
TIMERLO = $3C000A
IRQACK  = $3C000C
RES     = $100000
MARK    = $10F000                   ; $5AA5 once the program has started (the BIOS RAM test leaves other values)
GAMEVBL = $2296                     ; Cyber-Lip's own handlers (run_probe.py checks them): the BIOS needs them until USER
GAMETIM = $2408
LOOPRAM = $102000
COUNT   = 20000

    .org $7C000
start:
    move.w  #$2700,sr
    lea     $10F300,sp
    move.b  d0,SWPROM               ; the cartridge's vectors
    lea     RES,a0
    move.w  #63,d0
@clear:
    clr.l   (a0)+
    dbf     d0,@clear
    move.w  #0,LSPC                 ; timer off
    move.w  #7,IRQACK
    move.w  #$5AA5,MARK
    move.w  #$2000,sr

; phase 0: sixteen vertical blanks
@p0:
    move.b  d0,WD
    cmpi.w  #16,RES+2
    blo.s   @p0

; phase 1: a 30-line period loaded by the low write, repeating
    bsr     waitvbl
    move.w  #1,RES+6
    move.w  #$00B0,LSPC
    move.w  #0,TIMERHI
    move.w  LSPC,RES+$3E
    move.w  #30*384,TIMERLO
@p1:
    move.b  d0,WD
    cmpi.w  #16,RES+4
    blo.s   @p1
    move.w  #0,LSPC
    move.w  #2,IRQACK

; phase 2: 10 lines from the reload at the vertical blank, once a frame
    bsr     waitvbl
    clr.w   RES+4
    move.w  #2,RES+6
    move.w  #0,TIMERHI
    move.w  #10*384,TIMERLO         ; bit 5 clear: only the reload value
    move.w  #$0050,LSPC
@p2:
    move.b  d0,WD
    cmpi.w  #16,RES+4
    blo.s   @p2
    move.w  #0,LSPC
    move.w  #2,IRQACK
    move.w  #0,RES+6

; the loops
    lea     loop,a0                 ; copy the loop to work RAM for (d)
    lea     LOOPRAM,a1
    move.w  #(loopend-loop)/2-1,d0
@copy:
    move.w  (a0)+,(a1)+
    dbf     d0,@copy
    lea     RES+$C0,a2
    lea     $C00000,a1
    lea     loop,a3
    bsr     timed
    lea     $000000,a1
    lea     loop,a3
    bsr     timed
    lea     $101000,a1
    lea     loop,a3
    bsr     timed
    lea     $C00000,a1
    lea     LOOPRAM,a3
    bsr     timed
    move.w  #$AAAA,RES
@done:
    move.b  d0,WD
    bra.s   @done

; one timed loop: a1 the data, a3 the code, a2 where the four words go
timed:
    bsr     waitvbl
    move.w  RES+2,(a2)+
    move.w  LSPC,(a2)+
    move.l  #COUNT,d7
    moveq   #0,d0
    jsr     (a3)
    move.w  RES+2,(a2)+
    move.w  LSPC,(a2)+
    rts

; the BIOS's checksum loop (its own sum at $C11C4E)
loop:
    move.b  d0,WD
    add.b   (a1)+,d0
    subq.l  #1,d7
    bne.s   loop
    rts
loopend:

; waits for the next vertical blank interrupt
waitvbl:
    move.w  RES+2,d1
@w:
    move.b  d0,WD
    cmp.w   RES+2,d1
    beq.s   @w
    rts

; level 1: the vertical blank
vblank:
    cmpi.w  #$5AA5,MARK
    bne     gamevbl
    move.w  d0,-(sp)
    move.w  LSPC,d0
    movem.l d1/a0,-(sp)
    move.w  RES+2,d1
    cmpi.w  #16,d1
    bhs.s   @skip
    lea     RES+$10,a0
    add.w   d1,d1
    move.w  d0,0(a0,d1.w)
@skip:
    addq.w  #1,RES+2
    move.w  #4,IRQACK
    move.b  d0,WD
    movem.l (sp)+,d1/a0
    move.w  (sp)+,d0
    rte

; level 2: the timer
timer:
    cmpi.w  #$5AA5,MARK
    bne     gametim
    move.w  d0,-(sp)
    move.w  LSPC,d0
    movem.l d1/a0,-(sp)
    move.w  RES+4,d1
    cmpi.w  #16,d1
    bhs.s   @tskip
    lea     RES+$40,a0
    cmpi.w  #2,RES+6
    bne.s   @one
    lea     RES+$80,a0
@one:
    add.w   d1,d1
    move.w  d0,0(a0,d1.w)
@tskip:
    addq.w  #1,RES+4
    move.w  #2,IRQACK
    movem.l (sp)+,d1/a0
    move.w  (sp)+,d0
    rte

gamevbl:
    jmp     GAMEVBL
gametim:
    jmp     GAMETIM
