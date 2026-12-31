use super::*;

/// A 32 KB ROM of NOPs with the given bytes placed at the given addresses.
fn rom(parts: &[(usize, &[u8])]) -> Vec<u8> {
    let mut r = vec![0u8; 0x8000];
    for (at, bytes) in parts {
        r[*at..*at + bytes.len()].copy_from_slice(bytes);
    }
    r
}

/// A machine as it is at power on.
fn power_on(rom: Vec<u8>) -> Sms {
    Sms::new(Config {
        model: Model::MasterSystem,
        region: Region::Export,
        tv: Tv::Ntsc,
        rom,
        bios: None,
    })
    .unwrap()
}

/// A machine whose first RAM byte is cleared, for the programs that use `$C000` as a scratch byte.
fn machine(rom: Vec<u8>) -> Sms {
    let mut m = power_on(rom);
    m.sys.ram[0] = 0;
    m
}

/// The program that turns the display and the frame interrupt on and counts frame interrupts in RAM `$C000`.
fn frame_counter() -> Vec<u8> {
    rom(&[
        (
            0,
            &[
                0xF3, // di
                0x31, 0xF0, 0xDF, // ld sp,$DFF0
                0x3E, 0x60, 0xD3, 0xBF, 0x3E, 0x81, 0xD3, 0xBF, // register 1 = $60
                0xFB, // ei
                0x18, 0xFE, // jr $
            ],
        ),
        (
            0x38,
            &[
                0xF5, // push af
                0xDB, 0xBF, // in a,($BF): clears the flag
                0x3A, 0x00, 0xC0, 0x3C, 0x32, 0x00, 0xC0, // inc (ld/inc/ld) the counter
                0xF1, 0xFB, 0xC9, // pop af, ei, ret
            ],
        ),
    ])
}

#[test]
fn one_frame_interrupt_a_frame() {
    let mut m = machine(frame_counter());
    // the first frame is the short one after power-on
    m.run_frame();
    m.sys.ram[0] = 0;
    for _ in 0..3 {
        m.run_frame();
    }
    assert_eq!(m.sys.ram[0], 3);
    for _ in 0..7 {
        m.run_frame();
    }
    assert_eq!(m.sys.ram[0], 10);
}

#[test]
fn a_status_poll_can_see_the_frame_flag_before_the_interrupt_takes_it() {
    let mut program = frame_counter();
    // clear the flag the machine powers on with, then ei
    program[12..15].copy_from_slice(&[0xDB, 0xBF, 0xFB]);
    program[15..21].copy_from_slice(&[0xDB, 0xBF, 0xA7, 0xF2, 0x0F, 0x00]); // loop: in a,($BF); and a; jp p,loop
    program[21..28].copy_from_slice(&[0x3E, 0x01, 0x32, 0x01, 0xC0, 0x18, 0xFE]); // ld a,1; ld ($C001),a; jr $
    let mut m = machine(program);
    m.sys.ram[1] = 0;
    for _ in 0..200 {
        m.run_frame();
    }
    assert_eq!(m.sys.ram[1], 1);
}

#[test]
fn a_frame_is_262_lines_of_228_clocks_on_ntsc_and_313_on_pal() {
    let mut m = machine(frame_counter());
    m.run_frame();
    let start = m.sys.cycles;
    m.run_frame();
    m.run_frame();
    let d = m.sys.cycles - start;
    // each frame ends in the instruction that crosses its last line: within one instruction of the exact length
    assert!((d as i64 - 2 * 59_736).abs() < 30, "{d}");
    assert_eq!(m.frame_cycles(), 59_736);
    let pal = Sms::new(Config {
        model: Model::MasterSystem,
        region: Region::Export,
        tv: Tv::Pal,
        rom: frame_counter(),
        bios: None,
    })
    .unwrap();
    assert_eq!(pal.frame_cycles(), 71_364);
}

#[test]
fn controller_ports_read_active_low() {
    let mut m = machine(rom(&[(
        0,
        &[
            0xDB, 0xDC, 0x32, 0x00, 0xC0, 0xDB, 0xDD, 0x32, 0x01, 0xC0, 0x76,
        ],
    )]));
    m.set_key("Joy1Up", true);
    m.set_key("Joy1B", true);
    m.set_key("Joy2Left", true);
    for _ in 0..6 {
        m.step();
    }
    assert_eq!(
        m.sys.ram[0], !0b0010_0001,
        "port A: up and button 2 pressed"
    );
    assert_eq!(m.sys.ram[1] & 0x0F, !0b0001 & 0x0F, "port B: left pressed");
}

#[test]
fn the_v_counter_follows_the_documented_table() {
    let mut m = machine(rom(&[]));
    let at = |m: &mut Sms, line| {
        m.sys.line = line;
        m.sys.v_counter()
    };
    assert_eq!(
        [
            at(&mut m, 0),
            at(&mut m, 0xDA),
            at(&mut m, 0xDB),
            at(&mut m, 261)
        ],
        [0, 0xDA, 0xD5, 0xFF]
    );
    let mut pal = Sms::new(Config {
        model: Model::MasterSystem,
        region: Region::Export,
        tv: Tv::Pal,
        rom: rom(&[]),
        bios: None,
    })
    .unwrap();
    assert_eq!(
        [at(&mut pal, 0xF2), at(&mut pal, 0xF3), at(&mut pal, 312)],
        [0xF2, 0xBA, 0xFF]
    );
}

#[test]
fn the_sega_mapper_is_driven_by_writes_to_the_top_of_ram() {
    let mut r = vec![0u8; 4 * cart::PAGE];
    for (p, chunk) in r.chunks_mut(cart::PAGE).enumerate() {
        chunk.fill(p as u8 + 0x10);
    }
    // ld a,3; ld ($FFFF),a; ld a,($8000); ld ($C000),a; halt
    r[..12].copy_from_slice(&[
        0x3E, 0x03, 0x32, 0xFF, 0xFF, 0x3A, 0x00, 0x80, 0x32, 0x00, 0xC0, 0x76,
    ]);
    let mut m = machine(r);
    for _ in 0..5 {
        m.step();
    }
    assert_eq!(m.sys.ram[0], 0x13);
    assert_eq!(
        m.sys.ram[0x1FFF], 3,
        "the write also landed in RAM, which mirrors at $E000"
    );
}

#[test]
fn the_pause_button_takes_the_nmi() {
    // the NMI handler at $66 stores a marker and returns
    let mut m = machine(rom(&[
        (0, &[0x18, 0xFE]),
        (0x66, &[0x3E, 0x99, 0x32, 0x00, 0xC0, 0xED, 0x45]),
    ]));
    m.set_key("Joy1Start", true);
    for _ in 0..8 {
        m.step();
    }
    assert_eq!(m.sys.ram[0], 0x99);
}

#[test]
fn the_psg_makes_sound_and_the_sound_is_a_frame_long() {
    // tone 0 period 1, volume 0: out ($7F),$81 / $00 / $90
    let mut m = machine(rom(&[(
        0,
        &[
            0x3E, 0x81, 0xD3, 0x7F, 0x3E, 0x04, 0xD3, 0x7F, 0x3E, 0x90, 0xD3, 0x7F, 0x18, 0xFE,
        ],
    )]));
    m.run_frame(); // the short first frame after power-on
    m.take_audio();
    m.run_frame();
    let a = m.take_audio();
    assert!((1590..=1610).contains(&a.len()), "{} samples", a.len());
    assert!(a.iter().any(|s| s.abs() > 0.01));
}

#[test]
fn a_state_resumes_bit_for_bit_and_a_bad_one_changes_nothing() {
    let mut a = machine(frame_counter());
    for _ in 0..4 {
        a.run_frame();
    }
    let blob = a.save_state();
    let mut b = machine(frame_counter());
    b.load_state(&blob).unwrap();
    for _ in 0..5 {
        a.run_frame();
        b.run_frame();
    }
    assert_eq!(a.sys.ram, b.sys.ram);
    assert_eq!(a.cpu, b.cpu);
    assert_eq!(a.take_audio(), b.take_audio());
    assert_eq!(a.render_rgb().2, b.render_rgb().2);
    let before = b.save_state();
    for bad in [vec![1, 2, 3], blob[..blob.len() - 1].to_vec(), {
        let mut x = blob.clone();
        let n = x.len();
        x[n / 2] ^= 0xFF;
        x
    }] {
        assert!(b.load_state(&bad).is_err());
        assert_eq!(
            b.save_state(),
            before,
            "a refused state leaves the machine alone"
        );
    }
    let mut other = machine(rom(&[(0, &[0x76])]));
    assert!(other.load_state(&blob).is_err(), "another cartridge");
}

#[test]
fn a_bios_is_mapped_until_the_program_turns_it_off() {
    let mut bios = vec![0xAA; 8192];
    // ld a,$A8; out ($3E),a; jp $0000: switch the BIOS off and jump into the cartridge
    bios[..7].copy_from_slice(&[0x3E, 0xA8, 0xD3, 0x3E, 0xC3, 0x00, 0x00]);
    let m = Sms::new(Config {
        model: Model::MasterSystem,
        region: Region::Export,
        tv: Tv::Ntsc,
        rom: rom(&[(0, &[0x76])]),
        bios: Some(bios),
    })
    .unwrap();
    let mut m = m;
    assert_eq!(m.sys.peek(0), 0x3E);
    for _ in 0..4 {
        m.step();
    }
    assert_eq!(
        m.sys.peek(0),
        0x76,
        "the cartridge shows after the BIOS is switched off"
    );
}

#[test]
fn the_game_gear_shows_its_window_and_reads_its_start_button() {
    let mut m = Sms::new(Config {
        model: Model::GameGear,
        region: Region::Export,
        tv: Tv::Ntsc,
        rom: rom(&[]),
        bios: None,
    })
    .unwrap();
    let (w, h, rgb) = m.render_rgb();
    assert_eq!((w, h, rgb.len()), (160, 144, 160 * 144 * 3));
    assert_eq!(m.sys.read_io(0) & 0x80, 0x80);
    m.set_key("Joy1Start", true);
    assert_eq!(m.sys.read_io(0) & 0x80, 0);
}

#[test]
fn the_game_gears_link_registers_read_back_and_survive_a_state() {
    let mut m = Sms::new(Config {
        model: Model::GameGear,
        region: Region::Export,
        tv: Tv::Ntsc,
        rom: rom(&[]),
        bios: None,
    })
    .unwrap();
    assert_eq!(m.sys.read_io(1), 0x7F, "all inputs at power on");
    m.sys.write_io(1, 0x22);
    assert_eq!(m.sys.read_io(1), 0x7F);
    m.sys.write_io(2, 0x00);
    assert_eq!(m.sys.read_io(1), 0x22, "outputs read what was written");
    m.sys.write_io(5, 0x3F);
    assert_eq!(m.sys.read_io(5), 0x38);
    let state = crate::state::save(&m);
    m.sys.write_io(5, 0);
    m.sys.write_io(1, 0);
    crate::state::load(&mut m, &state).unwrap();
    assert_eq!(
        (m.sys.read_io(1), m.sys.read_io(2), m.sys.read_io(5)),
        (0x22, 0x00, 0x38)
    );
}

#[test]
fn a_japanese_console_reads_low_from_a_th_output() {
    for (region, want) in [(Region::Export, 0xC0), (Region::Japan, 0x00)] {
        let mut m = power_on(rom(&[]));
        m.sys.region = region;
        m.sys.write_io(0x3F, 0xF5);
        assert_eq!(m.sys.read_io(0xDD) & 0xC0, want);
        m.sys.write_io(0x3F, 0xFF);
        assert_eq!(m.sys.read_io(0xDD) & 0xC0, 0xC0, "inputs read high");
    }
}

#[test]
fn the_v_counter_wraps_without_a_jump_in_the_ntsc_240_line_mode() {
    let mut m = power_on(rom(&[]));
    for (reg, value) in [(0u8, 0x06u8), (1, 0x68)] {
        m.sys.write_io(0xBF, value);
        m.sys.write_io(0xBF, 0x80 | reg);
    }
    assert_eq!(m.sys.vdp.height(), 240);
    for (line, want) in [(235, 0xEB), (241, 0xF1), (255, 0xFF), (256, 0), (261, 5)] {
        m.sys.line = line;
        assert_eq!(m.sys.v_counter(), want, "line {line}");
    }
}

#[test]
fn without_a_bios_the_stack_starts_where_the_bios_leaves_it() {
    let m = power_on(rom(&[]));
    assert_eq!(m.cpu.sp, 0xDFF0);
    assert_eq!(
        m.sys.ram[0], 0xA8,
        "the BIOS leaves its memory control copy in RAM"
    );
    let mut with = Sms::new(Config {
        model: Model::MasterSystem,
        region: Region::Export,
        tv: Tv::Ntsc,
        rom: rom(&[]),
        bios: Some(vec![0; 8192]),
    })
    .unwrap();
    assert_eq!(with.cpu.sp, 0, "the BIOS sets its own");
    with.reset();
    assert_eq!(with.cpu.sp, 0);
}

/// `ld a` from the V counter into `$C000`, the status into `$C001`, then a halt loop.
fn phase_probe() -> Vec<u8> {
    rom(&[(
        0,
        &[
            0xF3, 0xDB, 0x7E, 0x32, 0x00, 0xC0, 0xDB, 0xBF, 0x32, 0x01, 0xC0, 0x18, 0xFE,
        ],
    )])
}

#[test]
fn without_a_bios_the_processor_starts_inside_a_frame_with_the_frame_flag_set() {
    for (tv, line) in [(Tv::Ntsc, 159u8), (Tv::Pal, 132u8)] {
        let mut m = Sms::new(Config {
            model: Model::MasterSystem,
            region: Region::Export,
            tv,
            rom: phase_probe(),
            bios: None,
        })
        .unwrap();
        let start = m.sys.cycles;
        m.run_frame();
        assert_eq!(m.sys.ram[0], line, "V counter at the first instructions");
        assert_eq!(m.sys.ram[1] & 0x80, 0x80, "the frame flag is pending");
        let first = m.sys.cycles - start;
        let lines = u64::from(tv.lines() - u16::from(line));
        assert!(
            first.abs_diff(lines * u64::from(LINE_CYCLES)) < 32,
            "{first}"
        );
    }
}

#[test]
fn a_state_keeps_the_eeprom_and_the_transfer_under_way() {
    let mut m = machine(rom(&[(0, &[0x18, 0xFE])]));
    m.sys.cart.fit_eeprom();
    m.sys.cart.write_register(0xFFFC, 0x08);
    // a start condition and nothing more: the chip is now waiting for an address
    for v in [3, 2] {
        m.sys.cart.write(0x8000, v);
    }
    let state = crate::state::save(&m);
    let before = format!("{:?}", m.sys.cart.eeprom());
    for v in [0, 2, 3] {
        m.sys.cart.write(0x8000, v);
    }
    assert_ne!(format!("{:?}", m.sys.cart.eeprom()), before);
    crate::state::load(&mut m, &state).unwrap();
    assert_eq!(format!("{:?}", m.sys.cart.eeprom()), before);
}

#[test]
fn the_listed_game_gear_cartridges_are_known_as_master_system_mode() {
    // Prince of Persia (fact V11); a checksum that is not on the list
    assert!(crate::cart::sms_mode_crc(0x311D_2863));
    assert!(!crate::cart::sms_mode_crc(0x1234_5678));
}

#[test]
fn a_game_gear_in_master_system_mode_keeps_its_cartridge_on_a_game_gear_port_write() {
    // R.C. Grand Prix does `out ($02),$FF`; on a console port $02 is memory control and switches the cartridge off
    let mut m = Sms::new(Config {
        model: Model::MasterSystem,
        region: Region::Export,
        tv: Tv::Ntsc,
        rom: vec![0x11; 0x8000],
        bios: None,
    })
    .unwrap();
    m.sys.gg_in_sms_mode = true;
    machine::Bus::write_io(&mut m.sys, 0x02, 0xFF);
    assert_eq!(m.sys.peek(0x0100), 0x11);
    m.sys.gg_in_sms_mode = false;
    machine::Bus::write_io(&mut m.sys, 0x02, 0xFF);
    assert_eq!(m.sys.peek(0x0100), 0xFF);
}

#[test]
fn the_game_gear_window_stays_in_the_middle_of_a_224_line_picture() {
    // the Codemasters games use 224 lines on the Game Gear; the screen shows the middle 144 of them
    let mut m = Sms::new(Config {
        model: Model::GameGear,
        region: Region::Export,
        tv: Tv::Ntsc,
        rom: vec![0x18; 0x8000],
        bios: None,
    })
    .unwrap();
    for (value, register) in [(0x06u8, 0u8), (0x50, 1)] {
        m.sys.vdp.write_control(value);
        m.sys.vdp.write_control(0x80 | register);
    }
    assert_eq!(m.sys.vdp.height(), 224);
    assert_eq!(super::window_top(224), 40);
    assert_eq!(super::window_top(192), 24);
}

/// The interrupt probe (`scenarios/sms/irq_probe.asm`): both reference emulators give these values (facts V5, V6, V8).
#[test]
fn the_interrupt_probe_measures_what_the_references_measure() {
    let mut image = include_bytes!("../../../../scenarios/sms/irq_probe.sms").to_vec();
    image.resize(32 * 1024, 0);
    let mut m = machine(image);
    for _ in 0..400 {
        m.run_frame();
    }
    assert_eq!(m.sys.ram[0], 0xA5, "the probe has finished");
    // (H counter, V counter) at each of the 64 frame interrupts and the 64 line interrupts
    for i in 0..64 {
        let (frame, line) = (0x100 + 3 * i, 0x200 + 3 * i);
        assert!(
            matches!(m.sys.ram[frame], 26 | 27),
            "frame H {}",
            m.sys.ram[frame]
        );
        assert_eq!(m.sys.ram[frame + 1], 193);
        assert!(
            matches!(m.sys.ram[line], 26 | 27),
            "line H {}",
            m.sys.ram[line]
        );
    }
    // the H counter just after the V counter was seen to change
    assert_eq!(m.sys.ram[0x300..0x340].iter().min(), Some(&26));
}

/// Runs the Light Phaser probe (`scenarios/sms/gun_probe.asm`) with a phaser in port A aimed `(dx, dy)` from the middle of
/// the screen, and gives the (V, H) pairs of the last frame.
fn gun_probe(dx: i32, dy: i32, port: usize) -> Vec<(u8, u8)> {
    let mut image = include_bytes!("../../../../scenarios/sms/gun_probe.sms").to_vec();
    image.resize(32 * 1024, 0);
    let mut m = machine(image);
    m.plug_phaser(port);
    m.phaser_move(dx, dy);
    for _ in 0..10 {
        m.run_frame();
    }
    let n = usize::from(m.sys.ram[0]);
    (0..n)
        .map(|i| (m.sys.ram[0x100 + 2 * i], m.sys.ram[0x101 + 2 * i]))
        .collect()
}

#[test]
fn the_phaser_sees_the_lines_around_the_aim_point_and_latches_the_h_counter() {
    // what Genesis Plus GX gives (facts L1-L3): five lines above and below, H = x / 2 + 20
    let at = |y: std::ops::RangeInclusive<u8>, h: u8| y.map(|v| (v, h)).collect::<Vec<_>>();
    assert_eq!(gun_probe(0, 0, 0), at(91..=101, 84));
    assert_eq!(gun_probe(-112, 0, 0), at(91..=101, 28));
    assert_eq!(gun_probe(127, 0, 0), at(91..=101, 147));
    // the picture's edges cut the circle
    assert_eq!(gun_probe(0, -96, 0), at(0..=5, 84));
    assert_eq!(gun_probe(0, 500, 0), at(186..=191, 84));
}

#[test]
fn a_phaser_in_port_b_leaves_port_a_dark() {
    assert_eq!(gun_probe(0, 0, 1), []);
}

#[test]
fn the_phaser_trigger_is_button_one_and_an_output_th_pin_sees_nothing() {
    let mut m = machine(rom(&[(0, &[0x18, 0xFE])]));
    m.plug_phaser(1);
    m.phaser_trigger(true);
    // port B's button 1 is bit 2 of $DD
    assert_eq!(m.sys.read_io(0xDD) & 0x04, 0);
    m.phaser_trigger(false);
    assert_eq!(m.sys.read_io(0xDD) & 0x04, 0x04);
    // $3F: port B's TH is an output, high: the level written is read, whatever the beam does
    m.sys.write_io(0x3F, 0xF7);
    for _ in 0..3000 {
        m.step();
        assert_eq!(m.sys.read_io(0xDD) & 0x80, 0x80);
    }
}

/// `$DC` and `$DD` as the program reads them with the clock at `cycles`.
fn read_pads_at(m: &mut Sms, cycles: u64) -> (u8, u8) {
    m.sys.cycles = cycles;
    (m.sys.read_io(0xDC), m.sys.read_io(0xDD))
}

#[test]
fn a_paddle_shows_the_low_nibble_while_tr_is_low_and_the_high_nibble_while_it_is_high() {
    let mut m = power_on(rom(&[]));
    m.sys.io_ctrl = 0xFF;
    m.plug_paddle(0);
    m.sys.paddle.as_mut().unwrap().pos = 0xA7;
    let (low, _) = read_pads_at(&mut m, 0);
    assert_eq!((low & 0x20, low & 0x0F), (0, 0x7), "TR low: the low nibble");
    let (high, _) = read_pads_at(&mut m, PADDLE_HALF_PERIOD);
    assert_eq!(
        (high & 0x20, high & 0x0F),
        (0x20, 0xA),
        "TR high: the high nibble"
    );
    // the knob's ends
    for (pos, lo, hi) in [(0u8, 0u8, 0u8), (255, 15, 15), (128, 0, 8)] {
        m.sys.paddle.as_mut().unwrap().pos = pos;
        assert_eq!(read_pads_at(&mut m, 0).0 & 0x0F, lo);
        assert_eq!(read_pads_at(&mut m, PADDLE_HALF_PERIOD).0 & 0x0F, hi);
    }
}

#[test]
fn a_paddle_clock_has_a_fifty_percent_duty_cycle_as_the_detection_routines_expect() {
    let mut m = power_on(rom(&[]));
    m.sys.io_ctrl = 0xFF;
    m.plug_paddle(0);
    // the documented detection reads 256 times and wants between $60 and $9F reads with TR low
    let low = (0..256u64)
        .filter(|i| read_pads_at(&mut m, i * 21).0 & 0x20 == 0)
        .count();
    assert!((0x60..=0x9F).contains(&low), "{low} reads with TR low");
}

#[test]
fn the_paddle_button_is_button_one_and_active_low() {
    let mut m = power_on(rom(&[]));
    m.sys.io_ctrl = 0xFF;
    m.plug_paddle(0);
    assert_ne!(read_pads_at(&mut m, 0).0 & 0x10, 0, "up");
    m.paddle_button(true);
    assert_eq!(read_pads_at(&mut m, 0).0 & 0x10, 0, "pressed");
}

#[test]
fn a_paddle_in_port_b_uses_port_bs_pins_and_leaves_port_a_a_pad() {
    let mut m = power_on(rom(&[]));
    m.sys.io_ctrl = 0xFF;
    m.plug_paddle(1);
    m.sys.paddle.as_mut().unwrap().pos = 0x0B; // low nibble 1011
    m.sys.pads[0] = button::LEFT;
    let (dc, dd) = read_pads_at(&mut m, 0);
    assert_eq!(dc & 0x3F, 0x3F & !button::LEFT, "port A is the pad");
    assert_eq!(
        (dc >> 6) & 3,
        0b11,
        "port B up and down: bits 0 and 1 of the nibble"
    );
    assert_eq!(dd & 3, 0b10, "port B left and right: bits 2 and 3");
    assert_eq!(dd & 0x08, 0, "TR B low");
    m.paddle_move(-300);
    assert_eq!(m.sys.paddle.unwrap().pos, 0, "the knob stops at its end");
}

#[test]
fn a_state_keeps_the_registers_of_a_korean_mapper_and_refuses_one_without_them() {
    let mut r = vec![0u8; 0x2000 * 16];
    for (i, b) in r.chunks_mut(0x2000).enumerate() {
        b.fill(i as u8);
    }
    let mut m = power_on(r.clone());
    m.sys.cart.set_mapper(crate::cart::Mapper::Msx);
    m.sys.cart.write(2, 9);
    let state = m.save_state();
    m.sys.cart.write(2, 5);
    assert_eq!(m.sys.cart.read(0x4000), 5);
    m.load_state(&state).unwrap();
    assert_eq!(m.sys.cart.read(0x4000), 9, "the register came back");
    // a machine that uses the Sega mapper cannot take a state with registers, nor one cut short
    let mut plain = power_on(r);
    assert!(plain.load_state(&state).is_err());
    let mut cut = state.clone();
    cut.truncate(cut.len() - 4);
    assert!(m.load_state(&cut).is_err());
}

fn sg(model: Model) -> Sms {
    Sms::new(Config {
        model,
        region: Region::Export,
        tv: Tv::Ntsc,
        rom: vec![0x76; 0x4000],
        bios: None,
    })
    .unwrap()
}

#[test]
fn the_sg_1000_has_1_kb_of_ram_the_sc_3000_2_kb_and_both_see_the_cartridge_up_to_bfff() {
    let mut m = sg(Model::Sg1000);
    m.sys.write(0xC000, 0x12);
    assert_eq!(m.sys.peek(0xC400), 0x12, "1 KB repeats");
    assert_eq!(m.sys.peek(0xFC00), 0x12);
    assert_eq!(
        m.sys.peek(0x0000),
        0x76,
        "the ROM is there with no memory control"
    );
    m.sys.write_io(0x3E, 0xFF);
    assert_eq!(m.sys.peek(0x0000), 0x76, "$3E does not exist here");
    let mut m = sg(Model::Sc3000);
    m.sys.write(0xC000, 0x34);
    assert_eq!(m.sys.peek(0xC400), 0, "2 KB does not repeat at 1 KB");
    assert_eq!(m.sys.peek(0xC800), 0x34);
    m.sys.write(0xFFFF, 0x55);
    assert_eq!(
        m.sys.peek(0xC7FF),
        0x55,
        "$FFFF is RAM, not a mapper register"
    );
}

#[test]
fn the_sg_1000_starts_with_no_bios_state() {
    let m = sg(Model::Sg1000);
    assert_eq!(m.sys.ram[0], 0);
    assert_ne!(m.cpu.sp, 0xDFF0);
    assert_eq!(m.sys.vdp.model(), sms_vdp::Model::Tms9918);
}

#[test]
fn the_sg_1000_reads_the_pads_at_dc_and_dd_with_the_unused_bits_high() {
    let mut m = sg(Model::Sg1000);
    assert_eq!((m.sys.read_io(0xDC), m.sys.read_io(0xDD)), (0xFF, 0xFF));
    assert!(m.set_key("Joy1Up", true) && m.set_key("Joy2A", true));
    assert_eq!(m.sys.read_io(0xDC), 0xFE);
    assert_eq!(m.sys.read_io(0xDD), 0xFB, "port B's button 1 is bit 2");
    assert!(!m.set_key("KbdA", true), "only the SC-3000 has a keyboard");
}

#[test]
fn the_sc_3000_reads_a_keyboard_row_through_its_8255_and_the_pads_on_row_7() {
    let mut m = sg(Model::Sc3000);
    m.sys.write_io(0xDF, 0x92);
    m.sys.write_io(0xDE, 0);
    assert_eq!(
        m.sys.read_io(0xDE),
        0,
        "port C reads back, which is how games tell an SC-3000"
    );
    assert!(m.set_key("KbdQ", true) && m.set_key("Kbd8", true) && m.set_key("KbdShift", true));
    assert_eq!(
        m.sys.read_io(0xDC),
        0xFD,
        "Q is row 0, port A bit 1, active low"
    );
    assert_eq!(m.sys.read_io(0xDD) & 0x0F, 0x0E, "8 is row 0, port B bit 0");
    m.sys.write_io(0xDE, 1);
    assert_eq!(m.sys.read_io(0xDC), 0xFF, "row 1 has no key down");
    m.sys.write_io(0xDE, 6);
    assert_eq!(
        m.sys.read_io(0xDD) & 0x0F,
        0x07,
        "shift is row 6, port B bit 3"
    );
    m.sys.write_io(0xDE, 7);
    m.set_key("Joy1Left", true);
    assert_eq!(m.sys.read_io(0xDC), 0xFB, "row 7 is the joypads");
    assert!(m.set_key("KbdQ", false));
}

#[test]
fn the_sg_1000_vdp_draws_graphics_ii_from_vram_set_through_the_ports() {
    let mut m = sg(Model::Sg1000);
    let out = |m: &mut Sms, port: u8, v: u8| m.sys.write_io(u16::from(port), v);
    for (r, v) in [
        (0u8, 0x02u8),
        (1, 0xC0),
        (2, 0x0E),
        (3, 0xFF),
        (4, 0x03),
        (7, 0x01),
    ] {
        out(&mut m, 0xBF, v);
        out(&mut m, 0xBF, 0x80 | r);
    }
    // name table cell 0 is character 1; its pattern row 0 is all set, its colour row 0 is white on blue
    for (addr, byte) in [(0x3800u16, 1u8), (0x0008, 0xFF), (0x2008, 0xF4)] {
        out(&mut m, 0xBF, addr as u8);
        out(&mut m, 0xBF, 0x40 | (addr >> 8) as u8);
        out(&mut m, 0xBE, byte);
    }
    m.sys.vdp.start_line(0);
    m.sys.vdp.start_line(1);
    let (_, _, rgb) = m.render_rgb();
    assert_eq!(&rgb[0..3], &[0xFF, 0xFF, 0xFF]);
}

#[cfg(feature = "debug")]
#[test]
fn a_vdp_write_is_logged_with_its_line() {
    let mut m = machine(frame_counter());
    let wanted = ["vdp".to_string()];
    m.sys.write_log.enable(&LOG_CHIPS, &wanted).unwrap();
    for _ in 0..8 {
        m.step();
    }
    let entries = m.sys.write_log.take();
    let writes: Vec<_> = entries.iter().map(|e| (e.address, e.value)).collect();
    assert_eq!(writes, [(0xBF, 0x60), (0xBF, 0x81)]);
    assert!(
        entries
            .iter()
            .all(|e| e.chip == 0 && e.line == Some(159) && e.cycle.is_some())
    );
}

#[test]
fn the_fm_unit_is_found_plays_and_is_in_the_state() {
    // turn the I/O chip off, write 3 to $F2, read it back to $C000, then a note with the organ
    let mut code = vec![
        0x3E, 0xAC, 0xD3, 0x3E, 0x3E, 0x03, 0xD3, 0xF2, 0xDB, 0xF2, 0x32, 0x00, 0xC0,
    ];
    for (register, value) in [(0x30, 0x80), (0x10, 0x20), (0x20, 0x19)] {
        code.extend([0x3E, register, 0xD3, 0xF0, 0x3E, value, 0xD3, 0xF1]);
    }
    code.extend([0x18, 0xFE]);
    let program = rom(&[(0, &code)]);
    let mut m = machine(program.clone());
    m.run_frame();
    assert_ne!(m.sys.ram[0], 3, "without the unit");

    let mut m = machine(program.clone());
    m.sys.fm = Some(Default::default());
    for _ in 0..3 {
        m.run_frame();
    }
    assert_eq!(m.sys.ram[0], 3);
    let peak = |m: &mut Sms| {
        m.sys.sound.take();
        m.run_frame();
        m.sys.sound.take().into_iter().fold(0f32, f32::max)
    };
    let saved = state::save(&m);
    let loud = peak(&mut m);
    assert!(loud > 0.05, "{loud}");

    let mut other = machine(program);
    assert!(state::load(&mut other, &saved).is_err());
    other.sys.fm = Some(Default::default());
    state::load(&mut other, &saved).unwrap();
    assert_eq!(peak(&mut other), loud);
}
