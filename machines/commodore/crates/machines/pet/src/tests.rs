use super::*;

/// ROMs that only set the stack and go round, unless a test puts a program there.
fn pet(model: Model, code: &[u8]) -> Pet {
    let mut kernal = vec![0xEA; 0x1000];
    kernal[..code.len()].copy_from_slice(code);
    let end = 0xF000 + code.len() as u16;
    kernal[code.len()..code.len() + 3].copy_from_slice(&[0x4C, end as u8, (end >> 8) as u8]);
    kernal[0xFFC..0xFFE].copy_from_slice(&[0x00, 0xF0]);
    kernal[0xFFE..].copy_from_slice(&[0x00, 0xF8]);
    let characters = (0..0x800u32).map(|i| ((i * 7) >> 3) as u8).collect();
    Pet::new(
        model,
        32,
        Roms {
            basic: vec![0; model.basic_size()],
            editor: vec![0; 0x800],
            kernal,
            characters,
        },
    )
    .unwrap()
}

#[test]
fn the_discrete_logic_makes_a_frame_of_260_lines_and_signals_its_end() {
    // enable the interrupt of CB1, falling edge
    let mut m = pet(Model::Cbm3032, &[0xA9, 0x05, 0x8D, 0x13, 0xE8]);
    m.run_frame();
    m.sys.read(0xE812);
    let mut clocks = 0;
    let mut irq_line = None;
    loop {
        let (c, done) = m.step();
        clocks += c;
        if m.sys.irq() && irq_line.is_none() {
            irq_line = Some(m.sys.line);
        }
        if done {
            break;
        }
    }
    assert!((16_640 - 3..=16_640 + 3).contains(&clocks), "{clocks}");
    assert_eq!(irq_line, Some(200));
}

#[test]
fn the_crtc_sets_the_frame_and_what_is_shown() {
    let mut m = pet(Model::Cbm8032, &[]);
    for (r, v) in [
        (0, 49),
        (1, 40),
        (4, 32),
        (5, 5),
        (6, 25),
        (9, 9),
        (12, 0x10),
        (13, 0),
    ] {
        m.sys.write(0xE880, r);
        m.sys.write(0xE881, v);
    }
    assert_eq!(m.frame_clocks(), 50 * (33 * 10 + 5));
    m.sys.screen[0] = 0x81;
    m.run_frame();
    m.run_frame();
    let (w, h, rgb) = m.frame();
    assert_eq!((w, h), (640, 250));
    let line = |y: usize| (0..8).fold(0u8, |b, x| b << 1 | u8::from(rgb[(y * 640 + x) * 3] != 0));
    let glyph = m.sys.roms.characters[0x400 + 8 + 3];
    assert_eq!(line(3), !glyph, "a reversed character");
    assert_eq!(line(9), 0, "the lines below a character are dark");
}

/// Plays the computer's part of the handshake.
struct Controller {
    device: Device,
    disk: D64,
    out: Lines,
}

impl Controller {
    fn new() -> Self {
        let mut disk = D64::blank_formatted(d64::Variant::Track35, *b"01");
        disk.save_program(b"HELLO", &[1, 4, 1, 2, 3], false)
            .unwrap();
        Self {
            device: Device::new(8),
            disk,
            out: Lines::RELEASED,
        }
    }

    fn settle(&mut self) -> Lines {
        for _ in 0..3 {
            let bus = self.out.and(self.device.out());
            self.device.run(&mut self.disk, bus);
        }
        self.out.and(self.device.out())
    }

    fn send(&mut self, bytes: &[u8]) {
        for b in bytes {
            assert!(self.settle().nrfd, "ready for {b:02X}");
            (self.out.data, self.out.dav) = (!b, false);
            assert!(self.settle().ndac, "took {b:02X}");
            (self.out.data, self.out.dav) = (0xFF, true);
        }
        self.settle();
    }

    fn command(&mut self, bytes: &[u8]) {
        self.out = Lines {
            atn: false,
            ..Lines::RELEASED
        };
        self.settle();
        self.send(bytes);
        self.out.atn = true;
        self.settle();
    }

    /// A byte and whether it is the last; nothing when the device keeps quiet.
    fn receive(&mut self) -> Option<(u8, bool)> {
        (self.out.nrfd, self.out.ndac) = (true, false);
        let bus = self.settle();
        if bus.dav {
            return None;
        }
        (self.out.nrfd, self.out.ndac) = (false, true);
        assert!(self.settle().dav);
        self.out.ndac = false;
        self.settle();
        Some((!bus.data, !bus.eoi))
    }
}

#[test]
fn a_file_comes_over_the_bus_and_an_interrupted_byte_is_not_lost() {
    let mut c = Controller::new();
    c.command(&[0x28, 0xF0]);
    c.send(b"HELLO");
    c.command(&[0x3F]);
    c.command(&[0x48, 0x60]);
    assert_eq!(c.receive(), Some((0x01, false)));
    // the drive shows the next byte already when the computer turns to something else
    c.out.nrfd = true;
    c.settle();
    c.command(&[0x5F]);
    c.command(&[0x48, 0x60]);
    let rest: Vec<_> = (0..4).map(|_| c.receive().unwrap()).collect();
    assert_eq!(rest, [(4, false), (1, false), (2, false), (3, true)]);
    assert_eq!(c.receive(), None);
    c.command(&[0x5F]);
}

#[test]
fn a_file_that_is_not_there_says_nothing_and_another_address_does_not_answer() {
    let mut c = Controller::new();
    c.command(&[0x28, 0xF0]);
    c.send(b"NONE");
    c.command(&[0x3F, 0x48, 0x60]);
    assert_eq!(c.receive(), None);
    c.command(&[0x5F, 0x29]);
    let bus = c.settle();
    assert!(bus.nrfd && bus.ndac, "nobody holds the lines");
}

#[test]
fn a_saved_file_reaches_the_disk() {
    let mut c = Controller::new();
    c.command(&[0x28, 0xF1]);
    c.send(b"NEW");
    c.command(&[0x3F, 0x28, 0x61]);
    c.send(&[0x01, 0x04, 9]);
    c.command(&[0x3F, 0x28, 0xE1, 0x3F]);
    assert!(c.device.changed);
    let e = cbm_find(&c.disk, b"NEW");
    assert_eq!(c.disk.read_file(&e).unwrap(), [1, 4, 9]);
}

fn cbm_find(disk: &D64, name: &[u8]) -> d64::DirectoryEntry {
    disk.directory_entries()
        .into_iter()
        .find(|e| e.name.starts_with(name))
        .unwrap()
}

#[test]
fn the_sound_goes_round_the_shift_register() {
    let mut m = pet(Model::Cbm3032, &[]);
    for (r, v) in [(8, 98), (10, 0x0F), (11, 16)] {
        m.sys.write(0xE840 + r, v);
    }
    m.run_frame();
    m.sys.sound.take();
    for _ in 0..60 {
        m.run_frame();
    }
    let sound = m.sys.sound.take();
    let rises = sound
        .windows(2)
        .filter(|w| w[0] < GAIN / 2.0 && w[1] >= GAIN / 2.0)
        .count();
    // 1 MHz / (8 bits x 2 x (98 + 2)) = 625 Hz for 60 frames of 16640 clocks
    assert!((622..=626).contains(&rises), "{rises}");
}

#[test]
fn every_key_of_a_matrix_has_one_place_and_every_character_a_key() {
    for business in [false, true] {
        let names: Vec<_> = keyboard::matrix(business)
            .iter()
            .flatten()
            .filter(|n| !n.is_empty())
            .collect();
        assert!(
            names
                .iter()
                .all(|n| names.iter().filter(|m| m == &n).count() == 1)
        );
        let typed: String = keyboard::typed(business).iter().map(|t| t.0).collect();
        for c in "abcdefghijklmnopqrstuvwxyzABCXYZ0123456789 !\"#$%&'()*+,-./:;<=>?@[\\]^_".chars()
        {
            assert_eq!(typed.matches(c).count(), 1, "{c} {business}");
        }
        for (_, (row, bit), _) in keyboard::typed(business) {
            assert!(!keyboard::matrix(business)[usize::from(row)][usize::from(bit)].is_empty());
        }
    }
}

#[test]
fn a_state_goes_on_where_it_was_and_damage_is_refused() {
    let mut m = pet(Model::Cbm4032, &[0xEE, 0x00, 0x80, 0x4C, 0x00, 0xF0]);
    m.attach_disk(Some(D64::blank_formatted(d64::Variant::Track35, *b"01")));
    m.run_frame();
    let state = m.save_state();
    let mut other = pet(Model::Cbm4032, &[0xEE, 0x00, 0x80, 0x4C, 0x00, 0xF0]);
    other.load_state(&state).unwrap();
    for _ in 0..3 {
        m.run_frame();
        other.run_frame();
    }
    assert_eq!(m.save_state(), other.save_state());
    assert_eq!(m.frame(), other.frame());
    assert!(pet(Model::Cbm8032, &[]).load_state(&state).is_err());
    for at in (0..state.len()).step_by(997) {
        let mut bad = state.clone();
        bad[at] ^= 0x41;
        assert!(other.load_state(&bad).is_err());
    }
}
