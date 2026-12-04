; p00_exec.s: proves the probe toolchain. Boot-block code (position independent): switches the OS off, writes $DEADBEEF to
; $40000 and VHPOSR to $40004 (chip RAM), then loops.
    .org $0
    move.w  #$7fff,$dff09a      ; INTENA: all interrupts off
    move.w  #$7fff,$dff096      ; DMACON: all DMA off
    move.l  #$deadbeef,$40000
    move.w  $dff006,$40004      ; VHPOSR
done:
    bra.s   done
