//! `debug-gdb`: a GDB remote serial protocol stub on a localhost TCP port. It talks to the machine through the same
//! `HostBridge` the other debuggers use, so it works for every machine: the register layout GDB sees is whatever the adapter
//! reports (sent as a target description), memory is the machine's primary address space, and `s`, `c`, breakpoints (`Z0`/`Z1`),
//! `g`/`G`/`p`/`P`, `m`/`M` and the break byte (0x03) are supported. A write watchpoint (`Z2`, GDB's `watch`) stops after the
//! instruction that changes the memory, a read or access watchpoint (`Z3`, `Z4`: `rwatch`, `awatch`) after the one that
//! reads it as data.
//!
//! Each CPU of the machine is a GDB process with one thread, the primary CPU process 1, as QEMU shows unlike CPUs: a process
//! has its own registers and memory. `add-inferior`, `inferior 2`, `attach 2` adds the second. Running and stepping always
//! move the whole machine by the primary CPU's instructions, and breakpoints and watchpoints are the primary CPU's. A client
//! without the multiprocess extension sees the CPUs as threads 1, 2, ...
//!
//! `gdb -ex 'target remote :2331'` (any GDB or LLDB-compatible client; the register names come from the machine).

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use adapter_api::{CpuInfo, DebugCommand, DebugResponse, DebugValue, NamedValue, RegisterField};

use super::api::{
    DebuggerHostCommand, DebuggerHostRequest, DebuggerHostResponse, DebuggerInfo,
    DebuggerOptionInfo, DebuggerRunMode, DebuggerStateSnapshot, WatchKind,
};
use super::{HostBridge, Running};

pub(super) const SELECTOR: &str = "debug-gdb";
const DEFAULT_PORT: u16 = 2331;
/// How long a single-step waits for the emulation thread to run the instruction.
const STEP_TIMEOUT: Duration = Duration::from_millis(500);

struct Handle {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Drop for Handle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

pub(super) fn describe() -> DebuggerInfo {
    DebuggerInfo {
        selector: SELECTOR.to_string(),
        display_name: "Debug GDB".to_string(),
        summary: "A GDB remote serial protocol stub on a localhost TCP port (registers, memory, step, continue, breakpoints)."
            .to_string(),
        options: vec![DebuggerOptionInfo {
            key: "port".to_string(),
            value_hint: "0-65535".to_string(),
            description: format!("TCP listen port (default {DEFAULT_PORT})."),
        }],
    }
}

pub(super) fn start(
    options: &[NamedValue],
    instance_id: &str,
    host: &HostBridge,
) -> Result<Running, String> {
    let port = match options.iter().find(|o| o.key == "port").map(|o| &o.value) {
        None => DEFAULT_PORT,
        Some(DebugValue::U64(v)) => {
            u16::try_from(*v).map_err(|_| "port out of range".to_string())?
        }
        Some(DebugValue::I64(v)) => {
            u16::try_from(*v).map_err(|_| "port out of range".to_string())?
        }
        Some(DebugValue::Text(t)) => t
            .trim()
            .parse()
            .map_err(|_| "invalid port value".to_string())?,
        Some(_) => return Err("invalid port value".to_string()),
    };
    let listener = TcpListener::bind(("127.0.0.1", port))
        .map_err(|e| format!("debug-gdb: failed to listen on port {port}: {e}"))?;
    let bound = listener.local_addr().map_err(|e| e.to_string())?.port();
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let stop = Arc::new(AtomicBool::new(false));
    let (host, instance, stop_thread) = (host.clone(), instance_id.to_string(), stop.clone());
    let join = thread::Builder::new()
        .name("debug-gdb".into())
        .spawn(move || {
            while !stop_thread.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = serve(stream, &host, &instance, &stop_thread);
                    }
                    Err(_) => thread::sleep(Duration::from_millis(50)),
                }
            }
        })
        .map_err(|e| format!("failed to spawn debug-gdb thread: {e}"))?;
    Ok(Running::new(
        None,
        Some(format!("127.0.0.1:{bound}")),
        Handle {
            stop,
            join: Some(join),
        },
    ))
}

fn call(
    host: &HostBridge,
    instance: &str,
    command: DebuggerHostCommand,
) -> Result<DebuggerHostResponse, String> {
    host.call(DebuggerHostRequest::Command {
        instance_id: instance.to_string(),
        command,
    })
}

fn state(host: &HostBridge, instance: &str) -> Result<DebuggerStateSnapshot, String> {
    match host.call(DebuggerHostRequest::GetState {
        instance_id: instance.to_string(),
    })? {
        DebuggerHostResponse::State(s) => Ok(*s),
        other => Err(format!("unexpected host response: {other:?}")),
    }
}

/// The machine's own debug commands, for the CPU `cpu` (a `CpuInfo::id`).
fn on_cpu(
    host: &HostBridge,
    instance: &str,
    cpu: &CpuInfo,
    command: DebugCommand,
) -> Result<DebugResponse, String> {
    let command = DebugCommand::OnCpu {
        cpu: cpu.id.clone(),
        command: Box::new(command),
    };
    match call(host, instance, DebuggerHostCommand::Machine { command })? {
        DebuggerHostResponse::Machine(response) => Ok(response),
        DebuggerHostResponse::Failed(e) => Err(e),
        other => Err(format!("unexpected host response: {other:?}")),
    }
}

/// The CPU number (from 1) a thread id names: `2`, or `p2.1` with the multiprocess extension. `0` and `-1` (any, all) are the
/// first; `None` for a malformed one.
fn thread_cpu(id: &str) -> Option<usize> {
    let id = match id.strip_prefix('p') {
        Some(id) => id.split('.').next().unwrap_or(id),
        None => id,
    };
    if id == "-1" {
        return Some(1);
    }
    usize::from_str_radix(id, 16).ok().map(|n| n.max(1))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(text.get(i..i + 2)?, 16).ok())
        .collect()
}

/// A register's bytes in the target's (little-endian) order, as wide as the register is.
fn reg_bytes(value: u64, bits: u16) -> Vec<u8> {
    value.to_le_bytes()[..usize::from(bits).div_ceil(8).min(8)].to_vec()
}

fn target_xml(registers: &[RegisterField]) -> String {
    let mut xml = String::from(
        "<?xml version=\"1.0\"?><!DOCTYPE target SYSTEM \"gdb-target.dtd\"><target version=\"1.0\"><feature name=\"org.retroclawd.cpu\">",
    );
    for (i, r) in registers.iter().enumerate() {
        let kind = if r.name.eq_ignore_ascii_case("pc") {
            " type=\"code_ptr\""
        } else {
            ""
        };
        xml.push_str(&format!(
            "<reg name=\"{}\" bitsize=\"{}\" regnum=\"{i}\"{kind}/>",
            r.name.to_lowercase(),
            (r.width_bits.div_ceil(8) * 8).max(8)
        ));
    }
    xml.push_str("</feature></target>");
    xml
}

struct Link<'a> {
    stream: TcpStream,
    host: &'a HostBridge,
    instance: &'a str,
    stop: &'a AtomicBool,
    /// The machine's CPUs; empty when its profile lists none (it has one).
    cpus: Vec<CpuInfo>,
    /// The CPU (from 1) that `g`, `p` and `m` are about (`Hg`).
    selected: usize,
    /// The CPUs whose processes the client has attached to; the first always is.
    attached: Vec<usize>,
    multiprocess: bool,
}

impl Link<'_> {
    fn cpu_count(&self) -> usize {
        self.cpus.len().max(1)
    }

    /// The selected CPU when it is not the primary one, which is reached through the debugger itself.
    fn other_cpu(&self) -> Option<&CpuInfo> {
        self.selected.checked_sub(2)?;
        self.cpus.get(self.selected - 1)
    }

    fn thread_id(&self, cpu: usize) -> String {
        if self.multiprocess {
            format!("p{cpu:x}.1")
        } else {
            format!("{cpu:x}")
        }
    }

    fn registers(&self) -> Result<Vec<RegisterField>, String> {
        match self.other_cpu() {
            None => Ok(state(self.host, self.instance)?.registers),
            Some(cpu) => match on_cpu(self.host, self.instance, cpu, DebugCommand::GetRegisters)? {
                DebugResponse::Registers(r) => Ok(r.registers),
                other => Err(format!("expected registers, got {other:?}")),
            },
        }
    }

    fn set_register(&self, name: String, value: u64) -> Result<(), String> {
        match self.other_cpu() {
            None => call(
                self.host,
                self.instance,
                DebuggerHostCommand::SetRegister { name, value },
            )
            .map(drop),
            Some(cpu) => on_cpu(
                self.host,
                self.instance,
                cpu,
                DebugCommand::SetRegister { name, value },
            )
            .map(drop),
        }
    }

    fn read_memory(&self, address: u64, len: u32) -> Result<Vec<u8>, String> {
        match self.other_cpu() {
            None => match call(
                self.host,
                self.instance,
                DebuggerHostCommand::ReadMemory { address, len },
            )? {
                DebuggerHostResponse::Bytes(b) => Ok(b),
                other => Err(format!("unexpected host response: {other:?}")),
            },
            Some(cpu) => {
                let command = DebugCommand::ReadMemory {
                    address,
                    len,
                    space: Some(cpu.address_space.clone()),
                };
                match on_cpu(self.host, self.instance, cpu, command)? {
                    DebugResponse::Memory(b) => Ok(b),
                    other => Err(format!("expected memory, got {other:?}")),
                }
            }
        }
    }

    fn write_memory(&self, address: u64, bytes: Vec<u8>) -> Result<(), String> {
        match self.other_cpu() {
            None => call(
                self.host,
                self.instance,
                DebuggerHostCommand::Poke { address, bytes },
            )
            .map(drop),
            Some(cpu) => {
                let command = DebugCommand::WriteMemory {
                    address,
                    bytes,
                    space: Some(cpu.address_space.clone()),
                };
                on_cpu(self.host, self.instance, cpu, command).map(drop)
            }
        }
    }

    /// Why the machine stands still: the memory change that stopped it, else a trap, always on the primary CPU.
    fn stop_reply(&self, s: Option<&DebuggerStateSnapshot>) -> String {
        let watch = s
            .and_then(|s| s.last_memory_hit)
            .map(|hit| {
                let kind = match hit.kind {
                    WatchKind::Write => "watch",
                    WatchKind::Read => "rwatch",
                    WatchKind::Access => "awatch",
                };
                format!("{kind}:{:x};", hit.address)
            })
            .unwrap_or_default();
        format!("T05{watch}thread:{};", self.thread_id(1))
    }

    fn send(&mut self, payload: &str) -> std::io::Result<()> {
        let sum = payload.bytes().fold(0u8, |a, b| a.wrapping_add(b));
        self.stream
            .write_all(format!("${payload}#{sum:02x}").as_bytes())
    }

    /// The next packet's payload (acknowledged), a lone break byte as `"\u{3}"`, or `None` once the client is gone.
    fn recv(&mut self) -> Option<String> {
        let mut byte = [0u8; 1];
        let mut data = String::new();
        let mut inside = false;
        let mut tail = 0;
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return None;
            }
            match self.stream.read(&mut byte) {
                Ok(0) => return None,
                Ok(_) => {
                    let c = byte[0];
                    if !inside {
                        match c {
                            b'$' => {
                                inside = true;
                                data.clear();
                            }
                            3 => return Some("\u{3}".to_string()),
                            b'+' | b'-' => {}
                            // not a debugger: a web page can reach this port too, and its request must not get as far
                            // as a packet in its body
                            _ => return None,
                        }
                    } else if tail > 0 {
                        tail -= 1;
                        if tail == 0 {
                            let _ = self.stream.write_all(b"+");
                            return Some(data);
                        }
                    } else if c == b'#' {
                        tail = 2;
                    } else {
                        data.push(char::from(c));
                    }
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    if !inside {
                        return Some(String::new());
                    }
                }
                Err(_) => return None,
            }
        }
    }

    /// Whether the client sent a break byte (or anything) while the target runs.
    fn interrupted(&mut self) -> bool {
        let mut byte = [0u8; 1];
        matches!(self.stream.read(&mut byte), Ok(1) if byte[0] == 3)
    }
}

fn serve(
    stream: TcpStream,
    host: &HostBridge,
    instance: &str,
    stop: &AtomicBool,
) -> Result<(), String> {
    stream.set_nonblocking(false).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_millis(30)))
        .map_err(|e| e.to_string())?;
    stream.set_nodelay(true).ok();
    let mut link = Link {
        stream,
        host,
        instance,
        stop,
        cpus: match call(host, instance, DebuggerHostCommand::ListCpus) {
            Ok(DebuggerHostResponse::Cpus(cpus)) => cpus,
            _ => Vec::new(),
        },
        selected: 1,
        attached: vec![1],
        multiprocess: false,
    };
    // GDB expects the target halted when it connects
    let _ = call(host, instance, DebuggerHostCommand::Pause);
    while let Some(packet) = link.recv() {
        if packet.is_empty() {
            continue;
        }
        if packet == "\u{3}" {
            let _ = call(host, instance, DebuggerHostCommand::Pause);
            link.send("S02").map_err(|e| e.to_string())?;
            continue;
        }
        match handle(&mut link, &packet) {
            Reply::Packet(p) => link.send(&p).map_err(|e| e.to_string())?,
            Reply::Close => return Ok(()),
        }
    }
    let _ = call(host, instance, DebuggerHostCommand::Resume);
    Ok(())
}

enum Reply {
    Packet(String),
    Close,
}

/// Waits for the target to stop after a step (`from_pc` is the pc before it) or a continue (`from_pc` is `None`: the machine
/// must first be seen running, since the resume is only carried out on the emulation thread's next tick).
fn wait_for_stop(link: &mut Link<'_>, from_pc: Option<u64>, hit_before: bool) -> Reply {
    let started = Instant::now();
    let mut saw_running = from_pc.is_some();
    loop {
        if link.interrupted() {
            let _ = call(link.host, link.instance, DebuggerHostCommand::Pause);
            return Reply::Packet("S02".to_string());
        }
        if let Ok(s) = state(link.host, link.instance) {
            if s.mode == DebuggerRunMode::Running {
                saw_running = true;
            }
            let moved = from_pc.is_none_or(|pc| s.pc != pc);
            if s.mode == DebuggerRunMode::Paused && moved && saw_running {
                return Reply::Packet(link.stop_reply(Some(&s)));
            }
            // a watched byte that changes in the first instructions after a resume stops the machine before it is seen running
            if s.mode == DebuggerRunMode::Paused && s.last_memory_hit.is_some() && !hit_before {
                return Reply::Packet(link.stop_reply(Some(&s)));
            }
            // a step that did not move the pc (a branch to itself), or a resume that never started, is reported after a while
            if started.elapsed() > STEP_TIMEOUT && s.mode == DebuggerRunMode::Paused {
                return Reply::Packet(link.stop_reply(Some(&s)));
            }
        }
        if link.stop.load(Ordering::Relaxed) {
            return Reply::Close;
        }
        thread::sleep(Duration::from_millis(2));
    }
}

/// What `monitor log-writes` is told: the chips and the file, or `off`. Anyone on this computer can connect, so the file
/// is a new one in the folder the program runs in.
fn log_writes(arguments: &str) -> Option<Result<DebuggerHostCommand, String>> {
    let arguments = arguments.trim();
    if arguments.eq_ignore_ascii_case("off") {
        return Some(Ok(DebuggerHostCommand::LogWrites {
            chips: Vec::new(),
            path: None,
        }));
    }
    let (chips, path) = arguments.split_once(char::is_whitespace)?;
    let path = path.trim();
    if path.contains(['/', '\\', ':']) || matches!(path, "." | "..") {
        return Some(Err(format!("{path}: a file name without a folder, please")));
    }
    if std::path::Path::new(path).exists() {
        return Some(Err(format!("{path} is there already")));
    }
    Some(Ok(DebuggerHostCommand::LogWrites {
        chips: chips.split(',').map(str::to_string).collect(),
        path: Some(path.to_string()),
    }))
}

/// GDB's `monitor dump registers|list|[SPACE@]START:LEN` and `monitor log-writes CHIPS|all FILE|off`: the line arrives
/// in hex and the text goes back in hex.
fn monitor(host: &HostBridge, instance: &str, line: &str) -> Reply {
    let line = unhex(line).and_then(|b| String::from_utf8(b).ok());
    let text = match line.as_deref().map(str::trim) {
        Some(line) if line.starts_with("dump ") => {
            let what = line["dump ".len()..].trim().to_string();
            match host.call(DebuggerHostRequest::Command {
                instance_id: instance.to_string(),
                command: DebuggerHostCommand::Dump { what },
            }) {
                Ok(DebuggerHostResponse::Text(text)) => text,
                _ => return Reply::Packet("E01".to_string()),
            }
        }
        Some(line) if let Some(command) = line.strip_prefix("log-writes ").and_then(log_writes) => {
            match command.map(|command| call(host, instance, command)) {
                Ok(Ok(DebuggerHostResponse::Ack)) => "ok\n".to_string(),
                Ok(Ok(DebuggerHostResponse::Failed(e))) | Err(e) => format!("{e}\n"),
                _ => return Reply::Packet("E01".to_string()),
            }
        }
        _ => "monitor commands: dump registers | list | [SPACE@]START:LEN\n\
              log-writes CHIP,CHIP...|all FILE, log-writes off\n"
            .to_string(),
    };
    Reply::Packet(hex(text.as_bytes()))
}

fn handle(link: &mut Link<'_>, packet: &str) -> Reply {
    let (host, instance) = (link.host, link.instance);
    let ok = || Reply::Packet("OK".to_string());
    let err = || Reply::Packet("E01".to_string());
    let empty = || Reply::Packet(String::new());
    let (head, rest) = packet.split_at(1);
    match head {
        "?" => Reply::Packet(link.stop_reply(state(host, instance).ok().as_ref())),
        "g" => match link.registers() {
            Ok(registers) => Reply::Packet(hex(&registers
                .iter()
                .flat_map(|r| reg_bytes(r.value, r.width_bits))
                .collect::<Vec<u8>>())),
            Err(_) => err(),
        },
        "G" => {
            let (Ok(registers), Some(bytes)) = (link.registers(), unhex(rest)) else {
                return err();
            };
            let mut at = 0;
            for r in &registers {
                let n = usize::from(r.width_bits).div_ceil(8).min(8);
                let Some(chunk) = bytes.get(at..at + n) else {
                    return err();
                };
                at += n;
                let mut le = [0u8; 8];
                le[..n].copy_from_slice(chunk);
                let _ = link.set_register(r.name.clone(), u64::from_le_bytes(le));
            }
            ok()
        }
        "p" => {
            let Ok(n) = usize::from_str_radix(rest, 16) else {
                return err();
            };
            match link.registers() {
                Ok(registers) => registers.get(n).map_or_else(err, |r| {
                    Reply::Packet(hex(&reg_bytes(r.value, r.width_bits)))
                }),
                Err(_) => err(),
            }
        }
        "P" => {
            let Some((n, v)) = rest.split_once('=') else {
                return err();
            };
            let (Ok(n), Some(bytes), Ok(registers)) =
                (usize::from_str_radix(n, 16), unhex(v), link.registers())
            else {
                return err();
            };
            let Some(r) = registers.get(n) else {
                return err();
            };
            let mut le = [0u8; 8];
            let k = bytes.len().min(8);
            le[..k].copy_from_slice(&bytes[..k]);
            match link.set_register(r.name.clone(), u64::from_le_bytes(le)) {
                Ok(_) => ok(),
                Err(_) => err(),
            }
        }
        "m" => {
            let Some((a, l)) = rest.split_once(',') else {
                return err();
            };
            let (Ok(address), Ok(len)) = (u64::from_str_radix(a, 16), u32::from_str_radix(l, 16))
            else {
                return err();
            };
            match link.read_memory(address, len.min(0x1000)) {
                Ok(b) => Reply::Packet(hex(&b)),
                Err(_) => err(),
            }
        }
        "M" => {
            let Some((spec, data)) = rest.split_once(':') else {
                return err();
            };
            let Some((a, _)) = spec.split_once(',') else {
                return err();
            };
            let (Ok(address), Some(bytes)) = (u64::from_str_radix(a, 16), unhex(data)) else {
                return err();
            };
            match link.write_memory(address, bytes) {
                Ok(_) => ok(),
                Err(_) => err(),
            }
        }
        "s" | "c" => {
            let before = state(host, instance).ok();
            let hit_before = before.as_ref().is_some_and(|s| s.last_memory_hit.is_some());
            let from = before.filter(|_| head == "s").map(|s| s.pc);
            let command = if head == "s" {
                DebuggerHostCommand::StepInstruction
            } else {
                DebuggerHostCommand::Resume
            };
            if call(host, instance, command).is_err() {
                return err();
            }
            wait_for_stop(link, from, hit_before)
        }
        "Z" | "z" => {
            let mut parts = rest.split(',');
            let (Some(kind), Some(Ok(address))) = (
                parts.next(),
                parts.next().map(|a| u64::from_str_radix(a, 16)),
            ) else {
                return err();
            };
            let len = parts.next().and_then(|l| {
                // conditions may follow the kind after a `;`
                u32::from_str_radix(l.split(';').next().unwrap_or(l), 16).ok()
            });
            let watch = match kind {
                "2" => Some(WatchKind::Write),
                "3" => Some(WatchKind::Read),
                "4" => Some(WatchKind::Access),
                _ => None,
            };
            let command = if let Some(kind) = watch {
                let Some(len) = len else {
                    return err();
                };
                DebuggerHostCommand::SetMemoryWatch {
                    address,
                    len,
                    kind,
                    on: head == "Z",
                }
            } else if kind != "0" && kind != "1" {
                return empty();
            } else if head == "Z" {
                DebuggerHostCommand::SetBreakpoint {
                    address,
                    condition: None,
                }
            } else {
                DebuggerHostCommand::ClearBreakpoint { address }
            };
            match call(host, instance, command) {
                Ok(DebuggerHostResponse::Failed(_)) | Err(_) => err(),
                Ok(_) => ok(),
            }
        }
        "D" => {
            // `D;PID` leaves one process; the machine runs on once none is left
            if let Some(pid) = rest.strip_prefix(';').and_then(thread_cpu) {
                link.attached.retain(|cpu| *cpu != pid);
                if !link.attached.is_empty() {
                    link.selected = link.attached[0];
                    return ok();
                }
            }
            let _ = call(host, instance, DebuggerHostCommand::Resume);
            let _ = link.send("OK");
            Reply::Close
        }
        "k" => Reply::Close,
        "H" => match rest.get(1..).and_then(thread_cpu) {
            Some(cpu) if cpu <= link.cpu_count() => {
                if rest.starts_with('g') {
                    link.selected = cpu;
                }
                ok()
            }
            _ => err(),
        },
        "T" => match thread_cpu(rest) {
            Some(cpu) if cpu <= link.cpu_count() => ok(),
            _ => err(),
        },
        "v" => {
            if rest == "Cont?" {
                Reply::Packet("vCont;c;s".to_string())
            } else if let Some(action) = rest.strip_prefix("Cont;") {
                match action.chars().next() {
                    Some(a @ ('c' | 's')) => handle(link, &a.to_string()),
                    _ => empty(),
                }
            } else if let Some(pid) = rest.strip_prefix("Attach;") {
                match thread_cpu(pid) {
                    Some(cpu) if cpu <= link.cpu_count() => {
                        if !link.attached.contains(&cpu) {
                            link.attached.push(cpu);
                        }
                        link.selected = cpu;
                        Reply::Packet(format!("T05thread:{};", link.thread_id(cpu)))
                    }
                    _ => err(),
                }
            } else if rest.starts_with("Kill") {
                Reply::Close
            } else {
                empty()
            }
        }
        "q" => {
            if rest.starts_with("Supported") {
                link.multiprocess = rest.contains("multiprocess+");
                Reply::Packet(format!(
                    "PacketSize=2000;qXfer:features:read+{}",
                    if link.multiprocess {
                        ";multiprocess+"
                    } else {
                        ""
                    }
                ))
            } else if let Some(line) = rest.strip_prefix("Rcmd,") {
                monitor(host, instance, line)
            } else if rest.starts_with("Attached") {
                Reply::Packet("1".to_string())
            } else if rest == "C" {
                Reply::Packet(format!("QC{}", link.thread_id(link.selected)))
            } else if rest == "fThreadInfo" {
                let cpus: Vec<usize> = if link.multiprocess {
                    link.attached.clone()
                } else {
                    (1..=link.cpu_count()).collect()
                };
                let ids: Vec<String> = cpus.iter().map(|cpu| link.thread_id(*cpu)).collect();
                Reply::Packet(format!("m{}", ids.join(",")))
            } else if let Some(id) = rest.strip_prefix("ThreadExtraInfo,") {
                match thread_cpu(id).and_then(|cpu| link.cpus.get(cpu - 1)) {
                    Some(cpu) => {
                        Reply::Packet(hex(format!("{} ({})", cpu.name, cpu.id).as_bytes()))
                    }
                    None => empty(),
                }
            } else if rest == "sThreadInfo" {
                Reply::Packet("l".to_string())
            } else if let Some(spec) = rest.strip_prefix("Xfer:features:read:target.xml:") {
                let Some((off, len)) = spec.split_once(',') else {
                    return err();
                };
                let (Ok(off), Ok(len), Ok(registers)) = (
                    usize::from_str_radix(off, 16),
                    usize::from_str_radix(len, 16),
                    link.registers(),
                ) else {
                    return err();
                };
                let xml = target_xml(&registers);
                let bytes = xml.as_bytes();
                let end = (off + len).min(bytes.len());
                let chunk =
                    String::from_utf8_lossy(bytes.get(off..end).unwrap_or(&[])).into_owned();
                Reply::Packet(format!(
                    "{}{chunk}",
                    if end >= bytes.len() { 'l' } else { 'm' }
                ))
            } else {
                empty()
            }
        }
        _ => empty(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_write_log_is_started_with_chips_and_a_file_and_stopped_with_off() {
        let parsed = |text| match log_writes(text) {
            Some(Ok(DebuggerHostCommand::LogWrites { chips, path })) => {
                Some((chips.join("+"), path))
            }
            _ => None,
        };
        let file = Some("my log.txt".to_string());
        assert_eq!(
            parsed("vdp,psg  my log.txt"),
            Some(("vdp+psg".to_string(), file))
        );
        assert_eq!(parsed("OFF"), Some((String::new(), None)));
        assert_eq!(parsed("vdp"), None, "no file");
        // only a new file in the program's own folder; tests run in the crate's
        for path in ["/tmp/a", "..\\a", "C:a", "\\\\host\\a", "..", "Cargo.toml"] {
            let refused = log_writes(&format!("vdp {path}"));
            assert!(matches!(refused, Some(Err(_))), "{path}");
        }
    }

    #[test]
    fn registers_are_sent_little_endian_at_their_width() {
        assert_eq!(hex(&reg_bytes(0x1234, 16)), "3412");
        assert_eq!(hex(&reg_bytes(0xAB, 8)), "ab");
        assert_eq!(hex(&reg_bytes(0x1, 1)), "01");
        assert_eq!(hex(&reg_bytes(0x00AB_CDEF, 24)), "efcdab");
    }

    #[test]
    fn thread_ids_name_cpus() {
        for (id, cpu) in [
            ("1", 1),
            ("2", 2),
            ("p2.1", 2),
            ("p2.-1", 2),
            ("p0.0", 1),
            ("0", 1),
            ("-1", 1),
            ("p-1.-1", 1),
        ] {
            assert_eq!(thread_cpu(id), Some(cpu), "{id}");
        }
        assert_eq!(thread_cpu("x"), None);
    }

    #[test]
    fn hex_round_trips() {
        assert_eq!(unhex("00ff10"), Some(vec![0, 255, 16]));
        assert_eq!(unhex("0"), None);
        assert_eq!(unhex("zz"), None);
        assert_eq!(hex(&[0, 255, 16]), "00ff10");
    }
}
