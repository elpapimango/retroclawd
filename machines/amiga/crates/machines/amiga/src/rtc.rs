//! The RP5C01 real-time clock at `$DC0000` (facts I13-I17): 13 four-bit registers in four banks, one register every four bytes.
//!
//! Bank 0 is the time and date (BCD digits), bank 1 the alarm, the 12/24 hour flag and the leap-year counter, banks 2 and 3 are 13 nibbles
//! of RAM. Register 13 (MODE) selects the bank (bits 1-0) and enables the timer (bit 3) and the alarm (bit 2); 14 is TEST, 15 is RESET.
//! The clock counts from the machine's own colour clock, so a run is reproducible; the start time is the option `rtc_time` (Unix seconds).

/// Colour clocks per second: the PAL colour clock, 3.546895 MHz (NTSC: 3.579545 MHz, `Rtc::with_clock`).
const PAL_CC_PER_SECOND: u32 = 3_546_895;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Rtc {
    /// Time of day as seconds since 1970-01-01 (UTC, no zones).
    seconds: i64,
    /// Colour clocks into the current second.
    sub: u32,
    mode: u8,
    /// Bank 1: the alarm (regs 0-9 hold minute, hour, weekday, day), 12/24 flag (reg 10), leap counter (reg 11).
    bank1: [u8; 16],
    ram: [[u8; 16]; 2],
    /// Set by the host: false removes the clock (reads float).
    pub present: bool,
    cc_per_second: u32,
}

/// 2000-01-01 00:00:00 UTC: the default, so a run is reproducible.
pub const DEFAULT_TIME: i64 = 946_684_800;

impl Default for Rtc {
    fn default() -> Self {
        Self::new(DEFAULT_TIME)
    }
}

/// Days since 1970-01-01 to (year, month 1-12, day 1-31) in the proleptic Gregorian calendar.
fn civil(days: i64) -> (i64, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

impl Rtc {
    #[must_use]
    pub fn new(unix: i64) -> Self {
        let mut bank1 = [0u8; 16];
        // 24-hour mode, leap counter for the current year
        bank1[10] = 1;
        let mut r = Self {
            seconds: unix,
            sub: 0,
            mode: 0x08,
            bank1,
            ram: [[0; 16]; 2],
            present: true,
            cc_per_second: PAL_CC_PER_SECOND,
        };
        r.bank1[11] = (civil(unix.div_euclid(86_400)).0.rem_euclid(4)) as u8;
        r
    }

    /// The colour clocks in a second (the video standard's).
    #[must_use]
    pub fn with_clock(mut self, cc_per_second: u32) -> Self {
        self.cc_per_second = cc_per_second;
        self
    }

    /// Sets the time (the option `rtc_time`).
    pub fn set(&mut self, unix: i64) {
        self.seconds = unix;
        self.sub = 0;
        self.bank1[11] = (civil(unix.div_euclid(86_400)).0.rem_euclid(4)) as u8;
    }

    /// The time as Unix seconds.
    #[must_use]
    pub fn unix(&self) -> i64 {
        self.seconds
    }

    /// One colour clock.
    pub fn tick(&mut self) {
        if self.mode & 0x08 == 0 {
            return;
        }
        self.sub += 1;
        if self.sub >= self.cc_per_second {
            self.sub = 0;
            self.seconds += 1;
        }
    }

    /// A register read: the four data bits (fact I13).
    #[must_use]
    pub fn read(&self, reg: u8) -> u8 {
        let reg = reg & 0xF;
        match reg {
            0xD => return self.mode & 0xF,
            0xE | 0xF => return 0,
            _ => {}
        }
        match self.mode & 3 {
            0 => self.time_nibble(reg),
            1 => self.bank1[usize::from(reg)] & 0xF,
            b => self.ram[usize::from(b - 2)][usize::from(reg)] & 0xF,
        }
    }

    fn time_nibble(&self, reg: u8) -> u8 {
        let secs = self.seconds.rem_euclid(86_400);
        let days = self.seconds.div_euclid(86_400);
        let (h, mi, s) = (
            (secs / 3600) as u8,
            ((secs / 60) % 60) as u8,
            (secs % 60) as u8,
        );
        let (y, mo, d) = civil(days);
        let h24 = self.bank1[10] & 1 != 0;
        let (hour, pm) = if h24 {
            (h, false)
        } else {
            let p = h >= 12;
            let h12 = h % 12;
            (if h12 == 0 { 12 } else { h12 }, p)
        };
        // 1970-01-01 was a Thursday; the chip counts 0 = Sunday
        let wd = ((days + 4).rem_euclid(7)) as u8;
        match reg {
            0 => s % 10,
            1 => s / 10,
            2 => mi % 10,
            3 => mi / 10,
            4 => hour % 10,
            5 => (hour / 10) | if pm { 2 } else { 0 },
            6 => wd,
            7 => d % 10,
            8 => d / 10,
            9 => mo % 10,
            10 => mo / 10,
            11 => ((y.rem_euclid(100)) % 10) as u8,
            12 => ((y.rem_euclid(100)) / 10) as u8,
            _ => 0,
        }
    }

    /// A register write of the low four bits (fact I14). Writes to the time set that digit and restart the second.
    pub fn write(&mut self, reg: u8, v: u8) {
        let reg = reg & 0xF;
        let v = v & 0xF;
        match reg {
            0xD => self.mode = v,
            // RESET: bit 3 clears the alarm, bit 2 the timer divider (fact I15, [H])
            0xF => {
                if v & 8 != 0 {
                    self.bank1[..10].fill(0);
                }
                if v & 4 != 0 {
                    self.sub = 0;
                }
            }
            0xE => {}
            _ => match self.mode & 3 {
                0 => self.write_time(reg, v),
                1 => self.bank1[usize::from(reg)] = v,
                b => self.ram[usize::from(b - 2)][usize::from(reg)] = v,
            },
        }
    }

    fn write_time(&mut self, reg: u8, v: u8) {
        let days = self.seconds.div_euclid(86_400);
        let secs = self.seconds.rem_euclid(86_400);
        let (h, mi, s) = (secs / 3600, (secs / 60) % 60, secs % 60);
        let (y, mo, d) = civil(days);
        let (mut h, mut mi, mut s) = (h, mi, s);
        let (mut y, mut mo, mut d) = (y, i64::from(mo), i64::from(d));
        let v = i64::from(v);
        match reg {
            0 => s = s / 10 * 10 + v.min(9),
            1 => s = v.min(5) * 10 + s % 10,
            2 => mi = mi / 10 * 10 + v.min(9),
            3 => mi = v.min(5) * 10 + mi % 10,
            4 => h = h / 10 * 10 + v.min(9),
            5 => h = (v & 3).min(2) * 10 + h % 10,
            7 => d = d / 10 * 10 + v.min(9),
            8 => d = (v & 3) * 10 + d % 10,
            9 => mo = mo / 10 * 10 + v.min(9),
            10 => mo = (v & 1) * 10 + mo % 10,
            11 => y = y / 10 * 10 + v.min(9),
            12 => y = y / 100 * 100 + v.min(9) * 10 + y % 10,
            _ => return,
        }
        let (h, mi, s) = (h.min(23), mi.min(59), s.min(59));
        let mo = mo.clamp(1, 12);
        let d = d.clamp(1, 31);
        self.seconds = days_from_civil(y, mo as u8, d as u8) * 86_400 + h * 3600 + mi * 60 + s;
        self.sub = 0;
    }
}

/// (year, month, day) to days since 1970-01-01.
fn days_from_civil(y: i64, m: u8, d: u8) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(m);
    let mp = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digits(r: &Rtc) -> [u8; 13] {
        let mut v = [0; 13];
        for (i, d) in v.iter_mut().enumerate() {
            *d = r.read(i as u8);
        }
        v
    }

    #[test]
    fn civil_dates_round_trip() {
        for days in [-1, 0, 59, 60, 365, 10_957, 11_016, 20_000, 47_482] {
            let (y, m, d) = civil(days);
            assert_eq!(days_from_civil(y, m, d), days);
        }
    }

    #[test]
    fn a_known_time_reads_as_bcd_digits() {
        // 2026-12-05 13:46:07 UTC is a Saturday
        let r = Rtc::new(days_from_civil(2026, 12, 5) * 86_400 + 13 * 3600 + 46 * 60 + 7);
        assert_eq!(digits(&r), [7, 0, 6, 4, 3, 1, 6, 5, 0, 2, 1, 6, 2]);
    }

    #[test]
    fn the_twelve_hour_mode_shows_pm_in_bit_1_of_the_tens() {
        let mut r = Rtc::new(days_from_civil(2026, 12, 5) * 86_400 + 13 * 3600);
        r.write(0xD, 0x09);
        r.write(10, 0);
        r.write(0xD, 0x08);
        assert_eq!((r.read(4), r.read(5)), (1, 2));
    }
}
