//! Sound through cpal: the machine's samples are queued and a callback on the audio thread plays them, resampled
//! (linear) from the machine's rate to the default output device's own rate.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

pub struct Audio {
    _stream: cpal::Stream,
    queue: Arc<Mutex<VecDeque<f32>>>,
    /// The most samples (not frames) to keep queued: a quarter of a second.
    max_samples: usize,
}

impl Audio {
    pub fn new(in_rate: u32, in_channels: usize) -> Result<Self, String> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("no audio output device")?;
        let supported = device.default_output_config().map_err(|e| e.to_string())?;
        if supported.sample_format() != cpal::SampleFormat::F32 {
            return Err(format!(
                "the output device wants {:?} samples, only f32 is handled here",
                supported.sample_format()
            ));
        }
        let (out_rate, out_channels) = (supported.sample_rate(), usize::from(supported.channels()));
        let queue: Arc<Mutex<VecDeque<f32>>> = Arc::default();
        let reader = queue.clone();
        let step = f64::from(in_rate) / f64::from(out_rate);
        let (mut pos, mut cur, mut next) = (1.0f64, [0.0f32; 2], [0.0f32; 2]);
        let stream = device
            .build_output_stream(
                &supported.config(),
                move |data: &mut [f32], _| {
                    let mut queue = reader.lock().unwrap();
                    for frame in data.chunks_mut(out_channels) {
                        while pos >= 1.0 {
                            cur = next;
                            next = if queue.len() >= in_channels {
                                let l = queue.pop_front().unwrap_or(0.0);
                                let r = if in_channels > 1 {
                                    queue.pop_front().unwrap_or(0.0)
                                } else {
                                    l
                                };
                                for _ in 2..in_channels {
                                    queue.pop_front();
                                }
                                [l, r]
                            } else {
                                [0.0; 2] // underrun: silence
                            };
                            pos -= 1.0;
                        }
                        let t = pos as f32;
                        let l = cur[0] + (next[0] - cur[0]) * t;
                        let r = cur[1] + (next[1] - cur[1]) * t;
                        pos += step;
                        match frame.len() {
                            1 => frame[0] = (l + r) / 2.0,
                            _ => {
                                frame[0] = l;
                                frame[1] = r;
                                frame[2..].fill(0.0);
                            }
                        }
                    }
                },
                |e| eprintln!("audio: {e}"),
                None,
            )
            .map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self {
            _stream: stream,
            queue,
            max_samples: in_rate as usize * in_channels / 4,
        })
    }

    pub fn push(&self, samples: &[f32]) {
        let mut queue = self.queue.lock().unwrap();
        queue.extend(samples);
        let excess = queue.len().saturating_sub(self.max_samples);
        queue.drain(..excess);
    }
}
