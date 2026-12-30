//! SNES core: 5A22 CPU, PPU1/2, S-SMP/S-DSP, DMA/HDMA, LoROM/HiROM
//!
//! See /docs/MODULE_DESIGN.md and /docs/design/ for the contract this crate
//! must implement. Do not add public API here without a ticket in plan.json.

pub mod apu;
pub mod bus;
pub mod core;
pub mod coverage;
pub mod cpu;
pub mod cx4;
pub mod cx4_cpu;
pub mod debug;
pub mod dma;
pub mod dsp1;
pub mod executor;
pub mod gsu;
pub mod gsu_observer;
pub mod idle;
pub mod mapping;
pub mod obc1;
pub mod ppu;
pub mod rebuild;
pub mod regs;
pub mod sa1;
pub mod sdd1;
pub mod st010;
pub mod state;
pub mod system;
pub mod timing;
pub mod trace;

pub use bus::SnesBus;
pub use mapping::{map, Target};
pub use ppu::Ppu;
pub use system::SnesSystem;

/// Crate marker used by the test harness to confirm workspace wiring.
pub const CRATE_NAME: &str = "rf-snes";

#[cfg(test)]
mod tests;
