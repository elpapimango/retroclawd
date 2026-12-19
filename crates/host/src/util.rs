//! Small helpers the front ends and the host modules share.

use std::fs;
use std::io::BufWriter;

use adapter_api::MachineOptionKind;

/// Writes an RGB24 picture as a PNG file.
pub fn write_png(path: &str, width: u32, height: u32, rgb: &[u8]) -> Result<(), String> {
    let file = fs::File::create(path).map_err(|e| e.to_string())?;
    let writer = BufWriter::new(file);
    let mut encoder = png::Encoder::new(writer, width, height);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(rgb).map_err(|e| e.to_string())
}

/// How an option's value is written in `--help` and the adapter list.
pub fn machine_option_value_hint(kind: &MachineOptionKind) -> String {
    match kind {
        MachineOptionKind::Bool => "true|false".to_string(),
        MachineOptionKind::Int { min, max } => match (min, max) {
            (Some(lo), Some(hi)) => format!("{lo}-{hi}"),
            (Some(lo), None) => format!("N >= {lo}"),
            (None, Some(hi)) => format!("N <= {hi}"),
            (None, None) => "N".to_string(),
        },
        MachineOptionKind::Text => "TEXT".to_string(),
        MachineOptionKind::Enum { choices } => choices.join("|"),
        MachineOptionKind::File => "FILE".to_string(),
        MachineOptionKind::FileSet {
            min_index,
            max_index,
        } => {
            format!("N=FILE, N={min_index}-{max_index}, repeatable")
        }
    }
}
