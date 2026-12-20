//! Sound the Bevy way: an audio asset whose decoder pulls the machine's queued samples (resampled, linear, to the
//! output device's own rate) and plays it as a never-ending source, as `rcd` does.

use std::collections::VecDeque;
use std::num::NonZero;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bevy::asset::Asset;
use bevy::audio::{ChannelCount, Decodable, Sample, SampleRate, Source};
use bevy::reflect::TypePath;

pub type Queue = Arc<Mutex<VecDeque<f32>>>;

/// The default output device's sample rate (`None` when there is no device).
pub fn output_rate() -> Option<u32> {
    use cpal::traits::{DeviceTrait, HostTrait};
    cpal::default_host()
        .default_output_device()?
        .default_output_config()
        .ok()
        .map(|c| c.sample_rate())
}

#[derive(Asset, TypePath, Clone)]
pub struct EmulatorAudio {
    pub queue: Queue,
    pub in_rate: u32,
    pub in_channels: usize,
    pub out_rate: u32,
}

pub struct Decoder {
    source: EmulatorAudio,
    position: f64,
    prev: [f32; 2],
    next: [f32; 2],
    right_pending: Option<f32>,
}

impl Decoder {
    fn pop(&self) -> [f32; 2] {
        let channels = self.source.in_channels;
        let mut queue = self.source.queue.lock().unwrap();
        if queue.len() < channels {
            return [0.0; 2]; // underrun: silence
        }
        let l = queue.pop_front().unwrap_or(0.0);
        let r = if channels > 1 {
            queue.pop_front().unwrap_or(0.0)
        } else {
            l
        };
        if channels > 2 {
            queue.drain(..channels - 2);
        }
        [l, r]
    }
}

impl Iterator for Decoder {
    type Item = Sample;

    fn next(&mut self) -> Option<Sample> {
        if let Some(right) = self.right_pending.take() {
            return Some(right);
        }
        let t = self.position as f32;
        let [l, r] = [0, 1].map(|c| self.prev[c] + (self.next[c] - self.prev[c]) * t);
        self.position += f64::from(self.source.in_rate) / f64::from(self.source.out_rate);
        while self.position >= 1.0 {
            self.position -= 1.0;
            self.prev = self.next;
            self.next = self.pop();
        }
        self.right_pending = Some(r);
        Some(l)
    }
}

impl Source for Decoder {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> ChannelCount {
        NonZero::new(2).unwrap()
    }
    fn sample_rate(&self) -> SampleRate {
        NonZero::new(self.source.out_rate).unwrap()
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

impl Decodable for EmulatorAudio {
    type Decoder = Decoder;

    fn decoder(&self) -> Decoder {
        Decoder {
            source: self.clone(),
            position: 0.0,
            prev: [0.0; 2],
            next: [0.0; 2],
            right_pending: None,
        }
    }
}
