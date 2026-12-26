//! What is in the cartridge slot: an 8-bit computer cartridge, or a 5200 one.
use atari_media::Cartridge;

/// A 5200 cartridge in the 32 KiB window `$4000-$BFFF` (Altirra Hardware Reference 13.2). 4 and 8 KiB parts repeat
/// through the window, 32 KiB fills it. 16 KiB boards come in two wirings: one chip (the image repeats at `$8000`)
/// and two chips (the first 8 KiB at `$4000` and `$6000`, the second at `$8000` and `$A000`).
pub struct Console {
    rom: Vec<u8>,
    one_chip: bool,
}

/// CAR header types of the 5200 boards (atari800's published `cart.txt`).
const CAR_32K: u32 = 4;
const CAR_16K_TWO_CHIP: u32 = 6;
const CAR_16K_ONE_CHIP: u32 = 16;
const CAR_8K: u32 = 19;
const CAR_4K: u32 = 20;

impl Console {
    pub fn from_car_type(rom: Vec<u8>, car_type: u32) -> Result<Self, String> {
        let size = match car_type {
            CAR_32K => 0x8000,
            CAR_16K_TWO_CHIP | CAR_16K_ONE_CHIP => 0x4000,
            CAR_8K => 0x2000,
            CAR_4K => 0x1000,
            _ => return Err(format!("unsupported 5200 CAR type {car_type}")),
        };
        if rom.len() != size {
            return Err(format!(
                "5200 CAR type {car_type} needs {size} bytes, not {}",
                rom.len()
            ));
        }
        Ok(Self {
            rom,
            one_chip: car_type == CAR_16K_ONE_CHIP,
        })
    }

    pub fn parse(extension: &str, bytes: &[u8]) -> Result<Self, String> {
        if extension.eq_ignore_ascii_case("car") {
            let header = bytes
                .get(..16)
                .filter(|h| h.starts_with(b"CART"))
                .ok_or("invalid CAR header")?;
            let car_type = u32::from_be_bytes(header[4..8].try_into().expect("4 bytes"));
            return Self::from_car_type(bytes[16..].to_vec(), car_type);
        }
        if !["a52", "bin", "rom"]
            .iter()
            .any(|e| extension.eq_ignore_ascii_case(e))
        {
            return Err(format!(
                "unsupported 5200 cartridge format {extension}; expected a52, bin, rom or car"
            ));
        }
        let car_type = match bytes.len() {
            0x8000 => CAR_32K,
            0x4000 if looks_one_chip(bytes) => CAR_16K_ONE_CHIP,
            0x4000 => CAR_16K_TWO_CHIP,
            0x2000 => CAR_8K,
            0x1000 => CAR_4K,
            size => return Err(format!("unsupported 5200 cartridge size {size}")),
        };
        Self::from_car_type(bytes.to_vec(), car_type)
    }

    fn read(&self, address: u16) -> Option<u8> {
        if !(0x4000..=0xbfff).contains(&address) {
            return None;
        }
        let at = usize::from(address - 0x4000);
        let index = if self.rom.len() == 0x4000 && !self.one_chip {
            (at & 0x1fff) | ((at >= 0x4000) as usize * 0x2000)
        } else {
            at & (self.rom.len() - 1)
        };
        Some(self.rom[index])
    }

    fn car_type(&self) -> u32 {
        match self.rom.len() {
            0x8000 => CAR_32K,
            0x4000 if self.one_chip => CAR_16K_ONE_CHIP,
            0x4000 => CAR_16K_TWO_CHIP,
            0x2000 => CAR_8K,
            _ => CAR_4K,
        }
    }
}

/// A 16 KiB dump does not say how its board is wired. A one-chip program is linked at `$8000-$BFFF` and addresses
/// its top quarter a lot; a two-chip one is linked at `$4000-$7FFF` plus its second chip at either of its two places.
/// So: many absolute operands in `$A000-$BFFF` and few in `$4000-$5FFF` means one chip. A CAR header settles it.
fn looks_one_chip(rom: &[u8]) -> bool {
    let (mut top, mut low) = (0u32, 0u32);
    for code in rom.windows(3) {
        // JSR, JMP, LDA abs, LDA abs,X, LDA abs,Y
        if matches!(code[0], 0x20 | 0x4c | 0xad | 0xbd | 0xb9) {
            match code[2] {
                0xa0..=0xbf => top += 1,
                0x40..=0x5f => low += 1,
                _ => {}
            }
        }
    }
    top > 40 && top > 2 * low
}

pub enum Slot {
    Computer(Cartridge),
    Console(Console),
}

impl Slot {
    pub fn read(&self, address: u16) -> Option<u8> {
        match self {
            Self::Computer(cart) => cart.read(address),
            Self::Console(cart) => cart.read(address),
        }
    }
    pub fn write_control(&mut self, address: u16, value: u8) {
        if let Self::Computer(cart) = self {
            cart.write_control(address, value);
        }
    }
    pub fn rom(&self) -> &[u8] {
        match self {
            Self::Computer(cart) => cart.rom(),
            Self::Console(cart) => &cart.rom,
        }
    }
    /// The CAR header's type number of this board.
    pub fn car_type(&self) -> u32 {
        match self {
            Self::Computer(cart) => cart.mapper().car_type(),
            Self::Console(cart) => cart.car_type(),
        }
    }
    pub fn bank(&self) -> u8 {
        match self {
            Self::Computer(cart) => cart.bank(),
            Self::Console(_) => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sixteen_k_wirings_and_mirrors() {
        let rom: Vec<u8> = (0..0x4000).map(|i| (i >> 8) as u8).collect();
        let two = Console::from_car_type(rom.clone(), CAR_16K_TWO_CHIP).unwrap();
        assert_eq!(two.read(0x6000), two.read(0x4000));
        assert_eq!(two.read(0x8000), Some(0x20));
        assert_eq!(two.read(0xbfff), Some(0x3f));
        let one = Console::from_car_type(rom, CAR_16K_ONE_CHIP).unwrap();
        assert_eq!(one.read(0x8000), Some(0));
        assert_eq!(one.read(0x6000), Some(0x20));
        assert_eq!(one.read(0x3fff), None);
    }

    #[test]
    fn small_parts_repeat_and_bad_sizes_fail() {
        let cart = Console::parse("a52", &[7; 0x1000]).unwrap();
        assert_eq!(cart.read(0xbfff), Some(7));
        assert!(Console::parse("a52", &[0; 0x3000]).is_err());
        assert!(Console::parse("xex", &[0; 0x1000]).is_err());
    }
}
