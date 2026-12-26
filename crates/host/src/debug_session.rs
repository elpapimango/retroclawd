//! A headless debugging session: the machine starts stopped and moves only when a debugger says so. It drives the same
//! [`DebuggerLink`] as the window's emulation thread, without its wall-clock pacing.

use std::sync::mpsc;
use std::time::Duration;

use crate::adapter_bridge::HostedMachine;
use crate::debugger::DebuggerLink;
use crate::debuggers::{self, LaunchOptions};
use crate::scripted::Runner;

/// Serves the debuggers until one of them asks to quit.
pub fn run(
    machine: &mut HostedMachine,
    mut actions: Runner,
    options: LaunchOptions,
    machine_id: &str,
) -> Result<(), String> {
    let (commands, received) = mpsc::channel();
    let state = DebuggerLink::new_handle();
    let mut link = DebuggerLink::new(received, state.clone());
    link.start_paused();
    link.publish(machine);
    let _running = debuggers::start_debuggers(options, commands, state, machine_id.to_string())?;
    let quit = link.quit_flag();
    while !quit.load(std::sync::atomic::Ordering::SeqCst) {
        link.drain_commands(machine);
        while let Some((action, reply)) = link.take_action() {
            link.note_untracked_input();
            let _ = reply.send(actions.perform_reporting(&action, machine));
        }
        if let Some(message) = machine.crash_message() {
            return Err(format!("the machine crashed: {message}"));
        }
        if !link.is_paused() {
            crate::emu_thread::advance_one_frame_with_debugger(machine, &mut link);
            link.frame_done();
            // nothing plays the sound, and it must not pile up
            machine.drain_audio();
        } else if !link.execute_pending(machine) {
            std::thread::sleep(Duration::from_millis(2));
        }
        link.publish(machine);
        link.answer_waiters(machine);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::debuggers::{LaunchSelection, send};
    use crate::emu_thread::MediaSettings;
    use adapter_api::{DebugValue, MachineCreateRequest, NamedValue};

    #[test]
    fn a_session_is_driven_over_the_pipe_and_quits() {
        let name = format!("rcdd_test_{}", std::process::id());
        let pipe = name.clone();
        let session = std::thread::spawn(move || {
            let mut machine = crate::adapter_bridge::create_hosted_machine(MachineCreateRequest {
                machine_id: "stub-machine".to_string(),
                region: Some("pal".to_string()),
                roms: Vec::new(),
                options: Vec::new(),
            })
            .expect("the bundled stub machine");
            let media = MediaSettings {
                tape_speed: 1,
                disk_writeback: false,
                disk_save: None,
                disk_path: None,
                disk_b_save: None,
                disk_b_path: None,
                title: None,
                record_mp4: false,
                game: None,
                rewind_seconds: 0,
            };
            let options = LaunchOptions {
                selections: vec![LaunchSelection {
                    selector: "debug-pipe".to_string(),
                    options: vec![NamedValue {
                        key: "name".to_string(),
                        value: DebugValue::Text(pipe),
                    }],
                }],
            };
            run(
                &mut machine,
                Runner::new("stub-machine", media, Vec::new()),
                options,
                "stub-machine",
            )
        });
        let ask = |line: &str| {
            for _ in 0..200 {
                match send(&name, line) {
                    Ok(answer) => return answer,
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
            panic!("nobody answered {line:?}");
        };
        assert_eq!(ask("PING").unwrap(), "PONG\n");
        assert!(ask("STATUS").unwrap().contains("frame=0"));
        assert!(ask("RUN\t3").unwrap().contains("frames run\tpc="));
        assert!(ask("STATUS").unwrap().contains("frame=3"));
        assert!(ask("STEP\t2").unwrap().contains("stepped"));
        assert!(ask("REGS").is_ok());
        assert!(ask("NOPE").unwrap_err().contains("unknown command"));
        assert!(ask("RUN").unwrap_err().contains("another argument"));
        ask("RESUME").unwrap();
        assert!(ask("STEP").unwrap_err().contains("PAUSE first"));
        ask("QUIT").unwrap();
        session.join().unwrap().unwrap();
    }
}
