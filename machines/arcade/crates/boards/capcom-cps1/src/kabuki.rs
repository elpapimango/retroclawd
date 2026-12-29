//! The Kabuki, a Z80 that decrypts its program, opcodes one way and data another (fact C55).

/// A chip's key: two that say which pairs of bits change places, one added to the address, and one for all bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Key {
    swaps: [u32; 2],
    address: u16,
    xor: u8,
}

const fn key(first: u32, second: u32, address: u16, xor: u8) -> Key {
    Key {
        swaps: [first, second],
        address,
        xor,
    }
}

pub(crate) const WOF: Key = key(0x0123_4567, 0x5416_3072, 0x5151, 0x51);
pub(crate) const DINO: Key = key(0x7654_3210, 0x2460_1357, 0x4343, 0x43);
pub(crate) const PUNISHER: Key = key(0x6745_2103, 0x7531_6024, 0x2222, 0x22);
pub(crate) const SLAMMAST: Key = key(0x5432_1076, 0x6543_2107, 0x3131, 0x19);

/// Bytes of the program that are encrypted: the ones the Z80 sees without a bank.
const LEN: usize = 0x8000;

/// Swaps the bits of each pair whose digit in `digits`, the lowest for the lowest pair, names a set bit of `select`.
fn swap_pairs(byte: u8, digits: [u32; 4], select: u8) -> u8 {
    (0..4).fold(byte, |byte, pair| {
        if select >> (digits[pair] & 7) & 1 == 0 {
            return byte;
        }
        let bits = byte >> (2 * pair) & 3;
        byte & !(3 << (2 * pair)) | (bits >> 1 | bits << 1 & 2) << (2 * pair)
    })
}

impl Key {
    fn byte(&self, byte: u8, select: u16) -> u8 {
        let [low, high] = select.to_le_bytes();
        let digits = |n: usize, half: u32| -> [u32; 4] {
            std::array::from_fn(|i| self.swaps[n] >> (16 * half + 4 * i as u32) & 0xF)
        };
        let reversed = |n, half| {
            let mut digits = digits(n, half);
            digits.reverse();
            digits
        };
        let byte = swap_pairs(byte, digits(0, 0), low).rotate_left(1);
        let byte = (swap_pairs(byte, reversed(0, 1), low) ^ self.xor).rotate_left(1);
        let byte = swap_pairs(byte, reversed(1, 0), high).rotate_left(1);
        swap_pairs(byte, digits(1, 1), high)
    }

    /// Decrypts the program at the start of `rom` into the data the Z80 reads there, and returns its opcodes.
    pub(crate) fn decrypt(&self, rom: &mut [u8]) -> Vec<u8> {
        let program = &mut rom[..LEN];
        let opcodes = std::iter::zip(0u16.., &*program)
            .map(|(at, &byte)| self.byte(byte, at.wrapping_add(self.address)))
            .collect();
        for (at, byte) in std::iter::zip(0u16.., program) {
            let select = (at ^ 0x1FC0).wrapping_add(self.address).wrapping_add(1);
            *byte = self.byte(*byte, select);
        }
        opcodes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairs_change_places_where_the_key_says() {
        // digits 0-3: bits 0, 2 and 3 of the selection swap the pairs 0, 2 and 3
        assert_eq!(
            swap_pairs(0b01_10_01_10, [0, 1, 2, 3], 0b1101),
            0b10_01_01_01
        );
        // the same byte is another one at another address, and as an opcode
        let mut rom = vec![0xA7; LEN];
        let opcodes = DINO.decrypt(&mut rom);
        assert!(opcodes.iter().any(|&b| b != opcodes[0]));
        assert_ne!(opcodes, rom);
        // every byte value stays apart from the others: nothing is lost
        let mut seen = [false; 256];
        (0..=255).for_each(|b| seen[usize::from(WOF.byte(b, 0x1234))] = true);
        assert!(seen.iter().all(|&s| s));
    }
}
