//! SNES save-state regions (ticket W7-09; FR-STATE-001/002/003).
//!
//! ## Why this crate writes bytes and not chunks
//!
//! `scripts/validate-arch.sh` forbids a core from importing `rf-state`, so
//! nothing here knows what a `.rfstate` chunk is. A core writes its raw
//! state in a fixed order through [`rf_core_api::StateWriter`] and reads it
//! back in the same order; framing, versioning and compression are
//! `rf-state`'s job. The region-to-tag table lives in the shell, which is
//! the only layer allowed to see both — `retroforge::snes_save_state`.
//!
//! This mirrors `rf-nes::state` deliberately. Two cores solving the same
//! problem two different ways would make the shell's job the union of both.
//!
//! ## Frame boundaries only, and what that buys
//!
//! FR-STATE-001 takes states at frame boundaries only. That is what lets
//! [`Ppu::line_state`] stay out of these payloads: it is per-frame scratch,
//! cleared at every frame start and refilled scanline by scanline as HDMA
//! runs, so at a frame boundary it holds last frame's leftovers and is
//! about to be discarded. Saving it would serialise 239 optional structs
//! that the next frame overwrites before reading. **This is a real
//! assumption, not a shortcut** — a mid-frame save would need it, and the
//! roundtrip test in the shell is what would catch its absence.
//!
//! ## Every field, or the hash test fails
//!
//! FR-STATE-002 wants a restored machine to be hash-identical to one that
//! never stopped. A missed field usually survives a one-frame check and
//! diverges later, so the shell's roundtrip runs N frames after the
//! restore and compares against an uninterrupted run of the same length.

use rf_core_api::{StateError, StateReader, StateWriter};

/// One save-state region. Each maps 1:1 to a chunk tag in
/// `docs/design/SAVE_STATES.md` §2's table; the tag names live in
/// `rf-state`'s registry, not here.
///
/// The SNES has two memories the NES does not — 64 KiB of ARAM and eight
/// DMA channels — and §2's table has no tag for either. They ride in the
/// chunk that owns them rather than inventing tags the format spec does
/// not define: **ARAM is part of `APU_`** (it is the APU's RAM, and the
/// SPC700 is meaningless without it) and **the DMA channels are part of
/// `CPU_`** (they are CPU-side bus hardware, and HDMA's per-line walk
/// state advances with the raster, not with the cartridge).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateRegion {
    /// `CPU_` — the 65816 register file, plus the bus-side counters that
    /// advance in lock-step with it: raster timing, the maths unit, IRQ/
    /// NMI enables, the WRAM port, joypad latches, open bus, and all
    /// eight DMA/HDMA channels.
    Cpu,
    /// `PPU_` — every PPU register, including mode 7, the windows,
    /// colour math, mosaic and SETINI. Not the memories below.
    Ppu,
    /// `APU_` — the SPC700 register file, its 64 KiB of ARAM, the three
    /// timers, the port pairs, the IPL boot handshake and the whole S-DSP
    /// (eight voices with their BRR decode cursors, the echo ring and the
    /// noise LFSR).
    Apu,
    /// `WRAM` — 128 KiB of console work RAM.
    Wram,
    /// `VRAM` — 64 KiB of video RAM.
    Vram,
    /// `OAM_` — the sprite table, low and high halves.
    Oam,
    /// `CGRM` — 256 BGR555 palette entries.
    Cgram,
    /// `MAPR` — the cartridge map mode. The SNES equivalent of a mapper
    /// number: it decides how every address decodes, so a state restored
    /// against the wrong one would read the whole ROM through the wrong
    /// window.
    Mapper,
    /// `CART` — battery-backed SRAM.
    Cart,
}

impl StateRegion {
    /// Every region, in the order a full state writes them.
    pub const ALL: [StateRegion; 9] = [
        StateRegion::Cpu,
        StateRegion::Ppu,
        StateRegion::Apu,
        StateRegion::Wram,
        StateRegion::Vram,
        StateRegion::Oam,
        StateRegion::Cgram,
        StateRegion::Mapper,
        StateRegion::Cart,
    ];
}

/// Little-endian byte sink over a [`StateWriter`].
pub struct StateOut<'a> {
    inner: &'a mut dyn StateWriter,
}

impl<'a> StateOut<'a> {
    pub fn new(inner: &'a mut dyn StateWriter) -> Self {
        Self { inner }
    }
    pub fn u8(&mut self, v: u8) -> Result<(), StateError> {
        self.inner.write_all(&[v])
    }
    pub fn i8(&mut self, v: i8) -> Result<(), StateError> {
        self.u8(v as u8)
    }
    pub fn bool(&mut self, v: bool) -> Result<(), StateError> {
        self.u8(u8::from(v))
    }
    pub fn u16(&mut self, v: u16) -> Result<(), StateError> {
        self.inner.write_all(&v.to_le_bytes())
    }
    pub fn i16(&mut self, v: i16) -> Result<(), StateError> {
        self.inner.write_all(&v.to_le_bytes())
    }
    pub fn u32(&mut self, v: u32) -> Result<(), StateError> {
        self.inner.write_all(&v.to_le_bytes())
    }
    pub fn u64(&mut self, v: u64) -> Result<(), StateError> {
        self.inner.write_all(&v.to_le_bytes())
    }
    pub fn usize(&mut self, v: usize) -> Result<(), StateError> {
        self.u32(v as u32)
    }
    pub fn bytes(&mut self, v: &[u8]) -> Result<(), StateError> {
        self.inner.write_all(v)
    }
    /// A length-prefixed byte block, for the memories whose size depends
    /// on the cartridge (SRAM).
    pub fn blob(&mut self, v: &[u8]) -> Result<(), StateError> {
        self.u32(v.len() as u32)?;
        self.bytes(v)
    }
    /// `Option<u8>`, as a present-flag then the value. Used for the
    /// write-twice latches, where "no pending byte" and "a pending zero"
    /// are different machines.
    pub fn opt_u8(&mut self, v: Option<u8>) -> Result<(), StateError> {
        self.bool(v.is_some())?;
        self.u8(v.unwrap_or(0))
    }
}

/// Little-endian byte source over a [`StateReader`].
pub struct StateIn<'a> {
    inner: &'a mut dyn StateReader,
}

impl<'a> StateIn<'a> {
    pub fn new(inner: &'a mut dyn StateReader) -> Self {
        Self { inner }
    }
    pub fn u8(&mut self) -> Result<u8, StateError> {
        let mut b = [0u8; 1];
        self.inner.read_exact(&mut b)?;
        Ok(b[0])
    }
    pub fn i8(&mut self) -> Result<i8, StateError> {
        Ok(self.u8()? as i8)
    }
    pub fn bool(&mut self) -> Result<bool, StateError> {
        Ok(self.u8()? != 0)
    }
    pub fn u16(&mut self) -> Result<u16, StateError> {
        let mut b = [0u8; 2];
        self.inner.read_exact(&mut b)?;
        Ok(u16::from_le_bytes(b))
    }
    pub fn i16(&mut self) -> Result<i16, StateError> {
        Ok(self.u16()? as i16)
    }
    pub fn u32(&mut self) -> Result<u32, StateError> {
        let mut b = [0u8; 4];
        self.inner.read_exact(&mut b)?;
        Ok(u32::from_le_bytes(b))
    }
    pub fn u64(&mut self) -> Result<u64, StateError> {
        let mut b = [0u8; 8];
        self.inner.read_exact(&mut b)?;
        Ok(u64::from_le_bytes(b))
    }
    pub fn usize(&mut self) -> Result<usize, StateError> {
        Ok(self.u32()? as usize)
    }
    pub fn fill(&mut self, buf: &mut [u8]) -> Result<(), StateError> {
        self.inner.read_exact(buf)
    }
    /// Read a length-prefixed block into an existing buffer, **refusing a
    /// size that disagrees** rather than resizing.
    ///
    /// A state whose SRAM is a different size than the cartridge now
    /// mapped is a state for a different cartridge, and silently growing
    /// the buffer would hand the game a save file it never wrote.
    pub fn blob_into(&mut self, buf: &mut [u8], what: &'static str) -> Result<(), StateError> {
        let len = self.usize()?;
        if len != buf.len() {
            return Err(StateError::Corrupt(format!(
                "{what}: state holds {len} bytes but this cartridge has {}",
                buf.len()
            )));
        }
        self.fill(buf)
    }
    pub fn opt_u8(&mut self) -> Result<Option<u8>, StateError> {
        let present = self.bool()?;
        let v = self.u8()?;
        Ok(present.then_some(v))
    }
}

impl crate::system::SnesSystem {
    /// Write one region's bytes (ticket W7-09, FR-STATE-001).
    ///
    /// # Errors
    /// Propagates the sink's [`StateError::Io`].
    pub fn save_region(
        &self,
        region: StateRegion,
        w: &mut dyn StateWriter,
    ) -> Result<(), StateError> {
        let o = &mut StateOut::new(w);
        match region {
            StateRegion::Cpu => {
                self.cpu.save(o)?;
                o.u64(self.master_cycles)?;
                // Bit 0: an NMI awaiting dispatch. Bits 1 and 2: an NMI and
                // an IRQ that rose too late for the last instruction
                // (`nmi_hold`, W14-38; `irq_hold`, W43-03). Bit 3: the H/V
                // timer was set too late for its next rise (W43-05). A state
                // written before a field was here has a 0 for it.
                o.u8(u8::from(self.pending_nmi)
                    | (u8::from(self.nmi_hold) << 1)
                    | (u8::from(self.irq_hold) << 2)
                    | (u8::from(self.bus.irq.missed) << 3))?;
                let b = &self.bus;
                o.u16(b.vram_address)?;
                o.u16(b.vram_prefetch)?;
                o.u8(b.vmain)?;
                b.math.save(o)?;
                o.u8(b.nmitimen.0)?;
                o.u16(b.irq.htime)?;
                o.u16(b.irq.vtime)?;
                o.bool(b.irq.fired)?;
                o.u32(b.wram_port.address)?;
                b.dma.save(o)?;
                o.bool(b.fast_rom)?;
                o.u8(b.open_bus)?;
                o.u64(b.apu_debt)?;
                o.u64(b.apu_overspent)?;
                o.u16(b.hv.h)?;
                o.u16(b.hv.v)?;
                o.bool(b.hv.latched)?;
                o.bool(b.hv.h_second)?;
                o.bool(b.hv.v_second)?;
                o.u8(b.hv.wrio)?;
                b.timing.save(o)?;
                b.joypads.save(o)?;
                o.bool(b.manual_latch)?;
                o.u16(b.manual_shift[0])?;
                o.u16(b.manual_shift[1])?;
                o.u8(b.hdmaen)?;
                // DSP-1 (ticket W14-19; D-010): a bus-mapped chip's live
                // protocol state, the same reasoning that puts the DMA
                // channels above in `CPU_` rather than a chunk of their
                // own — appended last so a state written before this
                // ticket and one written after only disagree in what
                // trails the byte the older format already ends at.
                // `None` (every non-DSP-1 cartridge) costs one byte.
                o.bool(b.dsp1.is_some())?;
                if let Some(d) = &b.dsp1 {
                    d.save(o)?;
                }
                // W14-47 shipped an enable-edge NMI latch here
                // (`nmi_and_line`) plus a follow-up "seen before" flag;
                // both were removed by the W14-47 follow-up ticket
                // (2026-09-20) once real ROMs (The Terminator, Super
                // Black Bass, Magical Drop II) proved the enable-edge
                // rule they backed regresses commercial titles with no
                // offsetting fix — see `SnesSystem::step`'s NMI-dispatch
                // doc. Nothing appended in their place; `pending_nmi`
                // above and the ordinary flag-edge dispatch need no
                // extra state.
                Ok(())
            }
            StateRegion::Ppu => self.bus.ppu.save(o),
            StateRegion::Apu => self.bus.apu.save(o),
            StateRegion::Wram => o.bytes(&self.bus.wram),
            StateRegion::Vram => o.bytes(&self.bus.ppu.vram),
            StateRegion::Oam => o.bytes(&self.bus.ppu.oam),
            StateRegion::Cgram => {
                for c in self.bus.ppu.cgram {
                    o.u16(c)?;
                }
                Ok(())
            }
            StateRegion::Mapper => o.u8(map_mode_bits(self.bus.mode)),
            StateRegion::Cart => {
                o.blob(&self.bus.sram)?;
                // SA-1 board state (ticket W17-01), appended the same way
                // DSP-1's `Cpu`-region chunk is: a presence flag then the
                // payload, so a state saved before this ticket and one
                // saved after only disagree in what trails the byte the
                // older format already ends at. `None` (every non-SA-1
                // cartridge) costs one byte.
                o.bool(self.bus.sa1.is_some())?;
                match &self.bus.sa1 {
                    Some(s) => {
                        s.regs.save(o)?;
                        o.blob(&s.iram)?;
                        o.blob(&s.bwram)?;
                        // Ticket W17-02: the second CPU's own register
                        // file, plus `booted` — without it a restore would
                        // re-fetch the reset vector on its very next step
                        // whenever Reset happened to read deasserted,
                        // silently restarting the SA-1 program. `credit`
                        // rides along too (clamped to a plain `u64`,
                        // matching the field's own type): dropping it
                        // would only cost a few master cycles of
                        // scheduling drift on the first step after load,
                        // but there is no reason to when it is one `u64`.
                        s.cpu.save(o)?;
                        o.bool(s.booted)?;
                        o.u64(s.credit)?;
                        Ok(())
                    }
                    None => Ok(()),
                }?;
                // GSU board state (ticket W18-01), same presence-flag
                // pattern as SA-1's above, appended after it so a state
                // saved before this ticket and one saved after only
                // disagree in what trails the byte the older format
                // already ends at. `None` (every non-GSU cartridge) costs
                // one byte.
                o.bool(self.bus.gsu.is_some())?;
                match &self.bus.gsu {
                    Some(g) => {
                        g.regs.save(o)?;
                        o.blob(&g.ram)?;
                        // Ticket W18-04: the credit-based interleave's
                        // banked master cycles, same reasoning as SA-1's
                        // `credit` above.
                        o.u64(g.credit)
                    }
                    None => Ok(()),
                }?;
                // CX4 board state (ticket W19-02), same presence-flag
                // pattern as SA-1/GSU above, appended last so an older
                // state and one saved after this ticket only disagree in
                // what trails the byte the older format already ends at.
                o.bool(self.bus.cx4.is_some())?;
                match &self.bus.cx4 {
                    Some(c) => c.save(o),
                    None => Ok(()),
                }?;
                // OBC1 registers (ticket W19-01), same presence-flag
                // pattern as SA-1/GSU above. No bulk buffer to append: the
                // table this chip addresses is `self.bus.sram`, already
                // saved at the top of this arm.
                o.bool(self.bus.obc1.is_some())?;
                match &self.bus.obc1 {
                    Some(regs) => regs.save(o),
                    None => Ok(()),
                }?;
                // S-DD1 registers (ticket W19-03), same presence-flag
                // pattern as SA-1/GSU/CX4/OBC1 above, appended last so an
                // older state and one saved after this ticket only disagree
                // in what trails the byte the older format already ends
                // at. The decompressor itself (`crate::sdd1::Sdd1Decompressor`)
                // is NOT part of machine state: a general-purpose DMA
                // always runs to completion within one `run_channel` call
                // in this build, so no decompression is ever in flight at
                // a frame boundary (see `crate::sdd1`'s module doc).
                o.bool(self.bus.sdd1.is_some())?;
                match &self.bus.sdd1 {
                    Some(regs) => regs.save(o),
                    None => Ok(()),
                }?;
                // ST010 (ticket W19-04), same presence-flag pattern as
                // SA-1/GSU/CX4/OBC1/S-DD1 above, appended last so an older
                // state and one saved after this ticket only disagree in
                // what trails the byte the older format already ends at.
                // The whole battery-backed RAM (including the command/busy
                // word) is the payload — see `crate::st010`'s module doc.
                // Diagnostic counters are not saved, same contract as
                // OBC1's `unknown_reg_other_writes`.
                o.bool(self.bus.st010.is_some())?;
                match &self.bus.st010 {
                    Some(c) => c.save(o),
                    None => Ok(()),
                }?;
                // Version 2: the bank behind the Super FX ROM buffer, last
                // so `migrate_cart_payload` only appends.
                o.u8(self.bus.gsu.as_ref().map_or(0, |g| g.regs.rom_buffer_bank))?;
                // Version 2 as well: the CX4's processor.
                o.bool(self.bus.cx4.is_some())?;
                match &self.bus.cx4 {
                    Some(c) => c.cpu.save(o),
                    None => Ok(()),
                }
            }
        }
    }

    /// Read one region's bytes back.
    ///
    /// # Errors
    /// [`StateError::Io`] on a short stream, or [`StateError::Corrupt`]
    /// when a payload names something this build cannot represent — an
    /// unknown map mode, a window combiner outside 0-3, an SRAM size that
    /// disagrees with the mounted cartridge.
    pub fn load_region(
        &mut self,
        region: StateRegion,
        r: &mut dyn StateReader,
    ) -> Result<(), StateError> {
        let i = &mut StateIn::new(r);
        match region {
            StateRegion::Cpu => {
                self.cpu.load(i)?;
                self.master_cycles = i.u64()?;
                let nmi_bits = i.u8()?;
                self.pending_nmi = nmi_bits & 1 != 0;
                self.nmi_hold = nmi_bits & 2 != 0;
                self.irq_hold = nmi_bits & 4 != 0;
                self.bus.irq.missed = nmi_bits & 8 != 0;
                self.bus.vram_address = i.u16()?;
                self.bus.vram_prefetch = i.u16()?;
                self.bus.vmain = i.u8()?;
                self.bus.math.load(i)?;
                let nmitimen = i.u8()?;
                self.bus.nmitimen = crate::regs::NmiTimen(nmitimen);
                self.bus.irq.htime = i.u16()?;
                self.bus.irq.vtime = i.u16()?;
                self.bus.irq.fired = i.bool()?;
                self.bus.wram_port.address = i.u32()?;
                self.bus.dma.load(i)?;
                self.bus.fast_rom = i.bool()?;
                self.bus.open_bus = i.u8()?;
                self.bus.apu_debt = i.u64()?;
                self.bus.apu_overspent = i.u64()?;
                self.bus.hv.h = i.u16()?;
                self.bus.hv.v = i.u16()?;
                self.bus.hv.latched = i.bool()?;
                self.bus.hv.h_second = i.bool()?;
                self.bus.hv.v_second = i.bool()?;
                self.bus.hv.wrio = i.u8()?;
                self.bus.timing.load(i)?;
                let line_start = self.master_cycles.wrapping_sub(self.bus.timing.line_cycles);
                self.bus.timing.line_phase = line_start % crate::dma::CLOCK;
                self.restart_rows();
                self.bus.joypads.load(i)?;
                self.bus.manual_latch = i.bool()?;
                self.bus.manual_shift[0] = i.u16()?;
                self.bus.manual_shift[1] = i.u16()?;
                self.bus.hdmaen = i.u8()?;
                // DSP-1 — see the matching write above. A state saved
                // with the chip present but loaded onto a bus with none
                // (or the reverse) would mean the cartridge changed
                // underneath the state, which `load_region`'s SRAM-size
                // check above already treats as this state's problem to
                // report rather than paper over; DSP-1 presence has no
                // such check yet, so a mismatch here is silently
                // resynchronised from the payload's own flag instead.
                if i.bool()? {
                    let mut d = self.bus.dsp1.take().unwrap_or_default();
                    d.load(i)?;
                    self.bus.dsp1 = Some(d);
                } else {
                    self.bus.dsp1 = None;
                }
                // W14-47's enable-edge latch and its follow-up's "seen
                // before" flag are gone (see the matching write above) —
                // nothing left to read here.
                Ok(())
            }
            StateRegion::Ppu => self.bus.ppu.load(i),
            StateRegion::Apu => self.bus.apu.load(i),
            StateRegion::Wram => i.fill(&mut self.bus.wram),
            StateRegion::Vram => i.fill(&mut self.bus.ppu.vram),
            StateRegion::Oam => i.fill(&mut self.bus.ppu.oam),
            StateRegion::Cgram => {
                for c in &mut self.bus.ppu.cgram {
                    *c = i.u16()?;
                }
                Ok(())
            }
            StateRegion::Mapper => {
                let bits = i.u8()?;
                self.bus.mode = map_mode_from_bits(bits)?;
                Ok(())
            }
            StateRegion::Cart => {
                i.blob_into(&mut self.bus.sram, "CART (battery SRAM)")?;
                let present = i.bool()?;
                match (self.bus.sa1.as_mut(), present) {
                    (Some(s), true) => {
                        s.regs.load(i)?;
                        i.blob_into(&mut s.iram, "SA-1 I-RAM")?;
                        i.blob_into(&mut s.bwram, "SA-1 BW-RAM")?;
                        s.cpu.load(i)?;
                        s.booted = i.bool()?;
                        s.credit = i.u64()?;
                        Ok(())
                    }
                    (None, false) => Ok(()),
                    // The cartridge mounted now disagrees with the one the
                    // state was saved against — the same class of problem
                    // `blob_into`'s size check reports above, just for
                    // "has an SA-1 board at all" instead of "what size".
                    (Some(_), false) | (None, true) => Err(StateError::Corrupt(
                        "SA-1 presence in the saved state disagrees with the mounted cartridge"
                            .to_string(),
                    )),
                }?;
                let gsu_present = i.bool()?;
                match (self.bus.gsu.as_mut(), gsu_present) {
                    (Some(g), true) => {
                        g.regs.load(i)?;
                        i.blob_into(&mut g.ram, "GSU RAM")?;
                        g.credit = i.u64()?;
                        Ok(())
                    }
                    (None, false) => Ok(()),
                    (Some(_), false) | (None, true) => Err(StateError::Corrupt(
                        "GSU presence in the saved state disagrees with the mounted cartridge"
                            .to_string(),
                    )),
                }?;
                let cx4_present = i.bool()?;
                match (self.bus.cx4.as_mut(), cx4_present) {
                    (Some(c), true) => c.load(i),
                    (None, false) => Ok(()),
                    (Some(_), false) | (None, true) => Err(StateError::Corrupt(
                        "CX4 presence in the saved state disagrees with the mounted cartridge"
                            .to_string(),
                    )),
                }?;
                let obc1_present = i.bool()?;
                match (self.bus.obc1.as_mut(), obc1_present) {
                    (Some(o), true) => o.load(i),
                    (None, false) => Ok(()),
                    (Some(_), false) | (None, true) => Err(StateError::Corrupt(
                        "OBC1 presence in the saved state disagrees with the mounted cartridge"
                            .to_string(),
                    )),
                }?;
                let sdd1_present = i.bool()?;
                match (self.bus.sdd1.as_mut(), sdd1_present) {
                    (Some(s), true) => s.load(i),
                    (None, false) => Ok(()),
                    (Some(_), false) | (None, true) => Err(StateError::Corrupt(
                        "S-DD1 presence in the saved state disagrees with the mounted cartridge"
                            .to_string(),
                    )),
                }?;
                let st010_present = i.bool()?;
                match (self.bus.st010.as_mut(), st010_present) {
                    (Some(c), true) => c.load(i),
                    (None, false) => Ok(()),
                    (Some(_), false) | (None, true) => Err(StateError::Corrupt(
                        "ST010 presence in the saved state disagrees with the mounted cartridge"
                            .to_string(),
                    )),
                }?;
                let bank = i.u8()?;
                if let Some(g) = self.bus.gsu.as_mut() {
                    g.regs.restore_rom_buffer_bank(bank);
                }
                // Absent for every other cartridge, and in an upgraded
                // version 1 state, whose CX4 never ran: it loads idle.
                let cx4_cpu_present = i.bool()?;
                if let Some(c) = self.bus.cx4.as_mut() {
                    c.cpu = crate::cx4_cpu::Cx4Cpu::default();
                    if cx4_cpu_present {
                        c.cpu.load(i)?;
                    }
                } else if cx4_cpu_present {
                    return Err(StateError::Corrupt(
                        "the saved state has a CX4 processor and the mounted cartridge has none"
                            .to_string(),
                    ));
                }
                Ok(())
            }
        }
    }
}

/// Upgrade a SNES `CART` payload from version 1 to version 2, for
/// `rf_state::MigrationRegistry::register_for_console`.
///
/// Version 2 (ticket W43-03) adds the bank the Super FX ROM buffer was
/// filled from. A version 1 state cannot say, so it gets
/// [`crate::gsu::ROM_BUFFER_BANK_UNKNOWN`], which loads as ROMBR. After it
/// comes whether a CX4 processor follows (ticket W43-04): it does not.
///
/// # Errors
/// A message naming the version when it cannot be upgraded.
pub fn migrate_cart_payload(found_version: u16, payload: &[u8]) -> Result<Vec<u8>, String> {
    if found_version != 1 {
        return Err(format!(
            "SNES CART version {found_version} cannot be upgraded; only 1 can"
        ));
    }
    let mut out = payload.to_vec();
    out.push(crate::gsu::ROM_BUFFER_BANK_UNKNOWN);
    out.push(0);
    Ok(out)
}

/// Upgrade a SNES `APU_` payload from version 2: it ends with how many port
/// writes were on their way (ticket W43-05), and there were none.
///
/// # Errors
/// A message naming the version when it cannot be upgraded.
pub fn migrate_apu_payload(found_version: u16, payload: &[u8]) -> Result<Vec<u8>, String> {
    if found_version != 2 {
        return Err(format!(
            "SNES APU_ version {found_version} cannot be upgraded; only 2 can"
        ));
    }
    let mut out = payload.to_vec();
    out.push(0);
    Ok(out)
}

/// The map mode, as one byte.
///
/// Written explicitly rather than by casting the enum: a `as u8` would
/// silently renumber every saved state the day a variant is inserted in
/// the middle, and the failure would be a game reading its own ROM through
/// the wrong window.
fn map_mode_bits(mode: rf_cart::SnesMapMode) -> u8 {
    match mode {
        rf_cart::SnesMapMode::LoRom => 0,
        rf_cart::SnesMapMode::HiRom => 1,
        // Ticket W17-01.
        rf_cart::SnesMapMode::Sa1 => 2,
        // Ticket W19-03.
        rf_cart::SnesMapMode::Sdd1 => 3,
    }
}

fn map_mode_from_bits(bits: u8) -> Result<rf_cart::SnesMapMode, StateError> {
    Ok(match bits {
        0 => rf_cart::SnesMapMode::LoRom,
        1 => rf_cart::SnesMapMode::HiRom,
        2 => rf_cart::SnesMapMode::Sa1,
        3 => rf_cart::SnesMapMode::Sdd1,
        other => {
            return Err(StateError::Corrupt(format!(
                "map mode {other} is not one of LoROM/HiROM/SA-1/S-DD1"
            )))
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cpu::CpuBus;

    struct MemStream {
        buf: Vec<u8>,
        at: usize,
    }
    impl StateWriter for MemStream {
        fn write_all(&mut self, bytes: &[u8]) -> Result<(), StateError> {
            self.buf.extend_from_slice(bytes);
            Ok(())
        }
    }
    impl StateReader for MemStream {
        fn read_exact(&mut self, out: &mut [u8]) -> Result<(), StateError> {
            let end = self.at + out.len();
            out.copy_from_slice(&self.buf[self.at..end]);
            self.at = end;
            Ok(())
        }
    }

    /// A minimal LoROM image with chipset $03 (DSP, hw=3), mirroring the
    /// helper `crate::tests::system` uses for the same purpose.
    fn dsp_lorom_image() -> Vec<u8> {
        let mut data = vec![0u8; 0x8000];
        let base = 0x7FC0;
        data[base + 0x15] = 0x20; // LoROM, SlowROM
        data[base + 0x16] = 0x03; // chipset: coprocessor nibble 0 ("DSP"), hw=3
        data[base + 0x17] = 6;
        data[base + 0x18] = 3;
        let checksum: u16 = 0xBEEF;
        data[base + 0x1C..base + 0x1E].copy_from_slice(&(checksum ^ 0xFFFF).to_le_bytes());
        data[base + 0x1E..base + 0x20].copy_from_slice(&checksum.to_le_bytes());
        data[base + 0x3C] = 0x00;
        data[base + 0x3D] = 0x80;
        data
    }

    /// Ticket W14-19 acceptance: "DSP state is in the save-state chunk
    /// and determinism tests pass". A DSP-1 mid-command (a `Collecting`
    /// with one of two parameter words already received) round-trips
    /// through `StateRegion::Cpu`, and finishing the command on the
    /// restored system reaches the same result as finishing it fresh —
    /// which a state that only saved `unknown_commands` and dropped the
    /// in-flight command would fail.
    #[test]
    fn dsp1_state_survives_a_cpu_region_round_trip() {
        let rom = dsp_lorom_image();
        let mut system = crate::SnesSystem::load(&rom).expect("DSP cart loads");
        system.bus.write(0x30_8000, 0x00); // multiply
        system.bus.write(0x30_8000, 0x00); // low byte of first param
        system.bus.write(0x30_8000, 0x40); // high byte -> first param 0x4000

        let mut stream = MemStream {
            buf: Vec::new(),
            at: 0,
        };
        system
            .save_region(StateRegion::Cpu, &mut stream)
            .expect("save");

        let mut restored = crate::SnesSystem::load(&rom).expect("DSP cart loads");
        restored
            .load_region(StateRegion::Cpu, &mut stream)
            .expect("load");

        // Finish the second parameter on both, the same way; a system
        // that lost the in-flight command would need a fresh opcode byte
        // here instead and would answer something else entirely.
        for s in [&mut system, &mut restored] {
            s.bus.write(0x30_8000, 0x00);
            s.bus.write(0x30_8000, 0x40); // second param 0x4000
            assert_eq!(s.bus.read(0x30_8000), 0x00);
            assert_eq!(s.bus.read(0x30_8000), 0x20); // 0.5*0.5 = 0.25 = 0x2000
        }
    }

    /// A cartridge with no DSP-1 round-trips the (now one byte longer)
    /// `Cpu` region with `dsp1` staying `None` throughout.
    #[test]
    fn a_plain_carts_cpu_region_round_trips_without_a_dsp1() {
        let mut system =
            crate::SnesSystem::from_rom(vec![0u8; 32 * 1024], rf_cart::SnesMapMode::LoRom, 0);
        assert!(system.bus.dsp1.is_none());
        let mut stream = MemStream {
            buf: Vec::new(),
            at: 0,
        };
        system
            .save_region(StateRegion::Cpu, &mut stream)
            .expect("save");
        system
            .load_region(StateRegion::Cpu, &mut stream)
            .expect("load");
        assert!(system.bus.dsp1.is_none());
    }

    /// A minimal SA-1 LoROM image: chipset $35 (ROM+SA-1+RAM+battery)
    /// under map mode $23, mirroring `dsp_lorom_image` above.
    fn sa1_lorom_image() -> Vec<u8> {
        let mut data = vec![0u8; 0x8000];
        let base = 0x7FC0;
        data[base + 0x15] = 0x23; // map mode SA-1
        data[base + 0x16] = 0x35; // chipset: SA-1, hw=5 (+RAM+battery)
        data[base + 0x17] = 6;
        data[base + 0x18] = 3;
        let checksum: u16 = 0xBEEF;
        data[base + 0x1C..base + 0x1E].copy_from_slice(&(checksum ^ 0xFFFF).to_le_bytes());
        data[base + 0x1E..base + 0x20].copy_from_slice(&checksum.to_le_bytes());
        data[base + 0x3C] = 0x00;
        data[base + 0x3D] = 0x80;
        data
    }

    /// Ticket W17-01 acceptance #4: "the mapping registers and BW-RAM/
    /// I-RAM contents round-trip with a test". Both the `Mapper` region
    /// (map mode) and the `Cart` region (SA-1 registers + I-RAM + BW-RAM)
    /// must carry the state, since a restore that got the map mode back
    /// but not the bank registers would resolve every SA-1 ROM address
    /// wrong.
    #[test]
    fn sa1_board_state_survives_a_mapper_and_cart_region_round_trip() {
        let rom = sa1_lorom_image();
        let mut system = crate::SnesSystem::load(&rom).expect("SA-1 cart loads");

        system.bus.write(0x00_2220, 0x85); // CXB: banked, block 5
        system.bus.write(0x00_2224, 0x03); // BMAPS: BW-RAM block 3
                                           // Ticket W17-03: SIWP/SBWE/BWPA reset to protect everything; a
                                           // real ROM enables writes first, so this test does too.
        system.bus.write(0x00_2229, 0xFF); // SIWP: enable all I-RAM chunks
        system.bus.write(0x00_2226, 0x80); // SBWE: enable BW-RAM writes
        system.bus.write(0x00_2228, 0x00); // BWPA: minimum protected floor
        system.bus.write(0x00_3000, 0x11); // I-RAM
        system.bus.write(0x00_6100, 0x22); // BW-RAM window, past the 256-byte floor

        let mut mapper_stream = MemStream {
            buf: Vec::new(),
            at: 0,
        };
        let mut cart_stream = MemStream {
            buf: Vec::new(),
            at: 0,
        };
        system
            .save_region(StateRegion::Mapper, &mut mapper_stream)
            .expect("save mapper");
        system
            .save_region(StateRegion::Cart, &mut cart_stream)
            .expect("save cart");

        let mut restored = crate::SnesSystem::load(&rom).expect("SA-1 cart loads");
        restored
            .load_region(StateRegion::Mapper, &mut mapper_stream)
            .expect("load mapper");
        restored
            .load_region(StateRegion::Cart, &mut cart_stream)
            .expect("load cart");

        assert_eq!(restored.bus.mode, rf_cart::SnesMapMode::Sa1);
        assert_eq!(restored.bus.read(0x00_3000), 0x11);
        assert_eq!(restored.bus.read(0x00_6100), 0x22);
        assert_eq!(
            restored.bus.sa1.as_ref().unwrap().regs.cxb(),
            0x85,
            "the $2220 write must have round-tripped"
        );
    }

    /// A plain cartridge's `Cart` region round-trips with `sa1` staying
    /// `None` throughout (the one-byte-longer flag this ticket added).
    #[test]
    fn a_plain_carts_cart_region_round_trips_without_an_sa1() {
        let mut system =
            crate::SnesSystem::from_rom(vec![0u8; 32 * 1024], rf_cart::SnesMapMode::LoRom, 0);
        assert!(system.bus.sa1.is_none());
        let mut stream = MemStream {
            buf: Vec::new(),
            at: 0,
        };
        system
            .save_region(StateRegion::Cart, &mut stream)
            .expect("save");
        system
            .load_region(StateRegion::Cart, &mut stream)
            .expect("load");
        assert!(system.bus.sa1.is_none());
    }

    /// A minimal GSU LoROM image: chipset $15 (ROM+Super FX+RAM+battery).
    fn gsu_lorom_image() -> Vec<u8> {
        let mut data = vec![0u8; 0x8000];
        let base = 0x7FC0;
        data[base + 0x15] = 0x20; // plain LoROM map mode
        data[base + 0x16] = 0x15; // chipset: Super FX, hw=5 (+RAM+battery)
        data[base + 0x17] = 6;
        data[base + 0x18] = 0;
        data[base - 3] = 0x05; // extended header: 32 KiB expansion RAM
        let checksum: u16 = 0xBEEF;
        data[base + 0x1C..base + 0x1E].copy_from_slice(&(checksum ^ 0xFFFF).to_le_bytes());
        data[base + 0x1E..base + 0x20].copy_from_slice(&checksum.to_le_bytes());
        data[base + 0x3C] = 0x00;
        data[base + 0x3D] = 0x80;
        data
    }

    /// Ticket W18-01 acceptance: "a save-state round trip mid-GSU-run
    /// reproduces the same frames" — the register file and RAM buffer must
    /// both round-trip through the `Cart` region.
    #[test]
    fn gsu_board_state_survives_a_cart_region_round_trip() {
        let rom = gsu_lorom_image();
        let mut system = crate::SnesSystem::load(&rom).expect("GSU cart loads");

        system.bus.write(0x00_301E, 0x34); // R15 LSB
        system.bus.write(0x00_301F, 0x12); // R15 MSB: commits, sets GO
        system.bus.write(0x00_7000, 0x99); // GSU RAM window
        system.bus.gsu.as_mut().unwrap().regs.rom_buffer_bank = 0x05;

        let mut stream = MemStream {
            buf: Vec::new(),
            at: 0,
        };
        system
            .save_region(StateRegion::Cart, &mut stream)
            .expect("save cart");

        let mut restored = crate::SnesSystem::load(&rom).expect("GSU cart loads");
        restored
            .load_region(StateRegion::Cart, &mut stream)
            .expect("load cart");

        let gsu = restored.bus.gsu.as_ref().expect("GSU board installed");
        assert!(gsu.regs.go(), "GO must round-trip set");
        assert_eq!(gsu.regs.r15(), 0x1234);
        assert_eq!(gsu.regs.rom_buffer_bank, 0x05);
        assert_eq!(restored.bus.read(0x00_7000), 0x99);

        // A version 1 state ends before the bank of the ROM buffer and the
        // CX4 flag: ROMBR (0) it is.
        let v1 = &stream.buf[..stream.buf.len() - 2];
        let mut old = MemStream {
            buf: migrate_cart_payload(1, v1).expect("migrates"),
            at: 0,
        };
        restored
            .load_region(StateRegion::Cart, &mut old)
            .expect("load migrated cart");
        assert_eq!(restored.bus.gsu.as_ref().unwrap().regs.rom_buffer_bank, 0);
        assert!(migrate_cart_payload(0, v1).unwrap_err().contains("0"));
    }

    /// A port write on its way to the sound processor is in the `Apu`
    /// region (ticket W43-05); a version 2 state has none.
    #[test]
    fn a_port_write_on_its_way_survives_an_apu_region_round_trip() {
        let rom = dsp_lorom_image();
        let save = |system: &crate::SnesSystem| {
            let mut stream = MemStream {
                buf: Vec::new(),
                at: 0,
            };
            system
                .save_region(StateRegion::Apu, &mut stream)
                .expect("save apu");
            stream
        };
        let mut system = crate::SnesSystem::load(&rom).expect("loads");
        let mut v2 = save(&system);
        assert_eq!(v2.buf.pop(), Some(0));
        system.bus.apu.cpu_write_port_at(1, 0x5A, 2);

        let mut restored = crate::SnesSystem::load(&rom).expect("loads");
        restored
            .load_region(StateRegion::Apu, &mut save(&system))
            .expect("load apu");
        restored.bus.apu.pass_port_time(2);
        assert_eq!(restored.bus.apu.ports_in[1], 0);
        restored.bus.apu.pass_port_time(1);
        assert_eq!(restored.bus.apu.ports_in[1], 0x5A);

        let mut old = MemStream {
            buf: migrate_apu_payload(2, &v2.buf).expect("migrates"),
            at: 0,
        };
        system
            .load_region(StateRegion::Apu, &mut old)
            .expect("load migrated apu");
        system.bus.apu.pass_port_time(9);
        assert_eq!(system.bus.apu.ports_in[1], 0, "nothing is on its way");
        assert!(migrate_apu_payload(1, &v2.buf).unwrap_err().contains('1'));
    }

    /// The CX4's processor is in the `Cart` region, and a version 1 state,
    /// which has none, loads with the chip idle.
    #[test]
    fn cx4_processor_survives_a_cart_region_round_trip() {
        let mut rom = gsu_lorom_image();
        rom[0x7FBF] = 0x10;
        rom[0x7FD6] = 0xF3;
        let mut system = crate::SnesSystem::load(&rom).expect("CX4 cart loads");
        system.bus.write(0x00_7F4D, 0x02);
        system.bus.write(0x00_7F4F, 0x34);
        let cpu = system.bus.cx4.as_ref().unwrap().cpu.clone();
        assert!(cpu.running);

        let mut stream = MemStream {
            buf: Vec::new(),
            at: 0,
        };
        system
            .save_region(StateRegion::Cart, &mut stream)
            .expect("save cart");
        let mut idle = MemStream {
            buf: Vec::new(),
            at: 0,
        };
        cpu.save(&mut StateOut::new(&mut idle)).expect("save cpu");
        let v1_len = stream.buf.len() - idle.buf.len() - 2;

        let mut restored = crate::SnesSystem::load(&rom).expect("CX4 cart loads");
        restored
            .load_region(StateRegion::Cart, &mut stream)
            .expect("load cart");
        assert_eq!(restored.bus.cx4.as_ref().unwrap().cpu, cpu);

        let mut old = MemStream {
            buf: migrate_cart_payload(1, &stream.buf[..v1_len]).expect("migrates"),
            at: 0,
        };
        restored
            .load_region(StateRegion::Cart, &mut old)
            .expect("load migrated cart");
        let chip = restored.bus.cx4.as_ref().unwrap();
        assert!(!chip.busy());
        assert_eq!(chip.instruction_pointer, 0x34);
    }

    /// A plain cartridge's `Cart` region round-trips with `gsu` staying
    /// `None` throughout (the one-byte-longer flag this ticket added).
    #[test]
    fn a_plain_carts_cart_region_round_trips_without_a_gsu() {
        let mut system =
            crate::SnesSystem::from_rom(vec![0u8; 32 * 1024], rf_cart::SnesMapMode::LoRom, 0);
        assert!(system.bus.gsu.is_none());
        let mut stream = MemStream {
            buf: Vec::new(),
            at: 0,
        };
        system
            .save_region(StateRegion::Cart, &mut stream)
            .expect("save");
        system
            .load_region(StateRegion::Cart, &mut stream)
            .expect("load");
        assert!(system.bus.gsu.is_none());
    }

    /// `$212D` TS (the sub-screen layer enables) round-trips through the
    /// `Ppu` region: before PPU_ v5 `Ppu::save` dropped it, so a restore
    /// kept the machine's pre-restore TS and a game that sets TS once
    /// lost its sub screen.
    #[test]
    fn ts_survives_a_ppu_region_round_trip() {
        let mut system =
            crate::SnesSystem::from_rom(vec![0u8; 32 * 1024], rf_cart::SnesMapMode::LoRom, 0);
        system.bus.ppu.write_register(0x212D, 0x16);
        let mut stream = MemStream {
            buf: Vec::new(),
            at: 0,
        };
        system
            .save_region(StateRegion::Ppu, &mut stream)
            .expect("save");

        let mut fresh =
            crate::SnesSystem::from_rom(vec![0u8; 32 * 1024], rf_cart::SnesMapMode::LoRom, 0);
        assert_eq!(fresh.bus.ppu.ts, 0);
        fresh
            .load_region(StateRegion::Ppu, &mut stream)
            .expect("load");
        assert_eq!(fresh.bus.ppu.ts, 0x16);
    }

    /// `PPU_` payloads written by the v5 code (commit cf568f88) after
    /// `$2121=07 $2122=CD` and `$2102=10 $2103=80 $2104=AB`: a low byte is
    /// pending in both ports. The second also moved to OAM word $100 and
    /// wrote five bytes there.
    const V5_LOW: &str = "0101007C010020010000000001000000004001000000000100000000000000000000000000000000000000000000030300000001100001010000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000701CD01AB16";
    const V5_HIGH: &str = "0101007C010020010000000001000000004001000000000100000000000000000000000000000000000000000000030300000001050100010000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000701CD01AB16";

    fn hex(s: &str) -> Vec<u8> {
        s.as_bytes()
            .chunks(2)
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
            .collect()
    }

    fn load_migrated(version: u16, payload: &[u8]) -> crate::SnesSystem {
        let migrated = crate::ppu::migrate_ppu_payload(version, payload).expect("migrates");
        let mut stream = MemStream {
            buf: migrated,
            at: 0,
        };
        let mut s =
            crate::SnesSystem::from_rom(vec![0u8; 32 * 1024], rf_cart::SnesMapMode::LoRom, 0);
        s.load_region(StateRegion::Ppu, &mut stream).expect("load");
        assert_eq!(stream.at, stream.buf.len(), "nothing left over");
        s
    }

    /// Real v5 payloads come back as the same machine: the pending low
    /// bytes complete, and the high-table position is kept.
    #[test]
    fn a_v5_ppu_payload_migrates_with_its_oam_and_cgram_ports_mid_word() {
        let mut s = load_migrated(5, &hex(V5_LOW));
        let ppu = &mut s.bus.ppu;
        assert_eq!((ppu.ts, ppu.obj_size, ppu.bg_mode), (0x16, 3, 1));
        assert_eq!((ppu.oam_addr, ppu.oam_reload), (0x21, 0x10));
        ppu.write_register(0x2104, 0x12);
        assert_eq!(ppu.oam[0x20..0x22], [0xAB, 0x12]);
        ppu.write_register(0x2122, 0x34);
        assert_eq!(ppu.cgram[7], 0x34CD);

        let mut s = load_migrated(5, &hex(V5_HIGH));
        let ppu = &mut s.bus.ppu;
        ppu.write_register(0x2104, 0x77);
        assert_eq!(ppu.oam[0x205], 0x77);
    }

    /// A v4 payload is a v5 one without TS; it loads with TS = 0. Older
    /// and cut-short payloads are refused, not misread.
    #[test]
    fn a_v4_ppu_payload_migrates_with_ts_zero_and_bad_ones_are_refused() {
        let v5 = hex(V5_LOW);
        let v4 = &v5[..v5.len() - 1];
        let s = load_migrated(4, v4);
        assert_eq!((s.bus.ppu.ts, s.bus.ppu.oam_addr), (0, 0x21));
        assert!(crate::ppu::migrate_ppu_payload(3, v4)
            .unwrap_err()
            .contains("version 3"));
        assert!(crate::ppu::migrate_ppu_payload(5, &v5[..40])
            .unwrap_err()
            .contains("too short"));
    }
}
