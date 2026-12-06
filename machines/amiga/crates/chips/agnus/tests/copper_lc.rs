//! The Copper location registers keep 21 bits on the chips that address 2 MiB (fact A2).
use agnus::copper::Copper;

#[test]
fn a_low_word_write_keeps_address_bits_19_and_20() {
    let mut c = Copper::default();
    c.write_cop1lc(true, 0x0010);
    c.write_cop1lc(false, 0x2000);
    c.strobe_cop1();
    assert_eq!(c.pc(), 0x10_2000);
    c.write_cop2lc(true, 0x0018);
    c.write_cop2lc(false, 0x0004);
    c.strobe_cop2();
    assert_eq!(c.pc(), 0x18_0004);
}
