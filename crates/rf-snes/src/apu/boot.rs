//! The IPL boot handshake, high-level-emulated (ticket W6-04b;
//! `docs/design/EMULATION_CORES.md` §3.4).
//!
//! ## This is what the W6-04a ruling chose
//!
//! Option (a) was "HLE the handshake: implement the boot protocol's
//! OBSERVABLE behaviour without the ROM's bytes". This module is that.
//! It is a state machine, not SPC700 code, and it is deliberately
//! explicit about the consequence: **while the boot handshake is
//! running, the SPC700 core does not execute.** The uploaded program
//! runs on the real core the moment the handshake hands control over.
//!
//! ## The protocol
//!
//! Documented behaviour, reimplemented — not Nintendo's bytes.
//!
//! 1. **Ready.** The APU clears `$01-$EF`, which takes it 2.3 ms, then puts
//!    `$AA` in port 0 and `$BB` in port 1 and waits. A CPU that never sees
//!    this pair concludes there is no APU.
//! 2. **Start.** The CPU puts a non-zero byte in port 1, the destination
//!    address in ports 2/3, and `$CC` in port 0. The APU echoes port 0
//!    back, which is the CPU's signal that it was heard.
//! 3. **Transfer.** For each byte the CPU writes the data to port 1 and
//!    an incrementing counter, from 0, to port 0; the APU stores the byte
//!    and echoes the counter. The counter is how both sides stay in step
//!    without a clock — it is an acknowledgement, not an index.
//! 4. **Next block or run.** The CPU writes port 1 = 0 to finish (or
//!    non-zero to start another block), a new address in ports 2/3, and
//!    a counter that has jumped ahead in port 0. The jump is what
//!    distinguishes "new block" from "next byte"; how far it goes is the
//!    uploader's choice.
//! 5. **Go.** The APU jumps to the last address supplied.
//!
//! ## Its clock (ticket W43-03)
//!
//! The boot ROM is a polling program, so what a game sees depends on when
//! the ROM looks: once every 11 cycles while it waits for a byte, once
//! every 9 while it waits for the start. [`Step`] is therefore every moment
//! at which the ROM touches a port or its pointer, and the numbers between
//! them come from fullsnes, "SNES APU Main CPU Communication Port" →
//! "Boot ROM Disassembly", with the SPC700's cycle counts (this crate's own
//! vector-verified `spc700::timing::CYCLES`). A game that uploads its sound
//! program and a second later waits for an exact line of the screen is as
//! far along as on hardware only if the upload took as long.

/// SPC cycles the boot ROM spends before it publishes `$AA`/`$BB`.
///
/// fullsnes, "Boot ROM Disassembly": the ROM begins `mov x,EF` / `mov sp,x`
/// / `mov a,00`, then a loop of `mov [x],a` / `dec x` / `jnz` that clears
/// `$01-$EF`, and only then `mov [F4],AA` / `mov [F5],BB`. That is 2 + 2 +
/// 2, then 238 laps of 4 + 2 + 4 and a last one of 4 + 2 + 2, then 5 + 5:
/// 2404 cycles, about 2.3 ms.
///
/// **This delay is load-bearing, not cosmetic.** A game that reboots the
/// APU by commanding a jump to `$FFC0` is still spinning on `CMP $2140`
/// for the echo of that jump's counter. Republishing `$AA` on the very
/// next SPC instruction overwrote the echo before the 65816 could read
/// it — Super Bonk waited for `$E3` for ever while the port held `$AA`.
pub const IPL_INIT_CYCLES: u16 = 2404;

/// Where the boot ROM publishes `$AA`/`$BB`: a program may jump straight to
/// it and skip what comes before, the stack pointer and the clearing
/// (fullsnes: "Some programs are also injumping to ROM:FFC9h"). One that
/// *calls* it gets its memory and its stack back: the next upload then ends
/// with the address of a `RET` (Bebe's Kids).
pub const PUBLISH_ENTRY: u16 = 0xFFC9;

/// The next thing the boot ROM touches.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// `mov [F4],AA`, after the clearing.
    PublishAa,
    /// `mov [F5],BB`.
    PublishBb,
    /// `cmp [F4],CC` looks for the start.
    Start,
    /// `movw ya,[F6]` reads the address, a byte at a time.
    AddressLow,
    AddressHigh,
    /// `movw ya,[F4]` reads the kick and the command.
    Kick,
    Command,
    /// `mov [F4],a` echoes the kick.
    EchoKick,
    /// `mov y,[F4]` waits for the first counter, which is 0.
    FirstCounter,
    /// `cmp y,[F4]` looks for the next counter.
    Counter,
    /// The second `cmp y,[F4]`: has the counter really jumped ahead?
    Jumped,
    /// `mov a,[F5]` reads the data byte.
    Data,
    /// `mov [F4],y` echoes the counter.
    EchoCounter,
    /// `mov [[00]+y],a` stores the byte.
    Store,
    /// `jmp [0000+x]` starts the program.
    Go,
    /// The program has the machine.
    Running,
    /// `mov [x],a` clears `$01-$EF`; here all of it at the last lap.
    Clear,
}

impl Step {
    /// In the order of their saved numbers.
    const ALL: [Self; 17] = [
        Self::PublishAa,
        Self::PublishBb,
        Self::Start,
        Self::AddressLow,
        Self::AddressHigh,
        Self::Kick,
        Self::Command,
        Self::EchoKick,
        Self::FirstCounter,
        Self::Counter,
        Self::Jumped,
        Self::Data,
        Self::EchoCounter,
        Self::Store,
        Self::Go,
        Self::Running,
        Self::Clear,
    ];
}

/// What the boot ROM did to the outside this cycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BootAction {
    None,
    /// Wrote `value` to `$F4 + index`, where the CPU reads it.
    Port {
        index: usize,
        value: u8,
    },
    /// Jumped to the uploaded program.
    Run {
        entry: u16,
    },
}

/// The HLE boot handshake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IplBoot {
    step: Step,
    /// SPC cycles until `step` happens, at least 1.
    left: u16,
    /// The ROM's Y: the counter expected next, and the low byte of where
    /// the byte goes. The high byte is in ARAM, at the pointer in `$00`.
    counter: u8,
    /// The kick or data byte between the read and its use.
    held: u8,
    /// Whether the command was to go rather than to transfer.
    go: bool,
    /// Bytes transferred, so tests can assert the upload actually moved.
    pub transferred: usize,
}

impl Default for IplBoot {
    fn default() -> Self {
        Self::new()
    }
}

impl IplBoot {
    /// The boot ROM started from its reset vector.
    #[must_use]
    pub fn new() -> Self {
        Self::entered_at(0xFFC0)
    }

    /// The boot ROM entered at `pc`, by reset or by a program that wants
    /// another upload.
    #[must_use]
    pub fn entered_at(pc: u16) -> Self {
        let (step, left) = if pc < PUBLISH_ENTRY {
            (Step::Clear, IPL_INIT_CYCLES - 5 - 5)
        } else {
            (Step::PublishAa, 5)
        };
        Self {
            step,
            left,
            counter: 0,
            held: 0,
            go: false,
            transferred: 0,
        }
    }

    /// Whether the uploaded program has the machine.
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.step == Step::Running
    }

    /// Whether the ROM is waiting for a game to start an upload.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.step == Step::Start
    }

    /// One SPC cycle of the boot ROM. `ports_in` is what the CPU last wrote
    /// to `$2140-$2143`.
    ///
    /// The ports are sampled when the ROM reads them, not when the CPU
    /// writes them: a 16-bit `STA $2140` lands as two byte writes, port 0
    /// first, and reacting to the first of them would read the command one
    /// instruction too early (ticket W7-08).
    pub fn poll(&mut self, ports_in: [u8; 4], aram: &mut [u8]) -> BootAction {
        self.left -= 1;
        if self.left > 0 {
            return BootAction::None;
        }
        let mut action = BootAction::None;
        // Cycles from this access to the next one: the rest of this
        // instruction, the instructions between them, and the next one up
        // to its own access (the last cycle of all but the word moves and
        // the compare with a constant).
        let (step, left) = match self.step {
            Step::Clear => {
                aram[0x01..=0xEF].fill(0);
                (Step::PublishAa, 5)
            }
            Step::PublishAa => {
                action = BootAction::Port {
                    index: 0,
                    value: 0xAA,
                };
                (Step::PublishBb, 5)
            }
            Step::PublishBb => {
                action = BootAction::Port {
                    index: 1,
                    value: 0xBB,
                };
                (Step::Start, 4)
            }
            Step::Start if ports_in[0] == 0xCC => (Step::AddressLow, 1 + 2 + 4 + 3),
            Step::Start => (Step::Start, 1 + 4 + 4),
            Step::AddressLow => {
                self.held = ports_in[2];
                (Step::AddressHigh, 2)
            }
            Step::AddressHigh => {
                aram[0] = self.held;
                aram[1] = ports_in[3];
                (Step::Kick, 5 + 3)
            }
            Step::Kick => {
                self.held = ports_in[0];
                (Step::Command, 2)
            }
            Step::Command => {
                self.go = ports_in[1] == 0;
                (Step::EchoKick, 4)
            }
            Step::EchoKick => {
                action = BootAction::Port {
                    index: 0,
                    value: self.held,
                };
                if self.go {
                    (Step::Go, 2 + 2 + 2 + 6)
                } else {
                    (Step::FirstCounter, 2 + 2 + 4 + 3)
                }
            }
            Step::FirstCounter if ports_in[0] != 0 => (Step::FirstCounter, 4 + 3),
            Step::FirstCounter => {
                self.counter = 0;
                (Step::Counter, 2 + 3)
            }
            Step::Counter if ports_in[0] == self.counter => (Step::Data, 2 + 3),
            // `jns` goes round again while the CPU's counter is behind,
            // which is what it is until the CPU writes the next one.
            Step::Counter if !self.jumped(ports_in[0]) => (Step::Counter, 4 + 4 + 3),
            Step::Counter => (Step::Jumped, 4 + 2 + 3),
            Step::Jumped if !self.jumped(ports_in[0]) => (Step::Counter, 4 + 3),
            Step::Jumped => (Step::AddressLow, 2 + 3),
            Step::Data => {
                self.held = ports_in[1];
                (Step::EchoCounter, 4)
            }
            Step::EchoCounter => {
                action = BootAction::Port {
                    index: 0,
                    value: self.counter,
                };
                (Step::Store, 7)
            }
            Step::Store => {
                let base = u16::from_le_bytes([aram[0], aram[1]]);
                let at = base.wrapping_add(u16::from(self.counter));
                aram[usize::from(at)] = self.held;
                self.transferred += 1;
                self.counter = self.counter.wrapping_add(1);
                if self.counter != 0 {
                    (Step::Counter, 2 + 4 + 3)
                } else {
                    // `inc [01]` leaves its sign for the `jns` that follows.
                    aram[1] = aram[1].wrapping_add(1);
                    if aram[1] & 0x80 == 0 {
                        (Step::Counter, 2 + 2 + 4 + 4 + 3)
                    } else {
                        (Step::Jumped, 2 + 2 + 4 + 2 + 3)
                    }
                }
            }
            Step::Go => {
                action = BootAction::Run {
                    entry: u16::from_le_bytes([aram[0], aram[1]]),
                };
                (Step::Running, 1)
            }
            // Law 8: `left` never reaches 0 again, whoever calls.
            Step::Running => (Step::Running, 1),
        };
        self.step = step;
        self.left = left;
        action
    }

    /// The sign of `cmp y,[F4]`: set when the CPU's counter is ahead of the
    /// one expected.
    fn jumped(&self, port: u8) -> bool {
        self.counter.wrapping_sub(port) & 0x80 != 0
    }
}

/// Added to a [`Step`]'s number in a saved state, which tells it from the
/// five states (0-4) of the handshake before ticket W43-03.
const STEP_TAG: u8 = 16;

impl IplBoot {
    /// Serialise the HLE boot handshake (ticket W7-09).
    ///
    /// The handshake is a multi-frame conversation between the CPU and the
    /// APU, so a state saved during boot must resume it rather than
    /// restart it — restarting would leave the CPU waiting on a `$BBAA`
    /// that never comes again.
    pub(crate) fn save(
        &self,
        o: &mut crate::state::StateOut,
    ) -> Result<(), rf_core_api::StateError> {
        o.u8(STEP_TAG + self.step as u8)?;
        o.u16(self.left)?;
        o.u8(self.counter)?;
        o.u8(self.held)?;
        o.bool(self.go)?;
        o.usize(self.transferred)
    }

    /// `aram` is the memory loaded with this state: the pointer the ROM
    /// keeps there was not in it before ticket W43-03.
    pub(crate) fn load(
        &mut self,
        i: &mut crate::state::StateIn,
        aram: &mut [u8],
    ) -> Result<(), rf_core_api::StateError> {
        let tag = i.u8()?;
        let Some(step) = tag.checked_sub(STEP_TAG) else {
            return self.load_before_w43(tag, i, aram);
        };
        self.step = *Step::ALL.get(usize::from(step)).ok_or_else(|| {
            rf_core_api::StateError::Corrupt(format!("IPL boot step {tag} does not exist"))
        })?;
        self.left = i.u16()?.max(1);
        self.counter = i.u8()?;
        self.held = i.u8()?;
        self.go = i.bool()?;
        self.transferred = i.usize()?;
        Ok(())
    }

    /// A state of the older handshake: which of its five states it was in,
    /// the address of the next byte, and an action on its way with the
    /// cycles left until it was done.
    fn load_before_w43(
        &mut self,
        tag: u8,
        i: &mut crate::state::StateIn,
        aram: &mut [u8],
    ) -> Result<(), rf_core_api::StateError> {
        let corrupt = |what: &str, n: u8| {
            Err(rf_core_api::StateError::Corrupt(format!(
                "IPL boot {what} {n} does not exist"
            )))
        };
        let arg = i.u16()?;
        let address = i.u16()?;
        let entry = i.u16()?;
        *self = Self {
            transferred: i.usize()?,
            ..Self::new()
        };
        let mut pointer = None;
        (self.step, self.left) = match tag {
            0 => (Step::Start, 1),
            1 => {
                self.counter = arg as u8;
                pointer = Some(address.wrapping_sub(arg));
                (Step::Counter, 1)
            }
            2 => {
                pointer = Some(address);
                (Step::FirstCounter, 1)
            }
            3 => (Step::Running, 1),
            4 => (Step::Clear, arg.saturating_sub(5).max(1)),
            other => return corrupt("state", other),
        };
        if i.bool()? {
            let kind = i.u8()?;
            let left = i.u16()?;
            match kind {
                // The jump; its echo comes 12 cycles ahead of it.
                0 => {
                    let _entry = i.u16()?;
                    self.held = i.u8()?;
                    self.go = true;
                    pointer = Some(entry);
                    (self.step, self.left) = match left.checked_sub(12) {
                        Some(to_echo @ 1..) => (Step::EchoKick, to_echo),
                        _ => (Step::Go, left.max(1)),
                    };
                }
                // A byte before its echo, 16 cycles ahead of the loop's end.
                1 => {
                    let at = i.u16()?;
                    self.held = i.u8()?;
                    self.counter = i.u8()?;
                    pointer = Some(at.wrapping_sub(u16::from(self.counter)));
                    self.step = Step::EchoCounter;
                    self.left = left.saturating_sub(16).max(1);
                }
                // The byte's store and the way back to the compare.
                2 => self.left = left.max(1),
                other => return corrupt("action", other),
            }
        }
        if let Some(pointer) = pointer {
            aram[..2].copy_from_slice(&pointer.to_le_bytes());
        }
        Ok(())
    }
}
