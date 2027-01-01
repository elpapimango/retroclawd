fn main() {
    for p in host::adapter_bridge::startup_report().unwrap().profiles {
        println!(
            "## {} | {} | {:?} | axes {:?} | keys {}",
            p.machine_id,
            p.display_name,
            p.media_kinds,
            p.axis_names,
            p.key_names.len()
        );
        for o in p.options {
            println!(
                "   {} {:?} req={} def={:?} | {}",
                o.key,
                o.kind,
                o.required,
                o.default,
                o.description.chars().take(90).collect::<String>()
            );
        }
    }
}
