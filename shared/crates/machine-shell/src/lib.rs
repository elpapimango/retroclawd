//! What the adapters of the smaller machines share. A machine implements [`Emulated`], and [`Shell`] is its
//! `MachineAdapter`: the registry of instances, the panic guards and the answers to the host's commands. [`envelope`] wraps
//! save states and [`Resampler`] makes the sound chips' levels into samples.
#![forbid(unsafe_code)]

pub mod envelope;
mod resampler;
mod save_file;
mod shell;

pub use resampler::Resampler;
pub use save_file::SaveFile;
pub use shell::{
    Emulated, Shell, blob, bool_option, choice, enum_option, file_option, flag, text_option,
};
#[cfg(feature = "debug")]
pub use shell::{mos6502_registers, register, snapshot, z80_registers};
