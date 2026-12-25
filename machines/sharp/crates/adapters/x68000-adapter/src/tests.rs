use super::*;
use adapter_api::BinaryBlob;

/// An IPL ROM whose program is `bra.s *` at $FF0010, with the reset vectors where the ROM keeps them.
fn roms() -> Vec<BinaryBlob> {
    let mut ipl = vec![0u8; x68000::config::IPL_BYTES];
    ipl[0x1_0000..0x1_0008].copy_from_slice(&[0, 0, 0x20, 0, 0, 0xFF, 0, 0x10]);
    ipl[0x1_0010..0x1_0012].copy_from_slice(&[0x60, 0xFE]);
    let blob = |key: &str, bytes| BinaryBlob {
        key: key.to_string(),
        bytes,
    };
    vec![
        blob("rom_ipl", ipl),
        blob("rom_cg", vec![0; x68000::config::CG_BYTES]),
    ]
}

fn text(key: &str, v: &str) -> NamedValue {
    NamedValue {
        key: key.to_string(),
        value: DebugValue::Text(v.to_string()),
    }
}

fn number(key: &str, v: u64) -> NamedValue {
    NamedValue {
        key: key.to_string(),
        value: DebugValue::U64(v),
    }
}

/// A request for `id` that keeps no file unless `options` names one.
fn request(id: &str, mut options: Vec<NamedValue>) -> MachineCreateRequest {
    if !options.iter().any(|o| o.key == "sram_file") {
        options.push(text("sram_file", "none"));
    }
    MachineCreateRequest {
        machine_id: id.to_string(),
        region: None,
        roms: roms(),
        options,
    }
}

fn create(options: Vec<NamedValue>) -> MachineInstanceHandle {
    adapter_create_instance(request(SHARP_X68000, options))
        .expect("create")
        .instance
}

fn try_call(i: MachineInstanceHandle, command: MachineCommand) -> Result<MachineResponse, String> {
    adapter_instance_call(i, MachineInstanceCallRequest { command }).map(|r| r.response)
}

fn call(i: MachineInstanceHandle, command: MachineCommand) -> MachineResponse {
    try_call(i, command).expect("call")
}

fn key(i: MachineInstanceHandle, name: &str, pressed: bool) {
    call(
        i,
        MachineCommand::KeyEvent {
            key: name.to_string(),
            pressed,
        },
    );
}

fn saved(i: MachineInstanceHandle) -> Vec<u8> {
    match call(i, MachineCommand::SaveState) {
        MachineResponse::StateBlob(b) => b,
        other => panic!("{other:?}"),
    }
}

fn attach(
    i: MachineInstanceHandle,
    drive: u8,
    name: &str,
    bytes: Vec<u8>,
) -> Result<MachineResponse, String> {
    try_call(
        i,
        MachineCommand::AttachMedia {
            slot: MediaSlot::Disk { drive },
            kind: MediaKind::Disk,
            name: Some(name.to_string()),
            bytes,
            options: Vec::new(),
        },
    )
}

fn export(i: MachineInstanceHandle, only_if_modified: bool) -> Option<Vec<u8>> {
    let command = MachineCommand::ExportDisk {
        drive: 0,
        only_if_modified,
    };
    match call(i, command) {
        MachineResponse::DiskImage(d) => d,
        other => panic!("{other:?}"),
    }
}

/// A 2HD disk of 77 cylinders, 2 heads and 8 sectors of 1024 bytes.
const XDF: usize = 77 * 2 * 8 * 1024;

#[test]
fn both_machines_have_a_profile_and_only_the_x68000_a_clock_option() {
    let profiles = ADAPTER.list_profiles_for_test();
    let ids: Vec<_> = profiles.iter().map(|p| p.machine_id.as_str()).collect();
    assert_eq!(ids, [SHARP_X68000, SHARP_X68030]);
    let has_clock = |p: &MachineProfile| p.options.iter().any(|o| o.key == "clock");
    assert!(has_clock(&profiles[0]) && !has_clock(&profiles[1]));
    let required: Vec<_> = profiles[0]
        .options
        .iter()
        .filter(|o| o.required)
        .map(|o| &o.key)
        .collect();
    assert_eq!(required, ["rom_ipl", "rom_cg"]);
}

trait Profiles {
    fn list_profiles_for_test(&self) -> Vec<MachineProfile>;
}

impl Profiles for FnAdapter {
    fn list_profiles_for_test(&self) -> Vec<MachineProfile> {
        let request = ListProfilesRequest {
            include_experimental: false,
        };
        (self.list_profiles)(request).unwrap().profiles
    }
}

#[test]
fn every_named_key_is_accepted_and_names_are_unique() {
    let i = create(vec![]);
    let mut seen = std::collections::HashSet::new();
    for info in key_names() {
        assert!(
            seen.insert(adapter_api::normalize_key_name(&info.name)),
            "{} twice",
            info.name
        );
        for name in info
            .aliases
            .iter()
            .filter(|a| a.len() > 1)
            .chain([&info.name])
        {
            if keyboard::code(name).is_some() || !info.aliases.contains(name) {
                key(i, name, true);
                key(i, name, false);
            }
        }
    }
    let refused = try_call(
        i,
        MachineCommand::KeyEvent {
            key: "Klingon".to_string(),
            pressed: true,
        },
    );
    assert!(refused.unwrap_err().contains("Klingon"));
    adapter_destroy_instance(i).unwrap();
}

#[test]
fn a_shifted_character_holds_shift_only_while_no_other_key_does() {
    let i = create(vec![]);
    let shift = |i| lock().unwrap().instances[&i].shift;
    key(i, "Exclamation", true);
    assert_ne!(shift(i), 0);
    key(i, "ShiftLeft", true);
    key(i, "Exclamation", false);
    assert_eq!(shift(i), 1, "the real SHIFT is still down");
    key(i, "ShiftLeft", false);
    assert_eq!(shift(i), 0);
    adapter_destroy_instance(i).unwrap();
}

#[test]
fn joysticks_are_separate_and_follow_a_loaded_state() {
    let i = create(vec![]);
    let held = |i: MachineInstanceHandle, p| lock().unwrap().instances[&i].machine.joystick_held(p);
    let before = saved(i);
    key(i, "Joy1Up", true);
    key(i, "Joy2Fire2", true);
    assert_eq!(
        held(i, 0),
        Joystick {
            up: true,
            ..Joystick::default()
        }
    );
    assert_eq!(
        held(i, 1),
        Joystick {
            b: true,
            ..Joystick::default()
        }
    );
    call(i, MachineCommand::LoadState { bytes: before });
    assert_eq!(held(i, 0), Joystick::default());
    adapter_destroy_instance(i).unwrap();
}

#[test]
fn a_bad_configuration_is_refused_by_name() {
    let err = |id: &str, options| adapter_create_instance(request(id, options)).unwrap_err();
    assert!(err("sharp-mz700", vec![]).contains("sharp-mz700"));
    assert!(err(SHARP_X68000, vec![number("ram", 13)]).contains("13"));
    assert!(err(SHARP_X68000, vec![number("clock", 12)]).contains("clock"));
    assert!(err(SHARP_X68000, vec![number("rtc_time", 5)]).contains("1980"));
    let mut short = request(SHARP_X68000, vec![]);
    short.roms[1].bytes.truncate(1000);
    assert!(
        adapter_create_instance(short)
            .unwrap_err()
            .contains("1000 bytes")
    );
    let mut none = request(SHARP_X68000, vec![]);
    none.roms.clear();
    assert!(
        adapter_create_instance(none)
            .unwrap_err()
            .contains("rom_ipl")
    );
}

#[test]
fn the_battery_backed_file_is_written_at_the_end_and_read_at_the_start() {
    let dir = std::env::temp_dir().join(format!("x68000-adapter-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("nested").join("settings.sram");
    let options = || vec![text("sram_file", &path.display().to_string())];
    let i = create(options());
    let poke = MachineCommand::WriteMemory {
        address: 0xED_0100,
        bytes: vec![0xAB, 0xCD],
        space: None,
    };
    assert_eq!(call(i, poke), MachineResponse::BytesWritten(2));
    // a copy for run-ahead leaves the file alone
    let copy = ADAPTER.clone_instance(i).unwrap().unwrap();
    adapter_destroy_instance(copy).unwrap();
    assert!(!path.exists());
    adapter_destroy_instance(i).unwrap();
    assert_eq!(std::fs::read(&path).unwrap()[0x100..0x102], [0xAB, 0xCD]);
    let i = create(options());
    let peek = MachineCommand::ReadMemory {
        address: 0xED_0100,
        len: 2,
        space: None,
    };
    assert_eq!(call(i, peek), MachineResponse::Memory(vec![0xAB, 0xCD]));
    adapter_destroy_instance(i).unwrap();
    std::fs::write(&path, [0; 9]).unwrap();
    let wrong = adapter_create_instance(request(SHARP_X68000, options())).unwrap_err();
    assert!(wrong.contains("9 bytes"), "{wrong}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_disk_goes_in_and_comes_out_unchanged() {
    let i = create(vec![]);
    let disk: Vec<u8> = (0..XDF).map(|b| (b % 251) as u8).collect();
    attach(i, 0, "game.xdf", disk.clone()).unwrap();
    assert_eq!(export(i, true), None, "nothing was written");
    assert_eq!(export(i, false), Some(disk));
    assert!(
        attach(i, 2, "game.xdf", vec![0; XDF])
            .unwrap_err()
            .contains("not 2")
    );
    assert!(attach(i, 1, "game.xdf", vec![0; 100]).is_err());
    let eject = MachineCommand::DetachMedia {
        slot: MediaSlot::Disk { drive: 0 },
    };
    call(i, eject);
    adapter_destroy_instance(i).unwrap();
}

#[test]
fn a_state_and_a_copy_run_on_as_the_original_does() {
    for id in [SHARP_X68000, SHARP_X68030] {
        let i = adapter_create_instance(request(id, vec![]))
            .unwrap()
            .instance;
        let run = |i| (0..20_000).for_each(|_| _ = adapter_step(i));
        run(i);
        let copy = ADAPTER
            .clone_instance(i)
            .expect("the adapter copies")
            .expect("copy");
        let state = saved(i);
        run(i);
        run(copy);
        assert_eq!(saved(copy), saved(i), "{id}: the copy");
        call(
            copy,
            MachineCommand::LoadState {
                bytes: state.clone(),
            },
        );
        run(copy);
        assert_eq!(saved(copy), saved(i), "{id}: the state");
        let mut bad = state;
        *bad.last_mut().unwrap() ^= 1;
        assert!(try_call(i, MachineCommand::LoadState { bytes: bad }).is_err());
        adapter_destroy_instance(copy).unwrap();
        adapter_destroy_instance(i).unwrap();
    }
}

#[test]
fn a_frame_ends_after_the_clocks_the_machine_names() {
    frames_are_as_long_as_named(create(vec![]), 10_000_000);
    // MOVEQ #1,D0; MOVEC D0,CACR; then MOVEQ and BRA.S back to it: from the X68030's cache a MOVEQ takes two clocks
    let mut r = request(SHARP_X68030, vec![]);
    r.roms[0].bytes[0x1_0010..0x1_001A]
        .copy_from_slice(&[0x70, 0x01, 0x4E, 0x7B, 0x00, 0x02, 0x70, 0x01, 0x60, 0xFC]);
    let created = adapter_create_instance(r).expect("create");
    assert_eq!(created.metadata.audio_channels, 2);
    let i = created.instance;
    let fastest = (0..1000).map(|_| adapter_step(i)).min();
    assert!(fastest < Some(4), "{fastest:?}");
    frames_are_as_long_as_named(i, 25_000_000);
}

fn frames_are_as_long_as_named(i: MachineInstanceHandle, clock_hz: u32) {
    let to_end = |i| {
        let mut clocks = 0u64;
        loop {
            let (c, end) = adapter_step_frame(i);
            clocks += u64::from(c);
            if end {
                return clocks;
            }
        }
    };
    to_end(i);
    let frames: u64 = (0..10).map(|_| to_end(i)).sum();
    let MachineResponse::FrameRate(hz, clocks) = call(i, MachineCommand::GetFrameRate) else {
        panic!()
    };
    assert_eq!(hz, clock_hz);
    assert!(
        frames.abs_diff(10 * u64::from(clocks)) < 100,
        "{frames} against ten of {clocks}"
    );
    let MachineResponse::Frame { width, height, rgb } = call(i, MachineCommand::RenderFrame) else {
        panic!()
    };
    assert_eq!(rgb.len(), (width * height * 3) as usize);
    adapter_destroy_instance(i).unwrap();
}

#[cfg(feature = "debug")]
#[test]
fn the_debugger_reads_and_sets_registers_and_disassembles() {
    let i = create(vec![]);
    let debug = |c| match call(i, MachineCommand::Debug(c)) {
        MachineResponse::Debug(r) => r,
        other => panic!("{other:?}"),
    };
    debug(DebugCommand::SetRegister {
        name: "d3".to_string(),
        value: 0x1234_5678,
    });
    let DebugResponse::Registers(r) = debug(DebugCommand::GetRegisters) else {
        panic!()
    };
    let value = |n: &str| r.registers.iter().find(|f| f.name == n).unwrap().value;
    assert_eq!((value("D3"), value("PC")), (0x1234_5678, 0xFF_0010));
    let DebugResponse::Disassembly(lines) = debug(DebugCommand::GetDisassembly {
        start: None,
        lines: 2,
    }) else {
        panic!()
    };
    assert_eq!(
        (lines[0].text.as_str(), lines[1].address),
        ("bra.s $ff0010", 0xFF_0012)
    );
    adapter_destroy_instance(i).unwrap();
}
