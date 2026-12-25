//! What a machine is built from.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Model {
    /// 68000.
    X68000,
    /// 68EC030 at 25 MHz.
    X68030,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Execution {
    /// The X68000 waits at video memory and the chips.
    Accurate,
    /// It does not. The X68030 is the same in both.
    Fast,
}

#[derive(Clone, Debug)]
pub struct Config {
    pub model: Model,
    /// The processor's clock in Hz.
    pub cpu_hz: u32,
    pub ram_mib: u32,
    pub execution: Execution,
    /// The IPL and IOCS ROM, 128 KiB at $FE0000.
    pub ipl: Vec<u8>,
    /// The character generator, 768 KiB at $F00000.
    pub cg: Vec<u8>,
    /// The battery-backed memory, 16 KiB; `None` is a machine whose battery ran out.
    pub sram: Option<Vec<u8>>,
    /// Keep the memory size in the battery-backed settings at what is fitted, as a user does with SWITCH.X.
    pub fit_ram: bool,
    /// The clock at power-on, in seconds since 1980-01-01.
    pub rtc_time: u64,
}

pub const IPL_BYTES: usize = 0x2_0000;
pub const CG_BYTES: usize = 0xC_0000;
pub const SRAM_BYTES: usize = 0x4000;

impl Config {
    /// # Errors
    /// What does not fit, in words.
    pub fn check(&self) -> Result<(), String> {
        let size = |what: &str, have: usize, want: usize| {
            if have == want {
                Ok(())
            } else {
                Err(format!("the {what} is {have} bytes; it must be {want}"))
            }
        };
        size("IPL ROM", self.ipl.len(), IPL_BYTES)?;
        size("character generator ROM", self.cg.len(), CG_BYTES)?;
        if let Some(s) = &self.sram {
            size("battery-backed memory", s.len(), SRAM_BYTES)?;
        }
        if !(1..=12).contains(&self.ram_mib) {
            return Err(format!("the memory is 1 to 12 MiB, not {}", self.ram_mib));
        }
        if !(1_000_000..=50_000_000).contains(&self.cpu_hz) {
            return Err(format!("no processor clock of {} Hz", self.cpu_hz));
        }
        Ok(())
    }
}
