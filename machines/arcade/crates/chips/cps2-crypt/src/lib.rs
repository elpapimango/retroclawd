//! The CPS2 board's encryption (facts P20-P21 in `machines/arcade/docs/hardware-facts.md`): a 68000 opcode is stored
//! encrypted with a key that depends on its address; data is not encrypted. The networks' wiring and S-boxes are the
//! chip's, recovered by Andreas Naive; they are here as wire lists and truth tables.
#![forbid(unsafe_code)]

/// The length of a key file.
pub const KEY_BYTES: usize = 20;

/// Six input bits (each XORed with a key bit) to two output bits.
#[derive(Clone, Copy)]
struct SBox {
    /// Which bits of the round's byte are the low bits of the index; the rest of it is key bits alone.
    inputs: &'static [u8],
    outputs: [u8; 2],
    /// The truth table of each output: bit `n` is its value for index `n`.
    truth: [u64; 2],
}

const fn sbox(inputs: &'static [u8], outputs: [u8; 2], truth: [u64; 2]) -> SBox {
    SBox {
        inputs,
        outputs,
        truth,
    }
}

/// The boxes of the network that turns an address into a key change, round by round. A round's 24 key bits go to its
/// boxes in this order, six to a box.
const NETWORK_1: [[SBox; 4]; 4] = [
    [
        sbox(
            &[3, 4, 5, 6],
            [3, 6],
            [0xCE29_27F0_7637_69D0, 0x9BF6_0453_8FE8_AB06],
        ),
        sbox(
            &[0, 1, 2, 4, 7],
            [2, 7],
            [0x2E3D_A7F6_E90E_85E1, 0x3BE7_487C_EE8B_C21D],
        ),
        sbox(
            &[0, 1, 2, 3, 6, 7],
            [0, 1],
            [0x01FB_4A16_482A_B31D, 0x1A2D_214B_02B0_F5C5],
        ),
        sbox(
            &[0, 1, 3, 5, 6, 7],
            [4, 5],
            [0xF4E3_27AA_0D5C_B589, 0xC4D7_7901_883B_6E6B],
        ),
    ],
    [
        sbox(
            &[0, 1, 2, 3, 6],
            [1, 6],
            [0x652D_5B28_65FB_CAD3, 0x4AC9_B346_BFDA_A257],
        ),
        sbox(
            &[2, 4, 5, 6, 7],
            [5, 7],
            [0x14DA_AA90_D54B_41B5, 0x5DAC_95C7_B833_E42E],
        ),
        sbox(
            &[1, 2, 3, 4, 5, 7],
            [0, 3],
            [0xE871_3777_1D8F_30B2, 0xB98E_0E54_FCF4_2E08],
        ),
        sbox(
            &[0, 1, 3, 4, 6, 7],
            [2, 4],
            [0xD7EA_E22F_5457_DD3A, 0xE200_9D6E_5426_4279],
        ),
    ],
    [
        sbox(
            &[0, 1, 5, 6, 7],
            [0, 5],
            [0xFE08_E6D9_814A_4078, 0xFA21_CCE1_C13C_C518],
        ),
        sbox(
            &[2, 3, 4, 6, 7],
            [6, 7],
            [0xF3C9_4D69_9279_144A, 0x8AAE_2775_680C_B76F],
        ),
        sbox(
            &[0, 2, 3, 4, 5, 6],
            [1, 4],
            [0x0847_6746_4306_8279, 0x1861_4989_4593_1DA5],
        ),
        sbox(
            &[0, 1, 2, 3, 5, 7],
            [2, 3],
            [0x74CE_4597_687B_EB62, 0x167E_3E56_E618_07D0],
        ),
    ],
    [
        sbox(
            &[1, 2, 3, 4, 5, 7],
            [0, 4],
            [0x7760_4B6A_4AAB_15DF, 0x6551_9DD8_9ED3_A780],
        ),
        sbox(
            &[0, 1, 2, 3, 5, 6],
            [1, 3],
            [0x4E7A_82A7_310C_6F21, 0x3C12_2AB4_3C47_AB81],
        ),
        sbox(
            &[0, 2, 4, 5, 6, 7],
            [2, 6],
            [0x7DAE_8309_4965_44E6, 0x4EB1_18ED_03F9_4D48],
        ),
        sbox(
            &[0, 1, 3, 4, 6, 7],
            [5, 7],
            [0x2813_56DF_E18E_1CA2, 0x3711_7E28_D3EC_B38C],
        ),
    ],
];

/// The boxes of the network that decrypts an opcode.
const NETWORK_2: [[SBox; 4]; 4] = [
    [
        sbox(
            &[0, 3, 4, 5, 7],
            [6, 7],
            [0xFCE3_52CA_6404_9B90, 0x4B28_9AF0_57A9_3095],
        ),
        sbox(
            &[1, 2, 3, 4, 6],
            [3, 5],
            [0x7CE7_680F_FC03_318B, 0x47E9_83FA_39EE_0528],
        ),
        sbox(
            &[1, 2, 4, 5, 6, 7],
            [1, 4],
            [0xFB21_A80C_068D_A9F1, 0x9671_3C41_8B16_46FC],
        ),
        sbox(
            &[0, 2, 3, 5, 6, 7],
            [0, 2],
            [0x1A37_09A2_B11A_BDD7, 0x722B_E143_318B_7376],
        ),
    ],
    [
        sbox(
            &[0, 2, 4, 6],
            [4, 6],
            [0x6B06_3B78_83AB_B9D7, 0x1426_8567_DDF0_A155],
        ),
        sbox(
            &[1, 3, 4, 5, 6, 7],
            [0, 3],
            [0x27B3_88CA_45E6_8F5A, 0x44B9_D513_1BDA_D1BA],
        ),
        sbox(
            &[0, 1, 3, 4, 5, 7],
            [1, 7],
            [0x9505_A9D3_D969_B158, 0x4EDD_B20F_611E_8E34],
        ),
        sbox(
            &[1, 2, 3, 5, 6, 7],
            [2, 5],
            [0x24D7_D23E_40DB_5304, 0x7880_760F_B36F_766A],
        ),
    ],
    [
        sbox(
            &[2, 3, 4, 6],
            [3, 5],
            [0xE570_383B_5338_9CEA, 0x7270_7EE4_B81A_1BB5],
        ),
        sbox(
            &[0, 1, 3, 5, 7],
            [0, 2],
            [0x21CF_0411_64AF_5C5D, 0x3CDA_2189_8FC5_414F],
        ),
        sbox(
            &[0, 1, 2, 3, 5, 7],
            [1, 6],
            [0xE871_A641_09AE_5C64, 0x655F_748E_87AB_E873],
        ),
        sbox(
            &[0, 2, 4, 5, 6, 7],
            [4, 7],
            [0xC4C1_42E7_7E6E_1BC5, 0x36F7_F113_8C90_61AE],
        ),
    ],
    [
        sbox(
            &[0, 1, 3, 6, 7],
            [0, 3],
            [0x7FCB_D8E1_9322_27EC, 0x18D0_61B5_3FB4_88D1],
        ),
        sbox(
            &[0, 1, 2, 4, 5, 6],
            [4, 7],
            [0x2D64_6BE4_D24B_50E9, 0x9BE8_43BB_F920_0E66],
        ),
        sbox(
            &[0, 2, 3, 4, 5, 7],
            [1, 2],
            [0xE954_D3E6_498B_4C5A, 0x98E8_8722_A771_C277],
        ),
        sbox(
            &[2, 3, 4, 5, 6, 7],
            [5, 6],
            [0xB2D2_7AE3_4915_8F88, 0x63BA_C8DA_5F4C_9379],
        ),
    ],
];

/// Which key bit each round key bit is, for the first and the second network.
const ROUND_KEY_1: [u8; 96] = [
    33, 58, 49, 36, 0, 31, 22, 30, 3, 16, 5, 53, 10, 41, 23, 19, 27, 39, 43, 6, 34, 12, 61, 21, 48,
    13, 32, 35, 6, 42, 43, 14, 21, 41, 52, 25, 18, 47, 46, 37, 57, 53, 20, 8, 55, 54, 59, 60, 27,
    33, 35, 18, 8, 15, 63, 1, 50, 44, 16, 46, 5, 4, 45, 51, 38, 25, 13, 11, 62, 29, 48, 2, 59, 61,
    62, 56, 51, 57, 54, 9, 24, 63, 22, 7, 26, 42, 45, 40, 23, 14, 2, 31, 52, 28, 44, 17,
];
const ROUND_KEY_2: [u8; 96] = [
    34, 9, 32, 24, 44, 54, 38, 61, 47, 13, 28, 7, 29, 58, 18, 1, 20, 60, 15, 6, 11, 43, 39, 19, 63,
    23, 16, 62, 54, 40, 31, 3, 56, 61, 17, 25, 47, 38, 55, 57, 5, 4, 15, 42, 22, 7, 2, 19, 46, 37,
    29, 39, 12, 30, 49, 57, 31, 41, 26, 27, 24, 36, 11, 63, 33, 16, 56, 62, 48, 60, 59, 32, 12, 30,
    53, 48, 10, 0, 50, 35, 3, 59, 14, 49, 51, 45, 44, 2, 21, 33, 55, 52, 23, 28, 8, 26,
];
/// Which bit of the first network's result each bit of the key change is.
const CHANGE: [u8; 64] = [
    5, 10, 14, 9, 4, 0, 15, 6, 1, 8, 3, 2, 12, 7, 13, 11, 5, 12, 7, 2, 13, 11, 9, 14, 4, 1, 6, 10,
    8, 0, 15, 3, 4, 10, 2, 0, 6, 9, 12, 1, 11, 7, 15, 8, 13, 5, 14, 3, 14, 11, 12, 7, 4, 5, 2, 10,
    1, 15, 0, 9, 8, 6, 13, 3,
];
/// Boxes with fewer than six inputs take some of them twice, under two key bits: the second index bit is then the XOR of
/// both key bits. The round key bits are paired here (from, into).
const TWICE_1: [(u8, u8); 7] = [
    (1, 4),
    (2, 5),
    (8, 11),
    (24, 29),
    (32, 35),
    (49, 53),
    (56, 59),
];
const TWICE_2: [(u8, u8); 8] = [
    (0, 5),
    (6, 11),
    (24, 29),
    (25, 28),
    (50, 53),
    (51, 52),
    (55, 59),
    (73, 77),
];

/// The bits of a word that go to the two halves of a network.
const HALVES_1: [[u8; 8]; 2] = [[10, 4, 6, 7, 2, 13, 15, 14], [0, 1, 3, 5, 8, 9, 11, 12]];
const HALVES_2: [[u8; 8]; 2] = [[6, 0, 2, 13, 1, 4, 14, 7], [3, 5, 9, 10, 8, 15, 12, 11]];

/// Collects bits of `value`: bit `n` of the result is bit `from[n]`.
fn gather(value: u64, from: &[u8]) -> u128 {
    from.iter()
        .enumerate()
        .fold(0, |all, (n, &bit)| all | u128::from(value >> bit & 1) << n)
}

/// A box with its answers worked out: the index bits of every byte, and the output byte of every index.
struct Ready {
    index: [u8; 256],
    output: [u8; 64],
}

impl Ready {
    fn new(sbox: &SBox) -> Ready {
        Ready {
            index: std::array::from_fn(|byte| gather(byte as u64, sbox.inputs) as u8),
            output: std::array::from_fn(|n| {
                ((sbox.truth[0] >> n & 1) as u8 * (1 << sbox.outputs[0]))
                    | ((sbox.truth[1] >> n & 1) as u8 * (1 << sbox.outputs[1]))
            }),
        }
    }
}

struct Network {
    rounds: [[Ready; 4]; 4],
    halves: [[u8; 8]; 2],
}

impl Network {
    fn new(boxes: &[[SBox; 4]; 4], halves: [[u8; 8]; 2]) -> Network {
        Network {
            rounds: std::array::from_fn(|r| std::array::from_fn(|b| Ready::new(&boxes[r][b]))),
            halves,
        }
    }

    fn round(&self, round: usize, byte: u8, key: u128) -> u8 {
        let key = (key >> (24 * round)) as u32;
        self.rounds[round]
            .iter()
            .enumerate()
            .fold(0, |out, (n, b)| {
                let at = b.index[usize::from(byte)] ^ (key >> (6 * n)) as u8 & 0x3F;
                out | b.output[usize::from(at)]
            })
    }

    fn run(&self, word: u16, key: u128) -> u16 {
        let half = |n: usize| gather(u64::from(word), &self.halves[n]) as u8;
        let (mut right, mut left) = (half(0), half(1));
        left ^= self.round(0, right, key);
        right ^= self.round(1, left, key);
        left ^= self.round(2, right, key);
        right ^= self.round(3, left, key);
        // the halves come out exchanged
        let spread = |byte: u8, to: &[u8; 8]| {
            (0..8).fold(0u16, |all, n| all | u16::from(byte >> n & 1) << to[n])
        };
        spread(left, &self.halves[0]) | spread(right, &self.halves[1])
    }
}

fn round_key(key: u64, bits: &[u8; 96], twice: &[(u8, u8)]) -> u128 {
    let mut round_key = gather(key, bits);
    for &(from, into) in twice {
        round_key ^= (round_key >> from & 1) << into;
    }
    round_key
}

/// What a key file says: the key and the encrypted range in bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Key {
    key: u64,
    range: std::ops::Range<usize>,
}

impl Key {
    pub fn new(file: &[u8; KEY_BYTES]) -> Key {
        let word = |n: usize| {
            (0..16).fold(0u16, |word, b| {
                let bit = (317 - (n * 16 + b)) % 160;
                word << 1 | u16::from(file[bit / 8] >> (7 - bit % 8) & 1)
            })
        };
        let half = |n: usize| u64::from(word(n)) << 16 | u64::from(word(n + 1));
        let end = word(9);
        Key {
            key: half(0) | half(2) << 32,
            // $FFFF is what a board that lost its battery has: none of the ROM is encrypted for it
            range: if end == 0xFFFF {
                0xFF_0000..0x100_0000
            } else {
                0..(usize::from(!end & 0x3FF) + 1) << 14
            },
        }
    }

    /// The program as the 68000 fetches it, from the ROM as it reads data (big-endian words).
    pub fn decrypt(&self, rom: &[u8]) -> Vec<u8> {
        let mut plain = rom.to_vec();
        let addresses = Network::new(&NETWORK_1, HALVES_1);
        let opcodes = Network::new(&NETWORK_2, HALVES_2);
        let address_key = round_key(self.key, &ROUND_KEY_1, &TWICE_1);
        // MAME's end is one word further than the range's last byte
        let end = (self.range.end + 2).min(rom.len());
        // the key repeats every 64 K words, so each is worked out once
        for low in 0..0x1_0000 {
            let change = gather(u64::from(addresses.run(low as u16, address_key)), &CHANGE) as u64;
            let key = round_key(self.key ^ change, &ROUND_KEY_2, &TWICE_2);
            for at in (low * 2..end).step_by(0x2_0000) {
                if at >= self.range.start && at + 1 < end {
                    let word = u16::from_be_bytes([rom[at], rom[at + 1]]);
                    plain[at..at + 2].copy_from_slice(&opcodes.run(word, key).to_be_bytes());
                }
            }
        }
        plain
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values of MAME's algorithm for keys that belong to no game.
    #[test]
    fn known_words_decrypt_as_in_the_reference() {
        let cases = [
            (0, [0x5D1F, 0xC068, 0xE959, 0xCC74, 0xB617]),
            (
                0x89AB_CDEF_0123_4567,
                [0x3567, 0xFF98, 0xDFAD, 0x124B, 0xB93C],
            ),
        ];
        let words = [
            (0x0000, 0),
            (0x4E71, 1),
            (0x1234, 0x8000),
            (0xFFFF, 0x1_FFFF),
            (0x60FE, 0xABCD),
        ];
        for (key, expected) in cases {
            let key = Key {
                key,
                range: 0..0x4_0000,
            };
            let mut rom = vec![0; 0x4_0000];
            for (word, at) in words {
                rom[at * 2..at * 2 + 2].copy_from_slice(&u16::to_be_bytes(word));
            }
            let plain = key.decrypt(&rom);
            let found = words.map(|(_, at)| u16::from_be_bytes([plain[at * 2], plain[at * 2 + 1]]));
            assert_eq!(found, expected);
        }
    }

    #[test]
    fn a_key_file_is_read_backwards() {
        // the first bit of the key is bit 157, the last one 158
        let mut file = [0; KEY_BYTES];
        file[19] = 0x04;
        assert_eq!(Key::new(&file).key, 1 << 31);
        // word 9 all ones: a dead board
        let bits = (144..160).map(|b| (317 - b) % 160);
        let mut file = [0; KEY_BYTES];
        bits.for_each(|b: usize| file[b / 8] |= 0x80 >> (b % 8));
        assert_eq!(Key::new(&file).range, 0xFF_0000..0x100_0000);
        // only the range is decrypted
        assert_eq!(Key::new(&[0; 20]).range, 0..0x100_0000);
    }
}
