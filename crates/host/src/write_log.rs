//! `--log-writes`: the machine's register writes, one line each, taken after every frame (debug builds only).

use std::io::Write;

use adapter_api::{DebugCommand, DebugResponse};

use crate::adapter_bridge::HostedMachine;

pub struct WriteLogSink {
    out: Box<dyn Write + Send>,
    chips: Vec<String>,
    frame: u64,
}

impl WriteLogSink {
    /// Turns the machine's log on for `wanted` and writes the header line.
    pub fn start(
        machine: &HostedMachine,
        wanted: &[String],
        mut out: Box<dyn Write + Send>,
    ) -> Result<Self, String> {
        let chips = match machine.debug(DebugCommand::WriteLogChips)? {
            DebugResponse::Names(names) => names,
            other => return Err(format!("expected chip names, got {other:?}")),
        };
        machine.debug(DebugCommand::SetWriteLog {
            chips: wanted.to_vec(),
        })?;
        writeln!(out, "# frame line cycle chip address value").map_err(|e| e.to_string())?;
        Ok(Self {
            out,
            chips,
            frame: 0,
        })
    }

    /// Writes what was logged since the last call as frame `self.frame`, and counts the frame.
    pub fn end_frame(&mut self, machine: &HostedMachine) -> Result<(), String> {
        let entries = match machine.debug(DebugCommand::TakeWriteLog)? {
            DebugResponse::WriteLog(entries) => entries,
            other => return Err(format!("expected a write log, got {other:?}")),
        };
        let frame = self.frame;
        self.frame += 1;
        let write = |out: &mut dyn Write| -> std::io::Result<()> {
            for e in &entries {
                let chip = self.chips.get(usize::from(e.chip)).map_or("?", |c| c);
                let cycle = e.cycle.map_or_else(|| "-".to_string(), |c| c.to_string());
                let line = e.line.map_or_else(|| "-".to_string(), |l| l.to_string());
                writeln!(
                    out,
                    "{frame} {line} {cycle} {chip} {:04X} {:02X}",
                    e.address, e.value
                )?;
            }
            out.flush()
        };
        write(&mut self.out).map_err(|e| format!("write log: {e}"))
    }
}
