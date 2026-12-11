//! `--video-out FILE`: records a headless run as a video. Three formats, picked by the file's extension:
//!
//! * `.apng` - an animated PNG, lossless, no sound (written with the `png` crate).
//! * `.avi` - Motion JPEG video with 16-bit PCM sound, muxed here (no outside tool, plays in VLC and most players).
//! * `.mp4` - H.264 video with AAC sound, made by `ffmpeg` (found on PATH) from the same AVI; the only format with small files.
//!
//! The picture of the first frame fixes the canvas; a later frame of another size is placed at its top left on black.

use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// What the machine plays, per frame: interleaved samples (-1..1), `channels` of them to a sample frame.
#[derive(Clone, Copy)]
pub(crate) struct AudioSpec {
    pub channels: u16,
    pub sample_rate: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Format {
    Apng,
    Avi,
    Mp4,
}

fn format_of(path: &str) -> Result<Format, String> {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("apng") | Some("png") => Ok(Format::Apng),
        Some("avi") => Ok(Format::Avi),
        Some("mp4") => Ok(Format::Mp4),
        _ => Err(format!(
            "--video-out {path}: the file must end in .apng, .avi or .mp4"
        )),
    }
}

/// Whether `ffmpeg` can be run (it is needed for `.mp4`).
fn ffmpeg_available() -> bool {
    Command::new("ffmpeg")
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// The recording in progress.
pub(crate) struct VideoWriter {
    path: String,
    format: Format,
    total_frames: u64,
    /// Frame rate as a fraction (frames per `den` seconds = `num`).
    fps: (u32, u32),
    audio: AudioSpec,
    scale: u32,
    canvas: Option<(u32, u32)>,
    pushed: u64,
    sink: Sink,
}

enum Sink {
    None,
    Apng(png::Writer<BufWriter<File>>),
    Avi(Avi),
}

impl VideoWriter {
    /// Checks the file name and the tools; nothing is written until the first frame. `total_frames` is how many frames will
    /// be pushed (an animated PNG states its length up front).
    pub(crate) fn create(
        path: &str,
        total_frames: u64,
        fps: (u32, u32),
        audio: AudioSpec,
        scale: u32,
    ) -> Result<VideoWriter, String> {
        let format = format_of(path)?;
        if format == Format::Mp4 && !ffmpeg_available() {
            return Err(format!(
                "--video-out {path}: .mp4 needs `ffmpeg` on PATH; use .avi (Motion JPEG with sound) or .apng (lossless, no sound) instead"
            ));
        }
        if total_frames == 0 || total_frames > u64::from(u32::MAX) {
            return Err("--video-out: the video must have at least one frame".to_string());
        }
        if fps.0 == 0 || fps.1 == 0 {
            return Err("--video-out: the machine reports no frame rate".to_string());
        }
        Ok(VideoWriter {
            path: path.to_string(),
            format,
            total_frames,
            fps,
            audio,
            scale: scale.max(1),
            canvas: None,
            pushed: 0,
            sink: Sink::None,
        })
    }

    /// Adds a frame (`rgb`: `width * height * 3` bytes) and the sound that went with it.
    pub(crate) fn push(
        &mut self,
        width: u32,
        height: u32,
        rgb: &[u8],
        samples: &[f32],
    ) -> Result<(), String> {
        if self.pushed >= self.total_frames {
            return Err("--video-out: more frames than the video was made for".to_string());
        }
        if rgb.len() != width as usize * height as usize * 3 {
            return Err("--video-out: the picture has the wrong size".to_string());
        }
        let (cw, ch) = *self
            .canvas
            .get_or_insert((width * self.scale, height * self.scale));
        if cw > 16383 || ch > 16383 {
            return Err(format!("--video-out: a {cw}x{ch} picture is too large"));
        }
        if matches!(self.sink, Sink::None) {
            self.open(cw, ch)?;
        }
        let frame = conform(rgb, width, height, self.scale, cw, ch);
        match &mut self.sink {
            Sink::None => unreachable!("opened above"),
            Sink::Apng(w) => {
                // the delay is a fraction of a second: den/num of the frame rate, in ten-thousandths
                let delay = ((10_000u64 * u64::from(self.fps.1) + u64::from(self.fps.0) / 2)
                    / u64::from(self.fps.0))
                .clamp(1, 65_535) as u16;
                w.set_frame_delay(delay, 10_000)
                    .and_then(|()| w.write_image_data(&frame))
                    .map_err(|e| format!("{}: {e}", self.path))?;
            }
            Sink::Avi(avi) => avi.add_frame(&frame, pcm16(samples))?,
        }
        self.pushed += 1;
        Ok(())
    }

    fn open(&mut self, cw: u32, ch: u32) -> Result<(), String> {
        match self.format {
            Format::Apng => {
                let file = File::create(&self.path).map_err(|e| format!("{}: {e}", self.path))?;
                let mut enc = png::Encoder::new(BufWriter::new(file), cw, ch);
                enc.set_color(png::ColorType::Rgb);
                enc.set_depth(png::BitDepth::Eight);
                enc.set_animated(self.total_frames as u32, 0)
                    .map_err(|e| format!("{}: {e}", self.path))?;
                let writer = enc
                    .write_header()
                    .map_err(|e| format!("{}: {e}", self.path))?;
                self.sink = Sink::Apng(writer);
            }
            Format::Avi | Format::Mp4 => {
                // the intermediate of an .mp4 is kept near-lossless
                let quality = if self.format == Format::Mp4 { 100 } else { 90 };
                self.sink = Sink::Avi(Avi::new(cw, ch, self.fps, self.audio, quality));
            }
        }
        Ok(())
    }

    /// Ends the recording: the file is complete after this.
    pub(crate) fn finish(self) -> Result<(), String> {
        if self.pushed != self.total_frames {
            return Err(format!(
                "--video-out: {} frames were made for a video of {}",
                self.pushed, self.total_frames
            ));
        }
        match self.sink {
            Sink::None => Err("--video-out: no frame was recorded".to_string()),
            Sink::Apng(w) => w.finish().map_err(|e| format!("{}: {e}", self.path)),
            Sink::Avi(avi) => {
                let bytes = avi.finish()?;
                let has_audio = avi.has_audio();
                if self.format == Format::Avi {
                    std::fs::write(&self.path, bytes).map_err(|e| format!("{}: {e}", self.path))
                } else {
                    encode_mp4(&self.path, &bytes, has_audio)
                }
            }
        }
    }
}

/// `.mp4` from the intermediate AVI through `ffmpeg`.
fn encode_mp4(path: &str, avi: &[u8], has_audio: bool) -> Result<(), String> {
    let tmp: PathBuf = std::env::temp_dir().join(format!("rcd-video-{}.avi", std::process::id()));
    std::fs::write(&tmp, avi).map_err(|e| format!("{}: {e}", tmp.display()))?;
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-y", "-loglevel", "error", "-i"])
        .arg(&tmp)
        .args([
            "-c:v",
            "libx264",
            "-crf",
            "16",
            "-pix_fmt",
            "yuv420p",
            "-vf",
            "scale=trunc(iw/2)*2:trunc(ih/2)*2:flags=neighbor",
        ]);
    if has_audio {
        cmd.args(["-c:a", "aac", "-b:a", "192k"]);
    } else {
        cmd.arg("-an");
    }
    let out = cmd.arg(path).stdin(Stdio::null()).output();
    let _ = std::fs::remove_file(&tmp);
    match out {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(format!(
            "ffmpeg failed: {}",
            String::from_utf8_lossy(&o.stderr).trim()
        )),
        Err(e) => Err(format!("could not run ffmpeg: {e}")),
    }
}

/// `rgb` (`w` x `h`) scaled by whole pixels (nearest) and placed at the top left of a black `cw` x `ch` canvas.
fn conform(rgb: &[u8], w: u32, h: u32, scale: u32, cw: u32, ch: u32) -> Vec<u8> {
    let (w, h, scale, cw, ch) = (
        w as usize,
        h as usize,
        scale as usize,
        cw as usize,
        ch as usize,
    );
    let mut out = vec![0u8; cw * ch * 3];
    for y in 0..(h * scale).min(ch) {
        let src_row = &rgb[(y / scale) * w * 3..(y / scale + 1) * w * 3];
        let dst_row = &mut out[y * cw * 3..(y + 1) * cw * 3];
        for x in 0..(w * scale).min(cw) {
            let s = (x / scale) * 3;
            dst_row[x * 3..x * 3 + 3].copy_from_slice(&src_row[s..s + 3]);
        }
    }
    out
}

/// Samples (-1..1) as little-endian 16-bit PCM.
fn pcm16(samples: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(samples.len() * 2);
    for s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

/// Builds an AVI: Motion JPEG video and, if the machine made any sound, a 16-bit PCM stream. The chunks are collected and the
/// file assembled at the end (the headers hold totals).
struct Avi {
    width: u32,
    height: u32,
    fps: (u32, u32),
    audio: AudioSpec,
    quality: u8,
    movi: Vec<u8>,
    /// (chunk id, offset in `movi` after its 'movi' tag, size, key frame)
    index: Vec<([u8; 4], u32, u32)>,
    frames: u32,
    audio_bytes: u64,
    max_chunk: u32,
}

impl Avi {
    fn new(width: u32, height: u32, fps: (u32, u32), audio: AudioSpec, quality: u8) -> Avi {
        Avi {
            width,
            height,
            fps,
            audio,
            quality,
            movi: Vec::new(),
            index: Vec::new(),
            frames: 0,
            audio_bytes: 0,
            max_chunk: 0,
        }
    }

    fn has_audio(&self) -> bool {
        self.audio_bytes > 0
    }

    fn chunk(&mut self, id: [u8; 4], data: &[u8]) {
        let offset = 4 + self.movi.len() as u32; // after the 'movi' tag
        self.index.push((id, offset, data.len() as u32));
        self.movi.extend_from_slice(&id);
        self.movi
            .extend_from_slice(&(data.len() as u32).to_le_bytes());
        self.movi.extend_from_slice(data);
        if data.len() % 2 == 1 {
            self.movi.push(0);
        }
        self.max_chunk = self.max_chunk.max(data.len() as u32);
    }

    fn add_frame(&mut self, rgb: &[u8], pcm: Vec<u8>) -> Result<(), String> {
        let mut jpeg = Vec::new();
        jpeg_encoder::Encoder::new(&mut jpeg, self.quality)
            .encode(
                rgb,
                self.width as u16,
                self.height as u16,
                jpeg_encoder::ColorType::Rgb,
            )
            .map_err(|e| format!("JPEG: {e}"))?;
        self.chunk(*b"00dc", &jpeg);
        if !pcm.is_empty() {
            self.audio_bytes += pcm.len() as u64;
            self.chunk(*b"01wb", &pcm);
        }
        self.frames += 1;
        Ok(())
    }

    fn finish(&self) -> Result<Vec<u8>, String> {
        fn u32le(v: &mut Vec<u8>, x: u32) {
            v.extend_from_slice(&x.to_le_bytes());
        }
        fn u16le(v: &mut Vec<u8>, x: u16) {
            v.extend_from_slice(&x.to_le_bytes());
        }
        /// A chunk or list: `id`, size, then `body`.
        fn wrap(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
            let mut v = id.to_vec();
            u32le(&mut v, body.len() as u32);
            v.extend_from_slice(body);
            if body.len() % 2 == 1 {
                v.push(0);
            }
            v
        }
        fn list(kind: &[u8; 4], parts: &[Vec<u8>]) -> Vec<u8> {
            let mut body = kind.to_vec();
            for p in parts {
                body.extend_from_slice(p);
            }
            wrap(b"LIST", &body)
        }
        let audio = self.has_audio();
        let (num, den) = self.fps;
        let micros = (1_000_000u64 * u64::from(den) / u64::from(num)) as u32;
        let channels = self.audio.channels.max(1);
        let block_align = u32::from(channels) * 2;
        let byte_rate = self.audio.sample_rate * block_align;

        let mut avih = Vec::new();
        u32le(&mut avih, micros);
        u32le(
            &mut avih,
            byte_rate + self.max_chunk.saturating_mul(num / den.max(1)),
        );
        u32le(&mut avih, 0);
        u32le(&mut avih, 0x10); // has an index
        u32le(&mut avih, self.frames);
        u32le(&mut avih, 0);
        u32le(&mut avih, if audio { 2 } else { 1 });
        u32le(&mut avih, self.max_chunk);
        u32le(&mut avih, self.width);
        u32le(&mut avih, self.height);
        for _ in 0..4 {
            u32le(&mut avih, 0);
        }

        let mut vsh = b"vidsMJPG".to_vec();
        u32le(&mut vsh, 0); // flags
        u16le(&mut vsh, 0);
        u16le(&mut vsh, 0);
        u32le(&mut vsh, 0); // initial frames
        u32le(&mut vsh, den); // scale
        u32le(&mut vsh, num); // rate
        u32le(&mut vsh, 0); // start
        u32le(&mut vsh, self.frames);
        u32le(&mut vsh, self.max_chunk);
        u32le(&mut vsh, 0xFFFF_FFFF); // quality
        u32le(&mut vsh, 0); // sample size
        u16le(&mut vsh, 0);
        u16le(&mut vsh, 0);
        u16le(&mut vsh, self.width as u16);
        u16le(&mut vsh, self.height as u16);
        let mut vsf = Vec::new();
        u32le(&mut vsf, 40);
        u32le(&mut vsf, self.width);
        u32le(&mut vsf, self.height);
        u16le(&mut vsf, 1);
        u16le(&mut vsf, 24);
        vsf.extend_from_slice(b"MJPG");
        u32le(&mut vsf, self.width * self.height * 3);
        for _ in 0..4 {
            u32le(&mut vsf, 0);
        }
        let mut strls = vec![list(b"strl", &[wrap(b"strh", &vsh), wrap(b"strf", &vsf)])];

        if audio {
            let mut ash = b"auds".to_vec();
            u32le(&mut ash, 0); // no handler
            u32le(&mut ash, 0); // flags
            u16le(&mut ash, 0);
            u16le(&mut ash, 0);
            u32le(&mut ash, 0);
            u32le(&mut ash, block_align); // scale
            u32le(&mut ash, byte_rate); // rate: scale/rate = one sample frame
            u32le(&mut ash, 0);
            u32le(&mut ash, (self.audio_bytes / u64::from(block_align)) as u32);
            u32le(&mut ash, 0);
            u32le(&mut ash, 0xFFFF_FFFF);
            u32le(&mut ash, block_align);
            for _ in 0..4 {
                u16le(&mut ash, 0);
            }
            let mut asf = Vec::new();
            u16le(&mut asf, 1); // PCM
            u16le(&mut asf, channels);
            u32le(&mut asf, self.audio.sample_rate);
            u32le(&mut asf, byte_rate);
            u16le(&mut asf, block_align as u16);
            u16le(&mut asf, 16);
            strls.push(list(b"strl", &[wrap(b"strh", &ash), wrap(b"strf", &asf)]));
        }
        let mut hdrl_parts = vec![wrap(b"avih", &avih)];
        hdrl_parts.extend(strls);
        let hdrl = list(b"hdrl", &hdrl_parts);

        let mut movi_body = b"movi".to_vec();
        movi_body.extend_from_slice(&self.movi);
        let movi = wrap(b"LIST", &movi_body);

        let mut idx = Vec::new();
        for (id, offset, size) in &self.index {
            idx.extend_from_slice(id);
            u32le(&mut idx, 0x10); // key frame (every JPEG is one; harmless for audio)
            u32le(&mut idx, *offset);
            u32le(&mut idx, *size);
        }
        let idx1 = wrap(b"idx1", &idx);

        let mut body = b"AVI ".to_vec();
        body.extend_from_slice(&hdrl);
        body.extend_from_slice(&movi);
        body.extend_from_slice(&idx1);
        if body.len() as u64 > u64::from(u32::MAX) {
            return Err("--video-out: the AVI would be over 4 GB; record fewer frames".to_string());
        }
        let mut out = b"RIFF".to_vec();
        u32le(&mut out, body.len() as u32);
        out.extend_from_slice(&body);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> String {
        std::env::temp_dir()
            .join(format!("rcd-video-test-{}-{name}", std::process::id()))
            .to_string_lossy()
            .into_owned()
    }

    fn solid(w: u32, h: u32, rgb: [u8; 3]) -> Vec<u8> {
        (0..w * h).flat_map(|_| rgb).collect()
    }

    fn u32_at(b: &[u8], at: usize) -> u32 {
        u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
    }

    #[test]
    fn the_extension_picks_the_format_and_others_are_refused() {
        assert_eq!(format_of("a.APNG"), Ok(Format::Apng));
        assert_eq!(format_of("a.avi"), Ok(Format::Avi));
        assert_eq!(format_of("dir/a.mp4"), Ok(Format::Mp4));
        assert!(
            format_of("a.mkv")
                .unwrap_err()
                .contains(".apng, .avi or .mp4")
        );
        assert!(format_of("noext").is_err());
    }

    #[test]
    fn a_picture_is_scaled_and_a_different_size_is_placed_on_black() {
        let two = [1, 2, 3, 4, 5, 6]; // 2x1: pixels (1,2,3) and (4,5,6)
        assert_eq!(
            conform(&two, 2, 1, 2, 4, 2),
            [
                1, 2, 3, 1, 2, 3, 4, 5, 6, 4, 5, 6, 1, 2, 3, 1, 2, 3, 4, 5, 6, 4, 5, 6
            ]
        );
        // a smaller picture on a bigger canvas, a bigger one cropped
        assert_eq!(
            conform(&two, 2, 1, 1, 3, 2),
            [1, 2, 3, 4, 5, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
        );
        assert_eq!(conform(&two, 2, 1, 1, 1, 1), [1, 2, 3]);
    }

    #[test]
    fn samples_become_clamped_16_bit_pcm() {
        assert_eq!(
            pcm16(&[0.0, 1.0, -1.0, 2.0, -3.0]),
            [0, 0, 0xFF, 0x7F, 0x01, 0x80, 0xFF, 0x7F, 0x01, 0x80]
        );
    }

    #[test]
    fn an_animated_png_has_every_frame_in_order() {
        let path = temp("a.apng");
        let mut w = VideoWriter::create(
            &path,
            3,
            (50, 1),
            AudioSpec {
                channels: 1,
                sample_rate: 44_100,
            },
            1,
        )
        .unwrap();
        for c in [[255, 0, 0], [0, 255, 0], [0, 0, 255]] {
            w.push(4, 2, &solid(4, 2, c), &[]).unwrap();
        }
        w.finish().unwrap();
        let mut reader = png::Decoder::new(std::io::BufReader::new(File::open(&path).unwrap()))
            .read_info()
            .unwrap();
        assert_eq!(reader.info().animation_control().unwrap().num_frames, 3);
        let mut seen = Vec::new();
        for _ in 0..3 {
            let mut buf = vec![0u8; reader.output_buffer_size().unwrap()];
            reader.next_frame(&mut buf).unwrap();
            seen.push([buf[0], buf[1], buf[2]]);
            let fc = reader.info().frame_control().unwrap();
            assert_eq!((fc.delay_num, fc.delay_den), (200, 10_000), "1/50 s");
        }
        assert_eq!(seen, [[255, 0, 0], [0, 255, 0], [0, 0, 255]]);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn an_avi_has_its_headers_totals_index_and_sound() {
        let path = temp("a.avi");
        let audio = AudioSpec {
            channels: 2,
            sample_rate: 48_000,
        };
        let mut w = VideoWriter::create(&path, 3, (50, 1), audio, 2).unwrap();
        for i in 0..3u8 {
            w.push(8, 4, &solid(8, 4, [i * 80, 10, 200]), &vec![0.25; 960 * 2])
                .unwrap();
        }
        w.finish().unwrap();
        let b = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(&b[..4], b"RIFF");
        assert_eq!(u32_at(&b, 4) as usize, b.len() - 8, "the RIFF size");
        assert_eq!(&b[8..12], b"AVI ");
        let find = |tag: &[u8]| b.windows(tag.len()).position(|w| w == tag).unwrap();
        let avih = find(b"avih") + 8;
        assert_eq!(u32_at(&b, avih), 20_000, "microseconds a frame");
        assert_eq!(u32_at(&b, avih + 16), 3, "frames");
        assert_eq!(u32_at(&b, avih + 24), 2, "streams");
        assert_eq!(
            (u32_at(&b, avih + 32), u32_at(&b, avih + 36)),
            (16, 8),
            "scaled canvas"
        );
        // the index lists three video and three audio chunks, each at an offset whose chunk has that id and size
        let idx = find(b"idx1");
        let n = u32_at(&b, idx + 4) as usize / 16;
        assert_eq!(n, 6);
        let movi = find(b"movi");
        let (mut video, mut sound) = (0, 0);
        for e in 0..n {
            let at = idx + 8 + e * 16;
            let id = &b[at..at + 4];
            let (offset, size) = (u32_at(&b, at + 8) as usize, u32_at(&b, at + 12));
            let chunk = movi + offset;
            assert_eq!(&b[chunk..chunk + 4], id);
            assert_eq!(u32_at(&b, chunk + 4), size);
            if id == b"00dc" {
                video += 1;
                assert_eq!(
                    &b[chunk + 8..chunk + 10],
                    [0xFF, 0xD8],
                    "a JPEG starts with SOI"
                );
            } else {
                assert_eq!(id, b"01wb");
                sound += 1;
                assert_eq!(size, 960 * 2 * 2);
            }
        }
        assert_eq!((video, sound), (3, 3));
    }

    #[test]
    fn a_silent_run_makes_an_avi_without_the_sound_stream() {
        let path = temp("silent.avi");
        let mut w = VideoWriter::create(
            &path,
            2,
            (60, 1),
            AudioSpec {
                channels: 1,
                sample_rate: 44_100,
            },
            1,
        )
        .unwrap();
        for _ in 0..2 {
            w.push(8, 4, &solid(8, 4, [1, 2, 3]), &[]).unwrap();
        }
        w.finish().unwrap();
        let b = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let avih = b.windows(4).position(|w| w == b"avih").unwrap() + 8;
        assert_eq!(u32_at(&b, avih + 24), 1, "one stream");
        assert!(b.windows(4).all(|w| w != b"01wb"));
    }

    #[test]
    fn bad_use_is_refused() {
        let audio = AudioSpec {
            channels: 1,
            sample_rate: 44_100,
        };
        assert!(VideoWriter::create(&temp("x.mkv"), 1, (50, 1), audio, 1).is_err());
        assert!(VideoWriter::create(&temp("x.avi"), 0, (50, 1), audio, 1).is_err());
        assert!(VideoWriter::create(&temp("x.avi"), 1, (0, 1), audio, 1).is_err());
        // too few frames pushed
        let path = temp("short.avi");
        let mut w = VideoWriter::create(&path, 2, (50, 1), audio, 1).unwrap();
        w.push(2, 2, &solid(2, 2, [0; 3]), &[]).unwrap();
        assert!(
            w.finish()
                .unwrap_err()
                .contains("1 frames were made for a video of 2")
        );
        // too many, and a picture whose bytes do not fit its size
        let mut w = VideoWriter::create(&path, 1, (50, 1), audio, 1).unwrap();
        assert!(w.push(2, 2, &[0; 5], &[]).is_err());
        w.push(2, 2, &solid(2, 2, [0; 3]), &[]).unwrap();
        assert!(w.push(2, 2, &solid(2, 2, [0; 3]), &[]).is_err());
        let _ = std::fs::remove_file(path);
    }
}
