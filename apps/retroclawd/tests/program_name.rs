//! The texts the program prints name the executable that was started (`rcd`, `rcdd`, `rcda`...), not a fixed name.

use std::path::{Path, PathBuf};
use std::process::Command;

/// A folder of its own, so no `retroclawd.toml` of the user's takes part.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rc-program-name-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn said(exe: &Path, args: &[&str], dir: &Path) -> String {
    let out = Command::new(exe)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned()
}

fn rcd() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_rcd"))
}

fn assert_names(text: &str, name: &str) {
    assert!(text.contains(name), "{name} missing:\n{text}");
    for old in ["retroclawd [", "`retroclawd ", "  retroclawd "] {
        assert!(!text.contains(old), "still says {old:?}:\n{text}");
    }
}

#[test]
fn help_uses_the_name_of_the_program() {
    let dir = scratch("help");
    assert_names(&said(rcd(), &["--help"], &dir), "rcd [MACHINE] [OPTIONS]");
    assert_names(
        &said(rcd(), &["romm", "--help"], &dir),
        "rcd romm platforms",
    );
    assert_names(
        &said(rcd(), &["sinclair-zx81", "--help"], &dir),
        "rcd [MACHINE] [OPTIONS]",
    );
}

#[test]
fn the_no_machine_error_uses_the_name_of_the_program() {
    let dir = scratch("none");
    assert_names(&said(rcd(), &["--region", "pal"], &dir), "`rcd cpc6128");
}

#[test]
fn a_renamed_program_names_itself() {
    let dir = scratch("renamed");
    let copy = dir.join(format!("myemu{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(rcd(), &copy).unwrap();
    assert_names(&said(&copy, &["--help"], &dir), "myemu [MACHINE] [OPTIONS]");
    // Windows can still hold the file for a moment (virus scanner): it is in the temporary folder either way
    let _ = std::fs::remove_file(copy);
}
