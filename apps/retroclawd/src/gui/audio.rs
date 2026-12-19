use std::num::NonZero;
use std::sync::Arc;
use std::time::Duration;

use bevy::asset::Asset;
use bevy::audio::{
    AudioPlayer, ChannelCount, Decodable, PlaybackSettings, SampleRate, Source,
};
use bevy::prelude::*;
use bevy::reflect::TypePath;

use super::audio_core::{AudioControl, EmulatorAudioDecoder};
use crate::emu_thread::{AudioQueue, RequestedCount, UnderrunCount};

/// A `Decodable` asset type whose "decoding" is really just draining a
/// live, ever-growing `AudioQueue` -- see `Decodable` and `Source`'s impls
/// below. There's exactly one of these per run (`setup_audio` creates and
/// plays it once), not a real per-file asset; it exists at all because
/// Bevy's audio playback API is built around `Handle<Source>` +
/// `AudioPlayer`, and `Decodable`/`add_audio_source` is the documented
/// escape hatch for streaming synthesized audio instead of a decoded file
/// (see `bevy_audio::audio_source::Decodable`'s own doc comment).
///
/// `output_rate` is the real audio output device's own configured sample
/// rate (queried via `cpal` in `setup_audio`). This exists because of a
/// real, confirmed bug: Bevy's `Decodable`/`add_audio_source` escape hatch
/// does NOT resample a custom source to the device's real rate the way
/// normal file-decoded playback does (rodio's own `Mixer::add` wraps every
/// appended source in a `UniformSourceIterator` that resamples to the
/// mixer's fixed rate -- confirmed by reading rodio's `mixer.rs` -- but
/// Bevy's `sink.append(decoder...)` path for a custom `Decodable` doesn't
/// go through that same conversion). Diagnosed live: with a 44100Hz-
/// declared source played on a real 48000Hz-configured device, the
/// backend pulled samples from `EmulatorAudioDecoder` at ~48000/sec (not
/// 44100/sec) with zero conversion -- every real second was ~8% short of
/// actual generated audio, heard as continuous skipping, not an
/// occasional glitch (diagnostic log evidence: `requested/s` tracked the
/// real device rate, not `machine::AUDIO_SAMPLE_RATE`). Since Bevy/rodio
/// won't do this conversion for us on this code path, `EmulatorAudioDecoder`
/// does its own linear-interpolation resampling instead.
#[derive(Asset, TypePath, Clone)]
pub(crate) struct EmulatorAudio {
    queue: AudioQueue,
    underrun_count: UnderrunCount,
    requested_count: RequestedCount,
    control: Arc<AudioControl>,
    output_rate: u32,
    /// The machine's sample layout (`Machine::audio_format`).
    format: machine::AudioFormat,
}

impl Source for EmulatorAudioDecoder {
    fn current_span_len(&self) -> Option<usize> {
        None // infinite stream
    }

    fn channels(&self) -> ChannelCount {
        NonZero::new(2).unwrap()
    }

    fn sample_rate(&self) -> SampleRate {
        // `output_rate` is validated non-zero when `setup_audio` obtains
        // it (falls back to `machine::AUDIO_SAMPLE_RATE`, itself a fixed
        // non-zero constant, if the real device query fails).
        NonZero::new(self.output_rate).unwrap()
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

impl Decodable for EmulatorAudio {
    type Decoder = EmulatorAudioDecoder;

    fn decoder(&self) -> Self::Decoder {
        EmulatorAudioDecoder::new(
            self.queue.clone(),
            self.underrun_count.clone(),
            self.requested_count.clone(),
            self.control.clone(),
            self.output_rate,
            self.format,
        )
    }
}

/// Wraps the emu thread's own audio queue as a Bevy resource -- the queue
/// itself is created by `emu_thread::spawn`, not here; `setup_audio` below
/// just clones it into the playable `EmulatorAudio` asset.
#[derive(Resource)]
pub(crate) struct AudioQueueRes(pub(crate) AudioQueue, pub(crate) machine::AudioFormat);

/// Wraps the emu thread's underrun counter -- see `UnderrunCount`'s doc
/// comment. Same "created by `emu_thread::spawn`, just cloned here" shape
/// as `AudioQueueRes`.
#[derive(Resource)]
pub(crate) struct UnderrunCountRes(pub(crate) UnderrunCount);

/// Wraps the emu thread's requested-sample counter -- see
/// `RequestedCount`'s doc comment. Same shape as `AudioQueueRes`/
/// `UnderrunCountRes`.
#[derive(Resource)]
pub(crate) struct RequestedCountRes(pub(crate) RequestedCount);

/// Mute/volume shared with the hotkey system -- see `AudioControl`.
#[derive(Resource, Clone, Default)]
pub(crate) struct AudioControlRes(pub(crate) Arc<AudioControl>);

/// Queries the real default output device's own configured sample rate
/// directly via `cpal` (already a transitive dependency through
/// `bevy_audio`/rodio -- added as a direct one here since we now need to
/// call it ourselves, see `EmulatorAudio`'s doc comment for why). `None`
/// if there's no default output device or the query otherwise fails --
/// `setup_audio` falls back to `machine::AUDIO_SAMPLE_RATE` (no
/// resampling needed) in that case rather than treating it as fatal.
fn default_output_sample_rate() -> Option<u32> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let device = cpal::default_host().default_output_device()?;
    let config = device.default_output_config().ok()?;
    Some(config.sample_rate())
}

/// Registers the emu thread's audio queue as a playable asset and starts
/// it playing on a loop -- the "loop" never actually restarts anything
/// (the decoder is an infinite stream, see above), it just means the sink
/// doesn't consider a never-ending source an error.
pub(crate) fn setup_audio(
    mut commands: Commands,
    mut audio_sources: ResMut<Assets<EmulatorAudio>>,
    queue: Res<AudioQueueRes>,
    underrun_count: Res<UnderrunCountRes>,
    requested_count: Res<RequestedCountRes>,
    control: Res<AudioControlRes>,
) {
    // The emu thread starts producing samples as soon as it's spawned (see
    // `gui::run_gui`), well before this `Startup` system runs -- window
    // creation, GPU adapter/device init, and shader compilation can take
    // several hundred ms to a couple of seconds, with nobody draining the
    // queue in the meantime. Whatever backlog built up during that window
    // is stale, pre-playback audio, not real dropped audio -- clear it right
    // before playback starts so it doesn't become permanent latency for the
    // rest of the session (production/consumption rates match from here on,
    // so nothing would otherwise shrink the queue back down later).
    queue.0.lock().unwrap().clear();

    let output_rate = default_output_sample_rate().unwrap_or(machine::AUDIO_SAMPLE_RATE);
    tracing::info!("audio: resampling to the real output device rate ({output_rate}Hz)");

    let handle = audio_sources.add(EmulatorAudio {
        queue: queue.0.clone(),
        underrun_count: underrun_count.0.clone(),
        requested_count: requested_count.0.clone(),
        control: control.0.clone(),
        output_rate,
        format: queue.1,
    });
    commands.spawn((AudioPlayer(handle), PlaybackSettings::LOOP));
}
