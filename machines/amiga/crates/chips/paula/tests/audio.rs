//! Paula audio: the four DMA channels (facts Y1-Y10 in machines/amiga/docs/hardware-facts.md).
use paula::audio::{Audio, MIN_PERIOD};

const LINE: u16 = 227;

struct Rig {
    audio: Audio,
    mem: Vec<u8>,
    hpos: u16,
    left: Vec<i32>,
    right: Vec<i32>,
    irq: [Vec<usize>; 4],
    cc: usize,
}

impl Rig {
    fn new() -> Self {
        Self {
            audio: Audio::new(),
            mem: vec![0; 0x1000],
            hpos: 0,
            left: Vec::new(),
            right: Vec::new(),
            irq: Default::default(),
            cc: 0,
        }
    }

    fn words(&mut self, at: usize, w: &[u16]) {
        for (i, v) in w.iter().enumerate() {
            self.mem[at + 2 * i] = (v >> 8) as u8;
            self.mem[at + 2 * i + 1] = *v as u8;
        }
    }

    fn channel(&mut self, ch: usize, at: u32, len: u16, per: u16, vol: u16) {
        self.audio.write_ptr(ch, true, (at >> 16) as u16);
        self.audio.write_ptr(ch, false, at as u16);
        self.audio.write_len(ch, len);
        self.audio.write_per(ch, per);
        self.audio.write_vol(ch, vol);
    }

    fn run(&mut self, clocks: usize) {
        for _ in 0..clocks {
            let mem = &self.mem;
            let ev = self.audio.colour_clock(self.hpos, |a| {
                let i = (a as usize) & !1;
                u16::from(mem[i % mem.len()]) << 8 | u16::from(mem[(i + 1) % mem.len()])
            });
            for (c, f) in ev.irq.iter().enumerate() {
                if *f {
                    self.irq[c].push(self.cc);
                }
            }
            let (l, r) = self.audio.sample();
            self.left.push(l);
            self.right.push(r);
            self.cc += 1;
            self.hpos = (self.hpos + 1) % LINE;
        }
    }
}

/// The distinct values of a signal with the number of clocks each lasted (the first and last runs are cut by the window).
fn runs(x: &[i32]) -> Vec<(i32, usize)> {
    let mut out: Vec<(i32, usize)> = Vec::new();
    for &v in x {
        match out.last_mut() {
            Some((p, n)) if *p == v => *n += 1,
            _ => out.push((v, 1)),
        }
    }
    out
}

#[test]
fn a_channel_plays_its_samples_at_the_period_rate() {
    let mut r = Rig::new();
    r.words(0x100, &[0x0102, 0x0304, 0x0506, 0x0708]);
    r.channel(0, 0x100, 4, 200, 64);
    r.audio.set_dma(0b0001);
    r.run(6000);
    // volume 64 at full scale: sample * 64 * 2 (fact Y5); one value lasts one period
    let v: Vec<_> = runs(&r.left).into_iter().filter(|(x, _)| *x != 0).collect();
    let first: Vec<i32> = v.iter().take(8).map(|(x, _)| *x).collect();
    assert_eq!(first, vec![128, 256, 384, 512, 640, 768, 896, 1024]);
    for (_, n) in &v[1..7] {
        assert_eq!(*n, 200);
    }
    assert!(r.right.iter().all(|x| *x == 0), "channel 0 is the left one");
}

#[test]
fn the_length_register_reloads_the_pointer_at_the_end_of_the_block() {
    let mut r = Rig::new();
    r.words(0x100, &[0x0101, 0x0202]);
    r.channel(0, 0x100, 2, 200, 64);
    r.audio.set_dma(0b0001);
    r.run(20_000);
    // a block is 2 words = 4 samples = 800 clocks: about 25 blocks, each raising the interrupt once (fact Y3)
    let n = r.irq[0].len();
    assert!((24..=26).contains(&n), "{n} interrupts");
    let v: Vec<i32> = runs(&r.left)
        .iter()
        .map(|(x, _)| *x)
        .filter(|x| *x != 0)
        .collect();
    assert_eq!(
        &v[..6],
        &[128, 256, 128, 256, 128, 256],
        "the block repeats from its start"
    );
}

#[test]
fn length_zero_means_65536_words() {
    let mut r = Rig::new();
    r.channel(0, 0x100, 0, MIN_PERIOD, 64);
    r.audio.set_dma(0b0001);
    r.run(2_000_000);
    assert_eq!(
        r.irq[0].len(),
        1,
        "only the first block start in 2 million clocks"
    );
}

#[test]
fn a_period_below_the_minimum_is_clamped() {
    let mut r = Rig::new();
    r.words(0x100, &[0x0100, 0x0200]);
    r.channel(0, 0x100, 2, 20, 64);
    r.audio.set_dma(0b0001);
    r.run(5000);
    let v: Vec<_> = runs(&r.left).into_iter().filter(|(x, _)| *x != 0).collect();
    for (_, n) in &v[1..v.len() - 1] {
        assert!(*n >= MIN_PERIOD as usize - 1, "a sample lasted {n} clocks");
    }
}

#[test]
fn volume_scales_the_sample_and_64_equals_full_scale_per_the_facts() {
    for (vol, want) in [
        (64, 127 * 128),
        (63, 127 * 126),
        (32, 127 * 64),
        (1, 127 * 2),
        (0, 0),
        (100, 127 * 128),
    ] {
        let mut r = Rig::new();
        r.words(0x100, &[0x7F7F, 0x7F7F]);
        r.channel(0, 0x100, 2, 200, vol);
        r.audio.set_dma(0b0001);
        r.run(3000);
        assert_eq!(r.left.iter().copied().max().unwrap(), want, "volume {vol}");
    }
}

#[test]
fn channels_0_and_3_go_left_1_and_2_right() {
    for (ch, left) in [(0, true), (1, false), (2, false), (3, true)] {
        let mut r = Rig::new();
        r.words(0x100, &[0x4040, 0x4040]);
        r.channel(ch, 0x100, 2, 200, 64);
        r.audio.set_dma(1 << ch);
        r.run(3000);
        let (on, off) = if left {
            (&r.left, &r.right)
        } else {
            (&r.right, &r.left)
        };
        assert!(on.iter().any(|x| *x != 0), "channel {ch} is silent");
        assert!(off.iter().all(|x| *x == 0), "channel {ch} leaks");
    }
}

#[test]
fn attached_channels_modulate_volume_and_period() {
    // channel 0 attached as a volume modulator of channel 1: its words are volumes, one per its period
    let mut r = Rig::new();
    r.words(0x100, &[0x7F7F, 0x7F7F]);
    r.words(0x200, &[16, 32, 64, 8]);
    r.channel(1, 0x100, 2, 200, 64);
    r.channel(0, 0x200, 4, 500, 64);
    r.audio.set_adkcon(0x0001);
    r.audio.set_dma(0b0011);
    r.run(6000);
    assert!(
        r.left.iter().all(|x| *x == 0),
        "an attached channel is silent"
    );
    let levels: Vec<i32> = runs(&r.right)
        .into_iter()
        .map(|(x, _)| x)
        .filter(|x| *x != 0)
        .collect();
    assert!(
        levels.contains(&(127 * 32))
            && levels.contains(&(127 * 64))
            && levels.contains(&(127 * 128)),
        "{levels:?}"
    );
    // period modulation: channel 0's words become channel 1's period (clocks per sample)
    let mut r = Rig::new();
    r.words(0x100, &[0x1020, 0x3040]);
    r.words(0x200, &[300, 300]);
    r.channel(1, 0x100, 2, 200, 64);
    r.channel(0, 0x200, 2, 1000, 64);
    r.audio.set_adkcon(0x0010);
    r.audio.set_dma(0b0011);
    r.run(8000);
    let held: Vec<usize> = runs(&r.right)
        .into_iter()
        .filter(|(x, _)| *x != 0)
        .map(|(_, n)| n)
        .collect();
    assert!(held.iter().skip(2).any(|n| *n == 300), "{held:?}");
}

#[test]
fn dma_off_in_the_middle_stops_the_channel_without_a_panic() {
    let mut r = Rig::new();
    r.words(0x100, &[0x7F7F, 0x7F7F]);
    r.channel(0, 0x100, 2, 200, 64);
    r.audio.set_dma(0b0001);
    r.run(1000);
    r.audio.set_dma(0);
    r.run(2000);
    let n = r.irq[0].len();
    assert!(
        r.left[1500..].iter().all(|x| *x == 0),
        "a stopped channel is silent"
    );
    r.run(2000);
    assert_eq!(r.irq[0].len(), n, "no more interrupts");
}
