//! One running machine: built from a file and the player's options as `rcd` builds it, then run a frame at a time.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::c_uint;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adapter_api::{
    BinaryBlob, DebugValue, MachineOptionKind, MachineProfile, MediaSlot, NamedValue,
};
use host::adapter_bridge::{
    CartridgeExitPolicy, DiskExitPolicy, HostedMachine, disk_file_for, write_file_atomically,
};
use host::controls::autorun::AutoRunState;
use host::emu_thread::{DebugSnapshotHandle, advance_one_frame};
use host::firmware::LocalFirmware;
use host::{inputs, launch};
use machine::{Machine, Region};

use crate::content::{self, Content, Slot};
use crate::ffi;
use crate::frontend;
use crate::input::Input;
use crate::options;

/// The options that name the file a machine keeps its own memory in.
const SAVE_FILES: [&str; 6] = [
    "sram",
    "sram_file",
    "backup_ram",
    "nvram",
    "memory_card",
    "cartridge_nvram",
];

/// What the player asked for, kept so that a restart builds the same machine.
#[derive(Clone)]
pub struct Request {
    pub machine: String,
    pub region: Region,
    pub auto_start: bool,
    /// The machine's options with the player's choices.
    pub values: HashMap<String, DebugValue>,
    /// Empty for a machine started without a file.
    pub images: Vec<String>,
    /// The name of the game: what its files in the save folder begin with.
    pub game: String,
    pub system_dir: Option<PathBuf>,
    pub save_dir: Option<PathBuf>,
}

/// The file name of `source`, without its folder (the entry's name in an archive).
pub fn file_name(source: &str) -> String {
    let (base, entry) = file_loader::split_entry_selector(source);
    let name = entry
        .filter(|e| e != "*")
        .unwrap_or_else(|| base.to_string());
    Path::new(&name)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or(name)
}

fn stem(name: &str) -> String {
    Path::new(name)
        .file_stem()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| name.to_string())
}

impl Request {
    /// The request for `path` (`None`: no file) with the options chosen in the frontend.
    pub fn new(path: Option<&str>) -> Result<Request, String> {
        let chosen = |key: &str| frontend::variable(key);
        let machines: Vec<&'static str> = options::profiles()
            .iter()
            .map(|p| p.machine_id.as_str())
            .collect();
        let named = chosen(options::MACHINE).filter(|m| m != "auto");
        let machine = match (&named, path) {
            (Some(name), _) => machines
                .iter()
                .copied()
                .find(|m| m == name)
                .ok_or_else(|| format!("this core has no machine \"{name}\""))?,
            (None, Some(path)) => content::detect(&content::inspect(path)?, &machines)?,
            (None, None) => {
                return Err(
                    "choose a machine in the core options to start one without a game".to_string(),
                );
            }
        };
        let profile = options::profile(machine).ok_or("the machine has no profile")?;
        Ok(Request {
            machine: machine.to_string(),
            region: match chosen(options::REGION).as_deref() {
                Some("ntsc") => Region::Ntsc,
                Some("japan") => Region::Japan,
                _ => Region::Pal,
            },
            auto_start: chosen(options::AUTO_START).as_deref() != Some("off"),
            values: options::machine_values(profile, &chosen),
            images: path.map_or_else(|| Ok(Vec::new()), content::playlist)?,
            game: path.map_or_else(|| machine.to_string(), |p| stem(&file_name(p))),
            system_dir: frontend::system_dir(),
            save_dir: frontend::save_dir(),
        })
    }

    /// Where a changed copy of the disk or cartridge `source` is kept. Never the file itself, even when the save folder is
    /// the folder of the games.
    fn copy_of(&self, source: &str) -> Option<PathBuf> {
        let name = file_name(source);
        let own = stem(&name);
        let extension = Path::new(&name)
            .extension()
            .map(|e| format!(".{}", e.to_string_lossy()))
            .unwrap_or_default();
        let front = if own == self.game {
            own
        } else {
            format!("{} - {own}", self.game)
        };
        Some(
            self.save_dir
                .as_ref()?
                .join(format!("{front}.saved{extension}")),
        )
    }

    /// The bytes and type of a disk or cartridge: the copy the machine changed last time, else the player's file.
    fn image(&self, source: &str) -> Result<(String, Vec<u8>), String> {
        if let Some(copy) = self.copy_of(source) {
            // a Commodore disk changes its type when it is written in the other form (`disk_file_for`)
            let saved = ["", ".g64", ".d64"]
                .iter()
                .map(|more| {
                    let mut name = copy.clone().into_os_string();
                    name.push(more);
                    PathBuf::from(name)
                })
                .filter_map(|p| Some((p.metadata().ok()?.modified().ok()?, p)))
                .max();
            if let Some((_, path)) = saved {
                let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                frontend::log(ffi::LOG_INFO, &format!("using {}", path.display()));
                let extension = path
                    .extension()
                    .map(|e| e.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                return Ok((extension, bytes));
            }
        }
        let loaded = inputs::load(source)?;
        Ok((inputs::extension(source), loaded.bytes.clone()))
    }
}

/// A key pressed for the player: the frame, the machine's key, down or up.
type Typed = VecDeque<(u64, &'static str, bool)>;

/// What starts a tape or disk on a Spectrum: `LOAD ""` on a 48K, Enter on the first line of the later machines' menu.
fn spectrum_start(machine: &str, slot: Slot) -> Typed {
    let keys: &[&[&str]] = match (machine, slot) {
        ("sinclair-zx-spectrum", Slot::Tape) => &[
            &["KeyJ"],
            &["SymbolShift", "KeyP"],
            &["SymbolShift", "KeyP"],
            &["Enter"],
        ],
        ("sinclair-zx-spectrum-128" | "sinclair-zx-spectrum-2a3", Slot::Tape)
        | ("sinclair-zx-spectrum-2a3", Slot::Disk) => &[&["Enter"]],
        _ => &[],
    };
    // the memory test and the copyright message take about two seconds; the ROM reads the keyboard once a frame and wants
    // a key held for a few
    let mut frame = 150;
    let mut typed = Typed::new();
    for chord in keys {
        for key in *chord {
            typed.push_back((frame, key, true));
        }
        for key in chord.iter().rev() {
            typed.push_back((frame + 6, key, false));
        }
        frame += 12;
    }
    typed
}

pub struct Session {
    machine: HostedMachine,
    pub request: Request,
    slot: Option<Slot>,
    pub input: Input,
    image: usize,
    ejected: bool,
    auto_run: Option<AutoRunState>,
    snapshot: DebugSnapshotHandle,
    typed_tx: Sender<(String, bool)>,
    typed_rx: Receiver<(String, bool)>,
    typed: Typed,
    frames: u64,
    pixels: Vec<u32>,
    /// The size of the last picture.
    pub size: Option<(u32, u32)>,
    samples: Vec<i16>,
}

impl Session {
    pub fn start(request: Request) -> Result<Session, String> {
        let profile =
            options::profile(&request.machine).ok_or("this core does not have the machine")?;
        let mut values = request.values.clone();
        let mut roms: Vec<BinaryBlob> = Vec::new();
        let declares = |key: &str| profile.options.iter().any(|o| o.key == key);

        let first = request.images.first().map(|s| content::inspect(s));
        let content = first.transpose()?;
        let slot = content
            .as_ref()
            .map(|c| slot_of(&request.machine, c))
            .transpose()?;
        if let (Some(content), Some(slot)) = (&content, slot) {
            match slot {
                Slot::Rom => {
                    let loaded = inputs::load(&content.source)?;
                    launch::prefer_pal(
                        &profile.options,
                        request.region != Region::Pal,
                        request.region,
                        &loaded.name,
                        &mut values,
                    );
                    roms.push(BinaryBlob {
                        key: "rom".into(),
                        bytes: loaded.bytes.clone(),
                    });
                }
                Slot::Path(key) => {
                    values.insert(
                        key.into(),
                        DebugValue::Text(disc_path(profile, &request, content)?),
                    );
                }
                Slot::Disk => plug_disk_interface(&content.extension, &mut values),
                _ => {}
            }
        }

        // programs start by themselves; tapes and disks when the player wants it
        let wanted = match slot {
            Some(Slot::Program) => true,
            Some(Slot::Disk | Slot::Tape) => request.auto_start,
            _ => false,
        };
        let mut auto_run = None;
        if let Some(content) = content.as_ref().filter(|_| wanted && declares("run")) {
            auto_run = launch::auto_run_profile(&request.machine, &values, &content.source)
                .unwrap_or(None)
                .map(|p| {
                    AutoRunState::new(p)
                        .with_file(launch::cpc_disk_run_file(&content.source).as_deref())
                });
            if auto_run.is_some() {
                values.insert("run".into(), DebugValue::Bool(true));
            }
        }

        if let Some(dir) = &request.save_dir {
            for key in SAVE_FILES.into_iter().filter(|key| declares(key)) {
                let file = dir.join(format!("{}.{key}", request.game));
                values.insert(key.into(), DebugValue::Text(file.display().to_string()));
            }
        }

        fill_firmware(profile, &request, &values, &mut roms)?;

        let region = request.region;
        let named = values
            .into_iter()
            .map(|(key, value)| NamedValue { key, value })
            .collect();
        let mut machine =
            launch::build_machine_from_rom_blobs(&request.machine, region, roms, named)?;
        machine.set_border(true);
        let names = machine
            .key_names()
            .unwrap_or_else(|| profile.key_names.clone());
        let input = Input::new(profile, &names)?;

        let (typed_tx, typed_rx) = channel();
        let typed = match slot {
            Some(slot) if request.auto_start => spectrum_start(&request.machine, slot),
            _ => Typed::new(),
        };
        let mut session = Session {
            machine,
            slot,
            input,
            image: 0,
            ejected: false,
            auto_run,
            snapshot: Arc::new(Mutex::default()),
            typed_tx,
            typed_rx,
            typed,
            frames: 0,
            pixels: Vec::new(),
            size: None,
            samples: Vec::new(),
            request,
        };
        if let (Some(content), Some(slot)) = (&content, slot) {
            session.insert(slot, content, profile)?;
        }
        // games for the X68000 and the X68030 that come on two disks want both in the machine
        if session.request.machine.starts_with("sharp-")
            && let Some(second) = session.request.images.get(1).cloned()
        {
            session.insert_disk(1, &second)?;
        }
        Ok(session)
    }

    /// The size of the picture and the length of a frame once the machine runs. The first frame is no measure: a console's may
    /// be cut short, and one that looks at its game finds out on the way whether it is PAL. A copy of the machine runs ahead
    /// for it.
    pub fn look_ahead(&mut self) -> ffi::SystemAvInfo {
        let mut copy = self.machine.clone();
        for _ in 0..10 {
            advance_one_frame(&mut copy, |_| false);
        }
        self.size = copy
            .render_frame()
            .map(|(width, height, _)| (width, height))
            .filter(|(width, height)| *width != 0 && *height != 0);
        let (width, height) = self.size.unwrap_or((320, 240));
        ffi::SystemAvInfo {
            geometry: self.geometry(width, height),
            timing: timing(&copy),
        }
    }

    fn insert(
        &mut self,
        slot: Slot,
        content: &Content,
        profile: &MachineProfile,
    ) -> Result<(), String> {
        match slot {
            Slot::Rom | Slot::Path(_) => Ok(()),
            Slot::Disk => self.insert_disk(0, &content.source),
            Slot::Tape => {
                let loaded = inputs::load(&content.source)?;
                self.machine
                    .apply_tape(&content.extension, &loaded.bytes, 1)
            }
            Slot::Snapshot => {
                let loaded = inputs::load(&content.source)?;
                self.machine
                    .apply_snapshot(&content.extension, &loaded.bytes)
            }
            Slot::Cartridge => {
                let (extension, bytes) = self.request.image(&content.source)?;
                self.machine.apply_cartridge(&extension, &bytes)?;
                self.machine.set_cartridge_exit_policy(CartridgeExitPolicy {
                    save_to: self.request.copy_of(&content.source),
                });
                Ok(())
            }
            Slot::Program => self.insert_program(content, profile),
        }
    }

    fn insert_program(
        &mut self,
        content: &Content,
        profile: &MachineProfile,
    ) -> Result<(), String> {
        let loaded = inputs::load(&content.source)?;
        if launch::program_goes_to_adapter(&loaded.name, &profile.media_kinds, &profile.cpu_family)
        {
            return self
                .machine
                .attach_program_file(&loaded.name, &loaded.bytes);
        }
        if content.extension == "xex" {
            return self.machine.apply_media("xex", &loaded.bytes, 1);
        }
        let (org, bytes) = launch::resolve_program_load(&loaded.name, loaded.bytes.clone(), 0)?;
        if bytes.is_empty() {
            return Err(format!("{} is empty", loaded.name));
        }
        if self.auto_run.is_some() {
            return self.machine.attach_program(u64::from(org), &bytes);
        }
        if self.machine.load(u64::from(org), &bytes) != bytes.len() {
            return Err(format!("{} does not fit in the memory", loaded.name));
        }
        self.machine.set_pc(u64::from(org));
        Ok(())
    }

    fn insert_disk(&mut self, drive: u8, source: &str) -> Result<(), String> {
        let (extension, bytes) = self.request.image(source)?;
        self.machine.apply_disk_in(drive, &extension, &bytes)?;
        self.machine.set_disk_exit_policy_for(
            drive,
            DiskExitPolicy {
                save_to: self.request.copy_of(source),
            },
        );
        Ok(())
    }

    /// Writes the disk in drive 0 to its copy in the save folder, if the machine changed it.
    fn save_disk(&mut self) {
        let Some(source) = self.request.images.get(self.image) else {
            return;
        };
        let Ok(Some(bytes)) = self.machine.export_disk(0, true) else {
            return;
        };
        let Some(copy) = self.request.copy_of(source) else {
            frontend::say(ffi::LOG_WARN, "No save folder: the changed disk is lost");
            return;
        };
        let file = disk_file_for(&copy, &bytes);
        match write_file_atomically(&file, &bytes) {
            Ok(()) => {
                let _ = self.machine.mark_disk_saved(0);
            }
            Err(e) => frontend::say(
                ffi::LOG_ERROR,
                &format!("The changed disk was not saved: {}: {e}", file.display()),
            ),
        }
    }

    pub fn image_index(&self) -> usize {
        self.image
    }

    pub fn is_ejected(&self) -> bool {
        self.ejected
    }

    /// Opens or closes the drive; closing it puts the chosen image in.
    pub fn set_ejected(&mut self, ejected: bool) -> Result<(), String> {
        if ejected == self.ejected {
            return Ok(());
        }
        if ejected {
            if self.slot == Some(Slot::Disk) {
                self.save_disk();
                // not every machine has an empty drive; the next disk replaces this one then
                let _ = self.machine.detach_media(MediaSlot::Disk { drive: 0 });
            }
        } else if let Some(source) = self.request.images.get(self.image).cloned() {
            match self.slot {
                Some(Slot::Disk) => self.insert_disk(0, &source)?,
                Some(Slot::Tape) => {
                    let loaded = inputs::load(&source)?;
                    self.machine
                        .apply_tape(&inputs::extension(&source), &loaded.bytes, 1)?;
                }
                _ => {}
            }
        }
        self.ejected = ejected;
        Ok(())
    }

    /// Chooses the image that goes in when the drive closes. A CD changes at once: its machine has the list.
    pub fn set_image(&mut self, index: usize) -> Result<(), String> {
        if index == self.image {
            return Ok(());
        }
        if matches!(self.slot, Some(Slot::Path("disc"))) {
            let count = self.request.images.len();
            loop {
                let (number, of) = self.machine.step_disc(index > self.image)?;
                self.image = (number.max(1) - 1) as usize;
                if self.image == index {
                    return Ok(());
                }
                if of as usize != count || index >= count {
                    return Err("the machine has another list of discs".into());
                }
            }
        }
        self.image = index;
        Ok(())
    }

    pub fn add_image(&mut self) {
        self.request.images.push(String::new());
    }

    /// Replaces an image of the list, or takes it away.
    pub fn replace_image(&mut self, index: usize, source: Option<String>) -> bool {
        if matches!(self.slot, Some(Slot::Path(_) | Slot::Rom) | None) {
            return false;
        }
        match source {
            Some(source) if index < self.request.images.len() => {
                self.request.images[index] = source;
            }
            None if index < self.request.images.len() => {
                self.request.images.remove(index);
                if self.image > index {
                    self.image -= 1;
                }
            }
            _ => return false,
        }
        true
    }

    /// The reset button, or for a machine that had something typed to start its game, switching it off and on.
    pub fn restarts_by_power(&self) -> bool {
        matches!(
            self.slot,
            Some(Slot::Program | Slot::Snapshot | Slot::Tape | Slot::Disk)
        )
    }

    pub fn reset(&mut self) {
        self.machine.reset();
    }

    pub fn timing(&self) -> ffi::SystemTiming {
        timing(&self.machine)
    }

    pub fn geometry(&self, width: u32, height: u32) -> ffi::GameGeometry {
        ffi::GameGeometry {
            base_width: width,
            base_height: height,
            max_width: MAX_SIZE.0.max(width),
            max_height: MAX_SIZE.1.max(height),
            aspect_ratio: aspect(width, height, self.machine.pixel_aspect()),
        }
    }

    /// Runs one frame: input, machine, sound. Returns what happened when the machine crashed.
    pub fn run_frame(&mut self, ports: &[c_uint]) -> Result<(), String> {
        let events = self.input.frame(ports);
        for (key, down) in events.keys {
            self.machine.key_event_name(&key, down);
        }
        for event in events.others {
            self.machine.mouse_event(event);
        }
        self.type_ahead();
        advance_one_frame(&mut self.machine, |_| false);
        self.frames += 1;
        if let Ok(mut snapshot) = self.snapshot.lock() {
            snapshot.pc = self.machine.pc();
        }

        let stereo = self.machine.audio_format().channels >= 2;
        self.samples.clear();
        let to_i16 = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0) as i16;
        for sample in self.machine.drain_audio() {
            let sample = to_i16(sample);
            self.samples.push(sample);
            if !stereo {
                self.samples.push(sample);
            }
        }
        if self.frames.is_multiple_of(60)
            && let Some(crash) = self.machine.crash_message()
        {
            return Err(crash);
        }
        Ok(())
    }

    fn type_ahead(&mut self) {
        if let Some(auto_run) = &mut self.auto_run {
            let frame = Duration::from_secs_f64(1.0 / self.machine.frame_rate().hz().max(1.0));
            auto_run.step(
                frame,
                Some(&self.snapshot),
                &self.typed_tx,
                self.input.router(),
            );
        }
        for (key, down) in self.typed_rx.try_iter() {
            self.machine.key_event_name(&key, down);
        }
        while let Some((_, key, down)) = self.typed.pop_front_if(|(at, _, _)| *at <= self.frames) {
            self.machine.key_event_name(key, down);
        }
    }

    pub fn samples(&self) -> &[i16] {
        &self.samples
    }

    /// The picture, if the machine shows one: its pixels and its size.
    pub fn picture(&mut self) -> Option<(&[u32], u32, u32)> {
        let (width, height, rgb) = self.machine.render_frame()?;
        if width == 0 || height == 0 || rgb.len() < width as usize * height as usize * 3 {
            return None;
        }
        self.pixels.clear();
        self.pixels.extend(
            rgb.as_chunks::<3>()
                .0
                .iter()
                .map(|p| u32::from(p[0]) << 16 | u32::from(p[1]) << 8 | u32::from(p[2])),
        );
        Some((&self.pixels, width, height))
    }

    /// The pixels of the last `picture`.
    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }

    pub fn save_state(&self) -> Vec<u8> {
        self.machine.save_state()
    }

    pub fn load_state(&mut self, state: &[u8]) -> Result<(), String> {
        self.machine.load_state(state)?;
        // what was still to be typed belongs to the time before
        self.auto_run = None;
        self.typed.clear();
        Ok(())
    }
}

fn timing(machine: &HostedMachine) -> ffi::SystemTiming {
    ffi::SystemTiming {
        fps: machine.frame_rate().hz(),
        sample_rate: f64::from(machine.audio_format().sample_rate),
    }
}

/// The largest picture a machine is expected to show (a frontend may reserve memory for it once).
const MAX_SIZE: (u32, u32) = (1536, 1152);

/// The shape of the picture, as rcd's window has it: 4:3 unless the machine says how wide its pixels are.
fn aspect(width: u32, height: u32, (num, den): (u16, u16)) -> f32 {
    if num == 0 || den == 0 || num == den || width == 0 || height == 0 {
        return 4.0 / 3.0;
    }
    width as f32 * f32::from(num) / f32::from(den) / height as f32
}

fn slot_of(machine: &str, content: &Content) -> Result<Slot, String> {
    if let Some(slot) = content::slot_for(machine, &content.extension) {
        return Ok(slot);
    }
    // a machine the player chose takes a dump with a general name as its cartridge
    let general = matches!(content.extension.as_str(), "bin" | "rom" | "");
    let takes_rom = options::profile(machine).is_some_and(|p| {
        p.options
            .iter()
            .any(|o| o.key == "rom" && o.kind == MachineOptionKind::File)
    }) && !host::firmware::is_system_rom(machine, "rom");
    if general && takes_rom {
        return Ok(Slot::Rom);
    }
    Err(format!(
        "{machine} does not take a .{} file",
        content.extension
    ))
}

/// What the machine opens itself: the file, or for one that changes discs the playlist.
fn disc_path(
    profile: &MachineProfile,
    request: &Request,
    content: &Content,
) -> Result<String, String> {
    if request.images.len() < 2 || !profile.machine_id.starts_with("nec-") {
        return Ok(content.source.clone());
    }
    // the machine reads the list itself, and its paths must not depend on where the list is
    let mut text = String::new();
    for image in &request.images {
        let full = std::path::absolute(image).map_err(|e| format!("{image}: {e}"))?;
        text.push_str(&format!("{}\n", full.display()));
    }
    let list = std::env::temp_dir().join(format!("retroclawd-{}.m3u", std::process::id()));
    std::fs::write(&list, text).map_err(|e| format!("{}: {e}", list.display()))?;
    Ok(list.display().to_string())
}

/// A Spectrum disk needs the interface it was made for; the player's own choice stays.
fn plug_disk_interface(extension: &str, values: &mut HashMap<String, DebugValue>) {
    if extension == "mdr" && values.contains_key("interface1") {
        values.insert("interface1".into(), DebugValue::Bool(true));
    }
    let interface = match extension {
        "trd" | "scl" => "beta128",
        "mgt" | "img" => "plusd",
        "opd" | "opu" => "opus",
        "d40" | "d80" => "didaktik",
        _ => return,
    };
    if let Some(DebugValue::Text(chosen)) = values.get_mut("disk_interface")
        && chosen == "none"
    {
        *chosen = interface.into();
    }
}

/// The Neo Geo's system set is a zip that differs from one collection to the next, so its checksum says little. The machine
/// checks the files in it.
fn neo_geo_bios(request: &Request) -> Option<Vec<u8>> {
    let beside = request
        .images
        .first()
        .and_then(|i| Path::new(i).parent())
        .map(Path::to_path_buf);
    let system = request.system_dir.as_ref();
    system
        .map(|d| d.join("neogeo.zip"))
        .into_iter()
        .chain(system.map(|d| d.join("fbneo").join("neogeo.zip")))
        .chain(beside.map(|d| d.join("neogeo.zip")))
        .find_map(|path| std::fs::read(path).ok())
}

/// Adds the system ROMs the machine still lacks, from the frontend's system folder and the images rcd keeps.
fn fill_firmware(
    profile: &MachineProfile,
    request: &Request,
    values: &HashMap<String, DebugValue>,
    roms: &mut Vec<BinaryBlob>,
) -> Result<(), String> {
    let have: HashSet<String> = roms.iter().map(|r| r.key.clone()).collect();
    let lacking = |roms: &[BinaryBlob]| {
        profile
            .options
            .iter()
            .filter(|o| o.kind == MachineOptionKind::File && !roms.iter().any(|r| r.key == o.key))
            .map(|o| (o.key.clone(), o.required))
            .collect::<Vec<_>>()
    };
    if lacking(roms).is_empty() {
        return Ok(());
    }
    let cache = host::romm::cache_root().ok().map(|c| c.join("firmware"));
    let dirs: Vec<PathBuf> = request.system_dir.iter().cloned().collect();
    let local = LocalFirmware::scan(&request.machine, &dirs, cache)?;
    let region = launch::region_name(request.region);
    let (found, mut missing) =
        local.fill(&request.machine, region, &profile.options, values, &have);
    roms.extend(found);
    if request.machine.starts_with("snk-")
        && !roms.iter().any(|r| r.key == "rom_bios")
        && let Some(bytes) = neo_geo_bios(request)
    {
        roms.push(BinaryBlob {
            key: "rom_bios".into(),
            bytes,
        });
        missing.clear();
    }
    // required files no list names: a console's cartridge
    for (key, _) in lacking(roms).into_iter().filter(|(_, required)| *required) {
        if !missing.iter().any(|m| m.starts_with(&key)) {
            missing.push(if key == "rom" {
                "a game".to_string()
            } else {
                key
            });
        }
    }
    if missing.is_empty() {
        return Ok(());
    }
    let place = request.system_dir.as_ref().map_or_else(
        || "the frontend's system folder".into(),
        |d| d.display().to_string(),
    );
    Err(format!(
        "{} needs {}. System ROMs go in {place}, under any name",
        options::machine_title(profile),
        missing.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(game: &str) -> Request {
        Request {
            machine: "amiga-500".into(),
            region: Region::Pal,
            auto_start: true,
            values: HashMap::new(),
            images: Vec::new(),
            game: game.into(),
            system_dir: None,
            save_dir: Some(PathBuf::from("saves")),
        }
    }

    #[test]
    fn a_changed_disk_never_gets_the_name_of_the_original() {
        let request = request("Game");
        let copy = |s| request.copy_of(s).unwrap();
        assert_eq!(copy("saves/Game.adf"), Path::new("saves/Game.saved.adf"));
        assert_eq!(
            copy("roms/Game (Disk 2).adf"),
            Path::new("saves/Game - Game (Disk 2).saved.adf")
        );
        assert_eq!(
            copy("roms/pack.zip#Game.adf"),
            Path::new("saves/Game.saved.adf")
        );
    }

    #[test]
    fn a_spectrum_disk_brings_its_interface_unless_one_was_chosen() {
        let with = |chosen: &str| {
            let mut values = HashMap::from([(
                "disk_interface".to_string(),
                DebugValue::Text(chosen.into()),
            )]);
            plug_disk_interface("trd", &mut values);
            values["disk_interface"].clone()
        };
        assert_eq!(with("none"), DebugValue::Text("beta128".into()));
        assert_eq!(with("opus"), DebugValue::Text("opus".into()));
    }

    #[test]
    fn the_shape_is_4_to_3_unless_the_pixels_are_not_square() {
        assert!((aspect(256, 192, (1, 1)) - 4.0 / 3.0).abs() < 1e-6);
        assert!((aspect(320, 200, (5, 6)) - 320.0 * 5.0 / 6.0 / 200.0).abs() < 1e-6);
    }
}
