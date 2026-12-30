//! Shared emulator-core traits, bus/event contracts, frame and AV types
//!
//! This is the contract every emulator core implements (`rf-nes`, `rf-snes`,
//! …); the frontend, debugger, enhancement layer and test harness all couple
//! through it rather than through any concrete core. See
//! `docs/ARCHITECTURE.md` §5/§6 and `docs/design/CONTRACTS.md` §1 for the
//! normative spec this module implements (ticket W0-04).
//!
//! Layering law (enforced by `scripts/validate-arch.sh`): this crate depends
//! on no other `rf-*` crate and performs no wall-clock/RNG access — see
//! [`cart`] for how that constrains `EmulatorCore::load`, and
//! `docs/ARCHITECTURE.md` §6 for the determinism model.
//!
//! Do not add public API here without a ticket in plan.json.

mod cart;
mod cheat;
pub mod color;
mod core;
pub mod coverage;
mod cpu_regs;
mod error;
mod event;
mod frame_bundle;
pub mod gsu_poly;
mod hooks;
mod input;
pub mod observe;
mod rebuild;
mod state_view;
mod triple_buffer;
mod video;
mod watch;

pub use cart::CartImage;
pub use cheat::{
    install_rom_overrides, resolve_rom_override, RamWrite, RomOverride, MAX_ROM_OVERRIDES,
};
pub use core::{CoreConfig, CoreSink, EmulatorCore, ResetKind, Step, StepResult};
pub use coverage::{
    CodeAddr, CoverageLog, IndirectEdge, IndirectKind, InterruptEntry, InterruptKind,
};
pub use cpu_regs::{CpuRegs, Mos6502Regs, Wdc65816Regs};
pub use error::{CoreError, StateError};
pub use event::{CoreEvent, EventMask};
pub use frame_bundle::{FrameBundle, FrameBundleBuilder};
pub use hooks::{FunctionEvent, HookCtx};
pub use input::{InputFrame, MAX_INPUT_PORTS};
pub use observe::{BusAccess, StepFacts, StepObserver};
pub use rebuild::RebuildStats;
pub use state_view::{StateReader, StateView, StateWriter};
pub use triple_buffer::{triple_buffer, TripleBufferReader, TripleBufferWriter};
pub use video::{
    hires_main_dots, ColorMathOp, LineColorChange, LineRegisters, Mode7Frame, Mode7Registers,
    OverlayPixel, PixelLayer, PpuPixel, SubLine, SubPixel,
};
pub use watch::{MemWatch, WatchAccess, WatchSpace, WatchTable, MAX_WATCHES};

/// Crate marker used by the test harness to confirm workspace wiring.
pub const CRATE_NAME: &str = "rf-core-api";

#[cfg(test)]
mod tests {
    #[test]
    fn crate_is_wired() {
        assert_eq!(super::CRATE_NAME, "rf-core-api");
    }
}
