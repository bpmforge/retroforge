//! MDMA — general-purpose DMA (ticket W6-02a;
//! `docs/design/EMULATION_CORES.md` §3.1, §3.2).
//!
//! The eight channels, the transfer patterns and the time a transfer takes.
//! The bytes move in `SnesBus::service_dma` and `SnesBus::hdma_run_line`.
//!
//! ## Cost
//!
//! 8 master cycles per byte, plus 8 for channel setup (§3.1). Returned
//! rather than applied, because the CPU owns the clock and the bus should
//! not silently advance it; [`Pause`] turns that work into the time the
//! CPU stands still.

/// One DMA channel's registers (`$43x0`-`$43xB`).
#[derive(Debug, Clone, Copy)]
pub struct Channel {
    /// `$43x0` DMAPn — direction (bit 7), addressing mode, transfer
    /// pattern (bits 0-2).
    pub control: u8,
    /// `$43x1` BBADn — the `$21xx` register this channel talks to.
    pub b_address: u8,
    /// `$43x2`-`$43x4` A1Tn/A1Bn — the 24-bit CPU-side address.
    pub a_address: u32,
    /// `$43x5`/`$43x6` — byte count for MDMA, and the **indirect
    /// address** for HDMA. The two uses share one register pair on
    /// hardware, which is why a channel cannot do both at once.
    pub count: u16,
    /// `$43x7` DASBn — bank of the HDMA indirect address.
    pub indirect_bank: u8,
    /// `$43x8`/`$43x9` A2An — the HDMA table pointer, reloaded from
    /// `a_address` at the start of each frame.
    pub table_addr: u16,
    /// `$43xA` NLTRn — the line counter. Bit 7 is the repeat flag; the
    /// low seven bits are the count.
    pub line_counter: u8,
    /// Set when this channel's table has terminated for the frame.
    pub hdma_done: bool,
    /// Whether the current line should transfer (the repeat flag,
    /// resolved).
    pub do_transfer: bool,
}

impl Default for Channel {
    /// As at power-on: every register reads `$FF` (fullsnes "SNES I/O
    /// Map", `$43x0`-`$43xB`: "(FFh)"). It shows when a game switches HDMA
    /// on in the middle of the very first frame.
    fn default() -> Self {
        Self {
            control: 0xFF,
            b_address: 0xFF,
            a_address: 0xFF_FFFF,
            count: 0xFFFF,
            indirect_bank: 0xFF,
            table_addr: 0xFFFF,
            line_counter: 0xFF,
            hdma_done: false,
            do_transfer: false,
        }
    }
}

impl Channel {
    /// Bit 7: 1 = B-bus to A-bus (read from the PPU side).
    #[must_use]
    pub fn reverse(&self) -> bool {
        self.control & 0x80 != 0
    }
    /// Bit 6: HDMA indirect addressing — the table holds POINTERS rather
    /// than data.
    #[must_use]
    pub fn indirect(&self) -> bool {
        self.control & 0x40 != 0
    }

    /// Bit 3: fixed address. Bit 4: decrement instead of increment.
    #[must_use]
    pub fn a_step(&self) -> i32 {
        if self.control & 0x08 != 0 {
            0
        } else if self.control & 0x10 != 0 {
            -1
        } else {
            1
        }
    }
    /// The B-bus offset pattern, bits 0-2. Each entry is added to
    /// `b_address` for successive bytes of the unit.
    #[must_use]
    pub fn pattern(&self) -> &'static [u8] {
        match self.control & 0x07 {
            0 => &[0],
            1 => &[0, 1],
            2 | 6 => &[0, 0],
            3 | 7 => &[0, 0, 1, 1],
            4 => &[0, 1, 2, 3],
            // Pattern 5 alternates between TWO registers — b, b+1, b, b+1
            // — it does not write b once and b+1 three times.
            _ => &[0, 1, 0, 1],
        }
    }
}

/// The eight channels plus the `$420B` enable latch.
#[derive(Debug, Clone, Default)]
pub struct Dma {
    pub channels: [Channel; 8],
}

/// Master cycles charged per byte transferred.
pub const CYCLES_PER_BYTE: u64 = 8;
/// Master cycles charged once per active channel.
pub const CYCLES_PER_CHANNEL: u64 = 8;
/// Master cycles charged once for a whole transfer.
pub const OVERHEAD: u64 = 8;
/// Transfers run on a clock of this many master cycles, counted from reset.
pub const CLOCK: u64 = 8;
/// Master cycles to load an indirect address (superfamicom.org wiki, "DMA
/// and HDMA": "16 master cycles are taken to load it").
pub const HDMA_INDIRECT_LOAD: u64 = 16;

/// The time the CPU stands still for a transfer.
///
/// superfamicom.org wiki, "Timing": "after the pause, wait 2-8 master
/// cycles to reach a whole multiple of 8 master cycles since reset. Then
/// perform the DMA: 8 master cycles overhead and 8 master cycles per byte
/// per channel, and an extra 8 master cycles overhead for the whole thing.
/// Then wait 2-8 master cycles to reach a whole number of CPU Clock cycles
/// since the pause", 0 not being an option for either wait. The same holds
/// for HDMA. Checked against the reference with test cartridges
/// (docs/TESTING.md, W43).
#[derive(Debug, Clone, Copy)]
pub struct Pause {
    /// Master cycles up to the end of the transfer's own work.
    held: u64,
    /// Length of the CPU's next cycle.
    next: u64,
}

impl Pause {
    /// No transfer, no pause.
    pub const NONE: Self = Self { held: 0, next: 1 };

    /// A pause that starts at `clock`, counted from reset, for `work` master
    /// cycles of channel setup and bytes, before a CPU cycle of `next`.
    #[must_use]
    pub fn new(clock: u64, work: u64, next: u64) -> Self {
        let held = CLOCK - clock % CLOCK + OVERHEAD + work;
        Self { held, next }
    }

    /// Master cycles until the CPU goes on.
    #[must_use]
    pub fn length(&self) -> u64 {
        match self.held {
            0 => 0,
            held => (held / self.next + 1) * self.next,
        }
    }

    /// HDMA takes the bus from the transfer for `work` cycles; returns how
    /// much longer the pause gets.
    pub fn extend(&mut self, work: u64) -> u64 {
        let before = self.length();
        self.held += OVERHEAD + work;
        self.length() - before
    }
}

impl Channel {
    /// Serialise one channel (ticket W7-09).
    ///
    /// `table_addr`, `line_counter`, `hdma_done` and `do_transfer` are
    /// mid-frame HDMA walk state. They are saved even though states are
    /// taken at frame boundaries, where `hdma_init` is about to reload
    /// them: a channel that terminated on a `$00` this frame stays
    /// terminated until the next init, and dropping that would restart a
    /// finished channel for the remainder of the frame.
    pub(crate) fn save(
        &self,
        o: &mut crate::state::StateOut,
    ) -> Result<(), rf_core_api::StateError> {
        o.u8(self.control)?;
        o.u8(self.b_address)?;
        o.u32(self.a_address)?;
        o.u16(self.count)?;
        o.u8(self.indirect_bank)?;
        o.u16(self.table_addr)?;
        o.u8(self.line_counter)?;
        o.bool(self.hdma_done)?;
        o.bool(self.do_transfer)
    }

    pub(crate) fn load(
        &mut self,
        i: &mut crate::state::StateIn,
    ) -> Result<(), rf_core_api::StateError> {
        self.control = i.u8()?;
        self.b_address = i.u8()?;
        self.a_address = i.u32()?;
        self.count = i.u16()?;
        self.indirect_bank = i.u8()?;
        self.table_addr = i.u16()?;
        self.line_counter = i.u8()?;
        self.hdma_done = i.bool()?;
        self.do_transfer = i.bool()?;
        Ok(())
    }
}

impl Dma {
    pub(crate) fn save(
        &self,
        o: &mut crate::state::StateOut,
    ) -> Result<(), rf_core_api::StateError> {
        for c in &self.channels {
            c.save(o)?;
        }
        Ok(())
    }

    pub(crate) fn load(
        &mut self,
        i: &mut crate::state::StateIn,
    ) -> Result<(), rf_core_api::StateError> {
        for c in &mut self.channels {
            c.load(i)?;
        }
        Ok(())
    }
}
