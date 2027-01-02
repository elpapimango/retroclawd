//! An SD or MMC card in SPI mode, behind the ZXMMC interface.
//!
//! Source for the protocol: *SD Specifications Part 1, Physical Layer Simplified Specification, Version 3.01*, chapter 7
//! (SPI mode): command format 7.3.1.1, responses 7.3.2, tokens 7.3.3, CSD fields in 5.3. The card modelled is a legacy
//! standard-capacity card (CMD8 is an illegal command, addresses are bytes) with 512-byte blocks.

use crate::storage::{BlockStore, SECTOR};
use std::collections::VecDeque;

const R1_IDLE: u8 = 0x01;
const R1_ILLEGAL: u8 = 0x04;
const R1_ADDRESS: u8 = 0x20;
const R1_PARAM: u8 = 0x40;
const TOKEN_START: u8 = 0xFE;
const TOKEN_MULTI_START: u8 = 0xFC;
const TOKEN_STOP: u8 = 0xFD;
const DATA_ACCEPTED: u8 = 0x05;
const DATA_WRITE_ERROR: u8 = 0x0D;
/// The largest capacity the CSD reports: 4096 * 512 blocks of 512 bytes (1 GiB).
const MAX_BLOCKS: u64 = 4096 * 512;

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize, serde::Deserialize)]
enum Write {
    None,
    /// Waiting for a start token; `multi` for CMD25. `addr` is the byte address of the next block.
    Token {
        multi: bool,
        addr: u64,
    },
    /// Collecting `SECTOR + 2` bytes.
    Data {
        multi: bool,
        addr: u64,
        got: usize,
    },
}

/// Everything of the card except its image (which stays in its file): saved with the machine's state.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SdState {
    selected: bool,
    idle: bool,
    app_cmd: bool,
    cmd: [u8; 6],
    cmd_len: usize,
    out: Vec<u8>,
    write: Write,
    block: Vec<u8>,
    multi_read: Option<u64>,
}

pub struct SdCard {
    store: Box<dyn BlockStore>,
    selected: bool,
    idle: bool,
    app_cmd: bool,
    cmd: [u8; 6],
    cmd_len: usize,
    out: VecDeque<u8>,
    write: Write,
    block: [u8; SECTOR + 2],
    /// CMD18 in progress: byte address of the next block.
    multi_read: Option<u64>,
}

impl SdCard {
    pub fn new(store: Box<dyn BlockStore>) -> Self {
        Self {
            store,
            selected: false,
            idle: true,
            app_cmd: false,
            cmd: [0; 6],
            cmd_len: 0,
            out: VecDeque::new(),
            write: Write::None,
            block: [0; SECTOR + 2],
            multi_read: None,
        }
    }

    pub fn dump_state(&self) -> SdState {
        SdState {
            selected: self.selected,
            idle: self.idle,
            app_cmd: self.app_cmd,
            cmd: self.cmd,
            cmd_len: self.cmd_len,
            out: self.out.iter().copied().collect(),
            write: self.write,
            block: self.block.to_vec(),
            multi_read: self.multi_read,
        }
    }

    /// The six bytes of the last command and what the card is doing, for the debugger.
    pub(crate) fn chip_dump(&self) -> crate::ChipDump {
        let (writing, address, position) = match self.write {
            Write::None => (false, self.multi_read.unwrap_or(0), 0),
            Write::Token { addr, .. } => (true, addr, 0),
            Write::Data { addr, got, .. } => (true, addr, got),
        };
        (
            "sd-card",
            vec![
                ("selected", self.selected.into()),
                ("idle", self.idle.into()),
                ("app_command", self.app_cmd.into()),
                ("command", (self.cmd[0] & 0x3F).into()),
                ("command_bytes", self.cmd_len as u64),
                ("answer_bytes", self.out.len() as u64),
                ("reading_blocks", self.multi_read.is_some().into()),
                ("writing", writing.into()),
                ("next_address", address),
                ("block_position", position as u64),
            ],
            self.cmd.to_vec(),
        )
    }

    /// The block being written to the card, with its CRC.
    pub(crate) fn buffer(&self) -> &[u8] {
        &self.block
    }

    /// Puts the card's protocol state back. A block buffer of the wrong size or a command length past six is refused.
    pub fn restore_state(&mut self, s: SdState) -> Result<(), String> {
        if s.block.len() != SECTOR + 2 || s.cmd_len > 6 {
            return Err("MMC state: bad buffer".into());
        }
        if let Write::Data { got, .. } = s.write
            && got > SECTOR + 1
        {
            return Err("MMC state: bad write position".into());
        }
        self.selected = s.selected;
        self.idle = s.idle;
        self.app_cmd = s.app_cmd;
        self.cmd = s.cmd;
        self.cmd_len = s.cmd_len;
        self.out = s.out.into();
        self.write = s.write;
        self.block.copy_from_slice(&s.block);
        self.multi_read = s.multi_read;
        Ok(())
    }

    /// Chip select (ZXMMC port `$1F`, active low). Releasing the card drops what it was doing.
    pub fn select(&mut self, selected: bool) {
        if !selected {
            self.cmd_len = 0;
            self.out.clear();
            self.write = Write::None;
            self.multi_read = None;
        }
        self.selected = selected;
    }

    fn blocks(&self) -> u64 {
        self.store.len() / SECTOR as u64
    }

    /// One byte each way on the SPI bus: `tx` goes to the card, the return value comes from it.
    pub fn exchange(&mut self, tx: u8) -> u8 {
        if !self.selected {
            return 0xFF;
        }
        if self.out.is_empty()
            && let Some(addr) = self.multi_read
        {
            self.queue_block_at(addr);
        }
        let rx = self.out.pop_front().unwrap_or(0xFF);
        match self.write {
            Write::Token { multi, addr } => {
                if tx == TOKEN_START && !multi || tx == TOKEN_MULTI_START && multi {
                    self.write = Write::Data {
                        multi,
                        addr,
                        got: 0,
                    };
                } else if tx == TOKEN_STOP && multi {
                    self.write = Write::None;
                }
            }
            Write::Data { multi, addr, got } => {
                self.block[got] = tx;
                if got + 1 == SECTOR + 2 {
                    self.finish_write(multi, addr);
                } else {
                    self.write = Write::Data {
                        multi,
                        addr,
                        got: got + 1,
                    };
                }
            }
            Write::None => self.command_byte(tx),
        }
        rx
    }

    fn command_byte(&mut self, tx: u8) {
        if self.cmd_len == 0 && tx & 0xC0 != 0x40 {
            return; // idle clocks (0xFF) between commands
        }
        self.cmd[self.cmd_len] = tx;
        self.cmd_len += 1;
        if self.cmd_len == 6 {
            self.cmd_len = 0;
            let index = self.cmd[0] & 0x3F;
            let arg = u32::from_be_bytes([self.cmd[1], self.cmd[2], self.cmd[3], self.cmd[4]]);
            self.execute(index, arg);
        }
    }

    fn r1(&self, flags: u8) -> u8 {
        flags | if self.idle { R1_IDLE } else { 0 }
    }

    fn execute(&mut self, index: u8, arg: u32) {
        let app = std::mem::take(&mut self.app_cmd);
        // A new command ends a multiple block read, except CMD12 which also answers.
        if index != 12 {
            self.multi_read = None;
        }
        if app {
            match index {
                41 => {
                    self.idle = false;
                    let r = self.r1(0);
                    self.out.push_back(r);
                }
                23 => {
                    let r = self.r1(0);
                    self.out.push_back(r);
                }
                _ => {
                    let r = self.r1(R1_ILLEGAL);
                    self.out.push_back(r);
                }
            }
            return;
        }
        match index {
            0 => {
                self.idle = true;
                self.out.clear();
                self.out.push_back(R1_IDLE);
            }
            1 => {
                self.idle = false;
                let r = self.r1(0);
                self.out.push_back(r);
            }
            9 | 10 => {
                let r = self.r1(0);
                self.out.push_back(r);
                let reg = if index == 9 { self.csd() } else { cid() };
                self.queue_data_block(&reg);
            }
            12 => {
                self.multi_read = None;
                self.out.clear();
                let r = self.r1(0);
                self.out.push_back(r);
            }
            13 => {
                let r = self.r1(0);
                self.out.push_back(r);
                self.out.push_back(0);
            }
            16 => {
                let r = self.r1(if arg == SECTOR as u32 { 0 } else { R1_PARAM });
                self.out.push_back(r);
            }
            17 | 18 => match self.check_address(arg) {
                Ok(addr) => {
                    let r = self.r1(0);
                    self.out.push_back(r);
                    self.out.push_back(0xFF);
                    if index == 18 {
                        self.multi_read = Some(addr);
                    } else {
                        self.queue_block_at(addr);
                    }
                }
                Err(flag) => {
                    let r = self.r1(flag);
                    self.out.push_back(r);
                }
            },
            24 | 25 => match self.check_address(arg) {
                Ok(addr) => {
                    let r = self.r1(0);
                    self.out.push_back(r);
                    self.write = Write::Token {
                        multi: index == 25,
                        addr,
                    };
                }
                Err(flag) => {
                    let r = self.r1(flag);
                    self.out.push_back(r);
                }
            },
            55 => {
                self.app_cmd = true;
                let r = self.r1(0);
                self.out.push_back(r);
            }
            58 => {
                let r = self.r1(0);
                self.out.push_back(r);
                // OCR: bit 31 set once the card has left the idle state, 2.7-3.6 V, CCS (bit 30) clear: byte addressing.
                let ocr: u32 = if self.idle { 0x00FF_8000 } else { 0x80FF_8000 };
                self.out.extend(ocr.to_be_bytes());
            }
            59 => {
                let r = self.r1(0);
                self.out.push_back(r);
            }
            _ => {
                // Includes CMD8: this is a legacy card (spec 7.2.1: "if the card indicates an illegal command, the card is legacy").
                let r = self.r1(R1_ILLEGAL);
                self.out.push_back(r);
            }
        }
    }

    /// A byte address (standard-capacity card) must be a whole block inside the card.
    fn check_address(&self, arg: u32) -> Result<u64, u8> {
        let addr = u64::from(arg);
        if !addr.is_multiple_of(SECTOR as u64) {
            return Err(R1_ADDRESS);
        }
        if addr / SECTOR as u64 >= self.blocks() {
            return Err(R1_PARAM);
        }
        Ok(addr)
    }

    /// Queues a start token, the block at `addr` and its CRC16. A read failure queues a data error token instead.
    fn queue_block_at(&mut self, addr: u64) {
        let mut data = [0u8; SECTOR];
        if addr / SECTOR as u64 >= self.blocks() || self.store.read(addr, &mut data).is_err() {
            self.multi_read = None;
            self.out.push_back(0x08); // data error token: out of range / error bit set
            return;
        }
        self.queue_data_block(&data);
        if let Some(next) = self.multi_read.as_mut() {
            *next += SECTOR as u64;
        }
    }

    fn queue_data_block(&mut self, data: &[u8]) {
        self.out.push_back(TOKEN_START);
        self.out.extend(data.iter().copied());
        self.out.extend(crc16(data).to_be_bytes());
    }

    fn finish_write(&mut self, multi: bool, addr: u64) {
        let ok = !self.store.read_only() && self.store.write(addr, &self.block[..SECTOR]).is_ok();
        self.out
            .push_back(if ok { DATA_ACCEPTED } else { DATA_WRITE_ERROR });
        self.out.push_back(0x00); // busy
        let next = addr + SECTOR as u64;
        self.write = if multi && ok && next / (SECTOR as u64) < self.blocks() {
            Write::Token {
                multi: true,
                addr: next,
            }
        } else {
            Write::None
        };
    }

    /// CSD version 1.0 (spec 5.3.2): 512-byte blocks, capacity (C_SIZE + 1) * 2^(C_SIZE_MULT + 2) blocks.
    fn csd(&self) -> [u8; 16] {
        let blocks = self.blocks().clamp(4, MAX_BLOCKS);
        // The biggest multiplier that divides the block count and leaves C_SIZE + 1 within 12 bits.
        let mut mult = 7u32;
        while mult > 0
            && (!blocks.is_multiple_of(1u64 << (mult + 2)) || blocks >> (mult + 2) > 4096)
        {
            mult -= 1;
        }
        let c_size = ((blocks >> (mult + 2)).clamp(1, 4096) - 1) as u32;
        let mut csd = [0u8; 16];
        set_bits(&mut csd, 127, 126, 0); // CSD_STRUCTURE
        set_bits(&mut csd, 119, 112, 0x0E); // TAAC
        set_bits(&mut csd, 103, 96, 0x32); // TRAN_SPEED, 25 Mbit/s
        set_bits(&mut csd, 95, 84, 0x5B5); // CCC: classes 0, 2, 4, 5, 7, 8, 10
        set_bits(&mut csd, 83, 80, 9); // READ_BL_LEN: 512
        set_bits(&mut csd, 73, 62, c_size);
        set_bits(&mut csd, 49, 47, mult);
        set_bits(&mut csd, 46, 46, 1); // ERASE_BLK_EN
        set_bits(&mut csd, 45, 39, 0x7F); // SECTOR_SIZE
        set_bits(&mut csd, 28, 26, 2); // R2W_FACTOR
        set_bits(&mut csd, 25, 22, 9); // WRITE_BL_LEN: 512
        csd[15] = (crc7(&csd[..15]) << 1) | 1;
        csd
    }
}

/// CID: a made-up identity (manufacturer 0, "RC" application, product "RCDSD", serial 1).
fn cid() -> [u8; 16] {
    let mut cid = [0u8; 16];
    cid[1] = b'R';
    cid[2] = b'C';
    cid[3..8].copy_from_slice(b"RCDSD");
    cid[8] = 0x10; // revision 1.0
    cid[12] = 1; // serial number
    cid[15] = (crc7(&cid[..15]) << 1) | 1;
    cid
}

/// Sets bits `hi..=lo` of a 128-bit register held big-endian in `reg` (bit 127 is the top bit of byte 0).
fn set_bits(reg: &mut [u8; 16], hi: u32, lo: u32, value: u32) {
    for bit in lo..=hi {
        let v = (value >> (bit - lo)) & 1;
        let byte = 15 - (bit / 8) as usize;
        let mask = 1u8 << (bit % 8);
        if v == 1 {
            reg[byte] |= mask;
        } else {
            reg[byte] &= !mask;
        }
    }
}

/// CRC-7 (polynomial x^7 + x^3 + 1), the check of the CID and CSD registers.
fn crc7(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &byte in data {
        for i in (0..8).rev() {
            let bit = (byte >> i) & 1;
            let top = (crc >> 6) & 1;
            crc = (crc << 1) & 0x7F;
            if bit ^ top == 1 {
                crc ^= 0x09;
            }
        }
    }
    crc
}

/// CRC-16 (CCITT, polynomial 0x1021, start value 0), the check of a data block.
fn crc16(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &byte in data {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 {
                (crc << 1) ^ 0x1021
            } else {
                crc << 1
            };
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::MemStore;

    fn image(blocks: usize) -> Vec<u8> {
        let mut v = vec![0u8; blocks * SECTOR];
        for (n, b) in v.chunks_mut(SECTOR).enumerate() {
            for (i, x) in b.iter_mut().enumerate() {
                *x = (n as u8).wrapping_mul(3).wrapping_add(i as u8);
            }
        }
        v
    }

    fn card(blocks: usize) -> SdCard {
        let mut c = SdCard::new(Box::new(MemStore::new(image(blocks), false)));
        c.select(true);
        c
    }

    /// Sends a command and returns the first non-0xFF byte within 8 clocks.
    fn send(c: &mut SdCard, index: u8, arg: u32) -> u8 {
        let mut frame = vec![0x40 | index];
        frame.extend(arg.to_be_bytes());
        frame.push(0x95);
        for b in frame {
            assert_eq!(c.exchange(b), 0xFF, "no answer while the command is sent");
        }
        for _ in 0..8 {
            let r = c.exchange(0xFF);
            if r != 0xFF {
                return r;
            }
        }
        panic!("no response");
    }

    /// Like `send`, for a command given while the card is still sending data: what comes back meanwhile is ignored.
    fn send_during_data(c: &mut SdCard, index: u8, arg: u32) -> u8 {
        let mut frame = vec![0x40 | index];
        frame.extend(arg.to_be_bytes());
        frame.push(0x95);
        for b in frame {
            c.exchange(b);
        }
        for _ in 0..8 {
            let r = c.exchange(0xFF);
            if r != 0xFF {
                return r;
            }
        }
        panic!("no response");
    }

    fn init(c: &mut SdCard) {
        assert_eq!(send(c, 0, 0), 0x01);
        assert_eq!(send(c, 1, 0), 0x00);
    }

    fn read_block(c: &mut SdCard) -> Vec<u8> {
        while c.exchange(0xFF) != TOKEN_START {}
        let mut data: Vec<u8> = (0..SECTOR + 2).map(|_| c.exchange(0xFF)).collect();
        let crc = u16::from_be_bytes([data[SECTOR], data[SECTOR + 1]]);
        data.truncate(SECTOR);
        assert_eq!(crc, crc16(&data), "block CRC");
        data
    }

    #[test]
    fn crc16_of_123456789_is_31c3() {
        assert_eq!(crc16(b"123456789"), 0x31C3);
    }

    #[test]
    fn crc7_of_cmd0_is_4a() {
        // The CRC the spec's CMD0 frame carries is 0x95 = (0x4A << 1) | 1.
        assert_eq!(crc7(&[0x40, 0, 0, 0, 0]), 0x4A);
    }

    #[test]
    fn an_unselected_card_answers_ff() {
        let mut c = SdCard::new(Box::new(MemStore::new(image(8), false)));
        assert_eq!(c.exchange(0x40), 0xFF);
        c.select(true);
        assert_eq!(send(&mut c, 0, 0), 0x01);
    }

    #[test]
    fn go_idle_then_cmd1_leaves_idle() {
        let mut c = card(8);
        assert_eq!(send(&mut c, 0, 0), 0x01);
        assert_eq!(send(&mut c, 1, 0), 0x00);
    }

    #[test]
    fn acmd41_leaves_idle_too() {
        let mut c = card(8);
        send(&mut c, 0, 0);
        assert_eq!(send(&mut c, 55, 0), 0x01);
        assert_eq!(send(&mut c, 41, 0), 0x00);
    }

    #[test]
    fn cmd8_is_illegal_on_a_legacy_card() {
        let mut c = card(8);
        send(&mut c, 0, 0);
        assert_eq!(send(&mut c, 8, 0x1AA), 0x05);
    }

    #[test]
    fn read_ocr_reports_power_up_after_init() {
        let mut c = card(8);
        send(&mut c, 0, 0);
        send(&mut c, 1, 0);
        assert_eq!(send(&mut c, 58, 0), 0x00);
        let ocr: Vec<u8> = (0..4).map(|_| c.exchange(0xFF)).collect();
        assert_eq!(ocr, [0x80, 0xFF, 0x80, 0x00]);
    }

    #[test]
    fn read_single_block() {
        let mut c = card(8);
        init(&mut c);
        assert_eq!(send(&mut c, 16, 512), 0x00);
        assert_eq!(send(&mut c, 17, 3 * 512), 0x00);
        let d = read_block(&mut c);
        assert_eq!(d[0], 9);
        assert_eq!(d[1], 10);
    }

    #[test]
    fn read_multiple_blocks_until_cmd12() {
        let mut c = card(8);
        init(&mut c);
        assert_eq!(send(&mut c, 18, 2 * 512), 0x00);
        assert_eq!(read_block(&mut c)[0], 6);
        assert_eq!(read_block(&mut c)[0], 9);
        assert_eq!(send_during_data(&mut c, 12, 0), 0x00);
        assert_eq!(c.exchange(0xFF), 0xFF, "nothing more after the stop");
    }

    #[test]
    fn a_misaligned_address_is_an_address_error() {
        let mut c = card(8);
        init(&mut c);
        assert_eq!(send(&mut c, 17, 100), R1_ADDRESS);
    }

    #[test]
    fn an_address_past_the_end_is_a_parameter_error() {
        let mut c = card(8);
        init(&mut c);
        assert_eq!(send(&mut c, 17, 8 * 512), R1_PARAM);
    }

    #[test]
    fn write_single_block_and_read_it_back() {
        let mut c = card(8);
        init(&mut c);
        assert_eq!(send(&mut c, 24, 5 * 512), 0x00);
        c.exchange(0xFF);
        c.exchange(TOKEN_START);
        for i in 0..SECTOR {
            c.exchange((i as u8) ^ 0x5A);
        }
        c.exchange(0);
        c.exchange(0); // the two CRC bytes
        let ack = c.exchange(0xFF);
        assert_eq!(ack, DATA_ACCEPTED);
        assert_eq!(c.exchange(0xFF), 0x00, "busy");
        assert_eq!(c.exchange(0xFF), 0xFF, "ready");
        assert_eq!(send(&mut c, 17, 5 * 512), 0x00);
        let d = read_block(&mut c);
        assert_eq!(d[0], 0x5A);
        assert_eq!(d[1], 0x5B);
    }

    #[test]
    fn write_to_a_read_only_card_gives_a_write_error() {
        let mut c = SdCard::new(Box::new(MemStore::new(image(8), true)));
        c.select(true);
        init(&mut c);
        send(&mut c, 24, 0);
        c.exchange(TOKEN_START);
        for _ in 0..SECTOR + 2 {
            c.exchange(0);
        }
        assert_eq!(c.exchange(0xFF), DATA_WRITE_ERROR);
    }

    #[test]
    fn csd_reports_the_capacity() {
        let mut c = card(1024); // 512 KiB
        init(&mut c);
        assert_eq!(send(&mut c, 9, 0), 0x00);
        let csd = read_block16(&mut c);
        // C_SIZE [73:62], C_SIZE_MULT [49:47], READ_BL_LEN [83:80].
        let bits = |hi: u32, lo: u32| -> u32 {
            (lo..=hi).fold(0, |acc, b| {
                acc | (u32::from((csd[15 - (b / 8) as usize] >> (b % 8)) & 1) << (b - lo))
            })
        };
        let blocks = u64::from(bits(73, 62) + 1) << (bits(49, 47) + 2);
        assert_eq!(bits(83, 80), 9);
        assert_eq!(blocks, 1024);
        assert_eq!(csd[15] & 1, 1);
    }

    fn read_block16(c: &mut SdCard) -> [u8; 16] {
        while c.exchange(0xFF) != TOKEN_START {}
        let mut d = [0u8; 16];
        for b in &mut d {
            *b = c.exchange(0xFF);
        }
        c.exchange(0xFF);
        c.exchange(0xFF);
        d
    }

    #[test]
    fn deselecting_drops_a_half_sent_command() {
        let mut c = card(8);
        c.exchange(0x40);
        c.exchange(0);
        c.select(false);
        c.select(true);
        assert_eq!(send(&mut c, 0, 0), 0x01, "starts clean");
    }
}
