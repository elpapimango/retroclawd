//! The machine side shared in spirit with rcdsdl (copied, not shared: both are proofs of concept): one instance of the
//! Genesis adapter, driven through the same typed `MachineAdapter` calls `rcd` uses. No windowing, graphics or audio here.

use std::time::Duration;

use adapter_api::{
    BinaryBlob, MachineAdapter, MachineCommand, MachineCreateRequest, MachineInstanceCallRequest,
    MachineInstanceHandle, MachineResponse,
};

const MACHINE_ID: &str = "sega-genesis";

/// One machine instance of an adapter, with the few calls the player needs.
pub struct Machine {
    adapter: &'static dyn MachineAdapter,
    instance: MachineInstanceHandle,
    pub clock_hz: u64,
    pub frame_rate: (u32, u32),
    pub pixel_aspect: (u16, u16),
    pub audio_channels: u8,
    pub audio_rate: u32,
    /// The machine has said where its own frames end; the clock budget is then only a safety limit.
    ends_frames: bool,
}

impl Machine {
    pub fn create(rom: Vec<u8>) -> Result<Self, String> {
        let adapter = sega_adapter_impl::adapter();
        let created = adapter.create_instance(MachineCreateRequest {
            machine_id: MACHINE_ID.to_string(),
            region: None,
            roms: vec![BinaryBlob {
                key: "rom".to_string(),
                bytes: rom,
            }],
            options: Vec::new(),
        })?;
        let meta = created.metadata;
        let mut machine = Machine {
            adapter,
            instance: created.instance,
            clock_hz: 0,
            frame_rate: meta.frame_rate,
            pixel_aspect: meta.pixel_aspect,
            audio_channels: meta.audio_channels.max(1),
            audio_rate: if meta.audio_sample_rate == 0 {
                44_100
            } else {
                meta.audio_sample_rate
            },
            ends_frames: false,
        };
        machine.clock_hz = match machine.call(MachineCommand::GetClockHz)? {
            MachineResponse::ClockHz(hz) => hz,
            other => return Err(format!("GetClockHz answered {other:?}")),
        };
        if machine.frame_rate.0 == 0 || machine.frame_rate.1 == 0 {
            machine.frame_rate = match machine.call(MachineCommand::GetFrameHz)? {
                MachineResponse::FrameHz(hz) => (hz as u32, 1),
                other => return Err(format!("GetFrameHz answered {other:?}")),
            };
        }
        Ok(machine)
    }

    fn call(&self, command: MachineCommand) -> Result<MachineResponse, String> {
        self.adapter
            .instance_call(self.instance, MachineInstanceCallRequest { command })
            .map(|r| r.response)
    }

    /// The machine's current frame rate: it can change as it runs (the video registers set it).
    fn current_rate(&self) -> (u32, u32) {
        match self.call(MachineCommand::GetFrameRate) {
            Ok(MachineResponse::FrameRate(n, d)) if n != 0 && d != 0 => (n, d),
            _ => self.frame_rate,
        }
    }

    /// Runs one frame and returns how long it should last in real time.
    pub fn run_frame(&mut self) -> Duration {
        let _ = self.call(MachineCommand::RequestInterrupt);
        let (num, den) = self.current_rate();
        let budget = (self.clock_hz * u64::from(den) / u64::from(num)).max(1);
        let limit = if self.ends_frames { budget * 2 } else { budget };
        let mut spent = 0u64;
        loop {
            let (cycles, frame_ended) = self.adapter.step_frame(self.instance);
            spent += u64::from(cycles);
            if frame_ended {
                self.ends_frames = true;
            }
            if frame_ended || spent >= limit {
                break;
            }
        }
        Duration::from_secs_f64(f64::from(den) / f64::from(num))
    }

    pub fn picture(&self) -> Option<(u32, u32, Vec<u8>)> {
        match self.call(MachineCommand::RenderFrame) {
            Ok(MachineResponse::Frame { width, height, rgb }) => Some((width, height, rgb)),
            _ => None,
        }
    }

    pub fn audio(&self) -> Vec<f32> {
        match self.call(MachineCommand::DrainAudio) {
            Ok(MachineResponse::AudioPcm { samples, .. }) => samples,
            _ => Vec::new(),
        }
    }

    pub fn key(&self, key: &str, pressed: bool) {
        let _ = self.call(MachineCommand::KeyEvent {
            key: key.to_string(),
            pressed,
        });
    }

    pub fn reset(&self) {
        let _ = self.call(MachineCommand::Reset);
    }
}

impl Drop for Machine {
    fn drop(&mut self) {
        let _ = self.adapter.destroy_instance(self.instance);
    }
}

