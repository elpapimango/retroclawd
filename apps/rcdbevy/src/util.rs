//! ROM loading (file, zip, URL or `romm:<id>`), `--press` parsing and PNG output.

use crate::romm;

/// A scripted key press for `--press`.
pub struct ScriptedPress {
    pub frame: u64,
    pub key: String,
    pub frames: u64,
}

pub fn parse_press(text: &str) -> Result<ScriptedPress, String> {
    let mut parts = text.split(':');
    let bad = || format!("--press \"{text}\": expected FRAME:KEY[:FRAMES]");
    let frame = parts.next().and_then(|p| p.parse().ok()).ok_or_else(bad)?;
    let key = parts.next().ok_or_else(bad)?;
    let frames = parts
        .next()
        .map_or(Ok(3), |p| p.parse())
        .map_err(|_| bad())?;
    let key = if key.to_ascii_lowercase().starts_with("joy") {
        key.to_string()
    } else {
        format!("Joy1{key}")
    };
    Ok(ScriptedPress { frame, key, frames })
}

pub fn load_rom(source: &str) -> Result<Vec<u8>, String> {
    let path = match romm::parse_source(source) {
        Some(id) => romm::fetch(id?)?.to_string_lossy().into_owned(),
        None => source.to_string(),
    };
    let mut loader = file_loader::FileLoader::new(file_loader::LoaderConfig::default())?;
    Ok(loader.load_binary(&path)?.bytes)
}

pub fn write_png(
    path: &std::path::Path,
    width: u32,
    height: u32,
    rgb: &[u8],
) -> Result<(), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgb).map_err(|e| e.to_string())
}
