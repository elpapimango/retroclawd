//! The serial port: `SERDAT` (transmit), `SERPER` (bit period) and `SERDATR` (status). Nothing is connected to the receiver; the transmitted
//! bytes are collected for the host to write to a file or drop (fact Y10).
//!
//! A byte written to `SERDAT` goes to the shift register when it is free (and the transmit-buffer-empty interrupt is requested at once), else it
//! waits in the buffer; the character is one start bit, eight data bits and one stop bit (eleven bit times with 9 data bits, `SERPER` bit 15),
//! each `SERPER & $7FFF` + 1 colour clocks ([H] manual, chapter 7). PUAE's transmit timing is not the same (it clears the shift register
//! after about 9 x SERPER - 630 clocks, measured with p30b): not followed, as no program can see a serial line that is not connected.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Uart {
    per: u16,
    nine: bool,
    buf: Option<u16>,
    shift: Option<u16>,
    cnt: u32,
    tbe_irq: bool,
    sent: Vec<u8>,
}

impl Uart {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn write_serper(&mut self, v: u16) {
        self.per = v & 0x7FFF;
        self.nine = v & 0x8000 != 0;
    }

    pub fn write_serdat(&mut self, v: u16) {
        if self.shift.is_none() {
            self.load(v);
        } else {
            self.buf = Some(v);
        }
    }

    fn load(&mut self, v: u16) {
        self.shift = Some(v);
        let bits = if self.nine { 11 } else { 10 };
        self.cnt = bits * (u32::from(self.per) + 1);
        self.tbe_irq = true;
    }

    /// `SERDATR`: bit 13 transmit buffer empty, bit 12 shift register empty, bit 11 RXD (high with nothing connected).
    #[must_use]
    pub fn serdatr(&self) -> u16 {
        let mut v = 0x0800;
        if self.buf.is_none() {
            v |= 0x2000;
        }
        if self.shift.is_none() {
            v |= 0x1000;
        }
        v
    }

    /// One colour clock.
    pub fn colour_clock(&mut self) {
        if self.shift.is_none() {
            return;
        }
        self.cnt -= 1;
        if self.cnt == 0 {
            let v = self.shift.take().unwrap_or(0);
            self.sent.push(v as u8);
            if let Some(b) = self.buf.take() {
                self.load(b);
            }
        }
    }

    /// Whether the transmit-buffer-empty interrupt was requested since the last call.
    pub fn take_tbe(&mut self) -> bool {
        std::mem::take(&mut self.tbe_irq)
    }

    /// The bytes sent since the last call.
    pub fn take_sent(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.sent)
    }
}
