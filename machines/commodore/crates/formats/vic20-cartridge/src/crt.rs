//! VIC-20 `.crt` files: the C64's container with another signature, and hardware types of its own. As VICE does, a banked board's chips are
//! taken in the order of the file; only the generic type looks at their load addresses.

use super::{BASES, Cartridge};
use c64_cartridge::{Chip, ChipKind, Crt};

const SIGNATURE: &[u8; 16] = b"VIC20 CARTRIDGE ";
const C64_SIGNATURE: &[u8; 16] = b"C64 CARTRIDGE   ";
const BANK: usize = 0x2000;

/// The boards with registers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    MegaCart,
    BehrBonz,
    FlashPlugin,
    UltiMem,
    FinalExpansion,
}

impl Kind {
    pub const ALL: [Kind; 5] = [
        Kind::MegaCart,
        Kind::BehrBonz,
        Kind::FlashPlugin,
        Kind::UltiMem,
        Kind::FinalExpansion,
    ];

    /// What the option that names a raw image's board calls it.
    pub fn key(self) -> &'static str {
        match self {
            Kind::MegaCart => "megacart",
            Kind::BehrBonz => "behrbonz",
            Kind::FlashPlugin => "flashplugin",
            Kind::UltiMem => "ultimem",
            Kind::FinalExpansion => "finalexpansion",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::MegaCart => "Mega-Cart",
            Kind::BehrBonz => "Behr Bonz",
            Kind::FlashPlugin => "Vic Flash Plugin",
            Kind::UltiMem => "UltiMem",
            Kind::FinalExpansion => "Final Expansion",
        }
    }

    fn hardware_type(self) -> u16 {
        Kind::ALL.iter().position(|&kind| kind == self).unwrap_or(0) as u16 + 1
    }

    fn sizes(self) -> &'static [usize] {
        match self {
            Kind::MegaCart | Kind::BehrBonz => &[0x20_0000],
            Kind::FlashPlugin => &[0x40_0000],
            Kind::UltiMem => &[0x8_0000, 0x80_0000, 0x100_0000],
            Kind::FinalExpansion => &[0x8_0000],
        }
    }

    /// A raw image. The Final Expansion's may be shorter than its chip: a program of up to 32K ends where the first 32K do.
    pub fn image(self, bytes: &[u8]) -> Result<Vec<u8>, String> {
        if self == Kind::FinalExpansion && !bytes.is_empty() && bytes.len() <= 0x8_0000 {
            let mut image = vec![0xff; 0x8_0000];
            let start = 0x8000usize.saturating_sub(bytes.len().next_multiple_of(0x1000));
            image[start..start + bytes.len()].copy_from_slice(bytes);
            return Ok(image);
        }
        if !self.sizes().contains(&bytes.len()) {
            return Err(format!(
                "a {} image of {} bytes (expected {:?})",
                self.name(),
                bytes.len(),
                self.sizes()
            ));
        }
        Ok(bytes.to_vec())
    }
}

#[derive(Debug, Clone)]
pub enum Image {
    Generic(Cartridge),
    Board { kind: Kind, image: Vec<u8> },
}

pub fn parse(bytes: &[u8]) -> Result<Image, String> {
    if bytes.get(..16) != Some(SIGNATURE) {
        return Err(match bytes.get(..16) == Some(C64_SIGNATURE) {
            true => "this .crt is a C64 cartridge, not a VIC-20 one".to_string(),
            false => "missing the \"VIC20 CARTRIDGE\" signature".to_string(),
        });
    }
    let mut file = bytes.to_vec();
    file[..16].copy_from_slice(C64_SIGNATURE);
    let crt = c64_cartridge::parse(&file).map_err(|error| error.to_string())?;
    if crt.hardware_type == 0 {
        return generic(&crt).map(Image::Generic);
    }
    let kind = Kind::ALL
        .into_iter()
        .find(|kind| kind.hardware_type() == crt.hardware_type)
        .ok_or_else(|| {
            let names = Kind::ALL.map(Kind::name).join(", ");
            format!(
                "VIC-20 .crt hardware type {} is not supported (supported: 0 generic, {names})",
                crt.hardware_type
            )
        })?;
    if crt.chips.iter().any(|chip| chip.data.len() != BANK) {
        return Err(format!("a {} .crt holds chips of 8K only", kind.name()));
    }
    let data: Vec<u8> = crt.chips.into_iter().flat_map(|chip| chip.data).collect();
    if !kind.sizes().contains(&data.len()) {
        return Err(format!(
            "a {} .crt with {} chips",
            kind.name(),
            data.len() / BANK
        ));
    }
    Ok(Image::Board { kind, image: data })
}

fn generic(crt: &Crt) -> Result<Cartridge, String> {
    let mut cartridge = Cartridge {
        blocks: std::array::from_fn(|_| None),
    };
    for chip in &crt.chips {
        let base = chip.load_address & 0xe000;
        let offset = usize::from(chip.load_address & 0x1fff);
        let block = BASES.iter().position(|&block| block == base);
        let (Some(block), true) = (block, offset + chip.data.len() <= BANK) else {
            return Err(format!(
                "a VIC-20 .crt chip of {} bytes at ${:04x} is not inside a cartridge block",
                chip.data.len(),
                chip.load_address
            ));
        };
        let block = cartridge.blocks[block].get_or_insert_with(|| vec![0xff; BANK]);
        block[offset..offset + chip.data.len()].copy_from_slice(&chip.data);
    }
    Ok(cartridge)
}

/// A board's contents as a `.crt` file.
pub fn write(kind: Kind, image: &[u8]) -> Vec<u8> {
    let flash = !matches!(kind, Kind::MegaCart | Kind::BehrBonz);
    let chips = image
        .chunks(BANK)
        .enumerate()
        .map(|(bank, data)| Chip {
            kind: if flash {
                ChipKind::Flash
            } else {
                ChipKind::Rom
            },
            bank: bank as u16,
            load_address: 0xa000,
            data: data.to_vec(),
        })
        .collect();
    let mut file = c64_cartridge::write(&Crt {
        version: 0x0200,
        hardware_type: kind.hardware_type(),
        exrom_level: false,
        game_level: false,
        name: kind.name().to_string(),
        chips,
    });
    file[..16].copy_from_slice(SIGNATURE);
    file[0x14..0x16].copy_from_slice(&0x0200u16.to_be_bytes());
    file
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn boards_round_trip_and_wrong_files_are_refused_in_words() {
        for kind in Kind::ALL {
            let mut image = vec![0; kind.sizes()[0]];
            image[BANK] = 7;
            let file = write(kind, &image);
            let Image::Board {
                kind: read,
                image: back,
            } = parse(&file).unwrap()
            else {
                panic!();
            };
            assert!(read == kind && back == image);
            let short = parse(&file[..file.len() - BANK - 16]).unwrap_err();
            assert!(short.contains(kind.name()), "{short}");
        }
        let mut file = write(Kind::MegaCart, &vec![0; 0x20_0000]);
        file[0x17] = 6;
        assert!(parse(&file).unwrap_err().contains("type 6"));
        file[..16].copy_from_slice(C64_SIGNATURE);
        assert!(parse(&file).unwrap_err().contains("C64"));
        assert!(parse(&[0; 8]).is_err());
    }

    #[test]
    fn generic_chips_go_to_their_blocks() {
        let chip = |load_address, data| Chip {
            kind: ChipKind::Rom,
            bank: 0,
            load_address,
            data,
        };
        let file = |chips| {
            let mut file = c64_cartridge::write(&Crt {
                version: 0x0200,
                hardware_type: 0,
                exrom_level: false,
                game_level: false,
                name: String::new(),
                chips,
            });
            file[..16].copy_from_slice(SIGNATURE);
            file
        };
        let both = file(vec![
            chip(0x6000, vec![1; 8192]),
            chip(0xb000, vec![2; 4096]),
        ]);
        let Image::Generic(cart) = parse(&both).unwrap() else {
            panic!();
        };
        assert_eq!(
            [0x6000, 0x7fff, 0xafff, 0xb000, 0x2000].map(|at| cart.read(at)),
            [Some(1), Some(1), Some(0xff), Some(2), None]
        );
        for chip in [chip(0x0400, vec![0; 2048]), chip(0xb000, vec![0; 8192])] {
            assert!(parse(&file(vec![chip])).is_err());
        }
    }

    #[test]
    fn a_short_final_expansion_image_ends_with_the_first_32k() {
        let image = Kind::FinalExpansion.image(&[9; 0x1800]).unwrap();
        assert_eq!(
            (image[0x5fff], image[0x6000], image[0x77ff], image[0x7800]),
            (0xff, 9, 9, 0xff)
        );
        assert!(Kind::FinalExpansion.image(&[]).is_err());
        assert!(Kind::UltiMem.image(&[0; 0x2000]).is_err());
    }
}
