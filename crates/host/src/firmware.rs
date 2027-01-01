//! `--firmware auto`: fill the file options a machine still lacks (its ROMs)
//! from the firmware the RomM server holds, matched by SHA-1.
//!
//! Which dump satisfies which option is data, not code: every machine adapter
//! ships a `firmware.toml` (staged next to its libraries as
//! `<adapter>.firmware.toml`) listing, per machine option, the accepted SHA-1s,
//! preferred first. This module reads those files from the machine adapter
//! folders, asks RomM for its firmware list (`GET /api/firmware`, which carries
//! each file's `sha1_hash`), downloads the winners through the normal RomM
//! cache and checks the downloaded bytes against the hash before they reach a
//! machine. A firmware chosen by id instead is `--rom romm:fw/<id>`, which
//! needs none of this.
//!
//! An entry may also name where the firmware is published (`url`, the
//! `archive_sha1` of that zip and the `entry` inside it): EmuTOS for the Atari
//! ST, free firmware a machine needs without a RomM server. Such a file is
//! downloaded, checked against both hashes and kept in the cache folder
//! (`<cache>/firmware/<sha1>.bin`, verified again on every use), so a later run
//! needs no network. Without a `url` the entry names a zip that only a RomM
//! server holds (the 32X boot programs). Lookup order per option: the cache,
//! the file on RomM, the zip on RomM, the URL.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;

use adapter_api::{BinaryBlob, DebugValue, MachineOptionInfo, MachineOptionKind};
use serde::Deserialize;
use sha1::{Digest, Sha1};

use crate::romm::{self, Item, RemoteFirmware};

// ------------------------------------------------------------ the data

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FirmwareFile {
    #[serde(default)]
    rom: Vec<RawEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEntry {
    machines: Vec<String>,
    option: String,
    label: String,
    #[serde(default)]
    sha1: Vec<String>,
    #[serde(default)]
    parts: Vec<String>,
    #[serde(default)]
    when: BTreeMap<String, String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    archive_sha1: Option<String>,
    #[serde(default)]
    entry: Option<String>,
}

/// A zip with SHA-1 `archive_sha1` that holds the firmware as `entry`: published at `url`, or on a RomM server only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrlSource {
    pub url: Option<String>,
    pub archive_sha1: String,
    pub entry: String,
}

/// Downloads a URL's body (the HTTP client in production, a fake in tests).
pub trait Fetcher {
    fn get(&self, url: &str) -> Result<Vec<u8>, String>;
}

/// The largest download or zip entry accepted.
const MAX_DOWNLOAD: u64 = 64 << 20;

struct HttpFetcher;

impl Fetcher for HttpFetcher {
    fn get(&self, url: &str) -> Result<Vec<u8>, String> {
        #[cfg(not(feature = "network"))]
        return Err(format!("{url}: this program does not download"));
        #[cfg(feature = "network")]
        {
            let client = file_loader::proxy::apply(reqwest::blocking::Client::builder())?
                .timeout(std::time::Duration::from_secs(120))
                .build()
                .map_err(|e| e.to_string())?;
            let response = client.get(url).send().map_err(|e| e.to_string())?;
            if !response.status().is_success() {
                return Err(format!("HTTP {}", response.status()));
            }
            if response.content_length().is_some_and(|n| n > MAX_DOWNLOAD) {
                return Err(format!("larger than {} MiB", MAX_DOWNLOAD >> 20));
            }
            let mut body = Vec::new();
            response
                .take(MAX_DOWNLOAD + 1)
                .read_to_end(&mut body)
                .map_err(|e| e.to_string())?;
            if body.len() as u64 > MAX_DOWNLOAD {
                return Err(format!("larger than {} MiB", MAX_DOWNLOAD >> 20));
            }
            Ok(body)
        }
    }
}

/// What an entry accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wants {
    /// Any one of these single-file dumps, preferred first.
    Any(Vec<String>),
    /// These files, in this order, joined into one image.
    Parts(Vec<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub machines: Vec<String>,
    pub option: String,
    pub label: String,
    pub wants: Wants,
    pub when: BTreeMap<String, String>,
    pub source: Option<UrlSource>,
}

fn clean_hash(hash: &str, origin: &str, label: &str) -> Result<String, String> {
    let hash = hash.trim().to_ascii_lowercase();
    if hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(hash)
    } else {
        Err(format!(
            "{origin}: \"{label}\": \"{hash}\" is not a SHA-1 (40 hex digits)"
        ))
    }
}

/// Parses one `firmware.toml`; `origin` names it in errors.
pub fn parse(text: &str, origin: &str) -> Result<Vec<Entry>, String> {
    let file: FirmwareFile = toml::from_str(text).map_err(|e| format!("{origin}: {e}"))?;
    file.rom
        .into_iter()
        .map(|raw| {
            let hashes = |list: Vec<String>| -> Result<Vec<String>, String> {
                list.iter()
                    .map(|h| clean_hash(h, origin, &raw.label))
                    .collect()
            };
            if raw.machines.is_empty() {
                return Err(format!("{origin}: \"{}\" lists no machines", raw.label));
            }
            let wants = match (raw.sha1.is_empty(), raw.parts.is_empty()) {
                (false, true) => Wants::Any(hashes(raw.sha1.clone())?),
                (true, false) => Wants::Parts(hashes(raw.parts.clone())?),
                _ => {
                    return Err(format!(
                        "{origin}: \"{}\" needs exactly one of sha1 = [...] or parts = [...]",
                        raw.label
                    ));
                }
            };
            let source = match (raw.url, raw.archive_sha1, raw.entry) {
                (None, None, None) => None,
                (url, Some(archive_sha1), Some(entry)) => {
                    if !matches!(&wants, Wants::Any(h) if h.len() == 1) {
                        return Err(format!(
                            "{origin}: \"{}\" with a zip needs exactly one sha1 (the file inside the zip)",
                            raw.label
                        ));
                    }
                    Some(UrlSource {
                        url,
                        archive_sha1: clean_hash(&archive_sha1, origin, &raw.label)?,
                        entry,
                    })
                }
                _ => {
                    return Err(format!(
                        "{origin}: \"{}\" needs all of url, archive_sha1 and entry, the last two, or none",
                        raw.label
                    ));
                }
            };
            Ok(Entry {
                machines: raw.machines,
                option: raw.option,
                label: raw.label,
                wants,
                when: raw.when,
                source,
            })
        })
        .collect()
}

/// The folders searched for extra `firmware.toml` / `*.firmware.toml` files of the user's own: next to the program
/// and the working directory. (The ones that ship with the machines are built into the program.)
pub fn extra_search_dirs() -> Vec<PathBuf> {
    if cfg!(test) {
        return Vec::new();
    }
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        dirs.push(dir.to_path_buf());
    }
    dirs.push(PathBuf::from("."));
    // The program's own folder is often the working directory too: search it once.
    let mut seen = Vec::new();
    dirs.retain(|d| {
        let key = d.canonicalize().unwrap_or_else(|_| d.clone());
        if seen.contains(&key) {
            false
        } else {
            seen.push(key);
            true
        }
    });
    dirs
}

/// Whether the file option `option` of `machine` holds the machine's own ROM and not a game: `--rom` is the one on a home
/// computer and the other on a console. A built-in firmware table names the first kind.
pub fn is_system_rom(machine: &str, option: &str) -> bool {
    crate::adapters::firmware_manifests()
        .iter()
        .filter_map(|(origin, text)| parse(text, origin).ok())
        .flatten()
        .any(|e| e.option == option && e.machines.iter().any(|m| m == machine))
}

/// The firmware tables built into the program, then any `*.firmware.toml` / `firmware.toml` the user put in a search
/// folder, entries in file-name order. Unreadable or invalid files are returned as warnings, not failures.
pub fn discover() -> (Vec<Entry>, Vec<String>, Vec<String>) {
    let (mut entries, mut warnings, mut searched) = (Vec::new(), Vec::new(), Vec::new());
    for (origin, text) in crate::adapters::firmware_manifests() {
        match parse(text, origin) {
            Ok(found) => entries.extend(found),
            Err(e) => warnings.push(e),
        }
    }
    searched.push("built in".to_string());
    let mut files = Vec::new();
    for dir in extra_search_dirs() {
        searched.push(dir.display().to_string());
        let Ok(read) = fs::read_dir(&dir) else {
            continue;
        };
        for item in read.flatten() {
            let path = item.path();
            let name = item.file_name().to_string_lossy().to_ascii_lowercase();
            if name == "firmware.toml" || name.ends_with(".firmware.toml") {
                files.push(path);
            }
        }
    }
    files.sort_by_key(|p| p.file_name().map(std::ffi::OsStr::to_os_string));
    files.dedup();
    for path in files {
        let origin = path.display().to_string();
        match fs::read_to_string(&path)
            .map_err(|e| format!("{origin}: {e}"))
            .and_then(|text| parse(&text, &origin))
        {
            Ok(found) => entries.extend(found),
            Err(e) => warnings.push(e),
        }
    }
    (entries, warnings, searched)
}

// ------------------------------------------------------------ matching

/// `value` as the text a `when = { key = "..." }` condition is compared with.
fn value_text(value: &DebugValue) -> String {
    match value {
        DebugValue::Bool(v) => v.to_string(),
        DebugValue::U64(v) => v.to_string(),
        DebugValue::I64(v) => v.to_string(),
        DebugValue::Text(v) => v.clone(),
        DebugValue::Bytes(v) => format!("{}B", v.len()),
    }
}

fn applies(
    entry: &Entry,
    machine: &str,
    option: &str,
    values: &HashMap<String, DebugValue>,
) -> bool {
    entry.option == option
        && entry.machines.iter().any(|m| m == machine)
        && entry
            .when
            .iter()
            .all(|(key, wanted)| values.get(key).is_some_and(|v| value_text(v) == *wanted))
}

/// The remote firmware that satisfies `wants`, in the order the files are
/// to be used (one for `Any`, one per part for `Parts`).
fn find<'a>(
    wants: &Wants,
    remote: &'a [RemoteFirmware],
) -> Option<Vec<(&'a RemoteFirmware, String)>> {
    let by_hash = |hash: &str| remote.iter().find(|f| f.sha1 == hash);
    match wants {
        Wants::Any(hashes) => hashes
            .iter()
            .find_map(|h| by_hash(h).map(|f| vec![(f, h.clone())])),
        Wants::Parts(hashes) => hashes
            .iter()
            .map(|h| by_hash(h).map(|f| (f, h.clone())))
            .collect(),
    }
}

/// The entry that matched and the files to fetch, each with the SHA-1 it must have.
#[cfg(test)]
type Match<'a> = (&'a Entry, Vec<(&'a RemoteFirmware, String)>);

/// One option's outcome (the RomM-only matching rules `fill_from` follows; kept for their tests).
#[cfg(test)]
#[derive(Debug)]
pub struct Planned<'a> {
    pub required: bool,
    /// The entry that matched and the files to fetch (with the SHA-1 each must have), or the labels tried.
    pub found: Result<Match<'a>, Vec<String>>,
}

#[cfg(test)]
/// For every `File` option without a value that has an applicable entry, what
/// the server can supply. Options no entry applies to (a drive ROM without
/// `--true-drive`) are left alone.
pub fn plan<'a>(
    entries: &'a [Entry],
    machine: &str,
    declared: &[MachineOptionInfo],
    values: &HashMap<String, DebugValue>,
    have: &HashSet<String>,
    remote: &'a [RemoteFirmware],
) -> Vec<Planned<'a>> {
    let mut planned = Vec::new();
    for info in declared {
        if info.kind != MachineOptionKind::File || have.contains(&info.key) {
            continue;
        }
        let applicable: Vec<&Entry> = entries
            .iter()
            .filter(|e| applies(e, machine, &info.key, values))
            .collect();
        if applicable.is_empty() {
            continue;
        }
        let found = applicable
            .iter()
            .find_map(|e| find(&e.wants, remote).map(|files| (*e, files)))
            .ok_or_else(|| applicable.iter().map(|e| e.label.clone()).collect());
        planned.push(Planned {
            required: info.required,
            found,
        });
    }
    planned
}

fn sha1_hex(bytes: &[u8]) -> String {
    Sha1::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Downloads (or reuses from the cache) the files of one match, checks each
/// against the hash it was chosen by, and joins them.
fn realize(files: &[(&RemoteFirmware, String)]) -> Result<Vec<u8>, String> {
    let mut image = Vec::new();
    for (firmware, expected) in files {
        let path = romm::fetch(Item::Firmware(firmware.id))?;
        let bytes = fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let actual = sha1_hex(&bytes);
        if actual != *expected {
            return Err(format!(
                "romm:fw/{} ({}) has SHA-1 {actual} but the server listed {expected}; \
                 `{} cache remove romm:fw/{}` drops the cached copy",
                firmware.id,
                firmware.name,
                crate::program::name(),
                firmware.id
            ));
        }
        image.extend_from_slice(&bytes);
    }
    Ok(image)
}

/// Whether `entry` names a file option the machine does not declare -- the
/// toml and the adapter disagree on a key, so the entry could never apply.
fn names_undeclared_option(entry: &Entry, declared: &[MachineOptionInfo]) -> bool {
    !declared
        .iter()
        .any(|i| i.kind == MachineOptionKind::File && i.key == entry.option)
}

/// The declared file option keys, for messages.
fn declared_file_keys(declared: &[MachineOptionInfo]) -> String {
    let keys: Vec<&str> = declared
        .iter()
        .filter(|i| i.kind == MachineOptionKind::File)
        .map(|i| i.key.as_str())
        .collect();
    keys.join(", ")
}

/// The verified cached copy of the file with SHA-1 `sha1`. A copy that does not
/// hash to its name is removed (and fetched again by the caller).
fn cached(cache: &std::path::Path, sha1: &str) -> Option<Vec<u8>> {
    let path = cache.join(format!("{sha1}.bin"));
    let bytes = fs::read(&path).ok()?;
    if sha1_hex(&bytes) == sha1 {
        return Some(bytes);
    }
    eprintln!(
        "firmware: the cached {} does not hash to its name; removed, fetching again",
        path.display()
    );
    let _ = fs::remove_file(&path);
    None
}

/// Stores `bytes` as `<sha1>.bin` (written aside, then renamed into place).
fn store(cache: &std::path::Path, sha1: &str, bytes: &[u8]) {
    let path = cache.join(format!("{sha1}.bin"));
    let partial = cache.join(format!("{sha1}.part"));
    let result = fs::create_dir_all(cache)
        .and_then(|()| fs::write(&partial, bytes))
        .and_then(|()| fs::rename(&partial, &path));
    if let Err(e) = result {
        eprintln!("firmware: cannot cache {}: {e}", path.display());
    }
}

/// The first bytes of a 7z archive (RomM stores some consoles' BIOS files that way).
const SEVEN_Z: &[u8] = b"7z\xbc\xaf\x27\x1c";

/// `entry` of a 7z `archive`, held in memory.
fn entry_of_7z(archive: &[u8], origin: &str, entry: &str) -> Result<Vec<u8>, String> {
    let bad = |e| format!("{origin} looks like 7z but could not be read: {e}");
    let mut reader = sevenz_rust2::ArchiveReader::new_with_memory_limit(
        std::io::Cursor::new(archive),
        sevenz_rust2::Password::empty(),
        256 * 1024,
    )
    .map_err(bad)?;
    let total = reader
        .archive()
        .files
        .iter()
        .try_fold(0u64, |sum, f| sum.checked_add(f.size()));
    if total.is_none_or(|total| total > MAX_DOWNLOAD) {
        return Err(format!("{origin}: larger than {} MiB", MAX_DOWNLOAD >> 20));
    }
    reader.read_file(entry).map_err(bad)
}

/// Takes `source.entry` out of the zip or 7z `archive`, which came from `origin`; the archive and the file must have the
/// pinned SHA-1s.
fn unpack(
    archive: Vec<u8>,
    origin: &str,
    source: &UrlSource,
    want: &str,
) -> Result<Vec<u8>, String> {
    let actual = sha1_hex(&archive);
    if actual != source.archive_sha1 {
        return Err(format!(
            "{origin} has SHA-1 {actual} but firmware.toml pins {}",
            source.archive_sha1
        ));
    }
    let bytes = if archive.starts_with(SEVEN_Z) {
        entry_of_7z(&archive, origin, &source.entry)?
    } else {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(archive))
            .map_err(|e| format!("{origin}: not a zip: {e}"))?;
        let file = zip
            .by_name(&source.entry)
            .map_err(|e| format!("{origin}: no {}: {e}", source.entry))?;
        if file.size() > MAX_DOWNLOAD {
            return Err(format!(
                "{origin}#{}: larger than {} MiB",
                source.entry,
                MAX_DOWNLOAD >> 20
            ));
        }
        let mut bytes = Vec::new();
        file.take(MAX_DOWNLOAD)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("{origin}#{}: {e}", source.entry))?;
        bytes
    };
    let actual = sha1_hex(&bytes);
    if actual != want {
        return Err(format!(
            "{origin}#{} has SHA-1 {actual} but firmware.toml pins {want}",
            source.entry
        ));
    }
    Ok(bytes)
}

/// The zip of `entry`, when the server holds it.
fn find_zip<'a>(
    entry: &Entry,
    remote: &'a [RemoteFirmware],
) -> Option<(&'a RemoteFirmware, String)> {
    let hash = &entry.source.as_ref()?.archive_sha1;
    let file = remote.iter().find(|f| f.sha1 == *hash)?;
    Some((file, hash.clone()))
}

/// The image `entry` yields from the cache, RomM or its URL, in that order.
fn obtain(
    entry: &Entry,
    remote: &[RemoteFirmware],
    fetcher: &dyn Fetcher,
    cache: &std::path::Path,
) -> Result<Option<Vec<u8>>, String> {
    if let Wants::Any(hashes) = &entry.wants
        && let Some(bytes) = hashes.iter().find_map(|h| cached(cache, h))
    {
        return Ok(Some(bytes));
    }
    if let Some(files) = find(&entry.wants, remote) {
        let bytes = realize(&files)?;
        if let [(_, hash)] = files.as_slice() {
            store(cache, hash, &bytes);
        }
        return Ok(Some(bytes));
    }
    let (Some(source), Wants::Any(hashes)) = (&entry.source, &entry.wants) else {
        return Ok(None);
    };
    let want = &hashes[0];
    let bytes = if let Some(file) = find_zip(entry, remote) {
        let origin = format!("romm:fw/{} ({})", file.0.id, file.0.name);
        unpack(realize(&[file])?, &origin, source, want)?
    } else if let Some(url) = &source.url {
        let archive = fetcher
            .get(url)
            .map_err(|e| format!("{url}: {e} (wanted SHA-1 {want})"))?;
        unpack(archive, url, source, want)?
    } else {
        return Ok(None);
    };
    store(cache, want, &bytes);
    Ok(Some(bytes))
}

/// The image an entry yields; `None` when nothing it accepts was found.
type Image = Result<Option<Vec<u8>>, String>;

/// Fills every `have`-less file option some entry applies to with what `obtain` yields for the entry. `region` is also a
/// `when` key (`when = { region = "ntsc" }`). Returns the images and, in words, the required options nothing satisfied.
fn fill_with(
    entries: &[Entry],
    machine: &str,
    region: &str,
    declared: &[MachineOptionInfo],
    values: &HashMap<String, DebugValue>,
    have: &HashSet<String>,
    obtain: &dyn Fn(&Entry) -> Image,
) -> (Vec<BinaryBlob>, Vec<String>) {
    let mut values = values.clone();
    values
        .entry("region".to_string())
        .or_insert_with(|| DebugValue::Text(region.to_string()));
    let mut blobs = Vec::new();
    let mut missing = Vec::new();
    for info in declared {
        if info.kind != MachineOptionKind::File || have.contains(&info.key) {
            continue;
        }
        let mut applicable: Vec<&Entry> = entries
            .iter()
            .filter(|e| applies(e, machine, &info.key, &values))
            .collect();
        // a national image replaces the general ones: never fall back to them
        if applicable.iter().any(|e| e.when.contains_key("country")) {
            applicable.retain(|e| e.when.contains_key("country"));
        }
        if applicable.is_empty() {
            continue;
        }
        let mut problems = Vec::new();
        let mut found = None;
        for entry in &applicable {
            match obtain(entry) {
                Ok(Some(bytes)) => {
                    found = Some((entry.label.clone(), bytes));
                    break;
                }
                Ok(None) => {}
                Err(e) => problems.push(format!("{}: {e}", entry.label)),
            }
        }
        match found {
            Some((label, bytes)) => {
                eprintln!("firmware: {} <- {label}", info.key);
                blobs.push(BinaryBlob {
                    key: info.key.clone(),
                    bytes,
                });
            }
            None => {
                let wanted: Vec<String> = applicable.iter().map(|e| e.label.clone()).collect();
                let detail = if problems.is_empty() {
                    String::new()
                } else {
                    format!(" [{}]", problems.join("; "))
                };
                let text = format!("{} (wanted: {}){detail}", info.key, wanted.join("; "));
                if info.required {
                    missing.push(text);
                } else {
                    eprintln!("firmware: nothing found for {text}");
                }
            }
        }
    }
    (blobs, missing)
}

/// `--firmware auto` with its inputs given: fills every `have`-less file option
/// some entry applies to. `region` is also a `when` key (`when = { region = "ntsc" }`).
#[allow(clippy::too_many_arguments)]
pub fn fill_from(
    entries: &[Entry],
    machine: &str,
    region: &str,
    declared: &[MachineOptionInfo],
    values: &HashMap<String, DebugValue>,
    have: &HashSet<String>,
    remote: &[RemoteFirmware],
    fetcher: &dyn Fetcher,
    cache: &std::path::Path,
) -> Result<Vec<BinaryBlob>, String> {
    let (blobs, missing) = fill_with(entries, machine, region, declared, values, have, &|entry| {
        obtain(entry, remote, fetcher, cache)
    });
    if missing.is_empty() {
        Ok(blobs)
    } else {
        Err(format!(
            "--firmware auto: no firmware with a matching SHA-1 for: {}\n\
             see `{} romm match {machine}`; or name a file with --<option> romm:fw/<id>",
            missing.join(", "),
            crate::program::name()
        ))
    }
}

/// The firmware files in a player's own folders, found by what they hold and not by their names.
pub struct LocalFirmware {
    /// SHA-1 to file, of every file whose size is that of a known dump.
    files: HashMap<String, PathBuf>,
    /// The archives seen, and their SHA-1s once one is asked for: a frontend's folder can hold thousands.
    archives: Vec<PathBuf>,
    hashed_archives: std::cell::OnceCell<HashMap<String, PathBuf>>,
    cache: Option<PathBuf>,
}

/// How many folders deep a firmware folder is searched: a frontend's system folder keeps one folder per core.
const LOCAL_DEPTH: u32 = 4;
/// The largest archive looked at; the ones `firmware.toml` pins are far smaller.
const LOCAL_ARCHIVE: u64 = 4 << 20;

impl LocalFirmware {
    /// Looks through `dirs` for firmware of `machine`. `cache` is where `--firmware auto` keeps its images; it is only read.
    pub fn scan(machine: &str, dirs: &[PathBuf], cache: Option<PathBuf>) -> Result<Self, String> {
        let sizes: HashSet<u64> = crate::firmware_list::registry()?
            .iter()
            .filter(|f| f.machines.iter().any(|m| m == machine))
            .map(|f| f.size)
            .collect();
        let mut found = LocalFirmware {
            files: HashMap::new(),
            archives: Vec::new(),
            hashed_archives: std::cell::OnceCell::new(),
            cache,
        };
        for dir in dirs {
            found.walk(dir, &sizes, LOCAL_DEPTH);
        }
        Ok(found)
    }

    fn walk(&mut self, dir: &std::path::Path, sizes: &HashSet<u64>, depth: u32) {
        let Ok(read) = fs::read_dir(dir) else {
            return;
        };
        let mut items: Vec<_> = read.flatten().map(|e| (e.path(), e.metadata())).collect();
        items.sort_by(|a, b| a.0.cmp(&b.0));
        for (path, meta) in items {
            let Ok(meta) = meta else {
                continue;
            };
            if meta.is_dir() {
                if depth > 1 {
                    self.walk(&path, sizes, depth - 1);
                }
                continue;
            }
            let archive = path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("zip") || e.eq_ignore_ascii_case("7z"));
            if archive && meta.len() <= LOCAL_ARCHIVE {
                self.archives.push(path);
            } else if sizes.contains(&meta.len())
                && let Ok(bytes) = fs::read(&path)
            {
                self.files.entry(sha1_hex(&bytes)).or_insert(path);
            }
        }
    }

    fn get(&self, sha1: &str) -> Option<Vec<u8>> {
        let cached = self.cache.iter().map(|c| c.join(format!("{sha1}.bin")));
        // hashed again: a file can change after the scan, and nothing vouches for the cache
        self.files
            .get(sha1)
            .cloned()
            .into_iter()
            .chain(cached)
            .find_map(|path| fs::read(path).ok().filter(|b| sha1_hex(b) == sha1))
    }

    fn archive(&self, sha1: &str) -> Option<Vec<u8>> {
        let hashed = self.hashed_archives.get_or_init(|| {
            let hash = |path: &PathBuf| Some((sha1_hex(&fs::read(path).ok()?), path.clone()));
            self.archives.iter().filter_map(hash).collect()
        });
        let bytes = fs::read(hashed.get(sha1)?).ok()?;
        (sha1_hex(&bytes) == sha1).then_some(bytes)
    }

    fn obtain(&self, entry: &Entry) -> Result<Option<Vec<u8>>, String> {
        let hashes = match &entry.wants {
            Wants::Parts(hashes) => {
                let parts: Option<Vec<_>> = hashes.iter().map(|h| self.get(h)).collect();
                return Ok(parts.map(|p| p.concat()));
            }
            Wants::Any(hashes) => hashes,
        };
        if let Some(bytes) = hashes.iter().find_map(|h| self.get(h)) {
            return Ok(Some(bytes));
        }
        match &entry.source {
            Some(source) => match self.archive(&source.archive_sha1) {
                Some(archive) => unpack(archive, &entry.label, source, &hashes[0]).map(Some),
                None => Ok(None),
            },
            None => Ok(None),
        }
    }

    /// Fills the file options of `machine` that `have` does not name from the files found, by the firmware lists built into
    /// the program. No network. Returns the images and, in words, the required options nothing satisfied.
    pub fn fill(
        &self,
        machine: &str,
        region: &str,
        declared: &[MachineOptionInfo],
        values: &HashMap<String, DebugValue>,
        have: &HashSet<String>,
    ) -> (Vec<BinaryBlob>, Vec<String>) {
        let entries: Vec<Entry> = crate::adapters::firmware_manifests()
            .iter()
            .filter_map(|(origin, text)| parse(text, origin).ok())
            .flatten()
            .collect();
        fill_with(
            &entries,
            machine,
            region,
            declared,
            values,
            have,
            &|entry| self.obtain(entry),
        )
    }
}

/// `--firmware auto`: fills `have`-less file options from the cache, RomM or the
/// published URL. Returns the blobs to add to the machine's ROMs; required options
/// nothing satisfied are one error, worded for the user.
pub fn auto_fill(
    machine: &str,
    region: &str,
    declared: &[MachineOptionInfo],
    values: &HashMap<String, DebugValue>,
    have: &HashSet<String>,
) -> Result<Vec<BinaryBlob>, String> {
    let (entries, warnings, _) = discover();
    for warning in warnings {
        eprintln!("firmware: {warning}");
    }
    let mine: Vec<&Entry> = entries
        .iter()
        .filter(|e| e.machines.iter().any(|m| m == machine))
        .collect();
    // no list names this machine: nothing to fill; a required file is still reported as missing
    if mine.is_empty() {
        return Ok(Vec::new());
    }
    for entry in &mine {
        if names_undeclared_option(entry, declared) {
            eprintln!(
                "firmware: \"{}\" names option \"{}\", which {machine} does not declare (file options: {}); fix the firmware.toml",
                entry.label,
                entry.option,
                declared_file_keys(declared)
            );
        }
    }
    let remote = match romm::firmware_index() {
        Ok(remote) => remote,
        Err(e) if mine.iter().any(|e| e.source.is_some()) => {
            eprintln!("firmware: no RomM server ({e}); using the cache and the published URLs");
            Vec::new()
        }
        Err(e) => return Err(e),
    };
    let cache = romm::cache_root()?.join("firmware");
    fill_from(
        &entries,
        machine,
        region,
        declared,
        values,
        have,
        &remote,
        &HttpFetcher,
        &cache,
    )
}

// ----------------------------------------------------------- the verb

/// `retroclawd romm match [<machine>]`: each firmware.toml entry and what the
/// server has for it.
pub fn print_matches(machine: Option<&str>, out: &mut impl Write) -> Result<(), String> {
    let (entries, warnings, searched) = discover();
    for warning in warnings {
        eprintln!("firmware: {warning}");
    }
    if entries.is_empty() {
        return Err(format!(
            "no firmware table found (searched {})",
            searched.join(", ")
        ));
    }
    let remote = romm::firmware_index()?;
    let profiles = crate::adapter_bridge::startup_report()
        .map(|r| r.profiles)
        .unwrap_or_default();
    let mut rows = Vec::new();
    for entry in &entries {
        for id in &entry.machines {
            if machine.is_some_and(|m| m != id) {
                continue;
            }
            let wanted = if entry.when.is_empty() {
                entry.label.clone()
            } else {
                let cond: Vec<String> =
                    entry.when.iter().map(|(k, v)| format!("{k}={v}")).collect();
                format!("{} [{}]", entry.label, cond.join(", "))
            };
            let declared = profiles
                .iter()
                .find(|p| p.machine_id == *id)
                .map(|p| p.options.as_slice());
            let files =
                find(&entry.wants, &remote).or_else(|| find_zip(entry, &remote).map(|f| vec![f]));
            let status = match files {
                _ if declared.is_some_and(|d| names_undeclared_option(entry, d)) => format!(
                    "OPTION NOT DECLARED by the adapter (file options: {})",
                    declared_file_keys(declared.unwrap_or_default())
                ),
                Some(files) => files
                    .iter()
                    .map(|(f, _)| format!("{} {}", f.id, f.name))
                    .collect::<Vec<_>>()
                    .join(" + "),
                None => "not on the server".to_string(),
            };
            rows.push(vec![id.clone(), entry.option.clone(), wanted, status]);
        }
    }
    if rows.is_empty() {
        return Err(format!(
            "no firmware.toml entry for machine \"{}\"",
            machine.unwrap_or("")
        ));
    }
    write!(
        out,
        "{}",
        romm::table(
            &["MACHINE", "OPTION", "WANTED", "ROMM FIRMWARE"],
            &[romm::Align::Left; 4],
            &rows
        )
    )
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const H1: &str = "5ea7c2b824672e914525d1d5c419d71b84a426a2";
    const H2: &str = "16375d42ea109b47edded7a16028de7fdb3013a1";

    fn remote(id: u64, name: &str, sha1: &str) -> RemoteFirmware {
        RemoteFirmware {
            id,
            name: name.to_string(),
            sha1: sha1.to_string(),
        }
    }

    fn file_option(key: &str, required: bool) -> MachineOptionInfo {
        MachineOptionInfo {
            key: key.to_string(),
            flag: key.replace('_', "-"),
            short: None,
            kind: MachineOptionKind::File,
            default: None,
            required,
            description: String::new(),
        }
    }

    fn entry_for(option: &str) -> Entry {
        Entry {
            machines: vec!["commodore-c64".into()],
            option: option.into(),
            label: "C64 KERNAL".into(),
            wants: Wants::Any(vec![H1.into()]),
            when: BTreeMap::new(),
            source: None,
        }
    }

    #[test]
    fn a_machine_no_firmware_list_names_has_nothing_to_fill() {
        // A global `[romm] firmware = "auto"` must not stop a machine that needs none.
        let declared = [file_option("rom", false)];
        let blobs = auto_fill(
            "a-machine-without-firmware",
            "pal",
            &declared,
            &HashMap::new(),
            &HashSet::new(),
        );
        assert!(blobs.expect("not an error").is_empty());
    }

    #[test]
    fn an_entry_must_name_a_declared_file_option() {
        // The commodore adapters declare `kernal`; a manifest saying `rom_kernal`
        // never matched anything.
        let declared = [file_option("kernal", true), file_option("rom_1541", false)];
        assert!(!names_undeclared_option(&entry_for("kernal"), &declared));
        assert!(names_undeclared_option(&entry_for("rom_kernal"), &declared));
        assert_eq!(declared_file_keys(&declared), "kernal, rom_1541");
        // A non-file option of that name does not count.
        let mut text = file_option("kernal", false);
        text.kind = MachineOptionKind::Text;
        assert!(names_undeclared_option(&entry_for("kernal"), &[text]));
    }

    const TOML: &str = r#"
[[rom]]
machines = ["sinclair-zx-spectrum"]
option = "rom"
label = "48K ROM"
sha1 = ["5EA7C2B824672E914525D1D5C419D71B84A426A2", "16375d42ea109b47edded7a16028de7fdb3013a1"]

[[rom]]
machines = ["commodore-c64", "commodore-c128"]
option = "rom_1541"
label = "1581 DOS"
when = { true_drive = "true", drive_type = "1581" }
sha1 = ["01228eae6f066bd9b7b2b6a7fa3f667e41dad393"]
"#;

    #[test]
    fn a_firmware_file_parses_and_normalizes_hashes() {
        let entries = parse(TOML, "test").unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].wants, Wants::Any(vec![H1.into(), H2.into()]));
        assert_eq!(entries[1].when["drive_type"], "1581");
    }

    #[test]
    fn bad_files_are_refused_with_the_file_named() {
        let err = parse(
            "[[rom]]\nmachines=[\"x\"]\noption=\"rom\"\nlabel=\"L\"\nsha1=[\"abc\"]",
            "f.toml",
        )
        .unwrap_err();
        assert!(
            err.contains("f.toml") && err.contains("not a SHA-1"),
            "{err}"
        );
        let err = parse(
            "[[rom]]\nmachines=[\"x\"]\noption=\"rom\"\nlabel=\"L\"",
            "f.toml",
        )
        .unwrap_err();
        assert!(err.contains("exactly one of"), "{err}");
        assert!(parse("[[rom]]\nbogus=1", "f.toml").is_err());
    }

    #[test]
    fn the_preferred_hash_wins_over_a_later_one() {
        let entries = parse(TOML, "t").unwrap();
        let both = [remote(9, "other.rom", H2), remote(4, "48.rom", H1)];
        let declared = [file_option("rom", true)];
        let planned = plan(
            &entries,
            "sinclair-zx-spectrum",
            &declared,
            &HashMap::new(),
            &HashSet::new(),
            &both,
        );
        let (entry, files) = planned[0].found.as_ref().unwrap();
        assert_eq!(entry.label, "48K ROM");
        assert_eq!(files[0].0.id, 4);
    }

    #[test]
    fn options_with_a_value_or_without_an_applicable_entry_are_skipped() {
        let entries = parse(TOML, "t").unwrap();
        let declared = [file_option("rom", true), file_option("rom_1541", false)];
        let have: HashSet<String> = ["rom".to_string()].into();
        // `rom` is given; `rom_1541` has no applicable entry without --true-drive.
        assert!(
            plan(
                &entries,
                "sinclair-zx-spectrum",
                &declared,
                &HashMap::new(),
                &have,
                &[]
            )
            .is_empty()
        );
        // Another machine's entries never apply.
        assert!(
            plan(
                &entries,
                "amstrad-cpc464",
                &declared,
                &HashMap::new(),
                &HashSet::new(),
                &[]
            )
            .is_empty()
        );
    }

    #[test]
    fn when_conditions_select_the_drive_rom() {
        let entries = parse(TOML, "t").unwrap();
        let declared = [file_option("rom_1541", false)];
        let dos = remote(3, "VC1581", "01228eae6f066bd9b7b2b6a7fa3f667e41dad393");
        let mut values = HashMap::new();
        values.insert("true_drive".to_string(), DebugValue::Bool(true));
        values.insert("drive_type".to_string(), DebugValue::Text("1571".into()));
        let none = plan(
            &entries,
            "commodore-c64",
            &declared,
            &values,
            &HashSet::new(),
            std::slice::from_ref(&dos),
        );
        assert!(none.is_empty(), "1571 selected, only a 1581 entry exists");
        values.insert("drive_type".to_string(), DebugValue::Text("1581".into()));
        let some = plan(
            &entries,
            "commodore-c64",
            &declared,
            &values,
            &HashSet::new(),
            std::slice::from_ref(&dos),
        );
        assert_eq!(some[0].found.as_ref().unwrap().1[0].0.id, 3);
    }

    /// The PC Engine CD's System Card follows `system_card` and `console` (machines/nec/firmware.toml).
    #[test]
    fn the_system_card_follows_system_card_and_console() {
        let entries = parse(include_str!("../../../machines/nec/firmware.toml"), "nec").unwrap();
        let declared = [file_option("rom_syscard", true)];
        let cards = [
            remote(
                267,
                "syscard1.pce",
                "a39a66da7de6ba94ab84d04eef7afeec7d4ee66a",
            ),
            remote(
                268,
                "syscard2.pce",
                "88da02e2503f7c32810f5d93a34849d470742b6d",
            ),
            remote(
                269,
                "syscard2u.pce",
                "2bea3dac98f84b2f2f469fa77ea720b8770d598d",
            ),
            remote(
                270,
                "syscard3.pce",
                "79f5ff55dd10187c7fd7b8daab0b3ffbd1f56a2c",
            ),
            remote(
                265,
                "syscard3u.pce",
                "d02611d99921986147c753df14c7349b31d71950",
            ),
        ];
        let pick = |card: &str, console: &str| {
            let mut values = HashMap::new();
            values.insert("system_card".to_string(), DebugValue::Text(card.into()));
            values.insert("console".to_string(), DebugValue::Text(console.into()));
            plan(
                &entries,
                "nec-pc-engine-cd",
                &declared,
                &values,
                &HashSet::new(),
                &cards,
            )
            .first()
            .and_then(|p| p.found.as_ref().ok().map(|f| f.1[0].0.id))
        };
        assert_eq!(pick("3", "pce"), Some(270));
        assert_eq!(pick("3", "tg16"), Some(265));
        assert_eq!(pick("2", "tg16"), Some(269));
        assert_eq!(pick("2", "pce"), Some(268));
        assert_eq!(pick("1", "pce"), Some(267));
        assert_eq!(
            pick("1", "tg16"),
            Some(267),
            "the Japanese card 1 serves either console"
        );
    }

    #[test]
    fn parts_need_every_file() {
        let wants = Wants::Parts(vec![H1.into(), H2.into()]);
        let only_first = [remote(1, "lo", H1)];
        assert!(find(&wants, &only_first).is_none());
        let both = [remote(2, "hi", H2), remote(1, "lo", H1)];
        let ids: Vec<u64> = find(&wants, &both)
            .unwrap()
            .iter()
            .map(|(f, _)| f.id)
            .collect();
        assert_eq!(ids, [1, 2], "in the order the entry lists them");
    }

    #[test]
    fn an_unmatched_required_option_names_what_was_wanted() {
        let entries = parse(TOML, "t").unwrap();
        let declared = [file_option("rom", true)];
        let planned = plan(
            &entries,
            "sinclair-zx-spectrum",
            &declared,
            &HashMap::new(),
            &HashSet::new(),
            &[],
        );
        assert_eq!(
            planned[0].found.as_ref().unwrap_err(),
            &["48K ROM".to_string()]
        );
        assert!(planned[0].required);
    }

    #[test]
    fn sha1_matches_a_known_digest() {
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
    }

    // ------------------------------------------------- URL sources

    /// A zip holding `name` with `bytes`, stored.
    fn zip_with(name: &str, bytes: &[u8]) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        let mut zip = zip::ZipWriter::new(&mut out);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zip.start_file(name, opts).unwrap();
        zip.write_all(bytes).unwrap();
        zip.finish().unwrap();
        out.into_inner()
    }

    struct FakeFetcher {
        body: Result<Vec<u8>, String>,
        calls: std::cell::Cell<u32>,
    }

    impl Fetcher for FakeFetcher {
        fn get(&self, _url: &str) -> Result<Vec<u8>, String> {
            self.calls.set(self.calls.get() + 1);
            self.body.clone()
        }
    }

    const ROM: &[u8] = b"pretend this is a TOS image";

    fn url_entry(region: &str, archive_sha1: &str, rom_sha1: &str) -> Entry {
        Entry {
            machines: vec!["atari-st".into()],
            option: "rom".into(),
            label: format!("EmuTOS ({region})"),
            wants: Wants::Any(vec![rom_sha1.into()]),
            when: BTreeMap::from([("region".to_string(), region.to_string())]),
            source: Some(UrlSource {
                url: Some(format!("https://example.invalid/emutos-{region}.zip")),
                archive_sha1: archive_sha1.into(),
                entry: format!("emutos/{region}.img"),
            }),
        }
    }

    fn fill(
        entries: &[Entry],
        region: &str,
        fetcher: &dyn Fetcher,
        cache: &std::path::Path,
    ) -> Result<Vec<BinaryBlob>, String> {
        fill_from(
            entries,
            "atari-st",
            region,
            &[file_option("rom", true)],
            &HashMap::new(),
            &HashSet::new(),
            &[],
            fetcher,
            cache,
        )
    }

    #[test]
    fn a_url_entry_parses_and_needs_all_three_fields() {
        let good = "[[rom]]
machines=[\"atari-st\"]
option=\"rom\"
label=\"E\"
sha1=[\"904ea9dc09ff8286f6e0272c12255dfe85beb17a\"]
            url=\"https://x/e.zip\"
archive_sha1=\"6f146a126065f0671a1df3d9a273c01f962e9d06\"
entry=\"e/uk.img\"
";
        let parsed = parse(good, "t").unwrap();
        assert_eq!(parsed[0].source.as_ref().unwrap().entry, "e/uk.img");
        let partial = "[[rom]]
machines=[\"atari-st\"]
option=\"rom\"
label=\"E\"
sha1=[\"904ea9dc09ff8286f6e0272c12255dfe85beb17a\"]
url=\"https://x/e.zip\"
";
        let err = parse(partial, "t").unwrap_err();
        assert!(err.contains("url, archive_sha1 and entry"), "{err}");
    }

    /// The 32X boot programs: the server lists the zips, not the files inside.
    #[test]
    fn a_zip_on_the_server_is_found_by_its_own_hash() {
        let mut entry = url_entry("pal", H1, H2);
        entry.source.as_mut().unwrap().url = None;
        let zips = [remote(1, "other.zip", H2), remote(7, "bios.zip", H1)];
        assert_eq!(find_zip(&entry, &zips).unwrap().0.id, 7);
        assert!(find_zip(&entry, &zips[..1]).is_none());
        entry.source.as_mut().unwrap().entry = "a.bin".into();
        entry.source.as_mut().unwrap().archive_sha1 = sha1_hex(&zip_with("a.bin", ROM));
        let source = entry.source.as_ref().unwrap();
        let zip = zip_with("a.bin", ROM);
        assert_eq!(
            unpack(zip.clone(), "z", source, &sha1_hex(ROM)).unwrap(),
            ROM
        );
        assert!(unpack(zip, "z", source, H2).unwrap_err().contains(H2));
        // nothing to download it from, and no server: not found, and no error
        let cache = tempfile::tempdir().unwrap();
        let fetcher = FakeFetcher {
            body: Err("not asked".into()),
            calls: Default::default(),
        };
        assert_eq!(obtain(&entry, &[], &fetcher, cache.path()), Ok(None));
        assert_eq!(fetcher.calls.get(), 0);
    }

    #[test]
    fn a_url_source_downloads_verifies_and_caches() {
        let cache = tempfile::tempdir().unwrap();
        let zip = zip_with("emutos/pal.img", ROM);
        let entries = [url_entry("pal", &sha1_hex(&zip), &sha1_hex(ROM))];
        let fetcher = FakeFetcher {
            body: Ok(zip),
            calls: Default::default(),
        };
        let blobs = fill(&entries, "pal", &fetcher, cache.path()).unwrap();
        assert_eq!(blobs[0].bytes, ROM);
        assert_eq!(fetcher.calls.get(), 1);
        let again = fill(&entries, "pal", &fetcher, cache.path()).unwrap();
        assert_eq!(again[0].bytes, ROM);
        assert_eq!(fetcher.calls.get(), 1, "the second run uses the cache");
    }

    fn country_entries(se_zip: &[u8], uk_zip: &[u8]) -> [Entry; 2] {
        let uk = url_entry("pal", &sha1_hex(uk_zip), &sha1_hex(ROM));
        let mut se = url_entry("se", &sha1_hex(se_zip), &sha1_hex(SE_ROM));
        se.when = BTreeMap::from([("country".to_string(), "se".to_string())]);
        // the region entry is listed first: the order in the file must not decide
        [uk, se]
    }

    const SE_ROM: &[u8] = b"pretend this is the Swedish image";

    struct ByUrl {
        se: Vec<u8>,
        uk: Vec<u8>,
    }

    impl Fetcher for ByUrl {
        fn get(&self, url: &str) -> Result<Vec<u8>, String> {
            let se = url.ends_with("emutos-se.zip");
            Ok(if se { &self.se } else { &self.uk }.clone())
        }
    }

    fn fill_country(
        entries: &[Entry],
        country: Option<&str>,
        fetcher: &dyn Fetcher,
    ) -> Result<Vec<BinaryBlob>, String> {
        let cache = tempfile::tempdir().unwrap();
        let values = country
            .map(|c| ("country".to_string(), DebugValue::Text(c.to_string())))
            .into_iter()
            .collect();
        fill_from(
            entries,
            "atari-st",
            "pal",
            &[file_option("rom", true)],
            &values,
            &HashSet::new(),
            &[],
            fetcher,
            cache.path(),
        )
    }

    #[test]
    fn a_country_entry_beats_the_region_entry() {
        let se = zip_with("emutos/se.img", SE_ROM);
        let uk = zip_with("emutos/pal.img", ROM);
        let entries = country_entries(&se, &uk);
        // both downloads work, so only the choice of entry decides what comes back
        let fetcher = ByUrl { se, uk };
        let blobs = fill_country(&entries, Some("se"), &fetcher).unwrap();
        assert_eq!(blobs[0].bytes, SE_ROM);
    }

    #[test]
    fn without_a_country_the_region_entry_is_used() {
        let uk = zip_with("emutos/pal.img", ROM);
        let entries = country_entries(&zip_with("emutos/se.img", SE_ROM), &uk);
        let fetcher = FakeFetcher {
            body: Ok(uk),
            calls: Default::default(),
        };
        let blobs = fill_country(&entries, None, &fetcher).unwrap();
        assert_eq!(blobs[0].bytes, ROM);
    }

    #[test]
    fn a_country_image_that_cannot_be_fetched_is_an_error() {
        let entries = country_entries(
            &zip_with("emutos/se.img", SE_ROM),
            &zip_with("emutos/pal.img", ROM),
        );
        let fetcher = FakeFetcher {
            body: Err("offline".into()),
            calls: Default::default(),
        };
        let err = fill_country(&entries, Some("se"), &fetcher).unwrap_err();
        assert!(
            err.contains("EmuTOS (se)") && !err.contains("(pal)"),
            "{err}"
        );
    }

    #[test]
    fn a_wrong_archive_hash_is_refused() {
        let cache = tempfile::tempdir().unwrap();
        let zip = zip_with("emutos/pal.img", ROM);
        let entries = [url_entry("pal", H1, &sha1_hex(ROM))];
        let fetcher = FakeFetcher {
            body: Ok(zip),
            calls: Default::default(),
        };
        let err = fill(&entries, "pal", &fetcher, cache.path()).unwrap_err();
        assert!(err.contains("SHA-1") && err.contains(H1), "{err}");
    }

    #[test]
    fn a_wrong_entry_hash_is_refused() {
        let cache = tempfile::tempdir().unwrap();
        let zip = zip_with("emutos/pal.img", ROM);
        let entries = [url_entry("pal", &sha1_hex(&zip), H2)];
        let fetcher = FakeFetcher {
            body: Ok(zip),
            calls: Default::default(),
        };
        let err = fill(&entries, "pal", &fetcher, cache.path()).unwrap_err();
        assert!(err.contains(H2), "{err}");
    }

    #[test]
    fn a_tampered_cache_file_is_refused_and_refetched() {
        let cache = tempfile::tempdir().unwrap();
        let zip = zip_with("emutos/pal.img", ROM);
        let entries = [url_entry("pal", &sha1_hex(&zip), &sha1_hex(ROM))];
        let fetcher = FakeFetcher {
            body: Ok(zip),
            calls: Default::default(),
        };
        fill(&entries, "pal", &fetcher, cache.path()).unwrap();
        let cached = cache.path().join(format!("{}.bin", sha1_hex(ROM)));
        std::fs::write(&cached, b"tampered").unwrap();
        let blobs = fill(&entries, "pal", &fetcher, cache.path()).unwrap();
        assert_eq!(blobs[0].bytes, ROM);
        assert_eq!(fetcher.calls.get(), 2);
        assert_eq!(std::fs::read(&cached).unwrap(), ROM);
    }

    #[test]
    fn offline_with_no_cache_names_the_url_and_hash() {
        let cache = tempfile::tempdir().unwrap();
        let entries = [url_entry("pal", H1, H2)];
        let fetcher = FakeFetcher {
            body: Err("connection refused".into()),
            calls: Default::default(),
        };
        let err = fill(&entries, "pal", &fetcher, cache.path()).unwrap_err();
        assert!(
            err.contains("https://example.invalid/emutos-pal.zip"),
            "{err}"
        );
        assert!(
            err.contains(H2) && err.contains("connection refused"),
            "{err}"
        );
    }

    #[test]
    fn region_selects_the_ntsc_image() {
        let cache = tempfile::tempdir().unwrap();
        let pal_zip = zip_with("emutos/pal.img", b"pal");
        let ntsc_zip = zip_with("emutos/ntsc.img", b"ntsc");
        let entries = [
            url_entry("pal", &sha1_hex(&pal_zip), &sha1_hex(b"pal")),
            url_entry("ntsc", &sha1_hex(&ntsc_zip), &sha1_hex(b"ntsc")),
        ];
        let fetcher = FakeFetcher {
            body: Ok(ntsc_zip),
            calls: Default::default(),
        };
        let blobs = fill(&entries, "ntsc", &fetcher, cache.path()).unwrap();
        assert_eq!(blobs[0].bytes, b"ntsc");
    }

    #[test]
    fn local_firmware_is_found_by_content_in_subfolders_and_the_cache() {
        let dir = std::env::temp_dir().join(format!("rc-localfw-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("system/core")).unwrap();
        fs::create_dir_all(dir.join("cache")).unwrap();
        let (a, b, c) = (vec![1u8; 16], vec![2u8; 16], vec![3u8; 16]);
        fs::write(dir.join("system/any name.rom"), &a).unwrap();
        fs::write(dir.join("system/core/b.bin"), &b).unwrap();
        fs::write(dir.join("cache").join(format!("{}.bin", sha1_hex(&c))), &c).unwrap();
        // a damaged cache file is passed over and left alone
        let damaged = dir.join("cache").join(format!("{}.bin", "0".repeat(40)));
        fs::write(&damaged, b"x").unwrap();
        let mut local = LocalFirmware {
            files: HashMap::new(),
            archives: Vec::new(),
            hashed_archives: std::cell::OnceCell::new(),
            cache: Some(dir.join("cache")),
        };
        local.walk(&dir.join("system"), &HashSet::from([16]), LOCAL_DEPTH);
        let entry = |wants| Entry {
            wants,
            ..entry_for("rom")
        };
        let (ha, hb, hc) = (sha1_hex(&a), sha1_hex(&b), sha1_hex(&c));
        let parts = entry(Wants::Parts(vec![ha.clone(), hb]));
        assert_eq!(local.obtain(&parts).unwrap(), Some([a.clone(), b].concat()));
        let missing = "0".repeat(40);
        let any = entry(Wants::Any(vec![missing.clone(), hc]));
        assert_eq!(local.obtain(&any).unwrap(), Some(c));
        let lost = entry(Wants::Parts(vec![ha, missing]));
        assert_eq!(local.obtain(&lost).unwrap(), None);
        assert!(damaged.exists());
        fs::remove_dir_all(&dir).unwrap();
    }
}
