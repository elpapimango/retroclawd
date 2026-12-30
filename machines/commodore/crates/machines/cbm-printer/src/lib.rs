//! A Commodore serial printer (device 4 or 5) of the MPS-801/803 kind: a listener on the serial bus ([`SerialPrinter`]) and
//! what it puts on paper ([`Paper`]), as text or as a picture.
//!
//! The control codes are those of the MPS-803 user's manual: 8 bit image, 14/15 double width on/off, 16 and `ESC 16` print
//! position, 17/145 the two character sets, 18/146 reverse on/off, 26 repeat. The printer's own character ROM is not needed:
//! the letters are drawn with the computer's, narrowed from 8 to the printer's 6 dots.

/// Dots in a line: 80 characters of 6.
pub const DOTS: usize = 480;
/// Paper kept: about 25 pages.
const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_ROWS: usize = 20_000;

/// Control codes.
const BIT_IMAGE: u8 = 8;
const LINE_FEED: u8 = 10;
const RETURN: u8 = 13;
const WIDE: u8 = 14;
const NARROW: u8 = 15;
const POSITION: u8 = 16;
const LOWER_CASE: u8 = 17;
const REVERSE: u8 = 18;
const REPEAT: u8 = 26;
const ESCAPE: u8 = 27;
const UPPER_CASE: u8 = 145;
const REVERSE_OFF: u8 = 146;

/// Everything the computer has sent.
#[derive(Debug, Clone, Default)]
pub struct Paper {
    bytes: Vec<u8>,
    lower_case: bool,
}

/// PETSCII -> ASCII for text output. Graphics and unknown codes become `?`.
fn petscii_to_ascii(byte: u8, lower: bool) -> Option<char> {
    Some(match byte {
        LINE_FEED | RETURN | 0x8D => '\n',
        0x41..=0x5A if lower => (byte + 0x20) as char,
        0x20..=0x5B | 0x5D => byte as char,
        0xC1..=0xDA if lower => (byte - 0x80) as char,
        0x00..=0x1F | 0x80..=0x9F => return None,
        _ => '?',
    })
}

/// The screen code of a printable PETSCII character.
fn screen_code(byte: u8) -> u8 {
    match byte {
        0x40..=0x5F => byte - 0x40,
        0x60..=0x7F => byte - 0x20,
        0xA0..=0xBF => byte - 0x40,
        0xC0..=0xFE => byte - 0x80,
        0xFF => 0x5E,
        _ => byte,
    }
}

impl Paper {
    /// The secondary address of what follows: 7 selects the lower case set, 0 the graphics set.
    pub fn set_secondary(&mut self, secondary: u8) {
        let lower = secondary & 0x0F == 7;
        if lower != self.lower_case {
            self.lower_case = lower;
            self.push(if lower { LOWER_CASE } else { UPPER_CASE });
        }
    }

    pub fn push(&mut self, byte: u8) {
        if self.bytes.len() < MAX_BYTES {
            self.bytes.push(byte);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty()
    }

    /// What was printed as ASCII text, without the bit images.
    pub fn text(&self) -> String {
        let mut out = String::new();
        self.run(|event| match event {
            Event::Character { code, lower, .. } => {
                out.extend(petscii_to_ascii(code, lower));
            }
            Event::NewLine { .. } => out.push('\n'),
            Event::Image(_) | Event::Column(_) => {}
        });
        out
    }

    /// The paper as a picture, one byte a dot (1 = ink), [`DOTS`] wide. `chargen` is the computer's 4K character ROM.
    pub fn picture(&self, chargen: &[u8]) -> Vec<u8> {
        let mut dots: Vec<u8> = Vec::new();
        let (mut x, mut y) = (0, 0);
        let column = |dots: &mut Vec<u8>, x: &mut usize, y: usize, bits: u8| {
            if *x >= DOTS || y + 7 > MAX_ROWS {
                return;
            }
            if dots.len() < (y + 7) * DOTS {
                dots.resize((y + 7) * DOTS, 0);
            }
            for row in 0..7 {
                dots[(y + row) * DOTS + *x] |= bits >> row & 1;
            }
            *x += 1;
        };
        self.run(|event| match event {
            Event::Character {
                code,
                lower,
                wide,
                reverse,
            } => {
                let width = if wide { 12 } else { 6 };
                if x + width > DOTS {
                    (x, y) = (0, y + 11);
                }
                let glyph = usize::from(screen_code(code)) * 8 + if lower { 0x800 } else { 0 };
                // Graphics characters reach the edges of the cell, which the six columns kept would lose.
                let edges = code >= 0xA0 && !(lower && matches!(code, 0xC1..=0xDA));
                for i in 0..6 {
                    let mut bits = 0;
                    for row in 0..7 {
                        let line = chargen.get(glyph + row).copied().unwrap_or(0);
                        let mut mask = 0x40 >> i;
                        if edges {
                            mask |= u8::from(i == 0) << 7 | u8::from(i == 5);
                        }
                        bits |= u8::from(line & mask != 0) << row;
                    }
                    if reverse {
                        bits ^= 0x7F;
                    }
                    for _ in 0..width / 6 {
                        column(&mut dots, &mut x, y, bits);
                    }
                }
            }
            Event::Image(bits) => column(&mut dots, &mut x, y, bits),
            Event::Column(dot) => x = dot,
            // Six lines an inch for text, nine for images: 72 dots an inch down the paper, so images join up.
            Event::NewLine { image } => (x, y) = (0, y + if image { 7 } else { 11 }),
        });
        dots
    }

    /// The picture as a PBM file; `None` if nothing left a mark.
    pub fn pbm(&self, chargen: &[u8]) -> Option<Vec<u8>> {
        let dots = self.picture(chargen);
        if dots.is_empty() {
            return None;
        }
        let mut out = format!("P4\n{DOTS} {}\n", dots.len() / DOTS).into_bytes();
        out.extend(
            dots.chunks(8)
                .map(|c| c.iter().fold(0, |byte, dot| byte << 1 | dot)),
        );
        Some(out)
    }

    /// What the host writes to a file: the PBM picture or the text; `None` if nothing was printed.
    pub fn export(&self, picture: bool, chargen: &[u8]) -> Option<Vec<u8>> {
        if picture {
            self.pbm(chargen)
        } else {
            (!self.is_empty()).then(|| self.text().into_bytes())
        }
    }

    /// Reads the bytes as the printer does.
    fn run(&self, mut print: impl FnMut(Event)) {
        let (mut lower, mut wide, mut reverse, mut image) = (false, false, false, false);
        let mut bytes = self.bytes.iter().copied();
        while let Some(byte) = bytes.next() {
            match byte {
                BIT_IMAGE => image = true,
                WIDE => (wide, image) = (true, false),
                NARROW => (wide, image) = (false, false),
                LINE_FEED | RETURN | 0x8D => {
                    print(Event::NewLine { image });
                    // A new line ends reverse printing.
                    reverse = false;
                }
                LOWER_CASE => lower = true,
                UPPER_CASE => lower = false,
                REVERSE => reverse = true,
                REVERSE_OFF => reverse = false,
                POSITION => {
                    // Two digits: the character column.
                    let mut digit = || usize::from(bytes.next().unwrap_or(0) & 0x0F);
                    let at = digit() * 10 + digit();
                    print(Event::Column((at * 6).min(DOTS)));
                }
                ESCAPE => {
                    if bytes.next() == Some(POSITION) {
                        let mut byte = || usize::from(bytes.next().unwrap_or(0));
                        let at = byte() * 256 + byte();
                        print(Event::Column(at.min(DOTS)));
                    }
                }
                REPEAT => {
                    let count = bytes.next().unwrap_or(0);
                    let bits = bytes.next().unwrap_or(0);
                    for _ in 0..count {
                        print(Event::Image(bits & 0x7F));
                    }
                }
                0x80.. if image => print(Event::Image(byte & 0x7F)),
                0x20..=0x7F | 0xA0.. => print(Event::Character {
                    code: byte,
                    lower,
                    wide,
                    reverse,
                }),
                _ => {}
            }
        }
    }
}

enum Event {
    Character {
        code: u8,
        lower: bool,
        wide: bool,
        reverse: bool,
    },
    /// Seven dots, bit 0 at the top.
    Image(u8),
    /// The head moves to this dot.
    Column(usize),
    NewLine {
        image: bool,
    },
}

/// Where the printer is in the serial protocol (Commodore 64 Programmer's Reference Guide, "The serial bus").
#[derive(Debug, Clone, Copy, Default)]
enum Phase {
    /// Not addressed.
    #[default]
    Idle,
    /// Holds DATA until the talker lets go of CLOCK: ready to send.
    Holding,
    /// Let go of DATA: ready for data. Counts microseconds, for the talker that is about to send its last byte.
    Ready(f64),
    /// Answers that with a pulse on DATA of so many more microseconds.
    LastByte(f64),
    /// Takes the bits, the lowest first.
    Bits(u8, u8),
}

const LAST_BYTE_WAIT: f64 = 200.0;
const LAST_BYTE_PULSE: f64 = 60.0;

/// The printer on the bus.
#[derive(Debug, Clone, Default)]
pub struct SerialPrinter {
    pub paper: Paper,
    phase: Phase,
    listening: bool,
    attention: bool,
    clock: bool,
    /// It has answered the pause before the last byte.
    last: bool,
}

impl SerialPrinter {
    /// Runs `microseconds` with the lines as they are now (`true` = pulled low) and returns whether the printer pulls DATA low.
    pub fn step(&mut self, microseconds: f64, attention: bool, clock: bool, data: bool) -> bool {
        if attention != self.attention {
            self.attention = attention;
            self.phase = if attention || self.listening {
                Phase::Holding
            } else {
                Phase::Idle
            };
        }
        let clock_released = self.clock && !clock;
        self.clock = clock;
        match self.phase {
            Phase::Idle => {}
            Phase::Holding => {
                if clock_released {
                    self.phase = Phase::Ready(0.0);
                    self.last = false;
                }
            }
            Phase::Ready(waited) => {
                self.phase = if clock {
                    Phase::Bits(0, 0)
                } else if waited > LAST_BYTE_WAIT && !self.last {
                    self.last = true;
                    Phase::LastByte(LAST_BYTE_PULSE)
                } else {
                    Phase::Ready(waited + microseconds)
                };
            }
            Phase::LastByte(left) => {
                self.phase = if left <= 0.0 {
                    Phase::Ready(0.0)
                } else {
                    Phase::LastByte(left - microseconds)
                };
            }
            Phase::Bits(count, value) => {
                if count == 8 && clock {
                    self.phase = Phase::Holding;
                    self.byte(value);
                } else if clock_released && count < 8 {
                    self.phase = Phase::Bits(count + 1, value | u8::from(!data) << count);
                }
            }
        }
        matches!(self.phase, Phase::Holding | Phase::LastByte(_))
    }

    fn byte(&mut self, value: u8) {
        if !self.attention {
            self.paper.push(value);
            return;
        }
        match value {
            0x3F => self.listening = false,
            0x20..=0x3E => self.listening |= matches!(value & 0x1F, 4 | 5),
            0x60..=0x6F | 0xF0..=0xFF if self.listening => self.paper.set_secondary(value),
            _ => {}
        }
    }

    pub fn reset(&mut self) {
        *self = Self {
            paper: std::mem::take(&mut self.paper),
            ..Self::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paper(bytes: &[u8]) -> Paper {
        let mut paper = Paper::default();
        bytes.iter().for_each(|&b| paper.push(b));
        paper
    }

    #[test]
    fn text_follows_the_character_set_and_leaves_images_out() {
        assert_eq!(paper(b"HELLO\r1+1\r").text(), "HELLO\n1+1\n");
        let mut p = Paper::default();
        p.set_secondary(0x67);
        [0x48, 0x49, 0xC8, 0xC9].iter().for_each(|&b| p.push(b));
        p.set_secondary(0x60);
        p.push(0x41);
        assert_eq!(p.text(), "hiHIA");
        assert_eq!(paper(&[17, 0x41, 145, 0x41, 0xA1]).text(), "aA?");
        assert_eq!(paper(&[8, 0xFF, 0x81, 13, 15, 0x41]).text(), "\nA");
    }

    #[test]
    fn images_join_up_and_text_has_gaps() {
        // Two image lines of one full column, then one repeated five times from dot 300 on.
        let p = paper(&[8, 0xFF, 13, 0xFF, 13, 27, 16, 1, 44, 26, 5, 0x81]);
        let dots = p.picture(&[]);
        assert_eq!(dots.len(), 21 * DOTS);
        assert!((0..14).all(|y| dots[y * DOTS] == 1 && dots[y * DOTS + 1] == 0));
        let line: Vec<usize> = (0..DOTS).filter(|x| dots[14 * DOTS + x] == 1).collect();
        assert_eq!(line, [300, 301, 302, 303, 304]);
        assert_eq!(p.pbm(&[]).unwrap().len(), 10 + 21 * DOTS / 8);

        let mut chargen = vec![0; 4096];
        chargen[8..15].fill(0x7E); // screen code 1 = A
        let dots = paper(&[14, 0x41, 15, 18, 0x20, 13, 16, b'0', b'2', 0x41]).picture(&chargen);
        assert_eq!(
            dots[..DOTS].iter().sum::<u8>(),
            18,
            "a wide A, a reversed space"
        );
        assert_eq!(dots[7 * DOTS..11 * DOTS].iter().sum::<u8>(), 0);
        assert_eq!(
            dots[11 * DOTS + 11..11 * DOTS + 19],
            [0, 1, 1, 1, 1, 1, 1, 0]
        );
    }
}
