//! The +3e 8-bit IDE interface and one ATA drive behind it.
//!
//! Wiring (facts I1-I6 in `machines/sinclair/docs/disk-interface-facts.md`): the data lines are D0-D7 only, the
//! register is chosen by Z80 A8, A12, A13, the drive is selected by any port with A4 low, CS1 is never active.

use crate::storage::{BlockStore, SECTOR};

const STATUS_DRDY: u8 = 0x40;
const STATUS_DSC: u8 = 0x10;
const STATUS_DRQ: u8 = 0x08;
const STATUS_ERR: u8 = 0x01;
const ERR_ABRT: u8 = 0x04;
const ERR_IDNF: u8 = 0x10;
const ERR_UNC: u8 = 0x40;

const HEADS: u32 = 16;
const SPT: u32 = 63;

/// What the data register is doing.
#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
enum Phase {
    Idle,
    /// The host reads `buf`; `more` sectors of a READ SECTORS still follow it. `sectors` is false for IDENTIFY.
    ReadingOut {
        more: u32,
        sectors: bool,
    },
    /// The host writes `buf`; `more` sectors still to come after it.
    WritingIn {
        more: u32,
    },
}

/// Everything of the drive except its image (which stays in its file): saved with the machine's state.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct IdeState {
    features: u8,
    count: u8,
    sector: u8,
    cyl_lo: u8,
    cyl_hi: u8,
    drive_head: u8,
    status: u8,
    error: u8,
    phase: Phase,
    buf: Vec<u8>,
    pos: usize,
    eight_bit: bool,
    cur_heads: u32,
    cur_spt: u32,
}

pub struct Ide {
    store: Box<dyn BlockStore>,
    // Task-file registers.
    features: u8,
    count: u8,
    sector: u8,
    cyl_lo: u8,
    cyl_hi: u8,
    drive_head: u8,
    status: u8,
    error: u8,
    phase: Phase,
    buf: [u8; SECTOR],
    pos: usize,
    /// SET FEATURES 01h: the data register moves one byte at a time (512 a sector).
    eight_bit: bool,
    cur_heads: u32,
    cur_spt: u32,
    /// The interface latches the other half of each word, so every byte is seen whatever the drive's mode; configuration.
    byte_latch: bool,
}

impl Ide {
    /// A drive behind an interface that splits each word in two bytes, the low one first (DivIDE).
    pub fn with_byte_latch(store: Box<dyn BlockStore>) -> Self {
        Self {
            byte_latch: true,
            ..Self::new(store)
        }
    }

    fn moves_bytes(&self) -> bool {
        self.eight_bit || self.byte_latch
    }

    pub fn new(store: Box<dyn BlockStore>) -> Self {
        let mut d = Self {
            store,
            features: 0,
            count: 1,
            sector: 1,
            cyl_lo: 0,
            cyl_hi: 0,
            drive_head: 0xA0,
            status: STATUS_DRDY | STATUS_DSC,
            error: 1,
            phase: Phase::Idle,
            buf: [0; SECTOR],
            pos: 0,
            eight_bit: false,
            cur_heads: HEADS,
            cur_spt: SPT,
            byte_latch: false,
        };
        d.reset();
        d
    }

    pub fn dump_state(&self) -> IdeState {
        IdeState {
            features: self.features,
            count: self.count,
            sector: self.sector,
            cyl_lo: self.cyl_lo,
            cyl_hi: self.cyl_hi,
            drive_head: self.drive_head,
            status: self.status,
            error: self.error,
            phase: self.phase,
            buf: self.buf.to_vec(),
            pos: self.pos,
            eight_bit: self.eight_bit,
            cur_heads: self.cur_heads,
            cur_spt: self.cur_spt,
        }
    }

    /// The task file (register 0, the data port, as 0) and what the drive is doing, for the debugger.
    pub(crate) fn chip_dump(&self) -> crate::ChipDump {
        let (reading, writing, left) = match self.phase {
            Phase::Idle => (false, false, 0),
            Phase::ReadingOut { more, .. } => (true, false, more),
            Phase::WritingIn { more } => (false, true, more),
        };
        (
            "ide",
            vec![
                ("features", self.features.into()),
                ("reading", reading.into()),
                ("writing", writing.into()),
                ("sectors_left", left.into()),
                ("buffer_position", self.pos as u64),
                ("eight_bit", self.eight_bit.into()),
                ("heads", self.cur_heads.into()),
                ("sectors_per_track", self.cur_spt.into()),
            ],
            vec![
                0,
                self.error,
                self.count,
                self.sector,
                self.cyl_lo,
                self.cyl_hi,
                self.drive_head,
                self.status,
            ],
        )
    }

    /// The sector buffer.
    pub(crate) fn buffer(&self) -> &[u8] {
        &self.buf
    }

    /// Puts the registers and the sector buffer back. A buffer of the wrong size or a position past it is refused.
    pub fn restore_state(&mut self, s: IdeState) -> Result<(), String> {
        if s.buf.len() != SECTOR
            || s.pos > SECTOR
            || (s.phase != Phase::Idle
                && s.pos > SECTOR - 2 + usize::from(s.eight_bit || self.byte_latch))
        {
            return Err("IDE state: bad sector buffer".into());
        }
        self.features = s.features;
        self.count = s.count;
        self.sector = s.sector;
        self.cyl_lo = s.cyl_lo;
        self.cyl_hi = s.cyl_hi;
        self.drive_head = s.drive_head;
        self.status = s.status;
        self.error = s.error;
        self.phase = s.phase;
        self.buf.copy_from_slice(&s.buf);
        self.pos = s.pos;
        self.eight_bit = s.eight_bit;
        self.cur_heads = s.cur_heads;
        self.cur_spt = s.cur_spt;
        Ok(())
    }

    /// Hardware reset (the interface resets the drive from the Spectrum's /RESET, fact I6).
    pub fn reset(&mut self) {
        self.features = 0;
        self.count = 1;
        self.sector = 1;
        self.cyl_lo = 0;
        self.cyl_hi = 0;
        self.drive_head = 0xA0;
        self.status = STATUS_DRDY | STATUS_DSC;
        self.error = 1; // diagnostic code: no error
        self.phase = Phase::Idle;
        self.pos = 0;
        self.eight_bit = false;
        self.cur_heads = HEADS;
        self.cur_spt = SPT;
    }

    /// The register a port selects: A8 is bit 0, A12 bit 1, A13 bit 2 (fact I2). `None` when A4 is high (fact I5).
    pub fn register_for(port: u16) -> Option<u8> {
        if port & 0x0010 != 0 {
            return None;
        }
        Some(
            ((port >> 8) & 1) as u8
                | (((port >> 12) & 1) as u8) << 1
                | (((port >> 13) & 1) as u8) << 2,
        )
    }

    fn total_sectors(&self) -> u32 {
        (self.store.len() / SECTOR as u64).min(0x0FFF_FFFF) as u32
    }

    /// Default geometry for IDENTIFY: 16 heads, 63 sectors a track.
    fn default_cylinders(&self) -> u32 {
        (self.total_sectors() / (HEADS * SPT)).clamp(1, 16383)
    }

    fn slave_selected(&self) -> bool {
        self.drive_head & 0x10 != 0
    }

    pub fn read(&mut self, reg: u8) -> u8 {
        if self.slave_selected() && reg != 6 {
            return 0; // no second drive
        }
        match reg {
            0 => self.read_data(),
            1 => self.error,
            2 => self.count,
            3 => self.sector,
            4 => self.cyl_lo,
            5 => self.cyl_hi,
            6 => self.drive_head,
            _ => self.status,
        }
    }

    pub fn write(&mut self, reg: u8, value: u8) {
        match reg {
            0 => self.write_data(value),
            1 => self.features = value,
            2 => self.count = value,
            3 => self.sector = value,
            4 => self.cyl_lo = value,
            5 => self.cyl_hi = value,
            6 => self.drive_head = value | 0xA0,
            _ => {
                if !self.slave_selected() {
                    self.command(value);
                }
            }
        }
    }

    fn abort(&mut self, error: u8) {
        self.status = STATUS_DRDY | STATUS_DSC | STATUS_ERR;
        self.error = error;
        self.phase = Phase::Idle;
    }

    /// Sector the task file names, as an LBA, or `None` when it does not exist.
    fn current_lba(&self) -> Option<u32> {
        let lba = if self.drive_head & 0x40 != 0 {
            (u32::from(self.drive_head & 0x0F) << 24)
                | (u32::from(self.cyl_hi) << 16)
                | (u32::from(self.cyl_lo) << 8)
                | u32::from(self.sector)
        } else {
            let cyl = (u32::from(self.cyl_hi) << 8) | u32::from(self.cyl_lo);
            let head = u32::from(self.drive_head & 0x0F);
            let sec = u32::from(self.sector);
            if sec == 0 || sec > self.cur_spt || head >= self.cur_heads {
                return None;
            }
            (cyl * self.cur_heads + head) * self.cur_spt + sec - 1
        };
        (lba < self.total_sectors()).then_some(lba)
    }

    /// Moves the task file to the next sector (LBA or CHS).
    fn advance(&mut self) {
        if self.drive_head & 0x40 != 0 {
            let lba = (u32::from(self.drive_head & 0x0F) << 24)
                | (u32::from(self.cyl_hi) << 16)
                | (u32::from(self.cyl_lo) << 8)
                | u32::from(self.sector);
            let n = lba.wrapping_add(1);
            self.sector = n as u8;
            self.cyl_lo = (n >> 8) as u8;
            self.cyl_hi = (n >> 16) as u8;
            self.drive_head = (self.drive_head & 0xF0) | ((n >> 24) as u8 & 0x0F);
        } else {
            let mut sec = u32::from(self.sector) + 1;
            let mut head = u32::from(self.drive_head & 0x0F);
            let mut cyl = (u32::from(self.cyl_hi) << 8) | u32::from(self.cyl_lo);
            if sec > self.cur_spt {
                sec = 1;
                head += 1;
                if head >= self.cur_heads {
                    head = 0;
                    cyl += 1;
                }
            }
            self.sector = sec as u8;
            self.drive_head = (self.drive_head & 0xF0) | head as u8;
            self.cyl_lo = cyl as u8;
            self.cyl_hi = (cyl >> 8) as u8;
        }
    }

    fn sectors_requested(&self) -> u32 {
        if self.count == 0 {
            256
        } else {
            u32::from(self.count)
        }
    }

    fn command(&mut self, cmd: u8) {
        self.error = 0;
        match cmd {
            // IDENTIFY DEVICE
            0xEC => {
                self.fill_identify();
                self.begin_read(0, false);
            }
            // READ SECTORS (with and without retry)
            0x20 | 0x21 => {
                let n = self.sectors_requested();
                self.read_next_sector(n);
            }
            // WRITE SECTORS
            0x30 | 0x31 => {
                if self.store.read_only() {
                    return self.abort(ERR_ABRT);
                }
                if self.current_lba().is_none() {
                    return self.abort(ERR_IDNF);
                }
                let n = self.sectors_requested();
                self.pos = 0;
                self.status = STATUS_DRDY | STATUS_DSC | STATUS_DRQ;
                self.phase = Phase::WritingIn { more: n - 1 };
            }
            // SET FEATURES: 01h / 81h switch the 8-bit data transfer on and off (CompactFlash).
            0xEF => match self.features {
                0x01 => {
                    self.eight_bit = true;
                    self.done();
                }
                0x81 => {
                    self.eight_bit = false;
                    self.done();
                }
                // Write cache, read look-ahead and the others: accepted, no effect.
                0x02 | 0x82 | 0xAA | 0x55 | 0xCC | 0x66 => self.done(),
                _ => self.abort(ERR_ABRT),
            },
            // INITIALIZE DEVICE PARAMETERS: sectors a track in the count, heads in the low nibble of drive/head.
            0x91 => {
                let spt = u32::from(self.count);
                let heads = u32::from(self.drive_head & 0x0F) + 1;
                if spt == 0 {
                    return self.abort(ERR_ABRT);
                }
                self.cur_spt = spt;
                self.cur_heads = heads;
                self.done();
            }
            // EXECUTE DRIVE DIAGNOSTIC: error register 01h = no error; the signature goes in the task file.
            0x90 => {
                self.error = 1;
                self.sector = 1;
                self.count = 1;
                self.cyl_lo = 0;
                self.cyl_hi = 0;
                self.drive_head &= 0xF0;
                self.done();
            }
            // RECALIBRATE (10h-1Fh), SEEK (70h-7Fh), IDLE, STANDBY, SLEEP-less power commands, FLUSH CACHE, NOP-like.
            0x10..=0x1F | 0x70..=0x7F | 0xE0..=0xE3 | 0xE7 | 0x40 | 0x41 => self.done(),
            // CHECK POWER MODE: active/idle (FFh in the count).
            0x98 | 0xE5 => {
                self.count = 0xFF;
                self.done();
            }
            _ => self.abort(ERR_ABRT),
        }
    }

    fn done(&mut self) {
        self.status = STATUS_DRDY | STATUS_DSC;
        self.phase = Phase::Idle;
    }

    fn begin_read(&mut self, more: u32, sectors: bool) {
        self.pos = 0;
        self.status = STATUS_DRDY | STATUS_DSC | STATUS_DRQ;
        self.phase = Phase::ReadingOut { more, sectors };
    }

    /// Loads the next sector of a READ SECTORS into the buffer; `left` includes this one.
    fn read_next_sector(&mut self, left: u32) {
        let Some(lba) = self.current_lba() else {
            return self.abort(ERR_IDNF);
        };
        if self
            .store
            .read(u64::from(lba) * SECTOR as u64, &mut self.buf)
            .is_err()
        {
            return self.abort(ERR_UNC);
        }
        self.advance();
        self.begin_read(left - 1, true);
    }

    fn commit_sector(&mut self, more: u32) {
        let Some(lba) = self.current_lba() else {
            return self.abort(ERR_IDNF);
        };
        if self
            .store
            .write(u64::from(lba) * SECTOR as u64, &self.buf)
            .is_err()
        {
            return self.abort(ERR_ABRT);
        }
        self.advance();
        self.count = self.count.wrapping_sub(1);
        if more == 0 {
            self.done();
        } else {
            self.pos = 0;
            self.status = STATUS_DRDY | STATUS_DSC | STATUS_DRQ;
            self.phase = Phase::WritingIn { more: more - 1 };
        }
    }

    fn read_data(&mut self) -> u8 {
        let Phase::ReadingOut { more, sectors } = self.phase else {
            return 0;
        };
        let value = self.buf[self.pos];
        // 16-bit mode on an 8-bit interface: only the low byte of each word is seen (fact I1).
        self.pos += if self.moves_bytes() { 1 } else { 2 };
        if self.pos >= SECTOR {
            if sectors {
                self.count = self.count.wrapping_sub(1);
            }
            if more > 0 {
                self.read_next_sector(more);
            } else {
                self.done();
            }
        }
        value
    }

    fn write_data(&mut self, value: u8) {
        let Phase::WritingIn { more } = self.phase else {
            return;
        };
        self.buf[self.pos] = value;
        if self.moves_bytes() {
            self.pos += 1;
        } else {
            self.buf[self.pos + 1] = 0;
            self.pos += 2;
        }
        if self.pos >= SECTOR {
            self.commit_sector(more);
        }
    }

    fn fill_identify(&mut self) {
        let total = self.total_sectors();
        let cyls = self.default_cylinders();
        let mut w = [0u16; 256];
        w[0] = 0x0040; // fixed disk
        w[1] = cyls as u16;
        w[3] = HEADS as u16;
        w[6] = SPT as u16;
        put_string(&mut w[10..20], "RC00000001");
        put_string(&mut w[23..27], "1.0");
        put_string(&mut w[27..47], "RetroClawd IDE disk");
        w[47] = 1; // sectors a READ MULTIPLE
        w[49] = 0x0200; // LBA supported
        w[53] = 0x0001; // words 54-58 valid
        w[54] = cyls as u16;
        w[55] = HEADS as u16;
        w[56] = SPT as u16;
        let chs = cyls * HEADS * SPT;
        w[57] = chs as u16;
        w[58] = (chs >> 16) as u16;
        w[60] = total as u16;
        w[61] = (total >> 16) as u16;
        for (i, word) in w.iter().enumerate() {
            self.buf[i * 2] = *word as u8;
            self.buf[i * 2 + 1] = (*word >> 8) as u8;
        }
    }
}

/// ATA strings: two characters a word, the first in the high byte, padded with spaces.
fn put_string(words: &mut [u16], s: &str) {
    let mut bytes = s.bytes().chain(std::iter::repeat(b' '));
    for w in words {
        let a = bytes.next().unwrap_or(b' ');
        let b = bytes.next().unwrap_or(b' ');
        *w = (u16::from(a) << 8) | u16::from(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::MemStore;

    /// An image of `sectors` sectors; sector n starts with the bytes n, n >> 8, then a ramp.
    fn image(sectors: usize) -> Vec<u8> {
        let mut v = vec![0u8; sectors * SECTOR];
        for (n, sec) in v.chunks_mut(SECTOR).enumerate() {
            for (i, b) in sec.iter_mut().enumerate() {
                *b = (n as u8).wrapping_add(i as u8);
            }
        }
        v
    }

    fn drive(sectors: usize) -> Ide {
        Ide::new(Box::new(MemStore::new(image(sectors), false)))
    }

    fn command(d: &mut Ide, lba: u32, count: u8, cmd: u8) {
        d.write(6, 0xE0 | ((lba >> 24) & 0x0F) as u8);
        d.write(5, (lba >> 16) as u8);
        d.write(4, (lba >> 8) as u8);
        d.write(3, lba as u8);
        d.write(2, count);
        d.write(7, cmd);
    }

    #[test]
    fn register_comes_from_a8_a12_a13_and_a4_must_be_low() {
        assert_eq!(Ide::register_for(0x0000), Some(0));
        assert_eq!(Ide::register_for(0x0100), Some(1));
        assert_eq!(Ide::register_for(0x1000), Some(2));
        assert_eq!(Ide::register_for(0x2000), Some(4));
        assert_eq!(Ide::register_for(0x3100), Some(7));
        assert_eq!(Ide::register_for(0x0010), None);
        assert_eq!(Ide::register_for(0x31FF), None);
    }

    #[test]
    fn a_fresh_drive_is_ready() {
        let mut d = drive(2048);
        assert_eq!(d.read(7), STATUS_DRDY | STATUS_DSC);
    }

    #[test]
    fn identify_in_16_bit_mode_gives_the_low_byte_of_each_word() {
        let mut d = drive(2048);
        d.write(7, 0xEC);
        assert_eq!(d.read(7) & STATUS_DRQ, STATUS_DRQ);
        let bytes: Vec<u8> = (0..256).map(|_| d.read(0)).collect();
        // Word 60 is the total LBA sectors, low word: 2048 = 0x0800 -> low byte 0.
        assert_eq!(bytes[49], 0x00); // word 49 = 0x0200, low byte 0
        assert_eq!(bytes[47], 1);
        assert_eq!(bytes[1], (2048 / (HEADS * SPT)) as u8);
        assert_eq!(d.read(7) & STATUS_DRQ, 0);
    }

    #[test]
    fn set_features_01_makes_identify_512_bytes_and_word_60_visible() {
        let mut d = drive(2048);
        d.write(1, 0x01);
        d.write(7, 0xEF);
        assert_eq!(d.read(7) & STATUS_ERR, 0);
        d.write(7, 0xEC);
        let bytes: Vec<u8> = (0..512).map(|_| d.read(0)).collect();
        let w = |i: usize| u16::from(bytes[i * 2]) | u16::from(bytes[i * 2 + 1]) << 8;
        assert_eq!(w(49) & 0x0200, 0x0200, "LBA supported");
        assert_eq!(u32::from(w(60)) | u32::from(w(61)) << 16, 2048);
        assert_eq!(d.read(7) & STATUS_DRQ, 0);
    }

    #[test]
    fn read_sectors_in_8_bit_mode_returns_the_image() {
        let mut d = drive(64);
        d.write(1, 0x01);
        d.write(7, 0xEF);
        command(&mut d, 5, 2, 0x20);
        for n in 5..7u8 {
            assert_eq!(d.read(7) & STATUS_DRQ, STATUS_DRQ);
            for i in 0..SECTOR {
                assert_eq!(d.read(0), n.wrapping_add(i as u8), "sector {n} byte {i}");
            }
        }
        assert_eq!(d.read(7) & STATUS_DRQ, 0);
        assert_eq!(d.read(2), 0, "count counted down");
        assert_eq!(d.read(3), 7, "task file points at the next sector");
    }

    #[test]
    fn a_count_of_zero_means_256_sectors() {
        let mut d = drive(300);
        d.write(1, 0x01);
        d.write(7, 0xEF);
        command(&mut d, 0, 0, 0x20);
        let mut n = 0u32;
        while d.read(7) & STATUS_DRQ != 0 {
            for _ in 0..SECTOR {
                d.read(0);
            }
            n += 1;
        }
        assert_eq!(n, 256);
    }

    #[test]
    fn write_sectors_reach_the_image() {
        let mut d = drive(16);
        d.write(1, 0x01);
        d.write(7, 0xEF);
        command(&mut d, 3, 1, 0x30);
        assert_eq!(d.read(7) & STATUS_DRQ, STATUS_DRQ);
        for i in 0..SECTOR {
            d.write(0, (i as u8) ^ 0xA5);
        }
        assert_eq!(d.read(7) & (STATUS_DRQ | STATUS_ERR), 0);
        command(&mut d, 3, 1, 0x20);
        for i in 0..SECTOR {
            assert_eq!(d.read(0), (i as u8) ^ 0xA5);
        }
    }

    #[test]
    fn a_sector_past_the_end_sets_idnf() {
        let mut d = drive(16);
        command(&mut d, 16, 1, 0x20);
        assert_eq!(d.read(7) & STATUS_ERR, STATUS_ERR);
        assert_eq!(d.read(1), ERR_IDNF);
    }

    #[test]
    fn a_read_only_store_refuses_to_write() {
        let mut d = Ide::new(Box::new(MemStore::new(image(16), true)));
        command(&mut d, 0, 1, 0x30);
        assert_eq!(d.read(7) & STATUS_ERR, STATUS_ERR);
        assert_eq!(d.read(1), ERR_ABRT);
    }

    #[test]
    fn an_unknown_command_aborts() {
        let mut d = drive(16);
        d.write(7, 0xF9);
        assert_eq!(d.read(7) & STATUS_ERR, STATUS_ERR);
        assert_eq!(d.read(1), ERR_ABRT);
    }

    #[test]
    fn chs_addressing_follows_initialize_device_parameters() {
        let mut d = drive(2048);
        d.write(1, 0x01);
        d.write(7, 0xEF);
        // 4 heads, 8 sectors a track.
        d.write(6, 0xA0 | 3);
        d.write(2, 8);
        d.write(7, 0x91);
        // cylinder 1, head 2, sector 3 -> (1*4+2)*8+2 = 50
        d.write(6, 0xA0 | 2);
        d.write(5, 0);
        d.write(4, 1);
        d.write(3, 3);
        d.write(2, 1);
        d.write(7, 0x20);
        assert_eq!(d.read(0), 50);
    }

    #[test]
    fn the_second_drive_is_absent() {
        let mut d = drive(16);
        d.write(6, 0xB0);
        d.write(7, 0xEC);
        assert_eq!(d.read(7), 0);
    }

    #[test]
    fn reset_returns_to_16_bit_mode() {
        let mut d = drive(16);
        d.write(1, 0x01);
        d.write(7, 0xEF);
        d.reset();
        command(&mut d, 0, 1, 0x20);
        d.read(0);
        d.read(0);
        assert_eq!(d.read(0), 4, "third read is byte 4 in 16 bit mode");
    }
}
