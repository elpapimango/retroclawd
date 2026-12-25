setup:  lea     $C00011,a1              ; the console's own sound off
        move.b  #$9F,(a1)
        move.b  #$BF,(a1)
        move.b  #$DF,(a1)
        move.b  #$FF,(a1)
        rts
finish: lea     $C00011,a1              ; 440 Hz, full volume
        move.b  #$8E,(a1)
        move.b  #$0F,(a1)
        move.b  #$90,(a1)
        rts
