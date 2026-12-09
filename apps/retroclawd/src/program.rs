//! What the running executable is called: `rcd`, `rcdd`, a variant, or whatever the file was renamed to. Texts that tell the
//! user what to type use this name; write `{prog}` where it goes and pass the text through [`named`].

use std::ffi::OsStr;
use std::path::Path;
use std::sync::OnceLock;

/// The name from `argv[0]`: the file name without folder and without `.exe`.
fn name_of(arg0: Option<&OsStr>) -> String {
    arg0.and_then(|a| Path::new(a).file_stem())
        .and_then(OsStr::to_str)
        .filter(|s| !s.is_empty())
        .unwrap_or(if cfg!(feature = "debug") {
            "rcdd"
        } else {
            "rcd"
        })
        .to_string()
}

pub(crate) fn name() -> &'static str {
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| name_of(std::env::args_os().next().as_deref()))
}

/// `text` with every `{prog}` replaced by the program's name.
pub(crate) fn named(text: &str) -> String {
    text.replace("{prog}", name())
}
