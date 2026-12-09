//! Everything the sprites and playfields put out, folded into one number over thousands of random register states. It pins the
//! behaviour while the sprite path is made faster: the number was taken from the code before the change. A change that is
//! meant to alter a picture or CLXDAT gets a new number.

use denise::Denise;

struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn word(&mut self) -> u16 {
        self.next() as u16
    }
}

#[test]
fn the_output_is_unchanged() {
    let mut r = Random(0x9E37_79B9_7F4A_7C15);
    let mut digest = 0xCBF2_9CE4_8422_2325u64;
    let mut mix = |v: u64| digest = (digest ^ v).wrapping_mul(0x0100_0000_01B3);
    let mut d = Denise::new();
    let (mut drawn, mut collisions) = (0u32, 0u32);
    for line in 0..3000 {
        // how many sprites take part: often none, which is the case being made faster
        let sprites = [0u64, 0, 1, 2, 8][r.below(5) as usize];
        if line % 7 == 0 {
            d.set_aga(r.below(2) == 0);
            d.set_sprite_window_clip(r.below(2) == 0);
        }
        // planes 0-6, hires, dual playfield, enhanced features
        let planes = r.below(7) as u16;
        let flags = (r.word() & 0x8400) | u16::from(r.below(4) == 0);
        d.write_bplcon0(planes << 12 | flags | 0x0200);
        d.write_bplcon1(r.word() & 0x00FF);
        d.write_bplcon2(r.word() & 0x007F);
        d.write_bplcon3(r.word() & 0x0022);
        d.write_clxcon(r.word());
        for i in 0..32 {
            d.write_color(i, r.word() & 0x0FFF);
        }
        for n in 0..8 {
            if (n as u64) < sprites {
                // horizontal start inside the stretch of the line that is drawn below
                d.write_sprite(n, 1, r.word() & 0x0081);
                d.write_sprite(n, 0, 20 + r.below(50) as u16);
                d.write_sprite(n, 3, r.word());
                d.write_sprite(n, 2, r.word() & r.word());
            } else {
                d.write_sprite(n, 1, r.word() & 0x0080);
            }
        }
        d.set_vertical_window(r.below(5) != 0);
        d.start_line();
        for clock in 0..96u32 {
            if clock % 8 == 0 && r.below(3) != 0 {
                for pl in 0..planes as u8 {
                    d.feed_bitplane_word(pl, r.word());
                }
            }
            let inside = r.below(6) != 0;
            let display = [inside, inside, inside || r.below(2) == 0, inside];
            for rgb in d.colour_clock(display) {
                mix(u64::from(rgb[0]) << 16 | u64::from(rgb[1]) << 8 | u64::from(rgb[2]));
                drawn += 1;
            }
            if r.below(40) == 0 {
                let c = d.read_clxdat();
                collisions += u32::from(c != 0x8000);
                mix(u64::from(c));
            }
        }
        let c = d.read_clxdat();
        mix(u64::from(c));
    }
    // the test has to reach what it claims to pin
    assert!(
        drawn > 1_000_000 && collisions > 1000,
        "{drawn} {collisions}"
    );
    assert_eq!(digest, 0x9d58_ed36_40ae_eaeb, "digest {digest:#018x}");
}
