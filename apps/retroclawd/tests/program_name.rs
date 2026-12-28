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
        .env("RETROCLAWD_CONFIG_DIR", dir)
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

/// `rcd romm platforms` reads the config before it does anything else: a broken one is reported with its path.
#[cfg(not(any(
    feature = "variant-arcade",
    feature = "variant-console",
    feature = "variant-home"
)))]
#[test]
fn the_config_folder_is_read_when_the_current_directory_has_no_config() {
    let dir = scratch("cwd");
    let user = scratch("user");
    std::fs::write(user.join("retroclawd.toml"), "not = [toml").unwrap();
    let run = |cwd: &Path| {
        let out = Command::new(rcd())
            .args(["sinclair-zx81", "--headless", "--frames", "1"])
            .current_dir(cwd)
            .env("RETROCLAWD_CONFIG_DIR", &user)
            .output()
            .unwrap();
        String::from_utf8_lossy(&[out.stdout, out.stderr].concat()).into_owned()
    };
    let said = run(&dir);
    assert!(said.contains("failed to parse"), "{said}");
    assert!(said.contains("-user"), "{said}");
    // a file in the current directory wins
    std::fs::write(dir.join("retroclawd.toml"), "").unwrap();
    let said = run(&dir);
    assert!(!said.contains("failed to parse"), "{said}");
    std::fs::remove_file(dir.join("retroclawd.toml")).unwrap();
}
