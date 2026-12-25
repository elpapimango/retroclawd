; blend.s: the picture of layers.s in the scenes of special priority and translucency, 40 frames each.
FRAMES = 40
    .include "layers.inc"
scenes:
    dc.w    0,$06e4,$146f   ; special priority, area by the colour code's lowest bit
    dc.w    0,$06e4,$106f   ; the same by the palette colour's lowest bit
    dc.w    0,$24e4,$1e6f   ; translucent by the code: with the second page
    dc.w    0,$24e4,$1d6f   ; with text or sprites
    dc.w    0,$24e4,$1f6f   ; with both
    dc.w    0,$06e4,$1e6f   ; the same three with the graphics behind
    dc.w    0,$06e4,$1d6f
    dc.w    0,$06e4,$1f6f
    dc.w    0,$24e4,$1a6f   ; translucent by the palette colour
    dc.w    0,$24e4,$196f
    dc.w    -1
