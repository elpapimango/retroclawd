//! What a television makes of the luminance's detail: hires pixels change at twice the colour subcarrier's rate, so on an NTSC
//! machine a pattern of single pixels decodes as colour (Altirra Hardware Reference 6.4 and D.3). The luminance is demodulated here
//! at the subcarrier and the result added to the picture's own colours, as in the receiver. Lines are independent.

/// Which of the two hues the even pixels take. The chips' delay differs, and with it the phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Artifacts {
    /// Even pixels green, odd ones purple to red-brown.
    Gtia,
    /// The other way round.
    Ctia,
}

/// Chroma of an even pixel, as I and Q for a luminance of 1: the direction of the Atari800 core's GTIA colours, the strength from
/// an 800XL's colour burst of 8 luminance steps against the palette's saturation of 0.22.
const EVEN: [f32; 2] = [-0.20, -0.74];

/// The colours of one line of `screen` bytes (hue and luminance).
pub fn line(screen: &[u8], palette: &[[u8; 3]; 256], artifacts: Artifacts, out: &mut Vec<u8>) {
    let luma = |at: isize| {
        let at = at.clamp(0, screen.len() as isize - 1) as usize;
        f32::from(screen[at] & 14) / 14.0
    };
    let sign = match artifacts {
        Artifacts::Gtia => 1.0,
        Artifacts::Ctia => -1.0,
    };
    // In phase with the pixels, and a quarter cycle on.
    let chroma = |at: isize| {
        let side = if at & 1 == 0 { sign } else { -sign };
        let (before, here, after) = (luma(at - 1), luma(at), luma(at + 1));
        [
            side * (2.0 * here - before - after) / 4.0,
            side * (after - before) / 4.0,
        ]
    };
    for (x, &color) in screen.iter().enumerate() {
        let at = x as isize;
        let (before, here, after) = (chroma(at - 1), chroma(at), chroma(at + 1));
        let [phase, quarter] = [0, 1].map(|i| (before[i] + 2.0 * here[i] + after[i]) / 4.0);
        let i = EVEN[0] * phase - EVEN[1] * quarter;
        let q = EVEN[1] * phase + EVEN[0] * quarter;
        let brightness = (luma(at - 1) + 2.0 * luma(at) + luma(at + 1)) / 4.0 - luma(at);
        let shift = [
            brightness + 0.956 * i + 0.621 * q,
            brightness - 0.272 * i - 0.647 * q,
            brightness - 1.106 * i + 1.703 * q,
        ];
        for (component, shift) in palette[usize::from(color)].into_iter().zip(shift) {
            out.push((f32::from(component) + shift * 255.0).clamp(0.0, 255.0) as u8);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn colours(pattern: [u8; 4], artifacts: Artifacts) -> Vec<[u8; 3]> {
        let screen: Vec<u8> = pattern.iter().copied().cycle().take(64).collect();
        let mut out = Vec::new();
        line(&screen, &gtia::Gtia::palette(), artifacts, &mut out);
        out[32 * 3..36 * 3]
            .chunks(3)
            .map(|c| [c[0], c[1], c[2]])
            .collect()
    }

    #[test]
    fn hires_patterns_take_the_hues_of_the_reference() {
        // atari8bit-artifacts.asm in the Atari800 core, mode GTIA: $AA is green, $55 red-brown, $CC pink, $66 light blue
        let [even, odd, pink, blue] = [
            [14, 0, 14, 0],
            [0, 14, 0, 14],
            [14, 14, 0, 0],
            [0, 14, 14, 0],
        ]
        .map(|pattern| colours(pattern, Artifacts::Gtia));
        assert!(even.iter().all(|c| *c == even[0]), "one colour: {even:?}");
        assert!(even[0][1] > even[0][0] && even[0][1] > even[0][2]);
        assert!(odd[0][0] > odd[0][1] && odd[0][2] > odd[0][1]);
        assert!(pink[0][0] > pink[0][2] && pink[1][0] > pink[1][2]);
        assert!(blue[1][2] > blue[1][0] && blue[2][2] > blue[2][0]);
        assert_eq!(colours([14, 0, 14, 0], Artifacts::Ctia), odd);
        let white = gtia::Gtia::palette()[14];
        assert!(
            colours([14; 4], Artifacts::Gtia)
                .iter()
                .all(|c| *c == white)
        );
    }
}
