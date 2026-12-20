//! Just enough RomM to read `romm:<id>`: the same server settings, cache folder and cache layout as `rcd`
//! (`<cache>/romm/rom-<id>/<file>`), so a game downloaded by either program is found by the other.
//!
//! Settings: `ROMM_URL` / `ROMM_TOKEN` in the environment, else `[romm]` in `./retroclawd.toml`. The token is only
//! ever sent as a bearer header and is never printed.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use serde_json::Value;

fn cache_root() -> Result<PathBuf, String> {
    let env = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    env("RETROCLAWD_CACHE_DIR")
        .or_else(|| env("LOCALAPPDATA").map(|p| p.join("retroclawd").join("cache")))
        .or_else(|| env("XDG_CACHE_HOME").map(|p| p.join("retroclawd")))
        .or_else(|| env("HOME").map(|p| p.join(".cache").join("retroclawd")))
        .ok_or_else(|| "no cache folder: set RETROCLAWD_CACHE_DIR".to_string())
}

/// `romm:<id>` -> the id (`None` when `source` is not a RomM source).
pub fn parse_source(source: &str) -> Option<Result<u64, String>> {
    let rest = source.strip_prefix("romm:")?;
    Some(
        rest.parse()
            .map_err(|_| format!("\"{source}\" is not a RomM source (use romm:<id>)")),
    )
}

struct Client {
    http: reqwest::blocking::Client,
    base: reqwest::Url,
    token: String,
}

impl Client {
    fn new() -> Result<Self, String> {
        let from_file = fs::read_to_string("retroclawd.toml")
            .ok()
            .and_then(|text| app_config::parse(&text).ok())
            .map(|c| c.romm)
            .unwrap_or_default();
        let env = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        let url = env("ROMM_URL")
            .or(from_file.url)
            .ok_or("RomM is not configured: set ROMM_URL (or [romm] url in retroclawd.toml)")?;
        let token = env("ROMM_TOKEN")
            .or(from_file.token)
            .ok_or("RomM is not configured: set ROMM_TOKEN (or [romm] token in retroclawd.toml)")?;
        let mut base = reqwest::Url::parse(url.trim())
            .map_err(|e| format!("ROMM_URL is not a valid URL: {e}"))?;
        if base.cannot_be_a_base() || !matches!(base.scheme(), "http" | "https") {
            return Err("ROMM_URL must be an http:// or https:// URL".into());
        }
        if let Ok(mut segments) = base.path_segments_mut() {
            segments.pop_if_empty();
        }
        let http = reqwest::blocking::Client::builder()
            .build()
            .map_err(|e| format!("failed to initialize HTTP client: {e}"))?;
        Ok(Self { http, base, token })
    }

    fn get(&self, segments: &[&str]) -> Result<reqwest::blocking::Response, String> {
        let mut url = self.base.clone();
        if let Ok(mut path) = url.path_segments_mut() {
            path.extend(segments);
        }
        let shown = url.path().to_string();
        let response = self
            .http
            .get(url)
            .bearer_auth(&self.token)
            .send()
            .map_err(|e| format!("RomM request {shown} failed: {}", e.without_url()))?;
        let status = response.status();
        if status.is_success() {
            Ok(response)
        } else {
            Err(format!("RomM request {shown} failed: {status}"))
        }
    }
}

fn first_file(dir: &Path) -> Option<PathBuf> {
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| p.is_file() && p.extension().is_none_or(|e| e != "part"))
}

/// The cached copy of ROM `id`, downloaded first when missing or a different size than the server lists. Falls back
/// to a cached copy when the server cannot be reached.
pub fn fetch(id: u64) -> Result<PathBuf, String> {
    let dir = cache_root()?.join("romm").join(format!("rom-{id}"));
    let cached = first_file(&dir);
    let id_text = id.to_string();
    let online = Client::new().and_then(|client| {
        let body = client
            .get(&["api", "roms", &id_text])?
            .bytes()
            .map_err(|e| format!("RomM request failed: {}", e.without_url()))?;
        let meta: Value = serde_json::from_slice(&body)
            .map_err(|_| "RomM answered with something that is not JSON".to_string())?;
        Ok((client, meta))
    });
    let (client, meta) = match online {
        Ok(ok) => ok,
        Err(e) => return cached.ok_or(e),
    };
    let name = meta.get("fs_name").and_then(Value::as_str).unwrap_or("-");
    if !usable_file_name(name) {
        return Err(format!("romm:{id} has no usable file name on the server"));
    }
    let size = meta
        .get("fs_size_bytes")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let target = dir.join(name);
    if fs::metadata(&target).is_ok_and(|m| m.is_file() && (size == 0 || m.len() == size)) {
        return Ok(target);
    }
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    eprintln!("downloading romm:{id} ({name}) ...");
    let mut response = client.get(&["api", "roms", &id_text, "content", name])?;
    let part = target.with_extension("part");
    let mut file =
        fs::File::create(&part).map_err(|e| format!("cannot write {}: {e}", part.display()))?;
    let (mut received, mut buffer) = (0u64, vec![0u8; 64 * 1024]);
    loop {
        let n = response
            .read(&mut buffer)
            .map_err(|e| format!("download of romm:{id} was interrupted: {e}"))?;
        if n == 0 {
            break;
        }
        file.write_all(&buffer[..n])
            .map_err(|e| format!("cannot write {}: {e}", part.display()))?;
        received += n as u64;
    }
    drop(file);
    if size != 0 && received != size {
        let _ = fs::remove_file(&part);
        return Err(format!(
            "romm:{id} downloaded {received} bytes, the server lists {size}"
        ));
    }
    fs::rename(&part, &target).map_err(|e| format!("cannot move the download into place: {e}"))?;
    Ok(target)
}

/// A file name from the server is used as a name in the cache folder only if it is a plain single name: no separators, no
/// drive or stream marker (`:`), no control characters, not `.` or `..`, no Windows device name, no trailing dot or space.
fn usable_file_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit());
    !name.is_empty()
        && name != "-"
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_control)
        && !name.ends_with(['.', ' '])
        && !device
}
