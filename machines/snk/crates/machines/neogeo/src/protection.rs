//! The chips on cartridges that the program talks to: the PRO-CT0 shift register, the SMA chip's random number, and the answers The
//! King of Fighters '98 and Metal Slug X check (facts N45, N53, N61). The program and sample ROMs they hide are put in order when
//! the set is loaded (`neo_set::carts`).

use neo_set::carts::{Board, sma_random};

/// What the PRO-CT0 (sold as SNK-9201 too) does: 32 bits taken from the data and address lines of a write, shifted two bits a pixel
/// inside each byte, and read back four and four from one end. It is the chip that turns stored sprite lines into pixels on the
/// console's own board (there it is the ALPHA-8921); Fatal Fury 2 has one on the cartridge and checks that it is there.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
struct ProCt0 {
    shift: u32,
}

/// The bits of `v` spread two apart: bit n goes to bit 2n of its byte for the low half of each byte and to 2n + 1 for the high half.
fn spread(v: u16) -> u32 {
    // data line n is chip input: D0 D4 D1 D5 D2 D6 D3 D7, and the same again for the upper byte
    const LINES: [u32; 8] = [0, 4, 1, 5, 2, 6, 3, 7];
    (0..16).fold(0, |c, n| {
        let from = LINES[n % 8] + (n as u32 & 8);
        c | u32::from(v >> from & 1) << n
    })
}

impl ProCt0 {
    fn write(&mut self, addr: u32, value: u16) {
        let sr = self.shift;
        self.shift = if addr & 2 != 0 {
            // LOAD
            spread((addr >> 4) as u16) << 16 | spread(value)
        } else if addr & 8 != 0 {
            (sr & 0x3F3F_3F3F) << 2
        } else {
            sr >> 2 & 0x3F3F_3F3F
        };
    }

    fn read(&self, addr: u32) -> u8 {
        // H set: the pixels leave at the top end of each byte, else at the bottom, the outermost bit first
        let (first, second) = if addr & 8 != 0 { (7, 6) } else { (0, 1) };
        let pixel = |bit: u32| {
            (0..4).fold(0u8, |v, plane| {
                v | (((self.shift >> (8 * plane + bit)) & 1) as u8) << plane
            })
        };
        let (mut a, mut b) = (pixel(first), pixel(second));
        // EVEN swaps the two pixels
        if addr & 4 != 0 {
            (a, b) = (b, a);
        }
        // the chip's pins to the data lines: GAD2 GAD3 GAD0 GAD1 GBD2 GBD3 GBD0 GBD1
        (b & 3) << 6 | (b >> 2) << 4 | (a & 3) << 2 | a >> 2
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Protection {
    ct0: ProCt0,
    /// The SMA chip's random number (fact N53).
    random: u16,
    /// The King of Fighters '98: which overlay `$100-$103` show, 0 for the program itself.
    overlay: u8,
    /// Metal Slug X: the command and how many bits were read with it.
    command: u16,
    bits_read: u32,
}

impl Default for Protection {
    fn default() -> Protection {
        Protection {
            ct0: ProCt0::default(),
            random: 0x2345,
            overlay: 0,
            command: 0,
            bits_read: 0,
        }
    }
}

/// Where Metal Slug X's chip finds the bits it answers with: in the program itself.
const MSLUGX_BITS: usize = 0x0D_EDD2;

impl Protection {
    /// A word written to `$200000-$2FFFFF`; `true` when the board's chip takes it.
    pub fn write_word(&mut self, board: Board, addr: u32, value: u16) -> bool {
        match (board, addr) {
            (Board::ProCt0, _) => self.ct0.write(addr, value),
            (Board::Kof98, 0x20_AAAA) => match value {
                0x0090 => self.overlay = 1,
                0x00F0 => self.overlay = 2,
                _ => {}
            },
            (Board::MslugX, 0x2F_FFE0..=0x2F_FFEF) => match addr & 0xF {
                0x0 => self.command = 0,
                0x2 | 0x4 => self.command |= value,
                0xA => {
                    self.command = 0;
                    self.bits_read = 0;
                }
                _ => {}
            },
            _ => return false,
        }
        true
    }

    /// A word read from `$200000-$2FFFFF`, when the board's chip answers there. `program` is the fixed program and `select` the word
    /// at `$10F00A` of the work RAM, both for Metal Slug X.
    pub fn read_word(
        &mut self,
        board: Board,
        addr: u32,
        program: &[u8],
        select: u16,
    ) -> Option<u16> {
        match board {
            // the chip has the lower data lines only
            Board::ProCt0 => Some(self.ct0.read(addr).into()),
            Board::MslugX if (0x2F_FFE0..=0x2F_FFEF).contains(&addr) => {
                let n = match self.command {
                    0x0001 => {
                        let n = self.bits_read;
                        self.bits_read = n.wrapping_add(1);
                        n
                    }
                    0x0FFF => u32::from(select).wrapping_sub(1),
                    _ => return Some(0),
                };
                let byte = program.get(MSLUGX_BITS + (n >> 3 & 0xFFF) as usize)?;
                Some(u16::from(byte >> (!n & 7) & 1))
            }
            Board::Sma(sma) if sma.random.contains(&addr) => {
                let v = self.random;
                self.random = sma_random(v);
                Some(v)
            }
            Board::Sma(_) if addr == 0x2F_E446 => Some(0x9A37),
            _ => None,
        }
    }

    /// The byte that hides the program's at `$100-$103` of The King of Fighters '98.
    pub fn overlay_byte(&self, board: Board, addr: usize) -> Option<u8> {
        if board != Board::Kof98 || !(0x100..0x104).contains(&addr) {
            return None;
        }
        match self.overlay {
            1 => Some([0x00, 0xC2, 0x00, 0xFD][addr & 3]),
            2 => Some([0x4E, 0x45, 0x4F, 0x2D][addr & 3]),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(p: &mut Protection, addr: u32) -> u8 {
        p.read_word(Board::ProCt0, addr & !1, &[], 0).unwrap() as u8
    }

    /// The answers Fatal Fury 2's own comparisons expect, read out of the program before the chip was understood (fact N45).
    #[test]
    fn the_shift_register_gives_what_fatal_fury_2_compares_with() {
        let mut p = Protection::default();
        assert!(p.write_word(Board::ProCt0, 0x25_5552, 0x5555));
        let mut answers = Vec::new();
        for addr in [0x25_5551, 0x2F_FFF1, 0x20_0001, 0x2F_F001] {
            answers.push(read(&mut p, addr));
            // the program writes the byte back, which shifts
            p.write_word(Board::ProCt0, addr & !1, 0);
        }
        assert_eq!(answers, [0xFF, 0x00, 0xFF, 0x00]);
        for (at, word, from, expected) in [
            (0x25_6782, 0x1234, 0x23_6001, [0xF0, 0x5A, 0x36, 0x01]),
            (0x25_6782, 0x1234, 0x23_6005, [0x0F, 0xA5, 0x63, 0x10]),
            (0x24_2812, 0x1824, 0x23_6009, [0x81, 0x42, 0x24, 0x18]),
            (0x24_2812, 0x1824, 0x23_600D, [0x18, 0x24, 0x42, 0x81]),
        ] {
            p.write_word(Board::ProCt0, at, word);
            let got = expected.map(|_| {
                let v = read(&mut p, from);
                p.write_word(Board::ProCt0, from & !1, 0);
                v
            });
            assert_eq!(got, expected, "${from:06X}");
        }
    }

    #[test]
    fn metal_slug_x_reads_its_own_program_bit_by_bit() {
        let mut program = vec![0u8; 0x10_0000];
        program[MSLUGX_BITS] = 0b1010_0000;
        let mut p = Protection::default();
        p.write_word(Board::MslugX, 0x2F_FFEA, 0);
        p.write_word(Board::MslugX, 0x2F_FFE2, 1);
        let bits: Vec<u16> = (0..4)
            .map(|_| p.read_word(Board::MslugX, 0x2F_FFE0, &program, 0).unwrap())
            .collect();
        assert_eq!(bits, [1, 0, 1, 0]);
        // the other command names the bit in the work RAM, counted from 1
        p.write_word(Board::MslugX, 0x2F_FFE0, 0);
        p.write_word(Board::MslugX, 0x2F_FFE4, 0x0FFF);
        assert_eq!(p.read_word(Board::MslugX, 0x2F_FFE0, &program, 3), Some(1));
        assert_eq!(p.read_word(Board::MslugX, 0x2F_FFE0, &program, 0), Some(0));
    }

    #[test]
    fn the_overlay_of_kof98_shows_after_its_command() {
        let mut p = Protection::default();
        assert_eq!(p.overlay_byte(Board::Kof98, 0x100), None);
        p.write_word(Board::Kof98, 0x20_AAAA, 0x0090);
        assert_eq!(p.overlay_byte(Board::Kof98, 0x101), Some(0xC2));
        p.write_word(Board::Kof98, 0x20_AAAA, 0x00F0);
        assert_eq!(p.overlay_byte(Board::Kof98, 0x102), Some(0x4F));
        assert_eq!(p.overlay_byte(Board::Kof98, 0x104), None);
        assert_eq!(p.overlay_byte(Board::Plain, 0x100), None);
    }
}
