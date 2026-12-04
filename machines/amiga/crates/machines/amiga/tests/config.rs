use amiga::Config;

fn cfg() -> Config {
    Config::a500(vec![0; 262_144])
}

#[test]
fn chip_1024_is_refused_on_ocs() {
    let mut c = cfg();
    c.chip_kib = 1024;
    assert!(c.validate().unwrap_err().contains("chip_kib"));
}

#[test]
fn slow_over_1536_refused() {
    let mut c = cfg();
    c.slow_kib = 1792;
    assert!(c.validate().unwrap_err().contains("slow_kib"));
}

#[test]
fn fast_not_a_power_of_two_refused() {
    let mut c = cfg();
    c.fast_kib = 1536;
    assert!(c.validate().unwrap_err().contains("fast_kib"));
}

#[test]
fn unknown_kickstart_hash_refused_with_its_sha1() {
    let e = cfg().validate().unwrap_err();
    assert!(
        e.contains("unknown Kickstart") && e.contains("SHA-1"),
        "{e}"
    );
}

#[test]
fn truncated_kickstart_refused() {
    let c = Config::a500(vec![0; 1000]);
    assert!(c.validate().unwrap_err().contains("1000 bytes"));
}
