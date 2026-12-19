//! RZX input recordings: the parser and the replay state.
//!
//! Source: the RZX format specification v0.13 (https://ftpmirror.infania.net/sites/www.worldofspectrum.org/RZXformat.html,
//! the World of Spectrum document). Facts and decisions: `machines/sinclair/docs/rzx.md`.
//!
//! A recording is a list of blocks. A snapshot block holds the machine state to start from; an input block holds
//! frames. A frame says how many instruction fetches (steps of the R register, the interrupt acknowledge not counted)
//! pass before the next interrupt, and the bytes every `IN` returned in that frame, in order.

use std::io::Read;

/// The whole file may hold at most this many bytes once decompressed, and its frames at most this many bytes of `IN`
/// values counting repeats: the file is untrusted, and a few bytes of zlib or repeat markers can stand for far more.
const MAX_DECOMPRESSED: u64 = 128 * 1024 * 1024;
/// The `IN` count that marks "the same bytes as the frame before".
const REPEAT_MARKER: u16 = 0xFFFF;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Frame {
    /// Instruction fetches until the next interrupt.
    pub(crate) fetches: u16,
    /// What each `IN` returns, first to last.
    pub(crate) ins: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Block {
    /// A snapshot to load: `extension` is lower case (`z80`, `sna`, `szx`).
    Snapshot {
        extension: String,
        data: Vec<u8>,
    },
    Input {
        frames: Vec<Frame>,
    },
}

fn le16(b: &[u8], at: usize) -> Result<u16, String> {
    b.get(at..at + 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
        .ok_or_else(|| "the RZX file is cut short".to_string())
}

fn le32(b: &[u8], at: usize) -> Result<u32, String> {
    b.get(at..at + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| "the RZX file is cut short".to_string())
}

fn inflate(data: &[u8], expected: Option<usize>, budget: &mut u64) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(expected.unwrap_or(0).min(1 << 24));
    flate2::read::ZlibDecoder::new(data)
        .take(*budget + 1)
        .read_to_end(&mut out)
        .map_err(|e| format!("the RZX file's compressed data is damaged: {e}"))?;
    if out.len() as u64 > *budget {
        return Err("the RZX file's data is too large".to_string());
    }
    *budget -= out.len() as u64;
    if let Some(expected) = expected
        && out.len() != expected
    {
        return Err("the RZX snapshot's length does not match its header".to_string());
    }
    Ok(out)
}

/// Reads the frames of an input block's (already decompressed) data.
fn parse_frames(data: &[u8], count: u32, budget: &mut u64) -> Result<Vec<Frame>, String> {
    // Every frame takes at least four bytes, so a larger count is a lie (and would be a huge allocation).
    if count as usize > data.len() / 4 {
        return Err("the RZX input block claims more frames than it holds".to_string());
    }
    let mut frames: Vec<Frame> = Vec::new();
    let mut at = 0usize;
    for _ in 0..count {
        let fetches = le16(data, at)?;
        let n = le16(data, at + 2)?;
        at += 4;
        let ins = if n == REPEAT_MARKER {
            let copy = frames.last().map(|f| f.ins.clone()).unwrap_or_default();
            // A repeat costs four bytes in the file and a whole frame of values in memory: counted in full.
            *budget = budget
                .checked_sub(copy.len() as u64)
                .ok_or_else(|| "the RZX file's frames are too large".to_string())?;
            copy
        } else {
            let end = at + usize::from(n);
            let bytes = data
                .get(at..end)
                .ok_or_else(|| "the RZX file is cut short".to_string())?
                .to_vec();
            at = end;
            bytes
        };
        // (bytes read plainly were already counted as part of the decompressed data)
        frames.push(Frame { fetches, ins });
    }
    Ok(frames)
}

/// Parses a whole `.rzx` file. Blocks the replay does not need (creator, security) are skipped by their length.
pub(crate) fn parse(bytes: &[u8]) -> Result<Vec<Block>, String> {
    if bytes.get(0..4) != Some(b"RZX!") {
        return Err("not an RZX file (no RZX! signature)".to_string());
    }
    if bytes.get(4) != Some(&0) {
        return Err(format!(
            "unsupported RZX major version {}",
            bytes.get(4).copied().unwrap_or(0)
        ));
    }
    let mut blocks = Vec::new();
    let mut budget = MAX_DECOMPRESSED;
    let mut at = 10usize;
    while at < bytes.len() {
        let id = bytes[at];
        let length = le32(bytes, at + 1)? as usize;
        if length < 5 || at.checked_add(length).is_none_or(|end| end > bytes.len()) {
            return Err("an RZX block is longer than the file".to_string());
        }
        let body = &bytes[at..at + length];
        match id {
            0x30 => {
                let flags = le32(body, 5)?;
                let extension = body
                    .get(9..13)
                    .ok_or_else(|| "the RZX file is cut short".to_string())?
                    .iter()
                    .take_while(|&&b| b != 0)
                    .map(|&b| char::from(b).to_ascii_lowercase())
                    .collect::<String>();
                let length_after = le32(body, 13)? as usize;
                if flags & 1 != 0 {
                    return Err(
                        "the RZX snapshot is stored outside the file (an external snapshot): not supported".to_string(),
                    );
                }
                let payload = body.get(17..).unwrap_or_default();
                let data = if flags & 2 != 0 {
                    inflate(payload, Some(length_after), &mut budget)?
                } else {
                    payload.to_vec()
                };
                blocks.push(Block::Snapshot { extension, data });
            }
            0x80 => {
                let count = le32(body, 5)?;
                let flags = le32(body, 14)?;
                if flags & 1 != 0 {
                    return Err(
                        "the RZX input is encrypted (a protected recording): not supported"
                            .to_string(),
                    );
                }
                let payload = body.get(18..).unwrap_or_default();
                let data = if flags & 2 != 0 {
                    inflate(payload, None, &mut budget)?
                } else {
                    payload.to_vec()
                };
                blocks.push(Block::Input {
                    frames: parse_frames(&data, count, &mut budget)?,
                });
            }
            // Creator (0x10), security (0x20, 0x21) and anything the format adds later.
            _ => {}
        }
        at += length;
    }
    if !blocks.iter().any(|b| matches!(b, Block::Input { .. })) {
        return Err("the RZX file has no input recording".to_string());
    }
    Ok(blocks)
}

/// A replay in progress: the blocks still to run and where the current frame stands.
#[derive(Debug, Clone)]
pub(crate) struct Replay {
    blocks: std::collections::VecDeque<Block>,
    frames: std::collections::VecDeque<Frame>,
    /// The frame being replayed.
    current: Option<Frame>,
    /// How many of `current.ins` have been returned.
    read: usize,
    /// Instruction fetches done in the current frame.
    fetched: u32,
    /// Set when the recording and the machine disagree (more `IN`s than recorded): the replay stops with this.
    pub(crate) error: Option<String>,
}

/// What the machine has to do when a frame ends.
pub(crate) enum Next {
    /// Nothing at this boundary yet.
    Running,
    /// Raise the frame interrupt (the next frame starts).
    Interrupt,
    /// A snapshot block comes next: load it, then ask again.
    Load { extension: String, data: Vec<u8> },
    /// The recording is used up.
    Finished,
}

impl Replay {
    pub(crate) fn new(blocks: Vec<Block>) -> Self {
        Replay {
            blocks: blocks.into(),
            frames: Default::default(),
            current: None,
            read: 0,
            fetched: 0,
            error: None,
        }
    }

    /// Instruction fetches this step added (R's seven-bit change, minus the interrupt acknowledge if there was one).
    pub(crate) fn count_fetches(&mut self, r_before: u8, r_after: u8, acknowledged: bool) {
        let delta = u32::from(r_after.wrapping_sub(r_before) & 0x7F);
        self.fetched += delta.saturating_sub(u32::from(acknowledged));
    }

    /// Called before each instruction: says what to do at a frame boundary. A frame whose fetch count is already
    /// reached ends here (a count of 0 ends at once).
    pub(crate) fn next(&mut self) -> Next {
        if self.error.is_some() {
            return Next::Finished;
        }
        if let Some(frame) = &self.current
            && self.fetched < u32::from(frame.fetches)
        {
            return Next::Running;
        }
        let started = self.current.is_some();
        if let Some(frame) = self.frames.pop_front() {
            self.current = Some(frame);
            self.read = 0;
            self.fetched = 0;
            return if started {
                Next::Interrupt
            } else {
                Next::Running
            };
        }
        // This input block is used up: the next block is a snapshot (load it) or another input block.
        self.current = None;
        loop {
            match self.blocks.pop_front() {
                Some(Block::Snapshot { extension, data }) => return Next::Load { extension, data },
                Some(Block::Input { frames }) => {
                    self.frames = frames.into();
                    if let Some(frame) = self.frames.pop_front() {
                        // A first frame of no instructions is the frame interrupt waiting at the snapshot.
                        let waiting = frame.fetches == 0 && frame.ins.is_empty();
                        self.read = 0;
                        self.fetched = 0;
                        if waiting {
                            self.current = self.frames.pop_front();
                            return Next::Interrupt;
                        }
                        self.current = Some(frame);
                        return Next::Running;
                    }
                }
                None => return Next::Finished,
            }
        }
    }

    /// The byte the next `IN` returns, or `None` (and the replay is failed) when the frame has none left.
    pub(crate) fn take_in(&mut self) -> Option<u8> {
        let frame = self.current.as_ref()?;
        match frame.ins.get(self.read) {
            Some(&byte) => {
                self.read += 1;
                Some(byte)
            }
            None => {
                self.error =
                    Some("the recording has fewer port reads than this machine made".to_string());
                None
            }
        }
    }
}

/// What a recording is made of: one snapshot and the frames run from it. A load or a reset in the middle starts
/// the next segment (the file then holds several snapshot and input blocks, which the format allows).
#[derive(Debug, Clone)]
struct Segment {
    extension: String,
    data: Vec<u8>,
    frames: Vec<Frame>,
}

/// An input recording being made: the other half of `Replay`. The machine hands it the instruction fetches, the
/// values every `IN` returned and the frame ends, and `finish` writes the RZX file.
#[derive(Debug, Clone, Default)]
pub(crate) struct Recorder {
    segments: Vec<Segment>,
    /// Instruction fetches in the frame being recorded.
    fetched: u32,
    ins: Vec<u8>,
    /// Bytes the frames hold so far (the replay refuses a file past `MAX_DECOMPRESSED`).
    size: u64,
    /// Set when the recording stopped growing: too many fetches or port reads in one frame, or too large a file.
    pub(crate) error: Option<String>,
}

impl Recorder {
    /// Starts a segment from this snapshot. A frame that was running is closed first (its interrupt did not happen,
    /// but the replay of it then ends where the recording did).
    pub(crate) fn begin_segment(&mut self, extension: &str, data: Vec<u8>) {
        self.close_partial_frame();
        self.segments.push(Segment {
            extension: extension.to_string(),
            data,
            frames: Vec::new(),
        });
    }

    /// Same counting as `Replay::count_fetches`: R's seven-bit change, minus the interrupt acknowledge.
    pub(crate) fn count_fetches(&mut self, r_before: u8, r_after: u8, acknowledged: bool) {
        let delta = u32::from(r_after.wrapping_sub(r_before) & 0x7F);
        self.fetched += delta.saturating_sub(u32::from(acknowledged));
    }

    /// An `IN` returned `value`.
    pub(crate) fn record_in(&mut self, value: u8) {
        if self.error.is_none() {
            self.ins.push(value);
        }
    }

    /// The frame interrupt happens (or would, with interrupts disabled): the frame so far is complete.
    pub(crate) fn end_frame(&mut self) {
        let fetched = std::mem::take(&mut self.fetched);
        let ins = std::mem::take(&mut self.ins);
        let Some(segment) = self.segments.last_mut() else {
            return;
        };
        if self.error.is_some() {
            return;
        }
        let Ok(fetches) = u16::try_from(fetched) else {
            self.error = Some(
                "a frame ran more than 65535 instructions: the recording stopped here".to_string(),
            );
            return;
        };
        if ins.len() >= usize::from(REPEAT_MARKER) {
            self.error =
                Some("a frame read more than 65534 ports: the recording stopped here".to_string());
            return;
        }
        self.size += 4 + ins.len() as u64;
        if self.size > MAX_DECOMPRESSED {
            self.error = Some("the recording grew past 128 MiB and stopped here".to_string());
            return;
        }
        segment.frames.push(Frame { fetches, ins });
    }

    /// The recording stops or restarts mid-frame: what ran since the last interrupt is kept as a last frame, unless
    /// nothing ran.
    fn close_partial_frame(&mut self) {
        if self.fetched > 0 || !self.ins.is_empty() {
            self.end_frame();
        }
        self.fetched = 0;
        self.ins.clear();
    }

    /// Closes the frame in progress and writes the RZX file.
    pub(crate) fn finish(mut self) -> Result<Vec<u8>, String> {
        self.close_partial_frame();
        let mut file = b"RZX!".to_vec();
        file.extend([0, 13]);
        file.extend(0u32.to_le_bytes());
        // Creator information block (0x10): name, version, no custom data.
        let mut creator = [0u8; 24];
        creator[..10].copy_from_slice(b"RetroClawd");
        creator[20..22].copy_from_slice(&0u16.to_le_bytes());
        creator[22..24].copy_from_slice(&1u16.to_le_bytes());
        file.extend(block(0x10, &creator));
        let mut frames_written = 0usize;
        for segment in &self.segments {
            if segment.frames.is_empty() {
                continue;
            }
            frames_written += segment.frames.len();
            let mut snap = 2u32.to_le_bytes().to_vec(); // flags: compressed
            let mut ext = [0u8; 4];
            for (slot, b) in ext.iter_mut().zip(segment.extension.bytes().take(3)) {
                *slot = b.to_ascii_uppercase();
            }
            snap.extend(ext);
            snap.extend((segment.data.len() as u32).to_le_bytes());
            snap.extend(deflate(&segment.data)?);
            file.extend(block(0x30, &snap));

            let mut data = Vec::new();
            for (i, frame) in segment.frames.iter().enumerate() {
                data.extend(frame.fetches.to_le_bytes());
                if i > 0 && !frame.ins.is_empty() && segment.frames[i - 1].ins == frame.ins {
                    data.extend(REPEAT_MARKER.to_le_bytes());
                } else {
                    data.extend((frame.ins.len() as u16).to_le_bytes());
                    data.extend(&frame.ins);
                }
            }
            let mut input = (segment.frames.len() as u32).to_le_bytes().to_vec();
            input.push(0); // reserved
            input.extend(0u32.to_le_bytes()); // T-states at the start: not used
            input.extend(2u32.to_le_bytes()); // flags: compressed
            input.extend(deflate(&data)?);
            file.extend(block(0x80, &input));
        }
        if frames_written == 0 {
            return Err("nothing was recorded: no frame was completed".to_string());
        }
        Ok(file)
    }
}

fn block(id: u8, body: &[u8]) -> Vec<u8> {
    let mut b = vec![id];
    b.extend(((body.len() + 5) as u32).to_le_bytes());
    b.extend(body);
    b
}

fn deflate(data: &[u8]) -> Result<Vec<u8>, String> {
    use std::io::Write;
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(data)
        .and_then(|()| z.finish())
        .map_err(|e| format!("compressing the recording failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn block(id: u8, body: &[u8]) -> Vec<u8> {
        let mut b = vec![id];
        b.extend(((body.len() + 5) as u32).to_le_bytes());
        b.extend(body);
        b
    }

    fn header() -> Vec<u8> {
        let mut h = b"RZX!".to_vec();
        h.extend([0, 13]);
        h.extend(0u32.to_le_bytes());
        h
    }

    fn input_block(frames: &[(u16, Option<&[u8]>)], compress: bool) -> Vec<u8> {
        let mut data = Vec::new();
        for (fetches, ins) in frames {
            data.extend(fetches.to_le_bytes());
            match ins {
                Some(bytes) => {
                    data.extend((bytes.len() as u16).to_le_bytes());
                    data.extend(*bytes);
                }
                None => data.extend(REPEAT_MARKER.to_le_bytes()),
            }
        }
        let mut body = (frames.len() as u32).to_le_bytes().to_vec();
        body.push(0);
        body.extend(0u32.to_le_bytes());
        body.extend(if compress { 2u32 } else { 0 }.to_le_bytes());
        if compress {
            let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
            z.write_all(&data).unwrap();
            body.extend(z.finish().unwrap());
        } else {
            body.extend(data);
        }
        block(0x80, &body)
    }

    #[test]
    fn frames_are_read_plain_and_compressed_and_the_repeat_marker_copies_the_frame_before() {
        for compress in [false, true] {
            let mut file = header();
            file.extend(block(0x10, &[0; 24])); // creator: skipped
            file.extend(input_block(
                &[(100, Some(&[1, 2, 3])), (50, None), (7, Some(&[]))],
                compress,
            ));
            let blocks = parse(&file).unwrap();
            let [Block::Input { frames }] = &blocks[..] else {
                panic!("one input block")
            };
            assert_eq!(frames.len(), 3);
            assert_eq!(
                frames[0],
                Frame {
                    fetches: 100,
                    ins: vec![1, 2, 3]
                }
            );
            assert_eq!(
                frames[1],
                Frame {
                    fetches: 50,
                    ins: vec![1, 2, 3]
                },
                "repeat"
            );
            assert_eq!(frames[2].ins, Vec::<u8>::new());
        }
    }

    #[test]
    fn a_snapshot_block_gives_its_extension_and_data() {
        let mut body = 0u32.to_le_bytes().to_vec(); // flags: plain
        body.extend(b"SNA\0");
        body.extend(3u32.to_le_bytes());
        body.extend([9, 8, 7]);
        let mut file = header();
        file.extend(block(0x30, &body));
        file.extend(input_block(&[(1, Some(&[]))], false));
        let blocks = parse(&file).unwrap();
        assert_eq!(
            blocks[0],
            Block::Snapshot {
                extension: "sna".to_string(),
                data: vec![9, 8, 7]
            }
        );
    }

    #[test]
    fn damaged_files_are_refused_not_trusted() {
        assert!(parse(b"nope").is_err());
        let mut file = header();
        file.extend(input_block(&[(5, Some(&[1, 2]))], false));
        assert!(parse(&file[..file.len() - 1]).is_err(), "cut short");
        // A block that claims to be longer than the file.
        let mut bad = header();
        bad.extend([0x80, 0xFF, 0xFF, 0xFF, 0x7F]);
        assert!(parse(&bad).is_err());
        // No input block.
        assert!(parse(&header()).is_err());
        // Garbage in a compressed input block.
        let mut body = 1u32.to_le_bytes().to_vec();
        body.push(0);
        body.extend(0u32.to_le_bytes());
        body.extend(2u32.to_le_bytes());
        body.extend([1, 2, 3]);
        let mut z = header();
        z.extend(block(0x80, &body));
        assert!(parse(&z).is_err());
    }

    #[test]
    fn a_file_cannot_grow_in_memory_far_beyond_its_size() {
        // One real frame of 60 000 bytes, then 4 000 repeat markers (four bytes each): 240 MB of values.
        let mut data = Vec::new();
        data.extend(1u16.to_le_bytes());
        data.extend(60_000u16.to_le_bytes());
        data.extend(vec![7u8; 60_000]);
        for _ in 0..4_000 {
            data.extend(1u16.to_le_bytes());
            data.extend(REPEAT_MARKER.to_le_bytes());
        }
        let mut body = 4_001u32.to_le_bytes().to_vec();
        body.push(0);
        body.extend(0u32.to_le_bytes());
        body.extend(0u32.to_le_bytes());
        body.extend(data);
        let mut file = header();
        file.extend(block(0x80, &body));
        assert!(parse(&file).unwrap_err().contains("too large"));
        // A frame count the data cannot hold is refused before anything is allocated for it.
        let mut body = u32::MAX.to_le_bytes().to_vec();
        body.push(0);
        body.extend(0u32.to_le_bytes());
        body.extend(0u32.to_le_bytes());
        body.extend([0u8; 8]);
        let mut file = header();
        file.extend(block(0x80, &body));
        assert!(parse(&file).unwrap_err().contains("more frames"));
    }

    #[test]
    fn protected_recordings_and_external_snapshots_say_so() {
        let mut body = 1u32.to_le_bytes().to_vec();
        body.push(0);
        body.extend(0u32.to_le_bytes());
        body.extend(1u32.to_le_bytes()); // protected
        let mut file = header();
        file.extend(block(0x80, &body));
        assert!(parse(&file).unwrap_err().contains("encrypted"));
        let mut snap = 1u32.to_le_bytes().to_vec(); // external
        snap.extend(b"Z80\0");
        snap.extend(0u32.to_le_bytes());
        let mut file = header();
        file.extend(block(0x30, &snap));
        file.extend(input_block(&[(1, Some(&[]))], false));
        assert!(parse(&file).unwrap_err().contains("outside the file"));
    }

    #[test]
    fn the_replay_ends_a_frame_after_its_fetch_count_and_hands_out_the_ins_in_order() {
        let frames = vec![
            Frame {
                fetches: 3,
                ins: vec![10, 11],
            },
            Frame {
                fetches: 2,
                ins: vec![12],
            },
        ];
        let mut r = Replay::new(vec![Block::Input { frames }]);
        assert!(matches!(r.next(), Next::Running));
        assert_eq!(r.take_in(), Some(10));
        assert_eq!(r.take_in(), Some(11));
        r.count_fetches(0, 2, false);
        assert!(matches!(r.next(), Next::Running), "2 of 3 fetches");
        r.count_fetches(2, 3, false);
        assert!(
            matches!(r.next(), Next::Interrupt),
            "3 of 3: the next frame starts"
        );
        assert_eq!(r.take_in(), Some(12));
        // An interrupt acknowledge moves R but is not a fetch.
        r.count_fetches(3, 4, true);
        assert!(matches!(r.next(), Next::Running));
        r.count_fetches(4, 6, false);
        assert!(matches!(r.next(), Next::Finished));
    }

    #[test]
    fn asking_for_more_ins_than_were_recorded_fails_the_replay() {
        let mut r = Replay::new(vec![Block::Input {
            frames: vec![Frame {
                fetches: 9,
                ins: vec![1],
            }],
        }]);
        assert!(matches!(r.next(), Next::Running));
        assert_eq!(r.take_in(), Some(1));
        assert_eq!(r.take_in(), None);
        assert!(r.error.is_some());
        assert!(matches!(r.next(), Next::Finished));
    }

    #[test]
    fn a_snapshot_between_input_blocks_is_handed_over_when_the_first_one_ends() {
        let blocks = vec![
            Block::Input {
                frames: vec![Frame {
                    fetches: 1,
                    ins: vec![],
                }],
            },
            Block::Snapshot {
                extension: "z80".to_string(),
                data: vec![1],
            },
            Block::Input {
                frames: vec![Frame {
                    fetches: 1,
                    ins: vec![],
                }],
            },
        ];
        let mut r = Replay::new(blocks);
        assert!(matches!(r.next(), Next::Running));
        r.count_fetches(0, 1, false);
        assert!(matches!(r.next(), Next::Load { .. }));
        assert!(
            matches!(r.next(), Next::Running),
            "the second input block starts"
        );
        r.count_fetches(0, 1, false);
        assert!(matches!(r.next(), Next::Finished));
    }

    #[test]
    fn a_recording_is_written_so_that_the_parser_reads_back_the_same_frames() {
        let mut r = Recorder::default();
        r.begin_segment("szx", vec![1, 2, 3, 4]);
        for (fetches, ins) in [
            (10u32, vec![1u8, 2]),
            (7, vec![1, 2]),
            (7, vec![]),
            (3, vec![9]),
        ] {
            r.count_fetches(0, fetches as u8, false);
            for b in ins {
                r.record_in(b);
            }
            r.end_frame();
        }
        let file = r.finish().unwrap();
        let blocks = parse(&file).unwrap();
        assert_eq!(
            blocks[0],
            Block::Snapshot {
                extension: "szx".to_string(),
                data: vec![1, 2, 3, 4]
            }
        );
        let Block::Input { frames } = &blocks[1] else {
            panic!("an input block follows")
        };
        assert_eq!(
            frames,
            &[
                Frame {
                    fetches: 10,
                    ins: vec![1, 2]
                },
                Frame {
                    fetches: 7,
                    ins: vec![1, 2]
                },
                Frame {
                    fetches: 7,
                    ins: vec![]
                },
                Frame {
                    fetches: 3,
                    ins: vec![9]
                },
            ]
        );
    }

    #[test]
    fn the_second_of_two_equal_frames_is_written_as_the_repeat_marker() {
        let mut r = Recorder::default();
        r.begin_segment("z80", vec![0]);
        for _ in 0..2 {
            r.record_in(5);
            r.end_frame();
        }
        let file = r.finish().unwrap();
        // Find the input block and read its (inflated) data: frame 1 is 4 + 1 bytes, frame 2 the 4-byte marker.
        let at = file.iter().position(|&b| b == 0x80).unwrap();
        let mut data = Vec::new();
        flate2::read::ZlibDecoder::new(&file[at + 18..])
            .read_to_end(&mut data)
            .unwrap();
        assert_eq!(data.len(), 5 + 4);
        assert_eq!(&data[7..9], &REPEAT_MARKER.to_le_bytes());
    }

    #[test]
    fn a_load_in_the_middle_starts_a_second_snapshot_and_input_block() {
        let mut r = Recorder::default();
        r.begin_segment("szx", vec![1]);
        r.end_frame();
        r.begin_segment("szx", vec![2]);
        r.end_frame();
        let blocks = parse(&r.finish().unwrap()).unwrap();
        assert_eq!(blocks.len(), 4);
        assert!(matches!(&blocks[2], Block::Snapshot { data, .. } if data == &[2]));
    }

    #[test]
    fn a_recording_with_no_completed_frame_is_refused() {
        let mut r = Recorder::default();
        r.begin_segment("szx", vec![1]);
        assert!(r.finish().is_err());
    }

    #[test]
    fn a_frame_past_the_16_bit_counters_stops_the_recording_with_a_message() {
        let mut r = Recorder::default();
        r.begin_segment("szx", vec![1]);
        r.end_frame();
        r.fetched = 70_000;
        r.end_frame();
        assert!(r.error.as_deref().unwrap().contains("65535"));
        let mut r = Recorder::default();
        r.begin_segment("szx", vec![1]);
        r.ins = vec![0; 65_535];
        r.end_frame();
        assert!(r.error.as_deref().unwrap().contains("65534"));
    }

    #[test]
    fn a_first_frame_of_no_instructions_raises_the_interrupt_before_the_first_instruction() {
        let blocks = vec![
            Block::Snapshot {
                extension: "szx".to_string(),
                data: vec![],
            },
            Block::Input {
                frames: vec![
                    Frame {
                        fetches: 0,
                        ins: vec![],
                    },
                    Frame {
                        fetches: 2,
                        ins: vec![],
                    },
                ],
            },
        ];
        let mut replay = Replay::new(blocks);
        assert!(matches!(replay.next(), Next::Load { .. }));
        assert!(matches!(replay.next(), Next::Interrupt));
        assert!(matches!(replay.next(), Next::Running));
        replay.count_fetches(0, 2, false);
        assert!(matches!(replay.next(), Next::Finished));
    }
}
