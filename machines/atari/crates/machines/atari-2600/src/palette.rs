//! The TIA's 128 colours, computed from the signal they describe (a luminance and a phase of the colour carrier).
//! An approximation: real consoles and emulators differ in hue and saturation.

fn rgb(luma: f32, degrees: Option<f32>) -> [u8; 3] {
    let y = 0.04 + luma * 0.135;
    let (u, v) = degrees.map_or((0.0, 0.0), |d| {
        let r = d.to_radians();
        (0.16 * r.cos(), 0.2 * r.sin())
    });
    let channel = |c: f32| (c.clamp(0.0, 1.0) * 255.0) as u8;
    [
        channel(y + 1.14 * v),
        channel(y - 0.395 * u - 0.581 * v),
        channel(y + 2.03 * u),
    ]
}

/// Indexed by the colour register's bits 7-1.
#[must_use]
pub fn palette(pal: bool) -> [[u8; 3]; 128] {
    // PAL: even and odd hues walk the circle in opposite directions from gold.
    const PAL_HUES: [f32; 12] = [
        180.0, 205.0, 150.0, 240.0, 110.0, 275.0, 75.0, 300.0, 50.0, 325.0, 20.0, 350.0,
    ];
    let mut out = [[0; 3]; 128];
    for (i, colour) in out.iter_mut().enumerate() {
        let hue = i >> 3;
        let luma = (i & 7) as f32;
        let degrees = if pal {
            (2..14).contains(&hue).then(|| PAL_HUES[hue - 2])
        } else {
            (hue > 0).then(|| 180.0 - (hue - 1) as f32 * 25.7)
        };
        *colour = rgb(luma, degrees);
    }
    out
}
