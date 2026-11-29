//! The ADPCM block's RAM side: its 64 KB, the address latch, the read and write addresses, the length and the transfer
//! of records from the drive into it (fact D6, and the developer library's use of the registers, HUC in the facts file).
//! Playback decodes the RAM as 4-bit ADPCM, the OKI/Dialogic algorithm the MSM5205 uses (fact D19), at the rate `$180E`
//! picks (fact D20).

use serde::{Deserialize, Serialize};

pub const ADPCM_RAM: usize = 0x1_0000;

/// `$180D` bits (fact D6).
const SET_WR: u8 = 0x02;
const SET_RD: u8 = 0x08;
const SET_SZ: u8 = 0x10;
const PLAY: u8 = 0x20;
const AUTO: u8 = 0x40;
const RESET: u8 = 0x80;

/// Interrupt bits (fact D3): length at or below `$7FFF`, and the end.
pub const INT_HALF: u8 = 0x04;
pub const INT_END: u8 = 0x08;

/// The step sizes of the 49 step indexes, and how a nibble's magnitude moves the index (fact D19).
const STEPS: [u16; 49] = [
    16, 17, 19, 21, 23, 25, 28, 31, 34, 37, 41, 45, 50, 55, 60, 66, 73, 80, 88, 97, 107, 118, 130,
    143, 157, 173, 190, 209, 230, 253, 279, 307, 337, 371, 408, 449, 494, 544, 598, 658, 724, 796,
    876, 963, 1060, 1166, 1282, 1411, 1552,
];
const INDEX_MOVE: [i8; 8] = [-1, -1, -1, -1, 2, 4, 6, 8];

/// Master clocks of one nibble at rate `$F`, times 100: 669.66 (about 32.07 kHz); rate r takes `16 - r` times as long
/// (fact D20).
const NIBBLE_X100: u64 = 66_966;
const MASTER_HZ: u64 = 21_477_272;
const OUT_RATE: u64 = 44_100;
/// The decoder's 12-bit value to the mix (fact D20, fitted to the reference).
const GAIN: f32 = 6.85 / 32768.0;

#[derive(Clone, Serialize, Deserialize)]
pub struct Adpcm {
    ram: Vec<u8>,
    /// `$1808/$1809`: the address latch.
    latch: u16,
    read_addr: u16,
    write_addr: u16,
    length: u16,
    /// What a read of `$180A` gives: the byte fetched by the read before (the library discards the first read after
    /// setting the read address).
    read_buffer: u8,
    control: u8,
    rate: u8,
    playing: bool,
    /// The next nibble is the byte's high one (the high one goes first, fact D20).
    high_next: bool,
    /// The decoder: its 12-bit value and step index.
    value: i16,
    index: u8,
    /// Master clocks times 100 into the nibble that plays.
    nibble_clock: u64,
    /// The output sample accumulator, as the sound generator counts its samples.
    sample_phase: u64,
    end_flags: u8,
    /// The output since the last `drain`, one value a stereo sample.
    #[serde(skip)]
    out: Vec<f32>,
}

impl Default for Adpcm {
    fn default() -> Self {
        Self::new()
    }
}

impl Adpcm {
    #[must_use]
    pub fn new() -> Self {
        Self {
            ram: vec![0; ADPCM_RAM],
            latch: 0,
            read_addr: 0,
            write_addr: 0,
            length: 0,
            read_buffer: 0,
            control: 0,
            rate: 0,
            playing: false,
            high_next: true,
            value: 0,
            index: 0,
            nibble_clock: 0,
            sample_phase: 0,
            end_flags: 0,
            out: Vec::new(),
        }
    }

    /// A read of `$1808-$180F` (`reg` 8-15); `$180B` (DMA) and `$180F` (fade) are the unit's.
    pub fn read(&mut self, reg: u8) -> u8 {
        match reg {
            0x0A => {
                let v = self.read_buffer;
                self.read_buffer = self.ram[usize::from(self.read_addr)];
                self.read_addr = self.read_addr.wrapping_add(1);
                v
            }
            // status: bit 0 ended, bit 3 playing (facts D6, D20); accesses are never busy here
            0x0C => u8::from(self.end_flags & INT_END != 0) | if self.playing { 0x08 } else { 0 },
            0x0D => self.control,
            0x0E => self.rate,
            _ => 0,
        }
    }

    pub fn write(&mut self, reg: u8, v: u8) {
        match reg {
            0x08 => self.latch = (self.latch & 0xFF00) | u16::from(v),
            0x09 => self.latch = (self.latch & 0x00FF) | u16::from(v) << 8,
            0x0A => self.dma_byte(v),
            0x0D => {
                let rising = v & !self.control;
                if v & RESET != 0 {
                    self.read_addr = 0;
                    self.write_addr = 0;
                    self.length = 0;
                }
                if rising & SET_WR != 0 {
                    self.write_addr = self.latch;
                }
                if rising & SET_RD != 0 {
                    self.read_addr = self.latch;
                }
                if rising & SET_SZ != 0 {
                    self.length = self.latch;
                    self.end_flags &= !INT_END;
                    // the half flag is the length at or below $7FFF (fact D3), so it follows a new length too
                    if self.length <= 0x7FFF {
                        self.end_flags |= INT_HALF;
                    } else {
                        self.end_flags &= !INT_HALF;
                    }
                }
                if v & RESET != 0 {
                    self.playing = false;
                    self.end_flags = 0;
                }
                if rising & PLAY != 0 {
                    self.playing = true;
                    self.high_next = true;
                    self.value = 0;
                    self.index = 0;
                    self.nibble_clock = 0;
                    self.end_flags = 0;
                } else if v & PLAY == 0 {
                    self.playing = false;
                }
                self.control = v;
            }
            0x0E => self.rate = v,
            _ => {}
        }
    }

    /// A byte into the RAM at the write address (a write of `$180A`, or a record byte the transfer from the drive brings).
    pub fn dma_byte(&mut self, v: u8) {
        self.ram[usize::from(self.write_addr)] = v;
        self.write_addr = self.write_addr.wrapping_add(1);
    }

    #[must_use]
    pub fn ram(&self) -> &[u8] {
        &self.ram
    }

    /// One nibble through the decoder (fact D19): the difference is the step over 8 plus the step, half and quarter for
    /// magnitude bits 2, 1, 0; bit 3 is the sign; the 12-bit value wraps around (the data sheet: it "returns to all bits
    /// zero" on overflow); the index moves and stays within 0-48.
    fn decode(&mut self, n: u8) {
        let step = STEPS[usize::from(self.index)];
        let mut d = step >> 3;
        if n & 4 != 0 {
            d += step;
        }
        if n & 2 != 0 {
            d += step >> 1;
        }
        if n & 1 != 0 {
            d += step >> 2;
        }
        let v = if n & 8 != 0 {
            i32::from(self.value) - i32::from(d)
        } else {
            i32::from(self.value) + i32::from(d)
        };
        self.value = (((v + 2048) & 0xFFF) - 2048) as i16;
        self.index =
            (i16::from(self.index) + i16::from(INDEX_MOVE[usize::from(n & 7)])).clamp(0, 48) as u8;
    }

    /// Brings playback up to date by `master` clocks: nibbles at the rate (fact D20), the output at the sound
    /// generator's sample rate.
    pub fn run(&mut self, master: u32) {
        self.sample_phase = self.sample_phase % MASTER_HZ + u64::from(master) * OUT_RATE;
        let samples = self.sample_phase / MASTER_HZ;
        self.sample_phase %= MASTER_HZ;
        let per_sample = MASTER_HZ * 100 / OUT_RATE;
        let nibble = NIBBLE_X100 * u64::from(16 - (self.rate & 0x0F));
        // a loaded state is checked (`validate`); this keeps a bad one from looping for long
        self.nibble_clock = self.nibble_clock.min(nibble);
        for _ in 0..samples {
            if self.playing {
                self.nibble_clock += per_sample;
                while self.playing && self.nibble_clock >= nibble {
                    self.nibble_clock -= nibble;
                    self.next_nibble();
                }
            }
            // nothing is heard once playback stops (fact D20)
            let v = if self.playing { self.value } else { 0 };
            self.out.push(f32::from(v) * GAIN);
        }
    }

    fn next_nibble(&mut self) {
        let byte = self.ram[usize::from(self.read_addr)];
        let n = if self.high_next {
            byte >> 4
        } else {
            byte & 0x0F
        };
        self.decode(n);
        if !self.high_next {
            self.read_addr = self.read_addr.wrapping_add(1);
            self.length = self.length.saturating_sub(1);
            if self.length <= 0x7FFF {
                self.end_flags |= INT_HALF;
            }
            if self.length == 0 && self.control & AUTO != 0 {
                self.playing = false;
                self.end_flags |= INT_END | INT_HALF;
            }
        }
        self.high_next = !self.high_next;
    }

    /// The output since the last call, one value a stereo sample (as many as the sound generator made).
    pub fn drain(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.out)
    }

    /// The interrupt bits playback raises (facts D3, D20).
    #[must_use]
    pub fn irq_bits(&self) -> u8 {
        self.end_flags
    }

    /// Checks a loaded state: the RAM's size and the step index.
    pub fn validate(&self) -> Result<(), String> {
        if self.ram.len() != ADPCM_RAM
            || usize::from(self.index) >= STEPS.len()
            || self.nibble_clock >= NIBBLE_X100 * 16
            || self.sample_phase >= MASTER_HZ
        {
            return Err("the ADPCM state in the save state is out of range".to_string());
        }
        Ok(())
    }

    #[must_use]
    pub fn debug_view(&self) -> (&[u8], u16, u8) {
        (&self.ram, self.read_addr, self.rate)
    }

    #[must_use]
    pub fn playing(&self) -> bool {
        self.playing
    }

    #[must_use]
    pub fn length(&self) -> u16 {
        self.length
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(a: &mut Adpcm, bit: u8, addr: u16) {
        a.write(0x08, addr as u8);
        a.write(0x09, (addr >> 8) as u8);
        a.write(0x0D, bit);
        a.write(0x0D, 0);
    }

    #[test]
    fn the_ram_is_written_and_read_through_the_address_registers() {
        let mut a = Adpcm::new();
        set(&mut a, SET_WR, 0x1234);
        for v in [1u8, 2, 3] {
            a.write(0x0A, v);
        }
        set(&mut a, SET_RD, 0x1234);
        a.read(0x0A); // the first read gives the old buffer
        assert_eq!([a.read(0x0A), a.read(0x0A), a.read(0x0A)], [1, 2, 3]);
    }

    #[test]
    fn dma_from_the_drive_fills_the_ram() {
        let mut a = Adpcm::new();
        set(&mut a, SET_WR, 0xFFFE);
        for v in [7u8, 8, 9] {
            a.dma_byte(v);
        }
        assert_eq!((a.ram()[0xFFFE], a.ram()[0xFFFF], a.ram()[0]), (7, 8, 9));
    }

    #[test]
    fn the_decoder_follows_the_data_sheet_steps() {
        let mut a = Adpcm::new();
        // index 0 (step 16): 7 adds 2 + 16 + 8 + 4 = 30 and moves the index by 8 (step 34)
        a.decode(7);
        assert_eq!((a.value, a.index), (30, 8));
        // 15 subtracts 4 + 34 + 17 + 8 = 63
        a.decode(15);
        assert_eq!((a.value, a.index), (-33, 16));
        // 1 adds step/8 + step/4 and moves the index down by 1
        let mut b = Adpcm::new();
        b.decode(1);
        assert_eq!((b.value, b.index), (6, 0));
    }

    #[test]
    fn the_value_wraps_at_12_bits() {
        let mut a = Adpcm::new();
        // 2040 + 30 = 2070 is past 2047: it comes round to -2026
        a.value = 2040;
        a.decode(7);
        assert_eq!(a.value, -2026);
    }

    #[test]
    fn the_rate_register_sets_the_sample_rate() {
        // 64 bytes (128 nibbles) at rate $F take 128 x 669.66 master clocks; at rate $E twice that
        for (rate, factor) in [(0x0F, 1u64), (0x0E, 2)] {
            let mut a = Adpcm::new();
            a.write(0x0E, rate);
            set(&mut a, SET_SZ, 64);
            a.write(0x0D, PLAY | AUTO);
            let whole = NIBBLE_X100 * 128 * factor / 100;
            a.run((whole - 2000) as u32);
            assert!(a.playing(), "rate {rate:X}");
            a.run(4000);
            assert!(!a.playing(), "rate {rate:X}");
        }
    }

    #[test]
    fn the_half_and_end_interrupts_fire_at_their_addresses() {
        let mut a = Adpcm::new();
        set(&mut a, SET_SZ, 0x8002);
        a.write(0x0E, 0x0F);
        a.write(0x0D, PLAY | AUTO);
        // the half flag comes up when the length gets to $7FFF, three bytes in
        for _ in 0..200 {
            a.run(100);
            assert_eq!(
                a.irq_bits() & INT_HALF != 0,
                a.length() <= 0x7FFF,
                "{:04X}",
                a.length()
            );
        }
        assert!(a.length() <= 0x7FFF);
        let mut b = Adpcm::new();
        set(&mut b, SET_SZ, 1);
        b.write(0x0E, 0x0F);
        b.write(0x0D, PLAY | AUTO);
        b.run((NIBBLE_X100 * 2 / 100) as u32 + 2000);
        assert_eq!(b.irq_bits(), INT_HALF | INT_END);
        assert_eq!(b.read(0x0C) & 1, 1, "the end shows in $180C bit 0");
    }

    #[test]
    fn a_state_out_of_range_is_refused() {
        let mut a = Adpcm::new();
        assert!(a.validate().is_ok());
        a.nibble_clock = u64::MAX;
        assert!(a.validate().is_err());
        a.playing = true;
        a.run(1000); // bounded even unchecked
    }

    #[test]
    fn a_new_length_sets_the_half_flag_again() {
        // fact D3: the half flag is "length at or below $7FFF"; a new length above it clears the flag the last sample left
        let mut a = Adpcm::new();
        set(&mut a, SET_SZ, 1);
        a.write(0x0E, 0x0F);
        a.write(0x0D, PLAY | AUTO);
        a.run((NIBBLE_X100 * 2 / 100) as u32 + 2000);
        assert_ne!(a.irq_bits() & INT_HALF, 0);
        a.write(0x0D, 0);
        set(&mut a, SET_SZ, 0x8000);
        assert_eq!(a.irq_bits() & INT_HALF, 0);
        set(&mut a, SET_SZ, 0x7FFF);
        assert_ne!(a.irq_bits() & INT_HALF, 0);
    }

    /// Fact D20: the high nibble of each byte plays first (Zero Wing's samples, decoded both ways, match Beetle PCE Fast
    /// only this way round).
    #[test]
    fn the_high_nibble_plays_first() {
        let mut a = Adpcm::new();
        a.ram[0] = 0x1F;
        set(&mut a, SET_SZ, 1);
        a.write(0x0D, PLAY | AUTO);
        a.next_nibble();
        assert_eq!(a.value, 6, "nibble 1 first: + step/8 + step/4 of 16");
        assert_eq!(a.read_addr, 0, "the byte is not done yet");
        a.next_nibble();
        assert_eq!(a.read_addr, 1);
    }

    #[test]
    fn set_length_takes_the_latch() {
        let mut a = Adpcm::new();
        set(&mut a, SET_SZ, 0x8000);
        assert_eq!(a.length(), 0x8000);
    }
}
