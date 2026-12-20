//! Plays the emu thread's audio queue on the default output device with cpal. The queue is read, resampled and mixed by
//! `audio_core::EmulatorAudioDecoder` (the same reader the Bevy front end uses); this only hands its stereo frames to the device.

use std::sync::Arc;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};

use super::super::audio_core::{AudioControl, EmulatorAudioDecoder};
use crate::emu_thread::{AudioQueue, RequestedCount, UnderrunCount};

/// A playing output stream. Dropping it stops the sound.
pub(crate) struct Sound {
    _stream: cpal::Stream,
}

impl Sound {
    /// Starts playing, or says why it cannot (no device, an unsupported format).
    pub(crate) fn start(
        queue: AudioQueue,
        underrun_count: UnderrunCount,
        requested_count: RequestedCount,
        control: Arc<AudioControl>,
        format: machine::AudioFormat,
    ) -> Result<Sound, String> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("no audio output device")?;
        let supported = device
            .default_output_config()
            .map_err(|e| format!("audio output: {e}"))?;
        let output_rate = supported.sample_rate();
        let channels = usize::from(supported.channels());
        let sample_format = supported.sample_format();
        let config: cpal::StreamConfig = supported.into();
        // What built up while the window opened is stale: it would stay as latency for the whole session.
        queue.lock().unwrap().clear();
        let decoder = EmulatorAudioDecoder::new(
            queue,
            underrun_count,
            requested_count,
            control,
            output_rate,
            format,
        );
        tracing::info!(
            "audio: resampling to the output device rate ({output_rate}Hz, {channels} channels, {sample_format:?})"
        );
        let stream = match sample_format {
            cpal::SampleFormat::F32 => build::<f32>(&device, &config, decoder, channels),
            cpal::SampleFormat::I16 => build::<i16>(&device, &config, decoder, channels),
            cpal::SampleFormat::U16 => build::<u16>(&device, &config, decoder, channels),
            cpal::SampleFormat::I32 => build::<i32>(&device, &config, decoder, channels),
            other => Err(format!("unsupported audio sample format {other:?}")),
        }?;
        stream.play().map_err(|e| format!("audio output: {e}"))?;
        Ok(Sound { _stream: stream })
    }
}

fn build<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    mut decoder: EmulatorAudioDecoder,
    channels: usize,
) -> Result<cpal::Stream, String>
where
    T: SizedSample + FromSample<f32>,
{
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _| {
                for frame in data.chunks_mut(channels) {
                    // the decoder yields interleaved stereo; a mono device gets the mix, a wider one the first two channels
                    let left = decoder.next().unwrap_or(0.0);
                    let right = decoder.next().unwrap_or(0.0);
                    for (i, out) in frame.iter_mut().enumerate() {
                        let v = match (channels, i) {
                            (1, _) => (left + right) * 0.5,
                            (_, 0) => left,
                            (_, 1) => right,
                            _ => 0.0,
                        };
                        *out = T::from_sample(v);
                    }
                }
            },
            |e| tracing::warn!("audio output error: {e}"),
            None,
        )
        .map_err(|e| format!("audio output: {e}"))
}
