; layers.s: text, two graphic pages and sprites on one screen, shown in SCENES settings of the video controller's three registers, 100 frames
; each. The scenes ask for the order of the layers and of the graphic pages, translucency, special priority, and the 256 and 65536 colour modes.
FRAMES = 100
    .include "layers.inc"
scenes:
    dc.w    0,$06e4,$006f   ; sprites, text, graphics; page 0 first
    dc.w    0,$24e4,$006f   ; graphics, text, sprites
    dc.w    0,$18e4,$006f   ; graphics, sprites, text
    dc.w    0,$12e4,$006f   ; text, graphics... sprites 1, text 0, graphics 2
    dc.w    0,$06e1,$006f   ; page 1 first
    dc.w    0,$24e4,$1a6f   ; translucent: with the second page, area by the lowest bit
    dc.w    0,$24e4,$1b6f   ; and text
    dc.w    0,$24e4,$196f   ; with text or sprites only
    dc.w    0,$06e4,$146f   ; special priority by the lowest bit
    dc.w    1,$06e4,$006f   ; 256 colours
    dc.w    3,$06e4,$006f   ; 65536 colours
    dc.w    3,$24e4,$006f
    dc.w    -1
