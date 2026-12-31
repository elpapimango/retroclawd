//! `debug-ui`: the browser debugger. A small `tiny_http` server (127.0.0.1
//! only) serves one self-contained page (`assets/debugger.html`, no external
//! requests) and a JSON API it polls and posts commands to.

use machine::Addr;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use adapter_api::{DebugValue, NamedValue};
use tiny_http::{Header, Method, Response, Server};

use super::api::{
    DebuggerHistoryEntry, DebuggerHostCommand, DebuggerHostRequest, DebuggerHostResponse,
    DebuggerInfo, DebuggerOptionInfo, DebuggerRunMode, DebuggerStateSnapshot, DebuggerWatch,
};
use super::{HostBridge, Running};

pub(super) const SELECTOR: &str = "debug-ui";
const DEBUGGER_HTML: &str = include_str!("../../../../assets/debugger.html");

fn host_call(
    host: &HostBridge,
    request: DebuggerHostRequest,
) -> Result<DebuggerHostResponse, String> {
    host.call(request)
}

fn host_state(host: &HostBridge, instance_id: &str) -> Result<DebuggerStateSnapshot, String> {
    let response = host_call(
        host,
        DebuggerHostRequest::GetState {
            instance_id: instance_id.to_string(),
        },
    )?;
    match response {
        DebuggerHostResponse::State(state) => Ok(*state),
        _ => Err("host returned non-state response".to_string()),
    }
}

fn host_command(
    host: &HostBridge,
    instance_id: &str,
    command: DebuggerHostCommand,
) -> Result<DebuggerHostResponse, String> {
    host_call(
        host,
        DebuggerHostRequest::Command {
            instance_id: instance_id.to_string(),
            command,
        },
    )
}

fn option<'a>(options: &'a [NamedValue], key: &str) -> Option<&'a DebugValue> {
    options
        .iter()
        .rev()
        .find(|opt| opt.key.eq_ignore_ascii_case(key))
        .map(|opt| &opt.value)
}

fn option_u16(options: &[NamedValue], key: &str) -> Result<Option<u16>, String> {
    let Some(value) = option(options, key) else {
        return Ok(None);
    };
    let parsed = match value {
        DebugValue::U64(v) => u16::try_from(*v).map_err(|_| format!("{key} out of range"))?,
        DebugValue::I64(v) => {
            if *v < 0 {
                return Err(format!("{key} out of range"));
            }
            u16::try_from(*v as u64).map_err(|_| format!("{key} out of range"))?
        }
        DebugValue::Text(text) => parse_u16(text).map_err(|_| format!("invalid {key} value"))?,
        DebugValue::Bool(_) | DebugValue::Bytes(_) => {
            return Err(format!("invalid {key} value"));
        }
    };
    Ok(Some(parsed))
}

fn parse_addr(token: &str) -> Result<Addr, String> {
    let token = token.trim();
    if let Some(hex) = token
        .strip_prefix("0x")
        .or_else(|| token.strip_prefix("0X"))
    {
        Addr::from_str_radix(hex, 16).map_err(|e| e.to_string())
    } else {
        token.parse::<Addr>().map_err(|e| e.to_string())
    }
}

fn parse_u16(token: &str) -> Result<u16, String> {
    let token = token.trim();
    if let Some(hex) = token
        .strip_prefix("0x")
        .or_else(|| token.strip_prefix("0X"))
    {
        u16::from_str_radix(hex, 16).map_err(|e| e.to_string())
    } else {
        token.parse::<u16>().map_err(|e| e.to_string())
    }
}

#[derive(serde::Serialize)]
struct BreakpointDetailResponse {
    addr: Addr,
    condition: Option<String>,
}

#[derive(serde::Serialize)]
struct DisasmLineResponse {
    addr: Addr,
    bytes: Vec<u8>,
    text: String,
}

#[derive(serde::Serialize)]
struct StateResponse {
    mode: DebuggerRunMode,
    registers: BTreeMap<String, u64>,
    halted: bool,
    pc: Addr,
    addr_bits: u8,
    memory_addr: Addr,
    memory: Vec<u8>,
    breakpoints: Vec<Addr>,
    breakpoint_details: Vec<BreakpointDetailResponse>,
    last_break: Option<Addr>,
    watches: Vec<DebuggerWatch>,
    history: Vec<DebuggerHistoryEntry>,
    reverse_depth: usize,
    last_event: Option<String>,
    disassembly: Vec<DisasmLineResponse>,
    following_pc: bool,
    bitmap_palette: Vec<adapter_api::BitmapPaletteColor>,
    bitmap_defaults: Option<adapter_api::BitmapExplorerDefaults>,
    port_breakpoints: Vec<adapter_api::PortWatchSpec>,
    last_port_hit: Option<adapter_api::PortHitInfo>,
    last_memory_hit: Option<crate::debugger::MemoryHit>,
    source_line: Option<String>,
}

impl From<DebuggerStateSnapshot> for StateResponse {
    fn from(state: DebuggerStateSnapshot) -> Self {
        let mut registers = BTreeMap::new();
        for reg in state.registers {
            registers.insert(reg.name, reg.value);
        }
        let breakpoints = state.breakpoints.iter().map(|bp| bp.address).collect();
        let breakpoint_details = state
            .breakpoints
            .into_iter()
            .map(|bp| BreakpointDetailResponse {
                addr: bp.address,
                condition: bp.condition,
            })
            .collect();
        let disassembly = state
            .disassembly
            .into_iter()
            .map(|line| DisasmLineResponse {
                addr: line.address,
                bytes: line.bytes,
                text: line.text,
            })
            .collect();

        Self {
            mode: state.mode,
            registers,
            halted: state.halted,
            pc: state.pc,
            addr_bits: state.addr_bits,
            memory_addr: state.memory_addr,
            memory: state.memory,
            breakpoints,
            breakpoint_details,
            last_break: state.last_break,
            watches: state.watches,
            history: state.history,
            reverse_depth: state.reverse_depth,
            last_event: state.last_event,
            disassembly,
            following_pc: state.following_pc,
            bitmap_palette: state.bitmap_palette,
            bitmap_defaults: state.bitmap_defaults,
            port_breakpoints: state.port_breakpoints,
            last_port_hit: state.last_port_hit,
            last_memory_hit: state.last_memory_hit,
            source_line: state.source_line,
        }
    }
}

#[derive(serde::Deserialize)]
struct PortBreakpointBody {
    port: u16,
    #[serde(default = "full_port_mask")]
    mask: u16,
    #[serde(default)]
    on_read: bool,
    #[serde(default)]
    on_write: bool,
}

fn full_port_mask() -> u16 {
    0xFFFF
}

#[derive(serde::Deserialize)]
struct AddrBody {
    addr: Addr,
}

#[derive(serde::Deserialize)]
struct SourceBreakpointBody {
    file: String,
    line: u32,
}

#[derive(serde::Deserialize)]
struct RunToBody {
    addr: Addr,
}

#[derive(serde::Deserialize)]
struct BreakpointBody {
    addr: Addr,
    #[serde(default)]
    condition: Option<String>,
}

#[derive(serde::Deserialize)]
struct PokeBody {
    addr: Addr,
    bytes: Vec<u8>,
}

#[derive(serde::Deserialize)]
struct KeyBody {
    key: String,
    pressed: bool,
}

#[derive(serde::Deserialize)]
struct PortWriteBody {
    port: u16,
    value: u8,
}

#[derive(serde::Deserialize)]
struct MemoryWindowBody {
    addr: Addr,
    len: u32,
}

#[derive(serde::Deserialize)]
struct CountBody {
    count: u16,
}

#[derive(serde::Deserialize)]
struct AddWatchBody {
    expr: String,
}

#[derive(serde::Deserialize)]
struct RemoveWatchBody {
    index: usize,
}

#[derive(serde::Deserialize)]
struct AssembleBody {
    addr: Addr,
    text: String,
}

#[derive(serde::Serialize)]
struct AssembleResponse {
    bytes: Vec<u8>,
}

#[derive(serde::Serialize)]
struct PokApplyResponse {
    applied: usize,
    trainer: String,
}

struct DebugServerHandle {
    port: u16,
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Drop for DebugServerHandle {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn spawn_server(
    host: HostBridge,
    instance_id: String,
    port: u16,
) -> Result<DebugServerHandle, String> {
    let server = Server::http(("127.0.0.1", port))
        .map_err(|e| format!("failed to bind debug-ui HTTP server: {e}"))?;
    let bound_port = server
        .server_addr()
        .to_ip()
        .map(|addr| addr.port())
        .unwrap_or(port);
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = stop.clone();

    let join = thread::Builder::new()
        .name("debug-ui-adapter".into())
        .spawn(move || {
            while !stop_thread.load(Ordering::Relaxed) {
                match server.recv_timeout(Duration::from_millis(200)) {
                    Ok(Some(request)) => handle_request(request, &host, &instance_id),
                    Ok(None) => {}
                    Err(_) => {}
                }
            }
        })
        .map_err(|e| format!("failed to spawn debug-ui thread: {e}"))?;

    Ok(DebugServerHandle {
        port: bound_port,
        stop,
        join: Some(join),
    })
}

fn url_path(url: &str) -> &str {
    url.split('?').next().unwrap_or(url)
}

fn query_param<'a>(url: &'a str, key: &str) -> Option<&'a str> {
    let query = url.split('?').nth(1)?;
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key).then_some(v)
    })
}

fn query_param_addr(url: &str, key: &str) -> Option<Addr> {
    let raw = query_param(url, key)?;
    parse_addr(raw).ok()
}

fn query_param_u32(url: &str, key: &str) -> Option<u32> {
    let raw = query_param(url, key)?;
    parse_addr(raw).ok().and_then(|v| u32::try_from(v).ok())
}

fn query_param_usize(url: &str, key: &str) -> Option<usize> {
    query_param(url, key)?.parse().ok()
}

fn read_body_bytes(request: &mut tiny_http::Request) -> Vec<u8> {
    let mut body = Vec::new();
    let _ = std::io::Read::read_to_end(request.as_reader(), &mut body);
    body
}

fn read_body_json<T: serde::de::DeserializeOwned>(
    request: &mut tiny_http::Request,
) -> Result<T, String> {
    let mut body = String::new();
    std::io::Read::read_to_string(request.as_reader(), &mut body)
        .map_err(|e| format!("failed to read request body: {e}"))?;
    serde_json::from_str(&body).map_err(|e| format!("invalid JSON body: {e}"))
}

fn respond_ok(request: tiny_http::Request) {
    let _ = request.respond(Response::from_string("ok"));
}

fn respond_not_found(request: tiny_http::Request) {
    let _ = request.respond(Response::from_string("not found").with_status_code(404));
}

fn respond_error(request: tiny_http::Request, message: String) {
    let _ = request.respond(Response::from_string(message).with_status_code(400));
}

fn respond_json<T: serde::Serialize>(request: tiny_http::Request, value: &T) {
    let body = serde_json::to_string(value).unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}"));
    let header = Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap();
    let _ = request.respond(Response::from_string(body).with_header(header));
}

fn respond_bytes(request: tiny_http::Request, bytes: Vec<u8>) {
    let header =
        Header::from_bytes(&b"Content-Type"[..], &b"application/octet-stream"[..]).unwrap();
    let _ = request.respond(Response::from_data(bytes).with_header(header));
}

fn expect_ack(result: Result<DebuggerHostResponse, String>) -> Result<(), String> {
    match result? {
        DebuggerHostResponse::Ack => Ok(()),
        other => Err(format!("host returned non-ack response: {other:?}")),
    }
}

/// The server listens on the loopback address only, but a web page open in the same browser can still send it requests.
/// So the `Host` must name this machine (a page under its own name pointed at 127.0.0.1 is refused), and a request that
/// carries an `Origin` (every cross-site `POST` does) must come from the debugger's own page. Scripts send no `Origin`.
fn from_our_own_page(host: Option<&str>, origin: Option<&str>) -> bool {
    let Some(host) = host else {
        return false;
    };
    let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
    if !(name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost")) {
        return false;
    }
    origin.is_none_or(|origin| origin.strip_prefix("http://") == Some(host))
}

fn header<'a>(request: &'a tiny_http::Request, name: &'static str) -> Option<&'a str> {
    request
        .headers()
        .iter()
        .find(|h| h.field.equiv(name))
        .map(|h| h.value.as_str())
}

fn handle_request(mut request: tiny_http::Request, host: &HostBridge, instance_id: &str) {
    if !from_our_own_page(header(&request, "Host"), header(&request, "Origin")) {
        let _ = request.respond(Response::from_string("forbidden").with_status_code(403));
        return;
    }
    let method = request.method().clone();
    let path = url_path(request.url()).to_string();

    match (&method, path.as_str()) {
        (Method::Get, "/") => {
            let header =
                Header::from_bytes(&b"Content-Type"[..], &b"text/html; charset=utf-8"[..]).unwrap();
            let _ = request.respond(Response::from_string(DEBUGGER_HTML).with_header(header));
        }

        (Method::Get, "/api/state") => match host_state(host, instance_id) {
            Ok(state) => {
                let response: StateResponse = state.into();
                respond_json(request, &response);
            }
            Err(e) => respond_error(request, e),
        },

        (Method::Post, "/api/pause") => {
            let result = host_command(host, instance_id, DebuggerHostCommand::Pause);
            match expect_ack(result) {
                Ok(()) => respond_ok(request),
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Post, "/api/resume") => {
            let result = host_command(host, instance_id, DebuggerHostCommand::Resume);
            match expect_ack(result) {
                Ok(()) => respond_ok(request),
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Post, "/api/step") => {
            let result = host_command(host, instance_id, DebuggerHostCommand::StepInstruction);
            match expect_ack(result) {
                Ok(()) => respond_ok(request),
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Post, "/api/step-over") => {
            let result = host_command(host, instance_id, DebuggerHostCommand::StepOverInstruction);
            match expect_ack(result) {
                Ok(()) => respond_ok(request),
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Post, "/api/step-line") => {
            let result = host_command(
                host,
                instance_id,
                DebuggerHostCommand::StepLine { over: false },
            );
            match expect_ack(result) {
                Ok(()) => respond_ok(request),
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Post, "/api/next-line") => {
            let result = host_command(
                host,
                instance_id,
                DebuggerHostCommand::StepLine { over: true },
            );
            match expect_ack(result) {
                Ok(()) => respond_ok(request),
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Post, "/api/breakpoint/source") => {
            match read_body_json::<SourceBreakpointBody>(&mut request) {
                Ok(body) => match crate::debug_source::address_of(&body.file, body.line) {
                    Ok(addr) => {
                        let result = host_command(
                            host,
                            instance_id,
                            DebuggerHostCommand::SetBreakpoint {
                                address: addr.into(),
                                condition: None,
                            },
                        );
                        match expect_ack(result) {
                            Ok(()) => respond_ok(request),
                            Err(e) => respond_error(request, e),
                        }
                    }
                    Err(e) => respond_error(request, e),
                },
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Post, "/api/step-out") => {
            let result = host_command(host, instance_id, DebuggerHostCommand::StepOut);
            match expect_ack(result) {
                Ok(()) => respond_ok(request),
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Post, "/api/frame-step") => {
            let result = host_command(host, instance_id, DebuggerHostCommand::FrameStep);
            match expect_ack(result) {
                Ok(()) => respond_ok(request),
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Post, "/api/run-to") => match read_body_json::<RunToBody>(&mut request) {
            Ok(body) => {
                let result = host_command(
                    host,
                    instance_id,
                    DebuggerHostCommand::RunToAddress { address: body.addr },
                );
                match expect_ack(result) {
                    Ok(()) => respond_ok(request),
                    Err(e) => respond_error(request, e),
                }
            }
            Err(e) => respond_error(request, e),
        },
        (Method::Post, "/api/reverse-continue") => {
            let result = host_command(host, instance_id, DebuggerHostCommand::ReverseContinue);
            match expect_ack(result) {
                Ok(()) => respond_ok(request),
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Post, "/api/backstep") => {
            let result = host_command(host, instance_id, DebuggerHostCommand::BackstepInstruction);
            match expect_ack(result) {
                Ok(()) => respond_ok(request),
                Err(e) => respond_error(request, e),
            }
        }

        (Method::Post, "/api/breakpoint/set") => {
            match read_body_json::<BreakpointBody>(&mut request) {
                Ok(body) => {
                    let result = host_command(
                        host,
                        instance_id,
                        DebuggerHostCommand::SetBreakpoint {
                            address: body.addr,
                            condition: body.condition,
                        },
                    );
                    match expect_ack(result) {
                        Ok(()) => respond_ok(request),
                        Err(e) => respond_error(request, e),
                    }
                }
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Post, "/api/breakpoint/condition") => {
            match read_body_json::<BreakpointBody>(&mut request) {
                Ok(body) => {
                    let result = host_command(
                        host,
                        instance_id,
                        DebuggerHostCommand::SetBreakpointCondition {
                            address: body.addr,
                            condition: body.condition,
                        },
                    );
                    match expect_ack(result) {
                        Ok(()) => respond_ok(request),
                        Err(e) => respond_error(request, e),
                    }
                }
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Post, "/api/breakpoint/clear") => match read_body_json::<AddrBody>(&mut request) {
            Ok(body) => {
                let result = host_command(
                    host,
                    instance_id,
                    DebuggerHostCommand::ClearBreakpoint { address: body.addr },
                );
                match expect_ack(result) {
                    Ok(()) => respond_ok(request),
                    Err(e) => respond_error(request, e),
                }
            }
            Err(e) => respond_error(request, e),
        },
        (Method::Post, "/api/port-breakpoint/set") => {
            match read_body_json::<PortBreakpointBody>(&mut request) {
                Ok(body) => {
                    let result = host_command(
                        host,
                        instance_id,
                        DebuggerHostCommand::SetPortBreakpoint {
                            port: body.port,
                            mask: body.mask,
                            on_read: body.on_read,
                            on_write: body.on_write,
                        },
                    );
                    match expect_ack(result) {
                        Ok(()) => respond_ok(request),
                        Err(e) => respond_error(request, e),
                    }
                }
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Post, "/api/port-breakpoint/clear-all") => {
            let result = host_command(host, instance_id, DebuggerHostCommand::ClearPortBreakpoints);
            match expect_ack(result) {
                Ok(()) => respond_ok(request),
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Post, "/api/breakpoint/clear-all") => {
            let result = host_command(host, instance_id, DebuggerHostCommand::ClearAllBreakpoints);
            match expect_ack(result) {
                Ok(()) => respond_ok(request),
                Err(e) => respond_error(request, e),
            }
        }

        (Method::Post, "/api/watch/add") => match read_body_json::<AddWatchBody>(&mut request) {
            Ok(body) => {
                let result = host_command(
                    host,
                    instance_id,
                    DebuggerHostCommand::AddWatch { expr: body.expr },
                );
                match expect_ack(result) {
                    Ok(()) => respond_ok(request),
                    Err(e) => respond_error(request, e),
                }
            }
            Err(e) => respond_error(request, e),
        },
        (Method::Post, "/api/watch/remove") => {
            match read_body_json::<RemoveWatchBody>(&mut request) {
                Ok(body) => {
                    let result = host_command(
                        host,
                        instance_id,
                        DebuggerHostCommand::RemoveWatch { index: body.index },
                    );
                    match expect_ack(result) {
                        Ok(()) => respond_ok(request),
                        Err(e) => respond_error(request, e),
                    }
                }
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Post, "/api/watch/clear") => {
            let result = host_command(host, instance_id, DebuggerHostCommand::ClearWatches);
            match expect_ack(result) {
                Ok(()) => respond_ok(request),
                Err(e) => respond_error(request, e),
            }
        }

        (Method::Post, "/api/reset") => {
            match expect_ack(host_command(
                host,
                instance_id,
                DebuggerHostCommand::ResetMachine,
            )) {
                Ok(()) => respond_ok(request),
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Post, "/api/key") => match read_body_json::<KeyBody>(&mut request) {
            Ok(body) => {
                let command = DebuggerHostCommand::KeyEvent {
                    key: body.key,
                    pressed: body.pressed,
                };
                match expect_ack(host_command(host, instance_id, command)) {
                    Ok(()) => respond_ok(request),
                    Err(e) => respond_error(request, e),
                }
            }
            Err(e) => respond_error(request, e),
        },
        (Method::Post, "/api/set-pc") => match read_body_json::<AddrBody>(&mut request) {
            Ok(body) => {
                let command = DebuggerHostCommand::SetPc { address: body.addr };
                match expect_ack(host_command(host, instance_id, command)) {
                    Ok(()) => respond_ok(request),
                    Err(e) => respond_error(request, e),
                }
            }
            Err(e) => respond_error(request, e),
        },
        (Method::Post, "/api/port/write") => match read_body_json::<PortWriteBody>(&mut request) {
            Ok(body) => {
                let command = DebuggerHostCommand::WritePort {
                    port: body.port,
                    value: body.value,
                };
                match expect_ack(host_command(host, instance_id, command)) {
                    Ok(()) => respond_ok(request),
                    Err(e) => respond_error(request, e),
                }
            }
            Err(e) => respond_error(request, e),
        },
        (Method::Get, "/api/timing") => {
            match host_command(host, instance_id, DebuggerHostCommand::GetTimingCounters) {
                Ok(DebuggerHostResponse::Bytes(text)) => respond_bytes(request, text),
                Ok(other) => respond_error(request, format!("unexpected host response: {other:?}")),
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Post, "/api/timing/reset") => {
            match expect_ack(host_command(
                host,
                instance_id,
                DebuggerHostCommand::ResetTimingPartial,
            )) {
                Ok(()) => respond_ok(request),
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Get, "/api/overlay") => {
            match host_command(host, instance_id, DebuggerHostCommand::GetOverlaySnapshot) {
                Ok(DebuggerHostResponse::Bytes(text)) => respond_bytes(request, text),
                Ok(other) => respond_error(request, format!("unexpected host response: {other:?}")),
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Post, "/api/poke") => match read_body_json::<PokeBody>(&mut request) {
            Ok(body) => {
                let result = host_command(
                    host,
                    instance_id,
                    DebuggerHostCommand::Poke {
                        address: body.addr,
                        bytes: body.bytes,
                    },
                );
                match expect_ack(result) {
                    Ok(()) => respond_ok(request),
                    Err(e) => respond_error(request, e),
                }
            }
            Err(e) => respond_error(request, e),
        },

        (Method::Post, "/api/pok/parse") => {
            let bytes = read_body_bytes(&mut request);
            match pok::parse(&bytes) {
                Ok(file) => respond_json(request, &file),
                Err(error) => respond_error(request, error.to_string()),
            }
        }
        (Method::Post, "/api/pok/apply") => {
            let Some(trainer_index) = query_param_usize(request.url(), "trainer") else {
                respond_error(
                    request,
                    "missing or invalid trainer query parameter".to_string(),
                );
                return;
            };
            let bytes = read_body_bytes(&mut request);
            let file = match pok::parse(&bytes) {
                Ok(file) => file,
                Err(error) => {
                    respond_error(request, error.to_string());
                    return;
                }
            };
            let Some(trainer) = file.trainers.get(trainer_index) else {
                respond_error(
                    request,
                    format!("trainer index {trainer_index} out of range"),
                );
                return;
            };
            for entry in &trainer.entries {
                let command = if entry.ignores_bank() {
                    DebuggerHostCommand::Poke {
                        address: u64::from(entry.address),
                        bytes: vec![entry.value],
                    }
                } else {
                    DebuggerHostCommand::PokeBank {
                        bank: entry.bank,
                        address: u64::from(entry.address),
                        bytes: vec![entry.value],
                    }
                };
                if let Err(error) = expect_ack(host_command(host, instance_id, command)) {
                    respond_error(request, error);
                    return;
                }
            }
            respond_json(
                request,
                &PokApplyResponse {
                    applied: trainer.entries.len(),
                    trainer: trainer.name.clone(),
                },
            );
        }

        (Method::Post, "/api/memory-window") => {
            match read_body_json::<MemoryWindowBody>(&mut request) {
                Ok(body) => {
                    let result = host_command(
                        host,
                        instance_id,
                        DebuggerHostCommand::SetMemoryWindow {
                            address: body.addr,
                            len: body.len,
                        },
                    );
                    match expect_ack(result) {
                        Ok(()) => respond_ok(request),
                        Err(e) => respond_error(request, e),
                    }
                }
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Post, "/api/disassembly-window") => {
            match read_body_json::<AddrBody>(&mut request) {
                Ok(body) => {
                    let result = host_command(
                        host,
                        instance_id,
                        DebuggerHostCommand::SetDisassemblyWindow { address: body.addr },
                    );
                    match expect_ack(result) {
                        Ok(()) => respond_ok(request),
                        Err(e) => respond_error(request, e),
                    }
                }
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Post, "/api/disassembly-follow-pc") => {
            let result = host_command(host, instance_id, DebuggerHostCommand::FollowPc);
            match expect_ack(result) {
                Ok(()) => respond_ok(request),
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Post, "/api/disassembly-line-count") => {
            match read_body_json::<CountBody>(&mut request) {
                Ok(body) => {
                    let result = host_command(
                        host,
                        instance_id,
                        DebuggerHostCommand::SetDisassemblyLineCount { count: body.count },
                    );
                    match expect_ack(result) {
                        Ok(()) => respond_ok(request),
                        Err(e) => respond_error(request, e),
                    }
                }
                Err(e) => respond_error(request, e),
            }
        }

        (Method::Get, "/api/memory-bytes") => {
            let addr = query_param_addr(request.url(), "addr");
            let len = query_param_u32(request.url(), "len");
            match (addr, len) {
                (Some(addr), Some(len)) => {
                    let response = host_command(
                        host,
                        instance_id,
                        DebuggerHostCommand::ReadMemory { address: addr, len },
                    );
                    match response {
                        Ok(DebuggerHostResponse::Bytes(bytes)) => respond_bytes(request, bytes),
                        Ok(other) => {
                            respond_error(request, format!("unexpected host response: {other:?}"))
                        }
                        Err(e) => respond_error(request, e),
                    }
                }
                _ => respond_error(
                    request,
                    "missing or invalid addr/len query params".to_string(),
                ),
            }
        }

        (Method::Get | Method::Post, "/api/layers") => {
            // `?change=all|next|only:NAME|NAME`, for a POST
            let change = match request.method() {
                Method::Post => query_param(request.url(), "change").map(|c| c.replace("%3A", ":")),
                _ => None,
            };
            match host_command(host, instance_id, DebuggerHostCommand::Layers { change }) {
                Ok(DebuggerHostResponse::Text(text)) => respond_bytes(request, text.into_bytes()),
                Ok(other) => respond_error(request, format!("unexpected host response: {other:?}")),
                Err(e) => respond_error(request, e),
            }
        }

        (Method::Get, "/api/dump") => match query_param(request.url(), "what") {
            Some(what) => {
                // `@` and `:` may arrive percent-encoded
                let what = what
                    .replace("%40", "@")
                    .replace("%3A", ":")
                    .replace("%3a", ":");
                match host_command(host, instance_id, DebuggerHostCommand::Dump { what }) {
                    Ok(DebuggerHostResponse::Text(text)) => {
                        respond_bytes(request, text.into_bytes())
                    }
                    Ok(other) => {
                        respond_error(request, format!("unexpected host response: {other:?}"))
                    }
                    Err(e) => respond_error(request, e),
                }
            }
            None => respond_error(request, "missing what query param".to_string()),
        },

        (Method::Post, "/api/load-state") => {
            let bytes = read_body_bytes(&mut request);
            let result = host_command(host, instance_id, DebuggerHostCommand::LoadState { bytes });
            match expect_ack(result) {
                Ok(()) => respond_ok(request),
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Post, "/api/load-snapshot") => {
            let extension = query_param(request.url(), "ext").unwrap_or("").to_string();
            let bytes = read_body_bytes(&mut request);
            let result = host_command(
                host,
                instance_id,
                DebuggerHostCommand::LoadSnapshot { extension, bytes },
            );
            match expect_ack(result) {
                Ok(()) => respond_ok(request),
                Err(e) => respond_error(request, e),
            }
        }

        (Method::Post, "/api/assemble") => match read_body_json::<AssembleBody>(&mut request) {
            Ok(body) => {
                let response = host_command(
                    host,
                    instance_id,
                    DebuggerHostCommand::Assemble {
                        addr: body.addr,
                        text: body.text,
                    },
                );
                match response {
                    Ok(DebuggerHostResponse::AssembledBytes(bytes)) => {
                        respond_json(request, &AssembleResponse { bytes })
                    }
                    Ok(other) => {
                        respond_error(request, format!("unexpected host response: {other:?}"))
                    }
                    Err(e) => respond_error(request, e),
                }
            }
            Err(e) => respond_error(request, e),
        },

        (Method::Get, "/api/save-state") => {
            let response = host_command(host, instance_id, DebuggerHostCommand::SaveState);
            match response {
                Ok(DebuggerHostResponse::Bytes(bytes)) => respond_bytes(request, bytes),
                Ok(other) => respond_error(request, format!("unexpected host response: {other:?}")),
                Err(e) => respond_error(request, e),
            }
        }
        (Method::Get, "/api/save-snapshot") => {
            let extension = query_param(request.url(), "ext").unwrap_or("").to_string();
            let response = host_command(
                host,
                instance_id,
                DebuggerHostCommand::SaveSnapshot { extension },
            );
            match response {
                Ok(DebuggerHostResponse::Bytes(bytes)) => respond_bytes(request, bytes),
                Ok(other) => respond_error(request, format!("unexpected host response: {other:?}")),
                Err(e) => respond_error(request, e),
            }
        }

        _ => respond_not_found(request),
    }
}

pub(super) fn describe() -> DebuggerInfo {
    DebuggerInfo {
        selector: SELECTOR.to_string(),
        display_name: "Debug UI".to_string(),
        summary: "Serves the browser debugger on localhost over HTTP.".to_string(),
        options: vec![DebuggerOptionInfo {
            key: "port".to_string(),
            value_hint: "0-65535".to_string(),
            description: "HTTP listen port (0 picks an OS-assigned free port).".to_string(),
        }],
    }
}

pub(super) fn start(
    options: &[NamedValue],
    instance_id: &str,
    host: &HostBridge,
) -> Result<Running, String> {
    let port = option_u16(options, "port")?.unwrap_or(0);
    let server = spawn_server(host.clone(), instance_id.to_string(), port)
        .map_err(|e| format!("debug-ui: failed to start the HTTP server: {e}"))?;
    let web_url = format!("http://127.0.0.1:{}/", server.port);
    Ok(Running::new(Some(web_url), None, server))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_own_page_and_scripts_are_answered() {
        let ours = Some("127.0.0.1:9099");
        assert!(from_our_own_page(ours, None));
        assert!(from_our_own_page(ours, Some("http://127.0.0.1:9099")));
        assert!(from_our_own_page(
            Some("localhost:1"),
            Some("http://localhost:1")
        ));
        for (host, origin) in [
            (ours, Some("http://evil.example")),
            (ours, Some("http://localhost:3000")),
            (ours, Some("null")),
            (Some("evil.example:9099"), None),
            (None, None),
        ] {
            assert!(!from_our_own_page(host, origin), "{host:?} {origin:?}");
        }
    }
}
