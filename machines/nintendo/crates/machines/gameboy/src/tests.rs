use super::*;

/// A cartridge of `kind` whose program starts at `$150`.
fn rom(kind: u8, banks: usize, code: &[u8]) -> Vec<u8> {
    let mut rom = vec![0; banks * 0x4000];
    for (i, bank) in rom.chunks_mut(0x4000).enumerate() {
        bank[0x3FFF] = i as u8;
        bank[0x3FFE] = (i >> 8) as u8;
    }
    rom[0x100..0x104].copy_from_slice(&[0x00, 0xC3, 0x50, 0x01]);
    (rom[0x147], rom[0x149]) = (kind, 3);
    rom[0x150..0x150 + code.len()].copy_from_slice(code);
    rom
}

fn machine(code: &[u8]) -> GameBoy {
    GameBoy::new(Model::GameBoy, rom(0, 2, code), None).unwrap()
}

const LOOP: [u8; 2] = [0x18, 0xFE];

#[test]
fn a_frame_is_70224_clocks() {
    let mut m = machine(&LOOP);
    m.run_frame();
    let mut clocks = 0;
    for _ in 0..60 {
        loop {
            let (c, done) = m.step();
            clocks += c;
            if done {
                break;
            }
        }
    }
    assert!((i64::from(clocks) - 60 * 70_224).abs() < 16, "{clocks}");
}

#[test]
fn the_divider_and_timer_count_at_their_rates() {
    for (tac, clocks) in [(4u8, 1024u32), (5, 16), (6, 64), (7, 256)] {
        let mut m = machine(&LOOP);
        m.sys.write_high(0x04, 0);
        m.sys.write_high(0x07, tac);
        for _ in 0..clocks / 4 * 100 {
            m.sys.cycle();
        }
        assert_eq!(
            (m.sys.io.tima, m.sys.read_high(0x04)),
            (100, ((clocks * 100) >> 8) as u8),
            "{tac}"
        );
    }
    // it runs over to TMA a cycle later, with an interrupt
    let mut m = machine(&LOOP);
    m.sys.write_high(0x0F, 0);
    m.sys.write_high(0x04, 0);
    for (r, v) in [(0x06, 0x80), (0x05, 0xFF), (0x07, 5)] {
        m.sys.write_high(r, v);
    }
    let mut seen = Vec::new();
    for _ in 0..6 {
        m.sys.cycle();
        seen.push((m.sys.io.tima, m.sys.io.requested & TIMER != 0));
    }
    assert_eq!(
        seen[2..6],
        [(0xFF, false), (0, false), (0x80, true), (0x80, true)]
    );
    // a write to the divider while its bit is up counts one
    let mut m = machine(&LOOP);
    m.sys.write_high(0x07, 5);
    m.sys.io.div = 8;
    m.sys.write_high(0x04, 0);
    assert_eq!(m.sys.io.tima, 1);
}

#[test]
fn a_line_goes_through_its_modes() {
    let mut m = machine(&LOOP);
    m.run_frame();
    while m.sys.ppu.ly != 1 {
        m.sys.ppu.run(1);
    }
    let mut lengths = [0; 4];
    while m.sys.ppu.ly == 1 {
        lengths[usize::from(m.sys.ppu.mode())] += 1;
        m.sys.ppu.run(1);
    }
    assert_eq!(lengths, [204, 0, 80, 172]);
}

#[test]
fn background_window_and_sprites_are_drawn_in_their_order() {
    let mut m = machine(&LOOP);
    let p = &mut m.sys.ppu;
    p.write_lcdc(0);
    // tile 1: colour 1; tile 2: colour 2; tile 3: colour 3 in its left half only
    for row in 0..8 {
        p.vram[16 + row * 2] = 0xFF;
        p.vram[32 + row * 2 + 1] = 0xFF;
        p.vram[48 + row * 2] = 0xF0;
        p.vram[48 + row * 2 + 1] = 0xF0;
    }
    p.vram[0x1800..0x1C00].fill(1);
    p.vram[0x1C00..0x2000].fill(2);
    (p.bgp, p.obp, p.wy, p.wx) = (0b11_10_01_00, [0b11_10_01_00, 0], 100, 7 + 80);
    p.oam[..12].copy_from_slice(&[16, 8, 3, 0, 16, 28, 3, 0x20, 16, 48, 3, 0x80]);
    p.write_lcdc(0xF3);
    m.run_frame();
    m.run_frame();
    let picture = m.sys.ppu.picture();
    let at = |x: usize, y: usize| picture[(y * WIDTH + x) * 3];
    assert_eq!(
        [at(0, 0), at(3, 0), at(4, 0), at(0, 8)],
        [0, 0, 0xAD, 0xAD],
        "a sprite at the corner"
    );
    assert_eq!(
        [at(20, 0), at(24, 0), at(27, 0), at(28, 0)],
        [0xAD, 0, 0, 0xAD],
        "mirrored"
    );
    assert_eq!(at(40, 0), 0xAD, "behind a colour that is not 0");
    assert_eq!(
        [at(79, 100), at(80, 100), at(80, 99), at(159, 143)],
        [0xAD, 0x52, 0xAD, 0x52],
        "the window"
    );
}

#[test]
fn the_sprite_dma_copies_160_bytes_and_shuts_the_table_meanwhile() {
    let mut m = machine(&LOOP);
    m.sys.ppu.write_lcdc(0);
    for (i, b) in m.sys.io.ram[..160].iter_mut().enumerate() {
        *b = i as u8 ^ 0x5A;
    }
    m.sys.write_high(0x46, 0xC0);
    for _ in 0..100 {
        m.sys.cycle();
    }
    assert_eq!(m.sys.load(0xFE00), 0xFF);
    for _ in 0..61 {
        m.sys.cycle();
    }
    assert_eq!([m.sys.load(0xFE00), m.sys.load(0xFE9F)], [0x5A, 159 ^ 0x5A]);
}

#[test]
fn the_joypad_shows_the_selected_half_and_interrupts() {
    let mut m = machine(&LOOP);
    m.sys.write_high(0x0F, 0);
    m.sys.write_high(0x00, 0x10);
    assert!(m.key("Joy1Left", true) && !m.key("Joy2A", true) && !m.key("Joy1C", true));
    assert_eq!((m.sys.read_high(0), m.sys.io.requested), (0xDF, 0));
    m.key("Joy1Start", true);
    assert_eq!((m.sys.read_high(0), m.sys.io.requested), (0xD7, JOYPAD));
    m.sys.write_high(0x00, 0x20);
    assert_eq!(m.sys.read_high(0), 0xED);
}

#[test]
fn the_bank_chips_switch_as_documented() {
    let bank =
        |c: &Cart, a: u16| u16::from_le_bytes([c.read_rom(a | 0x3FFF), c.read_rom(a | 0x3FFE)]);
    let mut c = Cart::new(rom(0x03, 128, &[])).unwrap();
    for (writes, want) in [
        (&[(0x2000u16, 0u8)][..], (0, 1)),
        (&[(0x2000, 0x12), (0x4000, 2)], (0, 0x52)),
        (&[(0x6000, 1)], (0x40, 0x52)),
        (&[(0x2000, 0x20)], (0x40, 0x41)),
    ] {
        for (a, v) in writes {
            c.write_rom(*a, *v);
        }
        assert_eq!((bank(&c, 0), bank(&c, 0x4000)), want);
    }
    assert_eq!(c.read_ram(0xA000), 0xFF);
    c.write_rom(0, 0x0A);
    c.write_ram(0xA000, 0x33);
    c.write_rom(0x4000, 1);
    assert_eq!(c.read_ram(0xA000), 0);
    let mut c = Cart::new(rom(0x1B, 512, &[])).unwrap();
    c.write_rom(0x2000, 0);
    assert_eq!(bank(&c, 0x4000), 0);
    c.write_rom(0x3000, 1);
    c.write_rom(0x2000, 0x23);
    assert_eq!(bank(&c, 0x4000), 0x123);
    let mut c = Cart::new(rom(0x06, 16, &[])).unwrap();
    c.write_rom(0x2100, 5);
    c.write_rom(0x2000, 0x0A);
    c.write_ram(0xA201, 0xAB);
    assert_eq!((bank(&c, 0x4000), c.read_ram(0xA001)), (5, 0xFB));
    assert!(Cart::new(rom(0xFC, 2, &[])).is_err_and(|e| e.contains("Camera")));
    assert!(Cart::new(rom(0x77, 2, &[])).is_err() && Cart::new(vec![0; 100]).is_err());
}

#[test]
fn the_calendar_counts_and_is_kept_with_the_battery() {
    let mut c = Cart::new(rom(0x10, 4, &[])).unwrap();
    let set = |c: &mut Cart, r: u8, v: u8| {
        c.write_rom(0x4000, r);
        c.write_ram(0xA000, v);
    };
    let get = |c: &mut Cart, r: u8| {
        c.write_rom(0x6000, 0);
        c.write_rom(0x6000, 1);
        c.write_rom(0x4000, r);
        c.read_ram(0xA000)
    };
    c.write_rom(0, 0x0A);
    for (r, v) in [(8, 59), (9, 59), (10, 23), (11, 255), (12, 1)] {
        set(&mut c, r, v);
    }
    for _ in 0..CLOCK_HZ / 4 {
        c.tick(4);
    }
    assert_eq!(
        [8, 9, 10, 11, 12].map(|r| get(&mut c, r)),
        [0, 0, 0, 0, 0x80]
    );
    set(&mut c, 9, 7);
    let file = c.saved().unwrap();
    assert_eq!(file.len(), 0x8005);
    let mut other = Cart::new(rom(0x10, 4, &[])).unwrap();
    other.restore(&file);
    other.write_rom(0, 0x0A);
    assert_eq!(get(&mut other, 9), 7);
}

/// How often the left output rises through zero in a second.
fn pitch(m: &mut GameBoy) -> usize {
    m.sys.sound[0].take();
    for _ in 0..60 {
        m.run_frame();
    }
    let s = m.sys.sound[0].take();
    s.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count()
}

#[test]
fn the_channels_play_their_pitches_and_stop_after_their_length() {
    let mut m = machine(&LOOP);
    for (r, v) in [
        (0x26, 0),
        (0x26, 0x80),
        (0x24, 0x77),
        (0x25, 0xFF),
        (0x16, 0x80),
        (0x17, 0xF0),
        (0x18, 0xD6),
        (0x19, 0x86),
    ] {
        m.sys.write_high(r, v);
    }
    let hz = pitch(&mut m);
    assert!(
        (438..=443).contains(&hz),
        "{hz}: 131072 / (2048 - 1750) is 440"
    );
    // the wave channel an octave lower at the same setting
    m.sys.write_high(0x17, 0);
    for i in 0..16 {
        m.sys.write_high(0x30 + i, if i < 8 { 0xFF } else { 0 });
    }
    for (r, v) in [(0x1A, 0x80), (0x1C, 0x20), (0x1D, 0xD6), (0x1E, 0x86)] {
        m.sys.write_high(r, v);
    }
    let hz = pitch(&mut m);
    assert!((218..=222).contains(&hz), "{hz}");
    // 64 steps of a 256th of a second
    for (r, v) in [(0x1A, 0), (0x17, 0xF0), (0x16, 0x80), (0x19, 0xC6)] {
        m.sys.write_high(r, v);
    }
    assert_eq!(m.sys.read_high(0x26) & 2, 2);
    for _ in 0..16 {
        m.run_frame();
    }
    assert_eq!(m.sys.read_high(0x26) & 2, 0);
}

fn color(code: &[u8]) -> GameBoy {
    let mut r = rom(0, 2, code);
    r[0x143] = 0x80;
    GameBoy::new(Model::Color, r, None).unwrap()
}

#[test]
fn the_color_doubles_its_speed_and_switches_its_banks() {
    // ld a,1; ldh ($4D),a; stop; jr $
    let mut m = color(&[0x3E, 1, 0xE0, 0x4D, 0x10, 0, 0x18, 0xFE]);
    m.run_frame();
    assert_eq!(m.sys.read_high(0x4D), 0xFE);
    m.run_frame();
    let mut steps = 0;
    while !m.step().1 {
        steps += 1;
    }
    assert!(
        (11_700..11_710).contains(&steps),
        "{steps}: twice as many jumps of twelve clocks in a frame"
    );
    m.sys.store(0xD000, 1);
    m.sys.write_high(0x70, 2);
    m.sys.store(0xD000, 2);
    m.sys.write_high(0x70, 0);
    assert_eq!(
        (
            m.sys.peek(0xD000),
            m.sys.io.ram[0x1000],
            m.sys.io.ram[0x2000]
        ),
        (1, 1, 2)
    );
}

#[test]
fn the_color_copies_to_its_video_memory_at_once_or_a_block_a_line() {
    let mut m = color(&LOOP);
    m.sys.ppu.write_lcdc(0);
    for (i, b) in m.sys.io.ram[..0x100].iter_mut().enumerate() {
        *b = i as u8;
    }
    let set = |m: &mut GameBoy, length: u8| {
        for (r, v) in [
            (0x51, 0xC0),
            (0x52, 0),
            (0x53, 0),
            (0x54, 0),
            (0x55, length),
        ] {
            m.sys.write_high(r, v);
        }
    };
    set(&mut m, 1);
    assert_eq!(
        (
            m.sys.ppu.vram[0x1F],
            m.sys.ppu.vram[0x20],
            m.sys.read_high(0x55)
        ),
        (0x1F, 0, 0xFF)
    );
    m.sys.ppu.vram[..0x100].fill(0xEE);
    m.sys.ppu.write_lcdc(0x80);
    m.sys.ppu.hblank = false;
    set(&mut m, 0x83);
    let mut lines = Vec::new();
    while m.sys.read_high(0x55) != 0xFF {
        let before = m.sys.io.hdma_left;
        m.step();
        if m.sys.io.hdma_left != before {
            lines.push(m.sys.ppu.ly);
        }
    }
    assert_eq!(
        (lines, m.sys.ppu.vram[0x3F], m.sys.ppu.vram[0x40]),
        (vec![0, 1, 2, 3], 0x3F, 0xEE)
    );
}

#[test]
fn a_state_resumes_exactly_and_bad_ones_are_refused() {
    // ld hl,$C000; loop: inc (hl); inc l; jr loop
    let code = [0x21, 0x00, 0xC0, 0x34, 0x2C, 0x18, 0xFC];
    let mut m = machine(&code);
    m.run_frame();
    let saved = m.save_state();
    m.run_frame();
    let later = m.save_state();
    m.load_state(&saved).unwrap();
    m.run_frame();
    assert!(m.save_state() == later);
    assert!(machine(&LOOP).load_state(&saved).is_err() && color(&code).load_state(&saved).is_err());
    for n in (0..saved.len()).step_by(997) {
        assert!(m.load_state(&saved[..n]).is_err());
    }
}
