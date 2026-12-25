//! A file `rcbench` cannot read is named, with the option it came from, instead of a panic.

use std::process::Command;

/// Any file that exists, for the arguments that come before the missing one.
const PRESENT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml");

/// Runs `rcbench` and checks that it stops without a panic and that its message holds every one of `words`.
fn stops_with(args: &[&str], words: &[&str]) {
    let out = Command::new(env!("CARGO_BIN_EXE_rcbench"))
        .args(args)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{args:?}: {text}");
    assert!(!text.contains("panicked"), "{args:?}: {text}");
    for word in words {
        assert!(text.contains(word), "{args:?}: no {word:?} in: {text}");
    }
}

#[test]
fn the_media_is_named() {
    for machine in ["nes", "snes", "sms", "gg", "32x", "x68000", "x68030"] {
        stops_with(&[machine, "no-such.rom"], &["no-such.rom"]);
    }
    stops_with(
        &[
            "cd32",
            "no-such.cue",
            "--kickstart",
            PRESENT,
            "--extended",
            PRESENT,
        ],
        &["no-such.cue"],
    );
}

#[test]
fn a_firmware_file_is_named_with_its_option() {
    stops_with(
        &["x68000", PRESENT, "--ipl", "no-ipl.bin", "--cg", PRESENT],
        &["--ipl", "no-ipl.bin"],
    );
    stops_with(
        &["x68030", PRESENT, "--ipl", PRESENT, "--cg", "no-cg.bin"],
        &["--cg", "no-cg.bin"],
    );
    stops_with(
        &[
            "cd32",
            PRESENT,
            "--kickstart",
            "no-kick.rom",
            "--extended",
            PRESENT,
        ],
        &["--kickstart", "no-kick.rom"],
    );
    stops_with(
        &[
            "cd32",
            PRESENT,
            "--kickstart",
            PRESENT,
            "--extended",
            "no-ext.rom",
        ],
        &["--extended", "no-ext.rom"],
    );
    stops_with(
        &["32x", PRESENT, "--system-dir", "no-such-dir"],
        &["--system-dir", "no-such-dir", "32X_G_BIOS.BIN"],
    );
}

#[test]
fn a_firmware_option_that_was_not_given_is_named() {
    stops_with(&["x68000", PRESENT], &["--ipl"]);
    stops_with(&["x68000", PRESENT, "--ipl", PRESENT], &["--cg"]);
    stops_with(&["cd32", PRESENT], &["--kickstart"]);
    stops_with(&["cd32", PRESENT, "--kickstart", PRESENT], &["--extended"]);
    stops_with(&["32x", PRESENT], &["--system-dir"]);
}

#[test]
fn the_input_script_and_the_reference_core_are_named_before_the_run() {
    stops_with(
        &["nes", PRESENT, "--input", "no-script.txt"],
        &["--input", "no-script.txt"],
    );
    stops_with(
        &[
            "nes",
            PRESENT,
            "--oracle",
            "no-core.dll",
            "--system-dir",
            ".",
        ],
        &["--oracle", "no-core.dll"],
    );
}
