//! The AGA palette and plane count (facts A1, A2).
use denise::Denise;

fn aga() -> Denise {
    let mut d = Denise::new();
    d.set_aga(true);
    d
}

#[test]
fn a_loct_clear_write_copies_the_high_nibbles_into_the_low_ones() {
    let mut d = aga();
    d.write_color(1, 0x0F7);
    assert_eq!(d.rgb_of(1), [0x00, 0xFF, 0x77]);
}

#[test]
fn a_loct_write_sets_only_the_low_nibbles() {
    let mut d = aga();
    d.write_color(1, 0x0F7);
    d.write_bplcon3(0x0C00 | 0x0200);
    d.write_color(1, 0x123);
    assert_eq!(d.rgb_of(1), [0x01, 0xF2, 0x73]);
}

#[test]
fn the_bank_bits_name_the_block_of_thirty_two() {
    let mut d = aga();
    d.write_bplcon3(0x0C00 | 3 << 13);
    d.write_color(2, 0xABC);
    assert_eq!(d.rgb_of(3 * 32 + 2), [0xAA, 0xBB, 0xCC]);
    assert_eq!(d.rgb_of(2), [0, 0, 0]);
}

#[test]
fn a_twelve_bit_chip_ignores_the_bank_and_loct() {
    let mut d = Denise::new();
    d.write_bplcon3(0x0C00 | 3 << 13);
    d.write_color(2, 0xABC);
    assert_eq!(d.color(2), 0xABC);
}
