//! `debug-pipe`: the debugger on a named pipe (a Unix socket elsewhere), and `rcdd ctl`, its client.
//!
//! A request is one line of tab-separated fields. The answer is `OK` or `ERROR<TAB>message`, data lines, then a line with
//! a single `.` (a data line that starts with `.` gets one more in front).

use std::io::{BufRead, BufReader, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use adapter_api::NamedValue;

use super::api::{
    DebuggerHostCommand as Cmd, DebuggerHostRequest, DebuggerHostResponse, DebuggerInfo,
    DebuggerOptionInfo, DebuggerRunMode, DebuggerStateSnapshot, WatchKind,
};
use super::{HostBridge, Running, pipe_io};

pub(super) const SELECTOR: &str = "debug-pipe";

const HELP: &str = "PING, HELP, STATUS, QUIT
PAUSE, RESUME, RUN frames, RUN_TO addr, RESET
STEP [n], STEP_OVER, STEP_OUT, STEP_LINE, NEXT_LINE, BACKSTEP, REVERSE_CONTINUE (stopped machine only)
BREAK addr|file:line [condition], UNBREAK addr|ALL, BREAKS, PORT_BREAK port [mask] [r|w|rw], PORT_UNBREAK
WATCH addr [len] [r|w|rw], UNWATCH (the same; stops after an instruction that reads the memory or changes it)
REGS, DISASM [addr] [n], READ [space@]start len, DUMP what, SCREENSHOT [file], HISTORY [n]
POKE addr byte..., SET_REG name value, SET_PC addr, OUT port value
DO action (as --at: key_down=NAME, mouse_move=X,Y, load_disk=FILE, save_state=FILE, ...)
LAYERS [all|next|only:NAME|NAME] (what the picture shows; a NAME alone hides or shows it)
LOG_WRITES chips|all file, LOG_WRITES OFF";

pub(super) fn describe() -> DebuggerInfo {
    DebuggerInfo {
        selector: SELECTOR.to_string(),
        display_name: "Debug pipe".to_string(),
        summary: "Commands over a named pipe (a Unix socket elsewhere), sent with `rcdd ctl`; works headless."
            .to_string(),
        options: vec![DebuggerOptionInfo {
            key: "name".to_string(),
            value_hint: "NAME".to_string(),
            description: "Pipe name (default rcdd, then rcdd_1 to rcdd_9).".to_string(),
        }],
    }
}

struct Server {
    stop: Arc<AtomicBool>,
    name: String,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // wake the thread out of `accept`; a thread that is serving a client is left to end with the process
        if pipe_io::connect(&self.name).is_ok()
            && let Some(thread) = self.thread.take()
            && thread.is_finished()
        {
            let _ = thread.join();
        }
    }
}

pub(super) fn start(
    options: &[NamedValue],
    host: &HostBridge,
    instance_id: &str,
) -> Result<Running, String> {
    let wanted = options
        .iter()
        .find(|o| o.key == "name")
        .map(|o| super::format_debug_value(&o.value));
    let (listener, name) = pipe_io::listen(wanted.as_deref())?;
    println!("debug-pipe: listening on {}", pipe_io::path(&name));
    let stop = Arc::new(AtomicBool::new(false));
    let (flag, host, instance) = (stop.clone(), host.clone(), instance_id.to_string());
    let thread = std::thread::Builder::new()
        .name("debug-pipe".into())
        .spawn(move || {
            while !flag.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok(stream) if !flag.load(Ordering::SeqCst) => {
                        serve(
                            stream,
                            &Session {
                                host: &host,
                                instance: &instance,
                            },
                        );
                    }
                    Ok(_) => break,
                    Err(e) => {
                        eprintln!("debug-pipe: {e}");
                        std::thread::sleep(std::time::Duration::from_millis(200));
                    }
                }
            }
        })
        .map_err(|e| format!("debug-pipe: {e}"))?;
    Ok(Running::new(
        None,
        None,
        Server {
            stop,
            name,
            thread: Some(thread),
        },
    ))
}

fn serve(stream: Box<dyn pipe_io::Stream>, session: &Session) {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let fields: Vec<&str> = line.trim_end_matches(['\r', '\n']).split('\t').collect();
        let quit = fields[0].eq_ignore_ascii_case("QUIT");
        let answer = frame(if quit {
            Ok(String::new())
        } else {
            session.execute(&fields)
        });
        let sent = reader
            .get_mut()
            .write_all(answer.as_bytes())
            .and_then(|()| reader.get_mut().flush());
        // answered first: the program ends as soon as it sees the request
        if quit {
            let _ = session.command(Cmd::Quit);
            return;
        }
        if sent.is_err() {
            return;
        }
    }
}

/// The answer as it goes over the wire.
fn frame(result: Result<String, String>) -> String {
    let (first, data) = match result {
        Ok(data) => ("OK".to_string(), data),
        Err(e) => (
            format!("ERROR\t{}", e.replace(['\r', '\n'], " ")),
            String::new(),
        ),
    };
    let mut out = first;
    out.push('\n');
    for line in data.lines() {
        if line.starts_with('.') {
            out.push('.');
        }
        out.push_str(line);
        out.push('\n');
    }
    out.push_str(".\n");
    out
}

/// A number as the debuggers write them: `0x1F`, `$1F` or decimal.
fn number(text: &str) -> Result<u64, String> {
    let hex = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .or_else(|| text.strip_prefix('$'));
    match hex {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => text.parse(),
    }
    .map_err(|_| format!("{text:?} is not a number"))
}

struct Session<'a> {
    host: &'a HostBridge,
    instance: &'a str,
}

impl Session<'_> {
    fn command(&self, command: Cmd) -> Result<DebuggerHostResponse, String> {
        match self.host.call(DebuggerHostRequest::Command {
            instance_id: self.instance.to_string(),
            command,
        })? {
            DebuggerHostResponse::Failed(e) => Err(e),
            other => Ok(other),
        }
    }

    fn text(&self, command: Cmd) -> Result<String, String> {
        match self.command(command)? {
            DebuggerHostResponse::Text(text) => Ok(text),
            _ => Ok(String::new()),
        }
    }

    /// Waits until the state shows what was sent; `until_stopped` also waits for the machine to stop.
    fn wait(&self, until_stopped: bool) -> Result<String, String> {
        self.text(Cmd::Wait { until_stopped })
    }

    fn state(&self) -> Result<Box<DebuggerStateSnapshot>, String> {
        self.wait(false)?;
        match self.host.call(DebuggerHostRequest::GetState {
            instance_id: self.instance.to_string(),
        })? {
            DebuggerHostResponse::State(state) => Ok(state),
            _ => Err("no state".to_string()),
        }
    }

    fn stopped(&self) -> Result<(), String> {
        match self.state()?.mode {
            DebuggerRunMode::Paused => Ok(()),
            _ => Err("the machine is running: PAUSE first".to_string()),
        }
    }

    fn then_wait(&self, command: Cmd, until_stopped: bool) -> Result<String, String> {
        self.command(command)?;
        self.wait(until_stopped)
    }

    fn execute(&self, fields: &[&str]) -> Result<String, String> {
        let name = fields[0].to_ascii_uppercase();
        let args = &fields[1..];
        let arg = |i: usize| {
            args.get(i)
                .copied()
                .filter(|a| !a.is_empty())
                .ok_or_else(|| format!("{name} needs another argument (HELP lists them)"))
        };
        let count = |i: usize, default: u64| args.get(i).map_or(Ok(default), |a| number(a));
        match name.as_str() {
            "PING" => Ok("PONG".to_string()),
            "HELP" => Ok(HELP.to_string()),
            "STATUS" => self.wait(false),
            "PAUSE" => self.then_wait(Cmd::Pause, false),
            "RESUME" => self.then_wait(Cmd::Resume, false),
            "RESET" => self.then_wait(Cmd::ResetMachine, false),
            "RUN" => {
                let frames =
                    u32::try_from(number(arg(0)?)?).map_err(|_| "too many frames".to_string())?;
                self.then_wait(Cmd::RunFrames { frames }, true)
            }
            "RUN_TO" => {
                let address = number(arg(0)?)?;
                self.stopped()?;
                self.then_wait(Cmd::RunToAddress { address }, true)
            }
            "STEP" => {
                self.stopped()?;
                let mut last = String::new();
                for _ in 0..count(0, 1)?.min(100_000) {
                    last = self.then_wait(Cmd::StepInstruction, true)?;
                }
                Ok(last)
            }
            "STEP_OVER" | "STEP_OUT" | "STEP_LINE" | "NEXT_LINE" | "BACKSTEP"
            | "REVERSE_CONTINUE" => {
                self.stopped()?;
                let command = match name.as_str() {
                    "STEP_OVER" => Cmd::StepOverInstruction,
                    "STEP_OUT" => Cmd::StepOut,
                    "STEP_LINE" => Cmd::StepLine { over: false },
                    "NEXT_LINE" => Cmd::StepLine { over: true },
                    "BACKSTEP" => Cmd::BackstepInstruction,
                    _ => Cmd::ReverseContinue,
                };
                self.then_wait(command, true)
            }
            "BREAK" => {
                let at = arg(0)?;
                let address = match at.rsplit_once(':') {
                    Some((file, line)) => {
                        let line = u32::try_from(number(line)?).map_err(|_| "no such line")?;
                        u64::from(crate::debug_source::address_of(file, line)?)
                    }
                    None => number(at)?,
                };
                let condition = (args.len() > 1).then(|| args[1..].join(" "));
                self.command(Cmd::SetBreakpoint { address, condition })?;
                self.wait(false)
                    .map(|_| format!("breakpoint at 0x{address:04X}"))
            }
            "UNBREAK" => {
                if arg(0)?.eq_ignore_ascii_case("ALL") {
                    self.command(Cmd::ClearAllBreakpoints)?;
                } else {
                    let address = number(arg(0)?)?;
                    self.command(Cmd::ClearBreakpoint { address })?;
                }
                self.wait(false).map(|_| String::new())
            }
            "BREAKS" => Ok(self
                .state()?
                .breakpoints
                .iter()
                .map(|b| {
                    format!(
                        "0x{:04X}\t{}",
                        b.address,
                        b.condition.as_deref().unwrap_or("")
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")),
            "WATCH" | "UNWATCH" => {
                let address = number(arg(0)?)?;
                let how = args.last().copied().unwrap_or("").to_ascii_lowercase();
                let (kind, given) = match how.as_str() {
                    "r" => (WatchKind::Read, true),
                    "rw" => (WatchKind::Access, true),
                    "w" => (WatchKind::Write, true),
                    _ => (WatchKind::Write, false),
                };
                let len = if args.len() > 1 + usize::from(given) {
                    u32::try_from(number(arg(1)?)?).map_err(|_| "too many bytes")?
                } else {
                    1
                };
                self.command(Cmd::SetMemoryWatch {
                    address,
                    len,
                    kind,
                    on: name == "WATCH",
                })?;
                Ok(String::new())
            }
            "PORT_BREAK" => {
                let port = u16::try_from(number(arg(0)?)?).map_err(|_| "no such port")?;
                let how = args.last().copied().unwrap_or("rw").to_ascii_lowercase();
                let (on_read, on_write, given) = match how.as_str() {
                    "r" => (true, false, true),
                    "w" => (false, true, true),
                    "rw" => (true, true, true),
                    _ => (true, true, false),
                };
                let mask = if args.len() > 1 + usize::from(given) {
                    u16::try_from(number(arg(1)?)?).map_err(|_| "no such mask")?
                } else {
                    0xFFFF
                };
                self.command(Cmd::SetPortBreakpoint {
                    port,
                    mask,
                    on_read,
                    on_write,
                })?;
                Ok(String::new())
            }
            "PORT_UNBREAK" => {
                self.command(Cmd::ClearPortBreakpoints)?;
                Ok(String::new())
            }
            "REGS" => Ok(self
                .state()?
                .registers
                .iter()
                .map(|r| {
                    let digits = usize::from(r.width_bits.div_ceil(4));
                    format!("{}\t{}\t0x{:0digits$X}", r.bank, r.name, r.value)
                })
                .collect::<Vec<_>>()
                .join("\n")),
            "DISASM" => {
                let lines = u16::try_from(count(1, 16)?.clamp(1, 200)).unwrap_or(16);
                self.command(Cmd::SetDisassemblyLineCount { count: lines })?;
                match args.first().filter(|a| !a.is_empty()) {
                    Some(address) => self.command(Cmd::SetDisassemblyWindow {
                        address: number(address)?,
                    })?,
                    None => self.command(Cmd::FollowPc)?,
                };
                let text = self
                    .state()?
                    .disassembly
                    .iter()
                    .map(|l| {
                        let bytes: String = l.bytes.iter().map(|b| format!("{b:02X}")).collect();
                        format!("0x{:04X}\t{bytes}\t{}", l.address, l.text)
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                self.command(Cmd::FollowPc)?;
                Ok(text)
            }
            "READ" => {
                let (start, len) = (arg(0)?, arg(1)?);
                self.text(Cmd::Dump {
                    what: format!("{start}:{len}"),
                })
            }
            "DUMP" => self.text(Cmd::Dump {
                what: arg(0)?.to_string(),
            }),
            "HISTORY" => {
                let history = self.state()?.history;
                let skip = history
                    .len()
                    .saturating_sub(usize::try_from(count(0, 64)?).unwrap_or(64));
                Ok(history[skip..]
                    .iter()
                    .map(|h| format!("0x{:04X}\t{}", h.before_pc, h.text))
                    .collect::<Vec<_>>()
                    .join("\n"))
            }
            "SCREENSHOT" => self.action(&match args.first().filter(|a| !a.is_empty()) {
                Some(file) => format!("screenshot={file}"),
                None => "screenshot".to_string(),
            }),
            "DO" => self.action(arg(0)?),
            "POKE" => {
                let address = number(arg(0)?)?;
                arg(1)?;
                let bytes = args[1..]
                    .iter()
                    .map(|b| u8::try_from(number(b)?).map_err(|_| format!("{b} is not a byte")))
                    .collect::<Result<Vec<_>, _>>()?;
                self.command(Cmd::Poke { address, bytes })?;
                self.wait(false).map(|_| String::new())
            }
            "SET_REG" => {
                let (register, value) = (arg(0)?.to_string(), number(arg(1)?)?);
                self.then_wait(
                    Cmd::SetRegister {
                        name: register,
                        value,
                    },
                    false,
                )
            }
            "SET_PC" => {
                let address = number(arg(0)?)?;
                self.then_wait(Cmd::SetPc { address }, false)
            }
            "OUT" => {
                let port = u16::try_from(number(arg(0)?)?).map_err(|_| "no such port")?;
                let value = u8::try_from(number(arg(1)?)?).map_err(|_| "not a byte")?;
                self.command(Cmd::WritePort { port, value })
                    .map(|_| String::new())
            }
            "LAYERS" => self.text(Cmd::Layers {
                change: args
                    .first()
                    .filter(|a| !a.is_empty())
                    .map(ToString::to_string),
            }),
            "LOG_WRITES" => {
                let (chips, path) = if arg(0)?.eq_ignore_ascii_case("OFF") {
                    (Vec::new(), None)
                } else {
                    (
                        arg(0)?.split(',').map(str::to_string).collect(),
                        Some(arg(1)?.to_string()),
                    )
                };
                self.command(Cmd::LogWrites { chips, path })
                    .map(|_| String::new())
            }
            _ => Err(format!("unknown command {name:?} (HELP lists them)")),
        }
    }

    fn action(&self, action: &str) -> Result<String, String> {
        let action = crate::scripted::parse(&format!("0:{action}"))
            .map_err(|e| e.replace("--at 0:", ""))?
            .action;
        self.text(Cmd::Do { action })
    }
}

/// `rcdd ctl [--pipe NAME] COMMAND [ARG...]`: one command, its answer printed; exit 1 on `ERROR`, 2 when nobody answers.
pub fn ctl(args: &[String]) -> std::process::ExitCode {
    use std::process::ExitCode;
    let (name, rest) = match args {
        [flag, name, rest @ ..] if flag == "--pipe" => (name.as_str(), rest),
        rest => (pipe_io::DEFAULT_NAME, rest),
    };
    if rest.is_empty() {
        eprintln!("usage: rcdd ctl [--pipe NAME] COMMAND [ARG...]\n{HELP}");
        return ExitCode::from(2);
    }
    match send(name, &rest.join("\t")) {
        Ok(Ok(data)) => {
            print!("{data}");
            ExitCode::SUCCESS
        }
        Ok(Err(refused)) => {
            eprintln!("{refused}");
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("{}: {e}", pipe_io::path(name));
            ExitCode::from(2)
        }
    }
}

/// The data of the answer, or the message of an `ERROR`.
pub(crate) fn send(name: &str, line: &str) -> std::io::Result<Result<String, String>> {
    let mut reader = BufReader::new(pipe_io::connect(name)?);
    reader.get_mut().write_all(format!("{line}\n").as_bytes())?;
    reader.get_mut().flush()?;
    let mut first = None;
    let mut data = String::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        let line = line.trim_end_matches('\n');
        if first.is_none() {
            first = Some(line.to_string());
        } else if line == "." {
            break;
        } else {
            data.push_str(line.strip_prefix('.').unwrap_or(line));
            data.push('\n');
        }
    }
    Ok(match first.as_deref() {
        Some("OK") => Ok(data),
        Some(error) => Err(error.replace('\t', ": ")),
        None => Err("no answer".to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_end_with_a_dot_and_data_cannot_forge_one() {
        assert_eq!(frame(Ok(String::new())), "OK\n.\n");
        assert_eq!(frame(Ok("a\n.\n.b".to_string())), "OK\na\n..\n..b\n.\n");
        assert_eq!(frame(Err("no\nsuch".to_string())), "ERROR\tno such\n.\n");
    }

    #[test]
    fn numbers_take_the_usual_prefixes() {
        assert_eq!(number("0x1F").unwrap(), 31);
        assert_eq!(number("$1f").unwrap(), 31);
        assert_eq!(number("31").unwrap(), 31);
        assert!(number("1F").is_err());
    }
}
