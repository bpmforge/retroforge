//! The S-PPU: BG modes 0/1 and OBJ (ticket W6-03a;
//! `docs/design/EMULATION_CORES.md` §3.3, FR-CORE-032/033).
//!
//! ## Scanline-composed, per §3.3
//!
//! Each scanline is composed at once from register state, rather than
//! per dot. §3.3 calls this "sufficient for the large majority of games"
//! and records the per-dot upgrade path; W6-03b's golden frames are what
//! will show whether any of the test content needs it.
//!
//! ## Scope: modes 0 and 1 only
//!
//! §3.3 describes the *finished* PPU across several tickets — modes 0-6,
//! mode 7, windows, color math, mosaic, hires. This ticket's acceptance
//! is "BG modes 0/1 with per-BG char/tile sizes + BG3 priority" and "OBJ
//! sprites with 32-sprite/34-sliver line limits". Anything else is
//! deliberately absent rather than half-present: a windowing
//! implementation that silently did nothing would make W6-03b's golden
//! frames fail for a reason nobody could locate.
//!
//! ## Indexed pixels, never RGB (law 4)
//!
//! [`render_scanline`](Ppu::render_scanline) emits
//! [`rf_core_api::video::PpuPixel`] — a palette index plus the layer,
//! sprite id and priority that produced it. Resolving CGRAM to a colour
//! is the renderer's job.
//!
//! ## `dropped_by_limit` stays `false`, and dropped sprites go elsewhere
//!
//! The sprite limits are real and this PPU applies them, but a dropped
//! sprite is **never** written into the [`PpuPixel`] stream. That stream
//! carries exactly one pixel per x, so putting a suppressed sprite there
//! would displace the pixel the CRT actually showed — forbidden by the
//! W1-05a ruling in `rf_core_api::video`, by CLAUDE.md law 6, and by
//! FR-MODE-002's mode invariant. Dropped sprites are reported separately
//! through [`Scanline::overlay`], the `OverlayPixel` channel built for
//! exactly this.
//!
//! §3.3's phrasing ("both emitted with `dropped_by_limit` metadata for
//! the enhancement layer") predates that ruling, in the same way §2.2's
//! superseded line about NES sprites did. See the W6-03a close note.

pub mod bg;
pub mod hd_mode7;
pub mod mode7;
pub mod obj;
pub mod window;

use rf_core_api::{OverlayPixel, PixelLayer, PpuPixel};

/// Visible width of a non-hires scanline.
pub const WIDTH: usize = 256;

/// The widest picture the PPU will compose.
///
/// **Why a fixed cap rather than a `Vec`.** The per-scanline layer
/// buffers are hot: four backgrounds plus objects, 224 times a frame.
/// Sizing them to a constant keeps them off the heap, at the cost of
/// carrying an explicit `width` alongside so callers know how much of
/// each buffer means anything.
///
/// 512 covers both users: true-hires modes 5 and 6 sample 512 columns,
/// and 16:9 widescreen at this height wants 398 (or 426 at 240 rows).
/// A caller asking for more is clamped rather than silently truncated —
/// see [`Ppu::render_scanline_at`].
pub const MAX_WIDTH: usize = 512;

/// A margin dot has no window state of its own: the registers only know the
/// 256 dots of the picture. It takes the state this many dots in from the
/// edge. The dot on the edge itself would not do: games hide the strip their
/// scrolling draws into behind a narrow window there, and that says nothing
/// about what lies beyond the picture.
const MARGIN_WINDOW_INSET: usize = 16;

/// Which layers may use the widened columns.
///
/// Widening is not all-or-nothing: `rf_enhance::widescreen` decides per
/// background, and a layer it declines must stay inside the 4:3 frame.
/// Carrying that as an explicit mask rather than a bool means the
/// refusal reaches the renderer instead of being lost between the policy
/// and the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WidenMask {
    pub bg: [bool; 4],
    pub obj: bool,
}

impl WidenMask {
    /// Widen everything — what a plain [`Ppu::render_scanline_at`] means.
    pub const ALL: Self = Self {
        bg: [true; 4],
        obj: true,
    };
    /// Widen nothing: every layer stays at 4:3.
    pub const NONE: Self = Self {
        bg: [false; 4],
        obj: false,
    };
}

impl Default for WidenMask {
    fn default() -> Self {
        Self::ALL
    }
}
/// Visible lines in the default (non-overscan) frame.
pub const VISIBLE_LINES: u16 = 224;
/// Visible lines with overscan enabled (`$2133` bit 2).
pub const VISIBLE_LINES_OVERSCAN: u16 = 239;
/// CGRAM holds 256 colours as 16-bit BGR555 entries.
pub const CGRAM_ENTRIES: usize = 256;
/// OAM: 512 bytes of low table plus 32 bytes of high table.
pub const OAM_LEN: usize = 544;

/// The register state a single scanline is composed from.
///
/// ## Why this exists (ticket W7-07)
///
/// §3.3 specifies "each scanline is composed at once from register state
/// **latched at line start** + mid-line writes recorded with H-position".
/// Until HDMA landed, composing the whole frame from the registers'
/// final values was indistinguishable from that — nothing changed them
/// mid-frame.
///
/// HDMA's entire purpose is changing them mid-frame. Without per-line
/// latching, a mode-7 perspective demo composes all 224 lines from the
/// LAST line's matrix and renders as one flat texture — which is exactly
/// what happened the first time HDMA was wired up here.
#[derive(Debug, Clone, Copy)]
pub struct LineState {
    pub mode7: mode7::Mode7,
    pub bg_mode: u8,
    pub bg3_priority: bool,
    /// Every background register: scroll, tile map and character bases,
    /// map size and tile size (`$2105` bits 4-7, `$2107`-`$2114`).
    ///
    /// The bases joined the scroll in ticket W43-01. They are ordinary
    /// `$21xx` ports, which HDMA may write before each line (fullsnes
    /// "H-DMA": "transfers are automatically invoked on H-Blank"), and
    /// games change them there to draw a text box or a status bar from a
    /// different map. Read live, the last value of the frame was used for
    /// every line, so those panels showed another panel's tiles.
    pub bgs: [BgLayer; 4],
    /// `$2101` OBSEL, for the same reason (ticket W43-01): sprite size,
    /// name base and name select.
    pub obj_size: u8,
    pub obj_name_base: u16,
    pub obj_name_select: u16,
    /// Windows, colour math and mosaic (ticket W7-05's criterion 4).
    ///
    /// **Added because three test ROMs proved they were missing.** W7-07
    /// latched the mode-7 matrix and the scroll registers and stopped
    /// there, which was enough for the ROMs it had. PeterLemon's
    /// WindowHDMA, WindowMultiHDMA and MosaicMode3 drive `$2126`-`$212F`
    /// and `$2106` from HDMA instead, and without these fields every line
    /// composed from the register values left at the END of the frame:
    /// the window mask came out IDENTICAL on all 224 lines (28 and 62
    /// masked pixels per row respectively, measured), and MosaicMode3
    /// settled at a block size of 1 -- mosaic enabled and doing nothing.
    /// A per-line effect rendered as a constant band is the same failure
    /// the perspective demo showed as a flat texture, in a different
    /// register file.
    pub windows: window::Windows,
    pub color_math: window::ColorMath,
    pub mosaic: window::Mosaic,
    /// `$2100` INIDISP bit 7 and bits 0-3 (ticket W14-32). fullsnes
    /// ("2100h - INIDISP"): force blank shows black from the moment it is
    /// written, and each line is drawn with the value in force when the
    /// beam reached it. A write in HBLANK (dot >= 256, where H/V-IRQ
    /// handlers run) is not a recorded mid-line write, so without this
    /// latch composition read the LIVE value and one late blanking write
    /// (Jungle Strike forces blank at line 220 for its OAM DMA) blanked
    /// every line of the frame.
    pub forced_blank: bool,
    pub brightness: u8,
    /// `$212C` TM (BG1-4 in bits 0-3, OBJ in bit 4) and `$212D` TS
    /// (ticket W14-51). fullsnes ("212Ch/212Dh"): the designation in
    /// force when the beam reaches a line is what that line is drawn
    /// with. Battletoads in Battlemaniacs and Final Fight 2 HDMA TM per
    /// line (0 for 31 lines, BG2 for 162, then 0 again); read live, the
    /// final 0 blanked every line of the picture.
    pub tm: u8,
    pub ts: u8,
    /// `$2133` and `$2130` bit 0, both of which a game may change below a
    /// split.
    pub setini: SetIni,
    pub direct_color: bool,
    /// [`Ppu::field`] while this line was scanned.
    pub field: bool,
}

/// Every register a mid-line write can touch, snapshotted (ticket W7-15).
///
/// **Separate from [`LineState`] on purpose.** `LineState` is latched for
/// EVERY line, so widening it changes how every line composes — and it
/// does: extending it broke StarWars's golden, because HDMA writes that
/// used to reach all lines through the live registers stopped doing so.
/// That is a real semantic change, and smuggling it in under a per-dot
/// ticket would be exactly the "fixes one suite, silently breaks another"
/// failure criterion 3 exists to prevent.
///
/// This is captured ONLY for a line that actually receives a mid-line
/// write, and only just before the first one lands. Lines without such a
/// write are untouched and compose exactly as they always did — which is
/// why 32 of 32 goldens stay green.
///
/// Memory (VRAM, CGRAM, OAM) is deliberately absent: it is data, not
/// registers, and [`Ppu::is_segmentable`] keeps its ports out of the
/// replay entirely.
#[derive(Debug, Clone, Copy)]
struct PpuRegs {
    mode7: mode7::Mode7,
    bg_mode: u8,
    bg3_priority: bool,
    windows: window::Windows,
    color_math: window::ColorMath,
    mosaic: window::Mosaic,
    forced_blank: bool,
    brightness: u8,
    obj_size: u8,
    obj_name_base: u16,
    obj_name_select: u16,
    obj_enabled: bool,
    ts: u8,
    setini: SetIni,
    direct_color: bool,
    field: bool,
    bgs: [BgLayer; 4],
    /// What the scroll registers keep of the write before: a replayed one
    /// must find what the first found.
    bgofs_latch: u8,
    bghofs_latch: u8,
}

impl PpuRegs {
    fn capture(p: &Ppu) -> Self {
        Self {
            mode7: p.mode7,
            bg_mode: p.bg_mode,
            bg3_priority: p.bg3_priority,
            windows: p.windows,
            color_math: p.color_math,
            mosaic: p.mosaic,
            forced_blank: p.forced_blank,
            brightness: p.brightness,
            obj_size: p.obj_size,
            obj_name_base: p.obj_name_base,
            obj_name_select: p.obj_name_select,
            obj_enabled: p.obj_enabled,
            ts: p.ts,
            setini: p.setini,
            direct_color: p.direct_color,
            field: p.field,
            bgs: p.bgs,
            bgofs_latch: p.bgofs_latch,
            bghofs_latch: p.bghofs_latch,
        }
    }

    fn apply(&self, p: &mut Ppu) {
        p.mode7 = self.mode7;
        p.bg_mode = self.bg_mode;
        p.bg3_priority = self.bg3_priority;
        p.windows = self.windows;
        p.color_math = self.color_math;
        p.mosaic = self.mosaic;
        p.forced_blank = self.forced_blank;
        p.brightness = self.brightness;
        p.obj_size = self.obj_size;
        p.obj_name_base = self.obj_name_base;
        p.obj_name_select = self.obj_name_select;
        p.obj_enabled = self.obj_enabled;
        p.ts = self.ts;
        p.setini = self.setini;
        p.direct_color = self.direct_color;
        p.field = self.field;
        p.bgs = self.bgs;
        p.bgofs_latch = self.bgofs_latch;
        p.bghofs_latch = self.bghofs_latch;
    }
}

/// Everything a line composition can touch on the PPU besides the pixels
/// it returns (ticket W14-08).
///
/// Composing a line in a **shadow** — a full `Ppu` clone — used to be how
/// the per-line register state and the sub screen were kept from leaking
/// into the live registers. A `Ppu` carries 64 KiB of VRAM plus CGRAM,
/// OAM and two per-line `Vec`-of-`Vec` fields, and the sub-screen path
/// was taking that clone **once per pixel** (it asked the main screen's
/// layer at `x` by cloning and re-composing the whole line, 256 times a
/// line). That was 100 ms per frame on any hires or colour-math title
/// against 1 ms for a plain one.
///
/// The memory never changes during a composition — every fetcher takes
/// `&Ppu` — so what a shadow actually isolated is this: the register
/// file, the two write-twice latches a replayed scroll write toggles,
/// two flags a replayed `$2130`/`$2133` write sets, and the sprite-limit
/// flags the compositor accumulates. Capture these, compose **in place**,
/// restore. What is restored and what is deliberately kept is decided at
/// each call site, because the two differ: the main screen's limit flags
/// accumulate on the real PPU, the sub screen's never do.
#[derive(Debug, Clone, Copy)]
struct LineScratch {
    regs: PpuRegs,
    overscan_changed: bool,
    range_over: bool,
    time_over: bool,
}

impl LineScratch {
    fn capture(p: &Ppu) -> Self {
        Self {
            regs: PpuRegs::capture(p),
            overscan_changed: p.overscan_changed,
            range_over: p.range_over,
            time_over: p.time_over,
        }
    }

    /// Put back everything EXCEPT the sprite-limit flags, which the
    /// hardware accumulates across the frame (`$213E` is sticky until
    /// vblank) and which the main screen therefore keeps.
    fn restore_keeping_limits(&self, p: &mut Ppu) {
        self.regs.apply(p);
        p.overscan_changed = self.overscan_changed;
    }

    /// Put back everything, limit flags included. The sub screen is
    /// composed for colour math and hires interleaving only; its sprite
    /// evaluation must not reach `$213E`, exactly as the forced-blank
    /// test insists the main screen's must not while the screen is off.
    fn restore(&self, p: &mut Ppu) {
        self.restore_keeping_limits(p);
        p.range_over = self.range_over;
        p.time_over = self.time_over;
    }
}

/// `$2133` SETINI, decoded (ticket W7-06).
///
/// Bit meanings are quoted from fullsnes's SETINI table rather than
/// recalled, because two of them are easy to get backwards:
///
/// * Bit 0 `V-Scanning (0=Non Interlace, 1=Interlace)`
/// * Bit 1 `OBJ V-Direction Display (0=Low, 1=High Resolution/Smaller OBJs)`
/// * Bit 2 `BG V-Direction Display (0=224 Lines, 1=239 Lines)` — this is
///   overscan, and it is the BG bit, NOT bit 1.
/// * Bit 3 `Horizontal Pseudo 512 Mode`, described as `SHIFT SUBSCREEN
///   HALF DOT TO THE LEFT` — see [`SetIni::hires_needs_subscreen`].
/// * Bits 4-5 `Not used`
/// * Bit 6 `EXTBG Mode (Screen expand)`
/// * Bit 7 `External Synchronization`
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SetIni {
    /// Bit 0: interlaced field scanning.
    pub interlace: bool,
    /// Bit 1: high-resolution (smaller) sprites.
    pub obj_interlace: bool,
    /// Bit 2: 239 visible lines instead of 224.
    pub overscan: bool,
    /// Bit 3: pseudo-hires.
    pub pseudo_hires: bool,
    /// Bit 6: EXTBG, the mode-7 BG2 priority-bit expansion.
    pub extbg: bool,
    /// Bit 7: external sync (superimpose). Carried, never acted on —
    /// there is no external LSI to sync to.
    pub external_sync: bool,
}

impl SetIni {
    pub fn write_register(&mut self, value: u8) {
        self.interlace = value & 0x01 != 0;
        self.obj_interlace = value & 0x02 != 0;
        self.overscan = value & 0x04 != 0;
        self.pseudo_hires = value & 0x08 != 0;
        self.extbg = value & 0x40 != 0;
        self.external_sync = value & 0x80 != 0;
    }

    /// Visible scanlines this frame: 239 with overscan, 224 without.
    #[must_use]
    pub fn visible_lines(&self) -> u16 {
        if self.overscan {
            VISIBLE_LINES_OVERSCAN
        } else {
            VISIBLE_LINES
        }
    }

    /// True when the display is asking for a 512-dot line **that this PPU
    /// cannot yet produce**, because producing it needs a sub-screen.
    ///
    /// Both routes to 512 dots are sub-screen effects, which is not
    /// obvious from their names and is the single fact that decides how
    /// much of hires can be built here:
    ///
    /// * Pseudo-hires (bit 3) is defined by fullsnes as `SHIFT SUBSCREEN
    ///   HALF DOT TO THE LEFT` — it is *only* a sub-screen operation.
    /// * True hires (modes 5 and 6) works because "the main/subscreen
    ///   pixels are rendered as half-pixels of the high-resolution
    ///   image": the two screens supply alternating half-dots.
    ///
    /// **This doc used to end "so it can produce the main screen's half of
    /// that image and nothing else" — that was true until W7-16 landed
    /// `CoreSink::sub_scanline` and is no longer.** Ticket W7-06's second
    /// pass composes the full 512 with
    /// [`Ppu::render_scanline_hires`]: the sub screen supplies the LEFT
    /// half-dot of each pair and the main screen the RIGHT, which is the
    /// same relationship pseudo-hires states directly (`SHIFT SUBSCREEN
    /// HALF DOT TO THE LEFT`).
    #[must_use]
    pub fn hires_requested(&self, bg_mode: u8) -> bool {
        self.pseudo_hires || bg_mode == 5 || bg_mode == 6
    }
}

/// VRAM, OAM and CGRAM at the end of a picture
/// ([`Ppu::picture_memory`]).
#[derive(Debug, Clone)]
pub struct PictureMemory {
    pub vram: Vec<u8>,
    pub oam: Vec<u8>,
    pub cgram: [u16; CGRAM_ENTRIES],
}

/// What a sink needs to know about a hires line
/// ([`rf_core_api::CoreSink::video_scanline_hires`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HiresLine {
    /// The half of a 448-line background this frame shows, in modes 5 and 6
    /// with interlace on.
    pub field: Option<u8>,
}

/// One composed scanline: the accuracy-exact pixels, plus the
/// overlay-only pixels for sprites the hardware limits dropped.
#[derive(Debug, Clone)]
pub struct Scanline {
    pub pixels: Vec<PpuPixel>,
    /// Sprites the 32-per-line or 34-sliver limit suppressed. Same length
    /// as `pixels`; `opaque` is false where nothing was dropped.
    pub overlay: Vec<OverlayPixel>,
    /// Direct color mode: per dot, the BGR555 colour of a BG1 pixel, `None`
    /// for every other layer. `None` as a whole on an ordinary line.
    pub direct: Option<Vec<Option<u16>>>,
}

/// One background layer's registers.
#[derive(Debug, Clone, Copy, Default)]
pub struct BgLayer {
    /// `$2107`-`$210A` bits 2-7: tilemap base, in 1 KiB words steps.
    pub tilemap_base: u16,
    /// `$2107`-`$210A` bits 0-1: 0 = 32×32, 1 = 64×32, 2 = 32×64,
    /// 3 = 64×64 tiles.
    pub tilemap_size: u8,
    /// `$210B`/`$210C` nibble: character data base, in 4 KiB word steps.
    pub char_base: u16,
    /// `$2105` bits 4-7: false = 8×8 tiles, true = 16×16.
    pub tile_size_16: bool,
    pub hofs: u16,
    pub vofs: u16,
    /// `$212C` bit — is this layer on the main screen?
    pub enabled: bool,
}

/// One background's geometry, as the widescreen policy engine needs it.
///
/// **Raw numbers, deliberately.** `rf_enhance::widescreen::LayerView` is
/// the same shape, and this does NOT reuse it: a core may not import an
/// upper layer (ARCHITECTURE §6). The caller in `retroforge` converts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BgGeometry {
    /// Tilemap width in DOTS — 256 for a 32-tile map, 512 for 64.
    pub tilemap_width: u16,
    pub tilemap_height: u16,
    pub hofs: u16,
    pub vofs: u16,
    pub enabled: bool,
}

/// The S-PPU.
#[derive(Debug, Clone)]
pub struct Ppu {
    /// Which layers the current render may widen. Set by
    /// [`Ppu::render_scanline_masked`] and reset to [`WidenMask::ALL`]
    /// by every accuracy render, so it cannot leak between frames.
    pub widen_mask: WidenMask,
    /// Report sprites the per-line limits dropped through
    /// [`Scanline::overlay`] (an opt-in enhancement, off by default). Not
    /// machine state.
    pub sprite_overlay: bool,
    /// Ticket W32-03: render under the bsnes-hd widescreen convention (see
    /// `Ppu::set_wide_convention`). Presentation only and off by default;
    /// not part of the saved machine.
    pub wide_convention: bool,
    /// Dots of margin per side of the line being composed (0 for a 256-dot
    /// one). Set by `render_scanline_live` so the window tests can work in
    /// the picture's own coordinates.
    line_pad: usize,
    pub vram: Vec<u8>,
    pub cgram: [u16; CGRAM_ENTRIES],
    pub oam: [u8; OAM_LEN],

    /// `$2105` bits 0-2.
    pub bg_mode: u8,
    /// `$2105` bit 3 — in mode 1, promotes BG3's high-priority tiles
    /// above everything else.
    pub bg3_priority: bool,
    pub bgs: [BgLayer; 4],

    /// `$2101` bits 5-7: which of the eight size pairs OBJ uses.
    pub obj_size: u8,
    /// `$2101` bits 0-2: base address of OBJ character data.
    pub obj_name_base: u16,
    /// `$2101` bits 3-4: offset to the second OBJ character page.
    pub obj_name_select: u16,
    /// `$212C` bit 4.
    pub obj_enabled: bool,

    /// `$2102`/`$2103` — the 9-bit OAM word address as written, and the
    /// priority-rotation bit that decides which sprite is evaluated first.
    ///
    /// fullsnes "2102h/2103h": this is a RELOAD value. It is copied to
    /// [`Self::oam_addr`] when either port is written and again at the
    /// start of vblank.
    pub oam_reload: u16,
    /// The 10-bit BYTE address the OAM data ports use and step.
    pub oam_addr: u16,
    pub oam_priority_rotation: bool,

    /// `$2100` bit 7: forced blank. Bits 0-3: master brightness.
    pub forced_blank: bool,
    pub brightness: u8,

    /// Mode 7 register state (ticket W7-04).
    pub mode7: mode7::Mode7,

    /// `$212D` TS — which layers are on the SUB screen (ticket W7-16).
    /// Bits 0-3 are BG1-4, bit 4 is OBJ, exactly as `$212C`.
    pub ts: u8,

    /// `$2133` SETINI (ticket W7-06).
    pub setini: SetIni,
    /// The interlace field being scanned, `false` for the first (`$213F` bit
    /// 7). Set from the frame counter as each line starts, so it is not
    /// saved.
    pub field: bool,
    /// Set when `$2133` is written so the bus can push overscan into
    /// `Timing`, which owns the vblank boundary but not the register.
    pub overscan_changed: bool,

    /// Windows, colour math and mosaic (ticket W7-05).
    pub windows: window::Windows,
    pub color_math: window::ColorMath,
    pub mosaic: window::Mosaic,

    /// `$2130` CGWSEL bit 0 — direct colour mode.
    ///
    /// In the 8bpp modes (3, 4 and 7) this makes a pixel's value a BGR333
    /// colour in its own right rather than a CGRAM index. The core still
    /// emits that value as `palette_index`, because that is genuinely what
    /// the PPU produced; what changes is how a renderer must INTERPRET it,
    /// which is why the flag is public state rather than something folded
    /// into the pixel.
    pub direct_color: bool,

    /// Register state latched at the start of each visible line, filled
    /// in as the frame is scanned out. `None` until a line has been
    /// reached — a caller rendering ahead of the beam falls back to the
    /// live registers.
    pub line_state: Vec<Option<LineState>>,
    /// Register writes that landed DURING each visible line's active
    /// display, in the order they happened (ticket W7-15).
    ///
    /// This is what makes composition per-DOT rather than per-line: a line
    /// with writes is composed in segments, each from the register state
    /// as of that dot. A line with none composes exactly as before, which
    /// is why 31 of 32 goldens are inert under this change.
    ///
    /// Indexed by HARDWARE line, like [`Ppu::line_state`]. Only
    /// [`crate::timing::Timing::mid_line_position`] decides what gets in
    /// here, and that decision is the whole ticket — see its doc.
    line_writes: Vec<Vec<(i16, u16, u8)>>,
    /// Registers as they stood just BEFORE a line's first mid-line write.
    ///
    /// `None` for every line that never receives one, which is almost all
    /// of them — and that is what keeps this change inert on lines it has
    /// no business touching.
    line_regs: Vec<Option<PpuRegs>>,

    /// The three fields above, as they stood for the LAST FRAME THAT
    /// FULLY ELAPSED — ticket W14-31.
    ///
    /// `line_state`/`line_writes`/`line_regs` are the CURRENT frame's
    /// scratch: they fill in as the beam scans out and, before this
    /// ticket, were wiped by [`Ppu::clear_line_state`] at the very
    /// instant the frame boundary crossed — which is BEFORE a
    /// `Step::Frame`/`render_frame` caller ever regains control to
    /// compose the frame that just ended. So a batch
    /// composer reading `line_state` etc. directly always saw an empty
    /// buffer, and every mid-frame register write (raster IRQ chains,
    /// `$2100` fades, HDMA-adjacent writes) silently fell back to
    /// whatever the live registers happened to be at that instant —
    /// always mid-blank, at a frame boundary. See docs/TESTING.md's
    /// W14-29 write-up for the traced case (Final Fantasy Mystic Quest).
    ///
    /// [`Ppu::advance_line_state`] runs at `frame_started` INSTEAD of
    /// clearing in place: it swaps the current (now-finished) frame's
    /// three buffers in here, then clears the (now live-again, but
    /// stale-by-two-frames) buffers left behind — an allocation-free
    /// rotation, not a realloc. [`Ppu::apply_line_state`] and
    /// [`Ppu::compose_line_segmented`] read from here FIRST and fall
    /// back to the live buffers only when a line has no record here —
    /// which is either "the completed frame never latched this line"
    /// (the pre-existing fallback-to-live-registers case) or "nothing
    /// has been swapped in yet at all", the case every direct
    /// `Ppu::new()` unit test is in, since it never calls
    /// `advance_line_state`. That second case is why this is a
    /// **fallback to the live buffer**, not a fallback straight to raw
    /// live registers as first sketched: the W13-02 latching tests
    /// (`window_and_mosaic_registers_are_latched_per_scanline` et al.)
    /// call `latch_line` and `render_scanline` directly against a bare
    /// `Ppu`, with no frame boundary ever crossed, and must see their
    /// own latch composed — which only the live buffer holds in that
    /// scenario.
    completed_line_state: Vec<Option<LineState>>,
    completed_line_writes: Vec<Vec<(i16, u16, u8)>>,
    completed_line_regs: Vec<Option<PpuRegs>>,

    /// CGRAM as it stood when each line was latched, live and completed
    /// (ticket W7-20), indexed like `line_state`. Kept out of
    /// [`LineState`] (which composition copies around) and behind an
    /// `Arc` so the per-line shadow clones `render_sub_scanline` makes do
    /// not copy 120 KiB each. HDMA rewrites CGRAM between lines for
    /// gradients, so a per-frame palette would be wrong for those frames.
    line_cgram: std::sync::Arc<Vec<Option<[u16; CGRAM_ENTRIES]>>>,
    completed_line_cgram: std::sync::Arc<Vec<Option<[u16; CGRAM_ENTRIES]>>>,

    /// The memories the last finished picture was drawn from; see
    /// [`Self::picture_memory`]. Not saved.
    picture: Option<std::sync::Arc<PictureMemory>>,

    /// `$213E` bit 6: more than 32 sprites on a line.
    pub range_over: bool,
    /// `$213E` bit 7: more than 34 tile slivers on a line.
    pub time_over: bool,

    bgofs_latch: u8,
    bghofs_latch: u8,
    cgram_addr: u8,
    /// Whether the next `$2122`/`$213B` access is the second (high) byte.
    cgram_second: bool,
    /// The low byte `$2122` holds until its high byte arrives.
    cgram_low: u8,
    /// The even byte `$2104` holds until its odd byte arrives.
    oam_low: u8,

    /// PPU1 open bus: the value most recently read from `$2134`-`$2136`,
    /// `$2138`-`$213A` or `$213E` (fullsnes "PPU1 Open Bus"). It fills
    /// the unused bit of `$213E` and is what the write-only ports
    /// `$21x4`-`$21x6` and `$21x8`-`$21xA` (x = 0, 1, 2) read back.
    pub open_bus1: u8,
    /// PPU2 open bus: the value most recently read from `$213B`-`$213D`
    /// or `$213F` (fullsnes "PPU2 Open Bus"). It fills the unused bits of
    /// the second `$213B`-`$213D` reads and of `$213F`.
    pub open_bus2: u8,
}

impl Default for Ppu {
    fn default() -> Self {
        Self::new()
    }
}

impl Ppu {
    #[must_use]
    pub fn new() -> Self {
        Self {
            widen_mask: WidenMask::ALL,
            sprite_overlay: false,
            wide_convention: false,
            line_pad: 0,
            vram: vec![0; 64 * 1024],
            cgram: [0; CGRAM_ENTRIES],
            oam: [0; OAM_LEN],
            bg_mode: 0,
            bg3_priority: false,
            bgs: [BgLayer::default(); 4],
            obj_size: 0,
            obj_name_base: 0,
            obj_name_select: 0,
            obj_enabled: false,
            oam_reload: 0,
            oam_addr: 0,
            oam_priority_rotation: false,
            forced_blank: true,
            brightness: 0,
            mode7: mode7::Mode7::default(),
            ts: 0,
            setini: SetIni::default(),
            field: false,
            overscan_changed: false,
            windows: window::Windows::default(),
            color_math: window::ColorMath::default(),
            mosaic: window::Mosaic::default(),
            line_state: vec![None; VISIBLE_LINES_OVERSCAN as usize],
            line_writes: vec![Vec::new(); VISIBLE_LINES_OVERSCAN as usize],
            line_regs: vec![None; VISIBLE_LINES_OVERSCAN as usize],
            completed_line_state: vec![None; VISIBLE_LINES_OVERSCAN as usize],
            completed_line_writes: vec![Vec::new(); VISIBLE_LINES_OVERSCAN as usize],
            completed_line_regs: vec![None; VISIBLE_LINES_OVERSCAN as usize],
            line_cgram: std::sync::Arc::new(vec![None; VISIBLE_LINES_OVERSCAN as usize]),
            completed_line_cgram: std::sync::Arc::new(vec![None; VISIBLE_LINES_OVERSCAN as usize]),
            direct_color: false,
            picture: None,
            range_over: false,
            time_over: false,
            bgofs_latch: 0,
            bghofs_latch: 0,
            cgram_addr: 0,
            cgram_second: false,
            cgram_low: 0,
            oam_low: 0,
            open_bus1: 0,
            open_bus2: 0,
        }
    }

    /// Write a `$21xx` register.
    ///
    /// Only the registers modes 0/1 and OBJ actually need are decoded.
    /// An unhandled register is ignored rather than panicking — a game
    /// writing a mode-7 register while this PPU renders mode 1 must not
    /// take the emulator down.
    pub fn write_register(&mut self, offset: u16, value: u8) {
        match offset {
            0x2100 => {
                self.forced_blank = value & 0x80 != 0;
                self.brightness = value & 0x0F;
            }
            0x2101 => {
                self.obj_size = (value >> 5) & 0x07;
                self.obj_name_select = u16::from((value >> 3) & 0x03);
                self.obj_name_base = u16::from(value & 0x07);
            }
            0x2102 => {
                self.oam_reload = (self.oam_reload & 0x0100) | u16::from(value);
                self.reload_oam_address();
            }
            0x2103 => {
                self.oam_reload = (self.oam_reload & 0x00FF) | (u16::from(value & 1) << 8);
                self.reload_oam_address();
                self.oam_priority_rotation = value & 0x80 != 0;
            }
            0x2104 => self.write_oam(value),
            0x2105 => {
                self.bg_mode = value & 0x07;
                self.bg3_priority = value & 0x08 != 0;
                for (i, bg) in self.bgs.iter_mut().enumerate() {
                    bg.tile_size_16 = value & (0x10 << i) != 0;
                }
            }
            0x2107..=0x210A => {
                let bg = &mut self.bgs[usize::from(offset - 0x2107)];
                bg.tilemap_size = value & 0x03;
                bg.tilemap_base = u16::from(value >> 2) << 10;
            }
            0x210B | 0x210C => {
                let base = usize::from(offset - 0x210B) * 2;
                self.bgs[base].char_base = u16::from(value & 0x0F) << 12;
                self.bgs[base + 1].char_base = u16::from(value >> 4) << 12;
            }
            0x210D..=0x2114 => self.write_scroll(offset, value),
            0x2121 => {
                self.cgram_addr = value;
                self.cgram_second = false;
            }
            0x2122 => self.write_cgram(value),
            0x211A..=0x2120 => self.mode7.write_register(offset, value),
            0x2106 => self.mosaic.write_register(value),
            0x2133 => {
                self.setini.write_register(value);
                self.overscan_changed = true;
            }
            0x2123..=0x212B | 0x212E | 0x212F => self.windows.write_register(offset, value),
            0x2131 | 0x2132 => self.color_math.write_register(offset, value),
            0x2130 => {
                self.direct_color = value & 0x01 != 0;
                self.color_math.write_register(offset, value);
            }
            0x212C => {
                for (i, bg) in self.bgs.iter_mut().enumerate() {
                    bg.enabled = value & (1 << i) != 0;
                }
                self.obj_enabled = value & 0x10 != 0;
            }
            // `$212D` TS — the SUB screen's layer designation. Not
            // handled at all before ticket W7-16, because nothing could
            // consume a sub-screen; a game that set it was silently
            // configuring a screen this PPU did not compose.
            0x212D => self.ts = value,
            _ => {}
        }
    }

    /// Scroll registers are **write-twice through two SHARED latches**,
    /// not a low/high byte pair.
    ///
    /// Per fullsnes, every BG scroll register shares one `BGOFS` latch,
    /// and the horizontal ones additionally share a `BGHOFS` latch:
    ///
    /// ```text
    /// BGnHOFS = (data << 8) | (bgofs_latch & $F8) | (bghofs_latch & $07)
    /// BGnVOFS = (data << 8) | bgofs_latch
    /// ```
    ///
    /// The latches are shared across ALL FOUR layers, so writing BG1's
    /// scroll changes what BG2's next write produces. Modelling these as
    /// four independent 16-bit registers looks right until a game writes
    /// them in an unusual order, and then scrolling is off by a few
    /// pixels in a way that is very hard to trace back here.
    fn write_scroll(&mut self, offset: u16, value: u8) {
        let index = usize::from(offset - 0x210D) / 2;
        let vertical = (offset - 0x210D) % 2 == 1;
        let data = u16::from(value);
        if vertical {
            self.bgs[index].vofs = (data << 8) | u16::from(self.bgofs_latch);
        } else {
            self.bgs[index].hofs = (data << 8)
                | u16::from(self.bgofs_latch & 0xF8)
                | u16::from(self.bghofs_latch & 0x07);
            self.bghofs_latch = value;
        }
        self.bgofs_latch = value;

        // **`$210D`/`$210E` write TWO registers, not one** (ticket W7-04).
        //
        // fullsnes: "Writing to 210Dh does BOTH update M7HOFS (via M7_old
        // mechanism), and also updates BG1HOFS (via BG_old mechanism). In
        // the same fashion, 210Eh updates both M7VOFS and BG1VOFS."
        //
        // Nothing wrote `mode7.hofs`/`vofs` before this: the fields
        // existed, the transform read them, and they were permanently 0.
        // Mode 7 has no scroll registers of its own, so a mode-7 game that
        // scrolled did nothing at all — StarWars set `M7X = M7Y = 512` and
        // scrolled via `$210D`, so every sample landed outside the
        // playfield and the logo never appeared.
        //
        // The M7 latch is a SEPARATE latch from the BG one ("M7_old" vs
        // "BG_old"), which is why this uses `mode7`'s rather than
        // `bgofs_latch`, and the value is signed 13-bit: "1st Write: Lower
        // 8bit, 2nd Write: Upper 5bit".
        if offset == 0x210D || offset == 0x210E {
            self.mode7.write_scroll(offset, value);
        }
    }

    fn write_cgram(&mut self, value: u8) {
        if self.cgram_second {
            self.cgram[usize::from(self.cgram_addr)] =
                u16::from(self.cgram_low) | (u16::from(value) << 8);
        } else {
            self.cgram_low = value;
        }
        self.step_cgram();
    }

    /// `$213B` RDCGRAM: low byte, then the high seven bits. The top bit
    /// of the second read is PPU2 open bus.
    ///
    /// It shares its first/second flip-flop with `$2122`: fullsnes says a
    /// `$2121` write "resets the 1st/2nd access flipflop (for
    /// 2122h/213Bh)".
    pub(crate) fn read_cgram(&mut self) -> u8 {
        let word = self.cgram[usize::from(self.cgram_addr)];
        let value = if self.cgram_second {
            ((word >> 8) as u8 & 0x7F) | (self.open_bus2 & 0x80)
        } else {
            word as u8
        };
        self.step_cgram();
        value
    }

    fn step_cgram(&mut self) {
        if self.cgram_second {
            self.cgram_addr = self.cgram_addr.wrapping_add(1);
        }
        self.cgram_second = !self.cgram_second;
    }

    /// Point the OAM data ports back at the address last written to
    /// `$2102`/`$2103`.
    ///
    /// fullsnes "2102h/2103h": rendering uses the address register for its
    /// own purposes, so the PPU "reinitializes the Address from the Reload
    /// value" at the start of vblank, but only when not in forced blank.
    /// Games set the address once and count on this every frame; without
    /// it each frame's sprite list lands after the last one's.
    pub(crate) fn reload_oam_address(&mut self) {
        self.oam_addr = self.oam_reload << 1;
    }

    /// Where the OAM byte at the current address lives. fullsnes: OAM is
    /// `$220` bytes, "addresses 220h..3FFh are mirrors of 200h..21Fh".
    fn oam_index(&self) -> usize {
        match usize::from(self.oam_addr) {
            at @ 0..=0x1FF => at,
            at => 0x200 | (at & 0x1F),
        }
    }

    fn step_oam(&mut self) {
        self.oam_addr = self.oam_addr.wrapping_add(1) & 0x03FF;
    }

    /// `$2138` RDOAM: the byte at the current address, low or high table.
    pub(crate) fn read_oam(&mut self) -> u8 {
        let value = self.oam[self.oam_index()];
        self.step_oam();
        value
    }

    /// `$2104` OAM write.
    ///
    /// The low table is written a WORD at a time — a byte is held until
    /// its partner arrives — while the high table (`$0200`+) commits on
    /// every byte. Getting this wrong leaves every other sprite's Y
    /// coordinate stale.
    fn write_oam(&mut self, value: u8) {
        let at = self.oam_index();
        let odd = at & 1 == 1;
        if !odd {
            self.oam_low = value;
        }
        if at >= 0x200 {
            self.oam[at] = value;
        } else if odd {
            self.oam[at - 1] = self.oam_low;
            self.oam[at] = value;
        }
        self.step_oam();
    }

    /// Latch the current registers as line `y`'s state.
    ///
    /// Called once per visible scanline, after that line's HDMA has run.
    pub fn latch_line(&mut self, y: u16) {
        let tm = self.tm_bits();
        if let Some(slot) = self.line_state.get_mut(usize::from(y)) {
            *slot = Some(LineState {
                mode7: self.mode7,
                bg_mode: self.bg_mode,
                bg3_priority: self.bg3_priority,
                bgs: self.bgs,
                obj_size: self.obj_size,
                obj_name_base: self.obj_name_base,
                obj_name_select: self.obj_name_select,
                windows: self.windows,
                color_math: self.color_math,
                mosaic: self.mosaic,
                forced_blank: self.forced_blank,
                brightness: self.brightness,
                tm,
                ts: self.ts,
                setini: self.setini,
                direct_color: self.direct_color,
                field: self.field,
            });
        }
        let cgram = self.cgram;
        if let Some(slot) = std::sync::Arc::make_mut(&mut self.line_cgram).get_mut(usize::from(y)) {
            *slot = Some(cgram);
        }
    }

    /// Whether line `y`'s latched colour math can change any pixel
    /// (ticket W7-21): some layer enabled in `$2131` with math not
    /// prevented everywhere, or force-black not "Never". When false the
    /// line needs no sub-screen at all, which is most lines of most games.
    #[must_use]
    pub fn line_color_math_active(&self, y: u16) -> bool {
        let idx = usize::from(y + 1);
        let state = self.drawn_state(idx);
        let math = state.map_or(self.color_math, |s| s.color_math);
        (math.enable != 0 && math.prevent_mode != 3)
            || math.clip_mode != 0
            || self.line_changes(idx, &[0x2130, 0x2131])
    }

    /// VRAM word address of sprite character `$000`, or of `$100` when
    /// `second_page`: `$2101`'s base in steps of 8K words, and for the second
    /// half another 4K words and the "gap between OBJ 0FFh and 100h"
    /// (fullsnes "2101h"). The two add up: base `$2000` and gap `$1000` make
    /// `$4000` (ticket W43-05).
    #[must_use]
    pub fn obj_char_base(&self, second_page: bool) -> u16 {
        let base = self.obj_name_base << 13;
        if second_page {
            base.wrapping_add((self.obj_name_select + 1) << 12)
        } else {
            base
        }
    }

    /// The register state visible row `y` was drawn with, for
    /// [`rf_core_api::CoreSink::line_registers`] (ticket W33-01).
    ///
    /// Reads the same set composition and [`Self::line_palette`] do
    /// (completed frame first, then live, then the current registers), at
    /// hardware line `y + 1`. Metadata only: nothing here renders.
    #[must_use]
    pub fn line_registers(&self, y: u16) -> rf_core_api::LineRegisters {
        let idx = usize::from(y + 1);
        let state = self.drawn_state(idx);
        let (palette, brightness) = self.line_palette(y);
        let (bgs, tm, ts, math, mosaic) = state.map_or(
            (
                self.bgs,
                self.tm_bits(),
                self.ts,
                self.color_math,
                self.mosaic,
            ),
            |s| (s.bgs, s.tm, s.ts, s.color_math, s.mosaic),
        );
        rf_core_api::LineRegisters {
            hofs: bgs.map(|bg| bg.hofs),
            vofs: bgs.map(|bg| bg.vofs),
            tm,
            ts,
            math_enable: math.enable,
            subtract: math.subtract,
            half: math.half,
            use_subscreen: math.use_subscreen,
            prevent_mode: math.prevent_mode,
            clip_mode: math.clip_mode,
            mosaic: mosaic.coarse_mask(),
            fixed_color: math.fixed_bgr555(),
            backdrop_color: palette[0],
            brightness,
        }
    }

    /// How visible row `y` composes when it is a true/pseudo-hires line, by
    /// its latched registers; `None` for an ordinary line. Ticket W30-03
    /// follow-up: a widescreen line and a hires line can both be 512 dots
    /// long, so the length alone cannot tell them apart.
    #[must_use]
    pub fn line_hires(&self, y: u16) -> Option<HiresLine> {
        let idx = usize::from(y + 1);
        let state = self.drawn_state(idx);
        let (mode, setini, field) = state.map_or((self.bg_mode, self.setini, self.field), |s| {
            (s.bg_mode, s.setini, s.field)
        });
        setini.hires_requested(mode).then(|| HiresLine {
            field: (setini.interlace && matches!(mode, 5 | 6)).then_some(u8::from(field)),
        })
    }

    /// Line `y`'s palette and effective brightness (ticket W7-20), for
    /// [`rf_core_api::CoreSink::palette_scanline`]. `y` is the 0-based
    /// visible row, as [`Ppu::render_scanline`] takes it; the hardware
    /// line is one more. Reads the same set composition does (completed
    /// frame first, then live, then the current registers), and returns
    /// brightness `0` for a force-blanked line, which fullsnes "2100h -
    /// INIDISP" shows as black whatever CGRAM holds.
    #[must_use]
    pub fn line_palette(&self, y: u16) -> ([u16; CGRAM_ENTRIES], u8) {
        let idx = usize::from(y + 1);
        let state = self.drawn_state(idx);
        let cgram = if self.line_uses_completed(idx) {
            &self.completed_line_cgram
        } else {
            &self.line_cgram
        };
        let cgram = cgram.get(idx).copied().flatten();
        // Before the first write that came while the line was drawn, if one did.
        let (forced_blank, brightness) = match (self.drawn_regs(idx), state) {
            (Some(regs), _) => (regs.forced_blank, regs.brightness),
            (None, Some(state)) => (state.forced_blank, state.brightness),
            (None, None) => (self.forced_blank, self.brightness),
        };
        (
            cgram.unwrap_or(self.cgram),
            if forced_blank { 0 } else { brightness },
        )
    }

    /// The state latched for line `y`, for tests.
    ///
    /// `line_state` is private because nothing outside composition has any
    /// business reading it; this accessor exists so the per-line latching
    /// tests can assert on what was latched rather than only on the
    /// picture that came out, which is a far weaker signal.
    #[must_use]
    pub fn line_state_for_test(&self, y: u16) -> Option<LineState> {
        *self.line_state.get(usize::from(y))?
    }

    /// Forget every latched line, in BOTH the live and completed sets.
    ///
    /// For a full reset (load-state — ticket W7-09/W14-31): a restored
    /// PPU must not serve a prior save's latched lines from either set.
    /// `frame_started` does NOT call this any more; see
    /// [`Ppu::advance_line_state`].
    pub fn clear_line_state(&mut self) {
        Self::clear_line_buffers(
            &mut self.line_state,
            &mut self.line_writes,
            &mut self.line_regs,
        );
        Self::clear_line_buffers(
            &mut self.completed_line_state,
            &mut self.completed_line_writes,
            &mut self.completed_line_regs,
        );
        std::sync::Arc::make_mut(&mut self.line_cgram).fill(None);
        std::sync::Arc::make_mut(&mut self.completed_line_cgram).fill(None);
    }

    fn clear_line_buffers(
        state: &mut [Option<LineState>],
        writes: &mut [Vec<(i16, u16, u8)>],
        regs: &mut [Option<PpuRegs>],
    ) {
        for slot in state {
            *slot = None;
        }
        for w in writes {
            w.clear();
        }
        for r in regs {
            *r = None;
        }
    }

    /// Keep the memories as the picture that just ended was drawn from them
    /// (ticket W43-04). Called as vblank starts, before the game's transfers
    /// for the next picture.
    pub fn keep_picture_memory(&mut self) {
        let kept = self.picture.get_or_insert_with(|| {
            std::sync::Arc::new(PictureMemory {
                vram: Vec::new(),
                oam: Vec::new(),
                cgram: [0; CGRAM_ENTRIES],
            })
        });
        let kept = std::sync::Arc::make_mut(kept);
        kept.vram.clone_from(&self.vram);
        kept.oam.clear();
        kept.oam.extend_from_slice(&self.oam);
        kept.cgram = self.cgram;
    }

    /// The memories the last finished picture was drawn from, `None` before
    /// the first one. After a [`rf_core_api::Step::Frame`] the live ones
    /// already belong to the next picture, so whatever is matched against
    /// the picture (which sprite won a dot, where its tiles are) reads these.
    #[must_use]
    pub fn picture_memory(&self) -> Option<&PictureMemory> {
        self.picture.as_deref()
    }

    /// Move the frame that just finished into the `completed` snapshot the
    /// render path composes from, then reset the live buffers for the
    /// frame starting now (ticket W14-31).
    ///
    /// Called at `frame_started`, replacing the old `clear_line_state()`
    /// call there. **Swaps rather than reallocates**: after this call
    /// `completed_line_*` holds exactly what `line_*` held the instant
    /// before (the frame that just elapsed, in full), and `line_*` holds
    /// whatever `completed_line_*` held before that (two frames stale,
    /// already composed, now cleared in place) — so no `Vec` is ever
    /// freed or grown here, only cleared.
    pub fn advance_line_state(&mut self) {
        std::mem::swap(&mut self.line_state, &mut self.completed_line_state);
        std::mem::swap(&mut self.line_writes, &mut self.completed_line_writes);
        std::mem::swap(&mut self.line_regs, &mut self.completed_line_regs);
        std::mem::swap(&mut self.line_cgram, &mut self.completed_line_cgram);
        Self::clear_line_buffers(
            &mut self.line_state,
            &mut self.line_writes,
            &mut self.line_regs,
        );
        std::sync::Arc::make_mut(&mut self.line_cgram).fill(None);
    }

    /// Whether hardware line `idx` is composed from the last completed
    /// frame's records instead of the live ones.
    ///
    /// The live record wins (ticket W43-04): a row is composed as soon as
    /// the beam has left it, when its line has just been latched. The
    /// completed set is for a caller that composes after the frame, when
    /// [`Self::advance_line_state`] has emptied the live one. With neither,
    /// as in a bare `Ppu::new()` test, the current registers stand in.
    fn line_uses_completed(&self, idx: usize) -> bool {
        matches!(self.line_state.get(idx), Some(None))
            && matches!(self.completed_line_state.get(idx), Some(Some(_)))
    }

    /// The registers hardware line `idx` was latched with, from the set
    /// [`Self::line_uses_completed`] picks; `None` if it has no record.
    fn drawn_state(&self, idx: usize) -> Option<LineState> {
        let set = if self.line_uses_completed(idx) {
            &self.completed_line_state
        } else {
            &self.line_state
        };
        set.get(idx).copied().flatten()
    }

    /// Write a register, recording it as a mid-line event when `at` says
    /// the beam was inside a visible line's active display.
    ///
    /// `at` comes from [`crate::timing::Timing::mid_line_position`], which
    /// returns `None` during vblank and hblank. Passing `None` is
    /// therefore the ordinary case and behaves exactly like
    /// [`Ppu::write_register`] — the register changes, but nothing is
    /// recorded, because a write outside active display has no mid-line
    /// position to take effect at.
    pub fn write_register_at(&mut self, addr: u16, value: u8, at: Option<(u16, i16)>) {
        if let Some((line, x)) = at.filter(|_| Self::is_segmentable(addr)) {
            let idx = usize::from(line);
            // Snapshot BEFORE the first write of this line lands — that is
            // the state the line has to be composed from. Later writes on
            // the same line must NOT overwrite it.
            if matches!(self.line_regs.get(idx), Some(None)) {
                self.line_regs[idx] = Some(PpuRegs::capture(self));
            }
            if let Some(slot) = self.line_writes.get_mut(idx) {
                slot.push((x, addr, value));
            }
        }
        self.write_register(addr, value);
    }

    /// The column from which a write at column `x` shows.
    ///
    /// Most registers act on the dot that is being drawn. Which tiles there
    /// are is settled when they are fetched, a slot of 8 dots for each
    /// column of tiles, two slots ahead (measured, docs/TESTING.md, W43-05).
    fn shows_from(&self, x: i16, addr: u16) -> usize {
        let bg = match addr {
            0x2105 | 0x210B => 0,
            0x2107..=0x210A => usize::from(addr - 0x2107),
            0x210C => 2,
            _ => return x.max(0) as usize,
        };
        let scrolled = (self.bgs[bg].hofs & 7) as i16;
        (((x + 3) & !7) + 24 - scrolled).max(0) as usize
    }

    /// Is this register one that segmentation may REPLAY?
    ///
    /// **The data ports are excluded, and not as an optimisation.** OAM,
    /// VRAM and CGRAM writes are MEMORY writes: they have already landed,
    /// and each one auto-increments its address register. Replaying them
    /// while composing a segment would write a second time at a second
    /// address, so the later segments of the line would be composed
    /// against corrupted memory.
    ///
    /// Their address registers go with them — replaying `$2116` without
    /// its `$2118` (or the reverse) desynchronises the pair, which is
    /// worse than replaying neither.
    ///
    /// This is also where the bulk of the traffic lives: the trace that
    /// found the attribution bug counted 16,307 OAMDATA and 19,455 CGDATA
    /// writes in one frame. Those are transfers, not mid-line effects.
    fn is_segmentable(addr: u16) -> bool {
        !matches!(
            addr,
            // OAMADDL/H + OAMDATA
            0x2102..=0x2104
            // VMADDL/H + VMDATAL/H
            | 0x2116..=0x2119
            // CGADD + CGDATA
            | 0x2121..=0x2122
        )
    }

    /// Mid-line writes recorded for a hardware line, for tests.
    #[must_use]
    pub fn line_writes_for_test(&self, line: u16) -> Vec<(i16, u16, u8)> {
        self.line_writes
            .get(usize::from(line))
            .cloned()
            .unwrap_or_default()
    }

    /// Compose one line, splitting it at every mid-line register write.
    ///
    /// **Segmentation rather than a per-dot fetcher.** Register state only
    /// changes where a write happens, so composing a line once per segment
    /// and splicing at the write's dot yields exactly what a dot-by-dot
    /// composer would — while leaving the background, sprite and mode-7
    /// fetchers, and the seventeen goldens that protect them, untouched.
    ///
    /// The cost is one full-line composition per mid-line write. That is
    /// affordable precisely BECAUSE attribution is correct: before it, a
    /// single line could carry thousands of misattributed frame-setup
    /// writes.
    fn compose_line_segmented(&mut self, line: u16, width: usize) -> Scanline {
        let mut out: Option<Scanline> = None;
        self.replay_line(line, width, |ppu, from| {
            let phase = ppu.hires_phase(bg::HiresPhase::Odd);
            let seg = ppu.render_scanline_live(line, phase, width, true);
            let Some(out) = &mut out else {
                out = Some(seg);
                return;
            };
            out.pixels[from..].copy_from_slice(&seg.pixels[from..]);
            out.overlay[from..].copy_from_slice(&seg.overlay[from..]);
            if out.direct.is_some() || seg.direct.is_some() {
                let direct = out.direct.get_or_insert_with(|| vec![None; width]);
                match &seg.direct {
                    Some(d) => direct[from..].copy_from_slice(&d[from..]),
                    None => direct[from..].fill(None),
                }
            }
        });
        out.expect("the start of the line is always drawn")
    }

    /// Call `draw` with the registers that `line` begins with, then again
    /// after each write that came while it was drawn, with the dot of a line
    /// `width` dots wide from which that write shows. The caller puts the
    /// registers back.
    fn replay_line(&mut self, line: u16, width: usize, mut draw: impl FnMut(&mut Self, usize)) {
        let idx = usize::from(line);
        // Rewind to the registers as they stood before this line's first
        // mid-line write, then replay forward. Lines with no writes skip
        // this entirely and compose exactly as they always did.
        if let Some(regs) = self.drawn_regs(idx) {
            regs.apply(self);
        }
        let mut writes: Vec<_> = self
            .drawn_writes(idx)
            .iter()
            .map(|&(x, addr, value)| (self.shows_from(x, addr), addr, value))
            .filter(|&(from, ..)| from < WIDTH)
            .collect();
        writes.sort_by_key(|&(from, ..)| from);
        if writes.first().is_none_or(|&(from, ..)| from > 0) {
            draw(self, 0);
        }
        for together in writes.chunk_by(|a, b| a.0 == b.0) {
            for &(_, addr, value) in together {
                self.write_register(addr, value);
            }
            // A widened line has margins left and right of the console's dots.
            let from = together[0].0;
            let margin = if from == 0 { 0 } else { (width - WIDTH) / 2 };
            draw(self, from + margin);
        }
    }

    /// The registers before the first of [`Self::drawn_writes`].
    fn drawn_regs(&self, idx: usize) -> Option<PpuRegs> {
        let set = if self.line_uses_completed(idx) {
            &self.completed_line_regs
        } else {
            &self.line_regs
        };
        set.get(idx).copied().flatten()
    }

    /// The writes that came while hardware line `idx` was drawn, from the
    /// same set as [`Self::drawn_state`].
    fn drawn_writes(&self, idx: usize) -> &[(i16, u16, u8)] {
        let set = if self.line_uses_completed(idx) {
            &self.completed_line_writes
        } else {
            &self.line_writes
        };
        set.get(idx).map_or(&[], Vec::as_slice)
    }

    /// Whether one of `registers` was written while line `idx` was drawn.
    fn line_changes(&self, idx: usize, registers: &[u16]) -> bool {
        let mut writes = self.drawn_writes(idx).iter();
        writes.any(|(_, addr, _)| registers.contains(addr))
    }

    /// Where visible row `y`'s brightness and fixed colour changed while it
    /// was drawn `width` dots wide (ticket W43-05), for
    /// [`rf_core_api::CoreSink::color_changes`].
    pub fn line_color_changes(
        &mut self,
        y: u16,
        width: usize,
    ) -> Vec<rf_core_api::LineColorChange> {
        if !self.line_changes(usize::from(y + 1), &[0x2100, 0x2132]) {
            return Vec::new();
        }
        let saved = LineScratch::capture(self);
        let _ = self.apply_line_state(y + 1);
        let (mut changes, mut last) = (Vec::new(), None);
        self.replay_line(y + 1, width, |ppu, from| {
            let brightness = if ppu.forced_blank { 0 } else { ppu.brightness };
            let now = (brightness, ppu.color_math.fixed_bgr555());
            if last.replace(now) != Some(now) {
                changes.push(rf_core_api::LineColorChange {
                    x: from as u16,
                    brightness: now.0,
                    fixed_color: now.1,
                });
            }
        });
        saved.restore(self);
        changes
    }

    /// Apply line `y`'s latched registers to the live register file.
    ///
    /// Returns `false` when that line was never latched, in which case
    /// the live registers are already the right answer and nothing is
    /// touched. The caller owns putting the registers back — see
    /// [`LineScratch`] for why this is no longer a clone.
    fn apply_line_state(&mut self, y: u16) -> bool {
        let idx = usize::from(y);
        // Prefer the just-completed frame's own record (ticket W14-31);
        // fall back to the live scratch — either because the completed
        // frame never latched this line (the pre-existing fallback,
        // which then also returns `false` below) or because nothing has
        // ever been swapped into `completed_*` yet, which is every W13-02
        // unit test that latches and composes against a bare `Ppu`
        // without a frame boundary in between.
        let state = self.drawn_state(idx);
        let Some(state) = state else {
            return false;
        };
        self.mode7 = state.mode7;
        self.bg_mode = state.bg_mode;
        self.bg3_priority = state.bg3_priority;
        self.bgs = state.bgs;
        self.obj_size = state.obj_size;
        self.obj_name_base = state.obj_name_base;
        self.obj_name_select = state.obj_name_select;
        self.windows = state.windows;
        self.color_math = state.color_math;
        self.mosaic = state.mosaic;
        self.forced_blank = state.forced_blank;
        self.brightness = state.brightness;
        self.obj_enabled = state.tm & 0x10 != 0;
        self.ts = state.ts;
        self.setini = state.setini;
        self.direct_color = state.direct_color;
        self.field = state.field;
        true
    }

    /// `$212C` TM as written, rebuilt from the decoded layer flags.
    fn tm_bits(&self) -> u8 {
        let bgs = self
            .bgs
            .iter()
            .enumerate()
            .fold(0u8, |acc, (i, bg)| acc | (u8::from(bg.enabled) << i));
        bgs | (u8::from(self.obj_enabled) << 4)
    }

    /// `$213E` STAT77 — the hardware's own report of the two OBJ limits.
    #[must_use]
    pub fn read_stat77(&self) -> u8 {
        // Low nibble is the PPU1 version (1 on retail).
        0x01 | (self.open_bus1 & 0x10)
            | (u8::from(self.range_over) << 6)
            | (u8::from(self.time_over) << 7)
    }

    /// Keep the two PPU chips' open-bus values up to date after the CPU
    /// read `value` from `offset`.
    pub(crate) fn note_read(&mut self, offset: u16, value: u8) {
        match offset {
            0x2134..=0x2136 | 0x2138..=0x213A | 0x213E => self.open_bus1 = value,
            0x213B..=0x213D | 0x213F => self.open_bus2 = value,
            _ => {}
        }
    }

    /// Read a 16-bit little-endian word from VRAM at a WORD address.
    #[must_use]
    pub fn vram_word(&self, word_addr: u16) -> u16 {
        let at = usize::from(word_addr) * 2 % self.vram.len();
        u16::from(self.vram[at]) | (u16::from(self.vram[at + 1]) << 8)
    }

    /// Compose the SUB-SCREEN for a visible row (ticket W7-16).
    ///
    /// The sub-screen is the same composition with `$212D` (TS) selecting
    /// the layers instead of `$212C` (TM), which is why this reuses the
    /// main path wholesale rather than duplicating priority resolution: a
    /// second copy of that order is a second thing to get wrong, and the
    /// two orders are not merely similar, they are the same.
    ///
    /// Returns the pixels plus each x's colour-math operation, decided
    /// here because the operation is hardware state — `$2130`'s prevent
    /// mode against the colour window, `$2131`'s per-layer enable, and its
    /// add/subtract and half bits. The renderer performs the arithmetic;
    /// the core says whether and which.
    #[must_use]
    pub fn render_sub_scanline(&mut self, y: u16) -> (Vec<rf_core_api::SubPixel>, u16) {
        self.render_sub_scanline_width(y, WIDTH, self.widen_mask)
    }

    /// [`Self::render_sub_scanline`] for a WIDESCREEN line (ticket W30-03
    /// follow-up): main and sub screen are composed `width` dots wide with
    /// the same per-layer widen `mask` as the main line, so colour math
    /// keeps working across the whole widened line. Before this, the
    /// sub-screen was only sent for 256-dot lines, and every widescreen line
    /// silently lost colour math -- Super Mario World's sky gradient and
    /// hills vanished, centre included. The windows are a 256-space test;
    /// for margin dots see [`MARGIN_WINDOW_INSET`].
    /// At `width == WIDTH` this is exactly the 256-dot path.
    pub fn render_sub_scanline_width(
        &mut self,
        y: u16,
        width: usize,
        mask: WidenMask,
    ) -> (Vec<rf_core_api::SubPixel>, u16) {
        let width = width.clamp(WIDTH, MAX_WIDTH);
        let saved_mask = self.widen_mask;
        self.widen_mask = if self.wide_convention {
            WidenMask::ALL
        } else {
            mask
        };

        let line = y + 1;
        let saved = LineScratch::capture(self);
        let _ = self.apply_line_state(line);
        let mut out: Option<(Vec<_>, u16)> = None;
        self.replay_line(line, width, |ppu, from| {
            let seg = ppu.sub_scanline_live(line, width);
            match &mut out {
                Some((pixels, _)) => pixels[from..].copy_from_slice(&seg[from..]),
                None => out = Some((seg, ppu.color_math.fixed_bgr555())),
            }
        });
        // The sprite evaluation of the sub screen counted toward the limit
        // flags too. None of that is the live PPU's: put it all back before
        // anything else reads a register.
        saved.restore(self);
        self.widen_mask = saved_mask;
        out.expect("the start of the line is always drawn")
    }

    /// The sub screen of hardware line `line` from the live registers.
    fn sub_scanline_live(&mut self, line: u16, width: usize) -> Vec<rf_core_api::SubPixel> {
        use rf_core_api::{ColorMathOp, SubPixel};
        let regs = PpuRegs::capture(self);

        // Which main-screen layer each dot is being blended INTO decides
        // whether `$2131` enables math there at all — so the main screen
        // is composed once, here, from the same latched registers, and
        // only its layer per dot is kept. On a true-hires line the main
        // screen owns the ODD half-dot while the sub pixel lands on the
        // EVEN one; asking `Odd` is still right, because the two
        // half-dots are the same DOT and `$2131`'s per-layer enable is a
        // per-dot decision. (Nothing in the golden suite can catch a
        // mistake here: the goldens hash palette indices and this decides
        // a `ColorMathOp`.)
        let main_phase = self.hires_phase(bg::HiresPhase::Odd);
        // The layer AND index: OBJ palettes 0-3 never take math (W7-21),
        // and only the index says which palette a sprite pixel used.
        // "Force Main Screen Black" is not applied: it changes the dot's
        // colour, not which layer `$2131` looks up.
        let main_pixels: Vec<(rf_core_api::PixelLayer, u8)> = self
            .render_scanline_live(line, main_phase, width, false)
            .pixels
            .iter()
            .map(|p| (p.layer, p.palette_index))
            .collect();

        // Swap TM for TS: same composition, the other screen's layers.
        let ts = self.ts;
        for (i, bg) in self.bgs.iter_mut().enumerate() {
            bg.enabled = ts & (1 << i) != 0;
        }
        self.obj_enabled = ts & 0x10 != 0;
        // `$212F` TSW is to the sub screen's windows what TS is to its
        // layers (fullsnes "212Eh/212Fh - Window Area Main/Sub Screen
        // Disable").
        self.windows.main_mask = self.windows.sub_mask;
        // The SUB screen owns the EVEN half-dot of every pair on a
        // true-hires line, so its backgrounds are fetched from the even
        // 512-columns. On any other line this is `None` and the fetch is
        // the ordinary 256-wide one — including pseudo-hires, which
        // really is two independent screens.
        let phase = self.hires_phase(bg::HiresPhase::Even);
        // The sub screen feeds colour math, which is a 256-space
        // per-dot operation; widening is a main-screen concern.
        let composed = self.render_scanline_live(line, phase, width, false);

        let math = self.color_math;
        // TS stood in TM's place.
        regs.apply(self);

        composed
            .pixels
            .iter()
            .enumerate()
            .map(|(x, px)| {
                let inside = self.window_hit(5, x);
                let (main_layer, main_index) = match main_pixels.get(x) {
                    Some((rf_core_api::PixelLayer::Background(n), i)) => (usize::from(*n), *i),
                    Some((rf_core_api::PixelLayer::Sprite, i)) => (4, *i),
                    Some((_, i)) => (5, *i),
                    None => (5, 0),
                };
                // fullsnes "SNES PPU Color-Math", $2131: math on OBJ is
                // "Palette4..7" only — "OBJ/Palette0..3 (Always=Off)". OBJ
                // palettes start at CGRAM 128, 16 entries each, so 4-7 are
                // 192-255.
                let obj_low_palette = main_layer == 4 && main_index < 192;
                let enabled = math.enable & (1 << main_layer) != 0 && !obj_low_palette;
                let main_black = math.clip_to_black(inside);
                // The sub source is the fixed colour when $2130 bit 1 says
                // so, or when no sub-screen layer is opaque here.
                let transparent_sub = matches!(px.layer, rf_core_api::PixelLayer::Backdrop);
                let fixed = !math.use_subscreen || transparent_sub;
                // Div2 is ignored "if Force Main Screen Black is used, also
                // ... on transparent subscreen pixels" — but not when
                // $2130 bit 1 selected the fixed colour on purpose.
                let half = math.half && !main_black && !(math.use_subscreen && transparent_sub);
                let op = if !enabled || math.prevented(inside) {
                    ColorMathOp::None
                } else {
                    match (math.subtract, half) {
                        (false, false) => ColorMathOp::Add,
                        (false, true) => ColorMathOp::AddHalf,
                        (true, false) => ColorMathOp::Subtract,
                        (true, true) => ColorMathOp::SubtractHalf,
                    }
                };
                SubPixel {
                    palette_index: px.palette_index,
                    layer: px.layer,
                    op,
                    // With no sub-screen layer opaque here, or $2130 bit 1
                    // clear, hardware uses the fixed colour.
                    fixed,
                    main_black,
                    direct: composed.direct.as_ref().and_then(|d| d[x]),
                }
            })
            .collect()
    }

    /// The colour-math sub-screen for a 512-dot HIRES line: one
    /// [`rf_core_api::SubPixel`] per half-dot of `line` (the interleaved
    /// output of [`Self::render_scanline_hires`]), built from the 256-dot
    /// `sub` that [`Self::render_sub_scanline`] returned for the same row.
    ///
    /// fullsnes "Hires and Pseudo 3-Layer Math": in hires "the main/sub
    /// screen pixels are rendered as half-pixels of the high-resolution
    /// image", and colour math still acts on both. Per half-dot (bsnes
    /// `sfc/ppu/screen.cpp`, `Screen::above`/`Screen::below(hires)`, read
    /// for behaviour only):
    ///
    /// * the RIGHT (main) half-dot is the 256-dot rule unchanged: the
    ///   main pixel blended with the sub pixel or the fixed colour;
    /// * the LEFT (sub) half-dot is the sub pixel blended the other way
    ///   round, with the MAIN pixel (when `$2130` bit 1 picks the
    ///   sub-screen and it is opaque) or the fixed colour, under the same
    ///   operation, which the main screen's layer decided for the dot.
    ///   Force Main Screen Black zeroes the main colour: with no math the
    ///   left half-dot is black too; with math, `sub + 0` leaves it as is.
    ///
    /// Not modelled (recorded): bsnes reads the left half's flags from the
    /// previous dot's main-screen decision, a one-dot lag this applies at
    /// the same dot.
    #[must_use]
    pub fn hires_sub_pixels(
        line: &Scanline,
        sub: &[rf_core_api::SubPixel],
    ) -> Vec<rf_core_api::SubPixel> {
        use rf_core_api::{ColorMathOp, SubPixel};
        let mut out = Vec::with_capacity(sub.len() * 2);
        for (x, sp) in sub.iter().enumerate() {
            let Some(main) = line.pixels.get(x * 2 + 1) else {
                break;
            };
            let left = if sp.main_black {
                SubPixel {
                    op: ColorMathOp::None,
                    main_black: sp.op == ColorMathOp::None,
                    ..*sp
                }
            } else {
                SubPixel {
                    palette_index: main.palette_index,
                    layer: main.layer,
                    direct: line.direct.as_ref().and_then(|d| d[x * 2 + 1]),
                    ..*sp
                }
            };
            out.push(left);
            out.push(*sp);
        }
        out
    }

    /// Compose one visible scanline.
    ///
    /// Returns accuracy-exact pixels plus the overlay channel; see the
    /// module doc for why dropped sprites are never in the first.
    #[must_use]
    /// Compose one visible row at the hardware's 256 dots.
    ///
    /// Unchanged, and deliberately kept as its own entry point: every
    /// accuracy caller goes through here, and it is `render_scanline_at`
    /// with the one width that is not an enhancement.
    pub fn render_scanline(&mut self, y: u16) -> Scanline {
        self.render_scanline_at(y, WIDTH)
    }

    /// Each background's geometry, for a widescreen policy decision.
    ///
    /// Tile sizes are converted to DOTS here rather than in the caller,
    /// because "is this map wider than the screen" is a question about
    /// dots and doing the conversion at the far end is how a 16x16-tile
    /// layer gets mistaken for a narrow one.
    #[must_use]
    pub fn bg_geometry(&self) -> [BgGeometry; 4] {
        std::array::from_fn(|i| {
            let bg = &self.bgs[i];
            let tile = if bg.tile_size_16 { 16u16 } else { 8 };
            // `$2107`-`$210A` bits 0-1: bit 0 doubles the width, bit 1
            // the height, each in TILES.
            let cols = if bg.tilemap_size & 0x01 != 0 { 64 } else { 32 };
            let rows = if bg.tilemap_size & 0x02 != 0 { 64 } else { 32 };
            BgGeometry {
                tilemap_width: cols * tile,
                tilemap_height: rows * tile,
                hofs: bg.hofs,
                vofs: bg.vofs,
                enabled: bg.enabled,
            }
        })
    }

    /// Compose one visible row at a caller-specified width.
    ///
    /// **The extra columns are fetched, not stretched.** Output column
    /// `x` is 256-space column `x - (width - 256) / 2`, so the centre is
    /// the picture hardware would draw and the margins show tilemap the
    /// screen edge would have cut off. That is bsnes-hd's technique, and
    /// it works here because tilemap addressing is modular: a negative
    /// column wraps to real tiles rather than off the end.
    ///
    /// **`width == WIDTH` is the accuracy path and is byte-identical**,
    /// which is structural rather than merely tested — the pad is zero,
    /// every derived index reduces to the old expression, and
    /// [`Ppu::render_scanline`] is the only thing the accuracy callers
    /// use. Law 6: widening is an opt-in overlay over an unmodified
    /// simulation.
    ///
    /// `width` is clamped to `WIDTH..=MAX_WIDTH`. A true-hires line
    /// ignores the request entirely and composes at 256 before its own
    /// widening to 512 — combining hires with widescreen is not modelled,
    /// and quietly half-doing it would be worse than declining.
    pub fn render_scanline_at(&mut self, y: u16, width: usize) -> Scanline {
        self.render_scanline_masked(y, width, WidenMask::ALL)
    }

    /// Compose one visible row at `width`, widening only the layers the
    /// mask permits.
    ///
    /// **This is what makes a policy REFUSAL visible** (ticket W11-03,
    /// FR-ENH-004). `rf_enhance::widescreen` decides per background
    /// whether widening is honest — a status bar or a full-screen image
    /// has nothing beyond 256 it ever meant to show — and a layer it
    /// declines simply stops at the 4:3 frame rather than being smeared
    /// or repeated into the margins. A caller that ignored the mask would
    /// produce a picture that looks wider and is wrong, which is the
    /// failure bsnes-hd's per-layer policies exist to prevent.
    pub fn render_scanline_masked(&mut self, y: u16, width: usize, mask: WidenMask) -> Scanline {
        let width = width.clamp(WIDTH, MAX_WIDTH);
        // The convention's game drew its margins on purpose: the per-layer
        // auto policies are ignored (ticket W32-03).
        self.widen_mask = if self.wide_convention {
            WidenMask::ALL
        } else {
            mask
        };
        // **`y` is a 0-based VISIBLE ROW; the hardware scanline is one
        // more** (ticket W7-13). fullsnes: the V counter runs 0-261 with
        // "1-224 (or 1-239 if overscan is enabled) visible on the
        // screen" -- line 0 is vblank, and the first row of the picture
        // is drawn on line 1. A BG row is fetched as `vofs + L` for
        // hardware line L, so a renderer that passed the 0-based row
        // straight through fetches `vofs + 0` for the first row and
        // draws the whole picture one row low.
        //
        // **This was found by comparing against PeterLemon's own
        // reference screenshots, not by reading the docs.** Rings and
        // 8x8BG1Map2BPP32x328PAL each matched their shipped PNG at
        // exactly 100% with a one-line offset and 79%/85% without --
        // two different ROMs in two different BG modes agreeing on the
        // same off-by-one. Every golden in this project was pinned over
        // it, which is precisely why an eyeball check could not catch
        // it: a picture one row low looks entirely correct.
        let line = y + 1;
        // Compose from the registers latched when the beam reached this
        // line, not from wherever they have since been left. Without
        // this, HDMA's per-line changes all collapse onto the frame's
        // final state.
        //
        // Composed IN PLACE against the latched registers and put back
        // afterwards (ticket W14-08; see `LineScratch`). The limit flags
        // are the one thing kept: they accumulate on the real PPU.
        let saved = LineScratch::capture(self);
        if self.apply_line_state(line) {
            // Segmented: the line is split at every mid-line register
            // write. With no writes this is exactly the old single
            // composition, which is why it is inert on 31 of 32 goldens.
            let width = if self.setini.hires_requested(self.bg_mode) {
                WIDTH
            } else {
                width
            };
            let composed = self.compose_line_segmented(line, width);
            // Hires is decided from the LATCHED registers, like everything
            // else on this line: a mid-frame BGMODE or SETINI write must
            // change the line it was written on, not retroactively rewrite
            // earlier ones. That is the same reason `apply_line_state`
            // exists at all.
            let out = if self.setini.hires_requested(self.bg_mode) {
                self.render_scanline_hires(y, composed)
            } else {
                composed
            };
            saved.restore_keeping_limits(self);
            return out;
        }
        let width = if self.setini.hires_requested(self.bg_mode) {
            WIDTH
        } else {
            width
        };
        let composed = self.compose_line_segmented(line, width);
        if self.setini.hires_requested(self.bg_mode) {
            return self.render_scanline_hires(y, composed);
        }
        composed
    }

    /// Which half-dot `screen` fetches from, or `None` when this line is
    /// not TRUE hires.
    ///
    /// **Only modes 5 and 6 take a phase**, and that is the whole point
    /// of this function existing rather than reusing
    /// [`SetIni::hires_requested`], which deliberately answers a
    /// different question: "does this line emit 512 dots?" Both routes to
    /// 512 answer yes, but only one of them changes the BG fetch.
    ///
    /// * **pseudo-hires** (`$2133` bit 3, any mode) — genuinely two
    ///   independent 256-wide screens, interleaved. `None` for both.
    /// * **true hires** (modes 5/6) — ONE 512-wide picture fetched at
    ///   double rate, split across the two screens. `Even`/`Odd`.
    ///
    /// Collapsing the two is what made every mode-5 ROM render the 256
    /// picture with its columns duplicated; see [`bg::HiresPhase`] for
    /// the measurement.
    fn hires_phase(&self, screen: bg::HiresPhase) -> bg::HiresPhase {
        if matches!(self.bg_mode, 5 | 6) {
            screen
        } else {
            bg::HiresPhase::None
        }
    }

    /// Compose a 512-dot scanline for pseudo-hires and modes 5/6
    /// (ticket W7-06 criterion 2; `EMULATION_CORES.md` §3.3, "pseudo-hires
    /// and hires modes 5/6 emit 512-wide scanlines").
    ///
    /// **The width tag is the slice length**, which is why this needs no
    /// `rf-core-api` change: `CoreSink::video_scanline` already takes
    /// `&[PpuPixel]`, so a 512-long line *is* a 512-wide line. Adding a
    /// separate width field would have created a second source of truth
    /// that could disagree with the data beside it.
    ///
    /// **Which screen supplies which half-dot**: pseudo-hires is defined
    /// by fullsnes as `SHIFT SUBSCREEN HALF DOT TO THE LEFT`, so the sub
    /// screen lands on the LEFT (even) dot of each pair and the main
    /// screen on the RIGHT (odd). True hires in modes 5/6 agrees — "the
    /// main/subscreen pixels are rendered as half-pixels of the
    /// high-resolution image".
    ///
    /// **An earlier version of this comment claimed that swapping the two
    /// would make a hires ROM "look subtly soft rather than obviously
    /// wrong", and that an eyeball would pass it. Both halves were
    /// false** (RF-L-11 — a doc comment is a claim about code, and this
    /// one was never checked). Swapping the order changes 9,012 bytes of
    /// InterlaceFont and is plainly visible. It also was not the bug: the
    /// real defect was that BOTH screens fetched the same 256-wide
    /// background, so both orders rendered the same mangled glyphs. The
    /// fetch is what [`bg::HiresPhase`] fixed; this function only
    /// interleaves.
    ///
    /// A sub-screen pixel whose source is the `$2132` fixed colour has no
    /// palette index to carry, so it contributes the backdrop index here.
    /// That is a deliberate narrowing: the fixed colour is a *colour
    /// math* input and this is the *picture* path, and law 4 forbids this
    /// crate from resolving either to RGB.
    ///
    /// `y` is the 0-based visible row, as [`Self::render_sub_scanline`] takes
    /// it (ticket W43-02: given the hardware line, the sub screen's half-dots
    /// came from the row below).
    fn render_scanline_hires(&mut self, y: u16, main: Scanline) -> Scanline {
        let (sub, _fixed_color) = self.render_sub_scanline(y);
        let width = main.pixels.len();
        let mut pixels = Vec::with_capacity(width * 2);
        let mut overlay = Vec::with_capacity(width * 2);

        for x in 0..width {
            // LEFT half-dot: the sub screen.
            let left = sub.get(x).map_or(main.pixels[x], |sp| PpuPixel {
                // A transparent sub pixel carries no index. Keyed on the
                // layer, not `fixed`: since W7-21 `fixed` also follows
                // `$2130` bit 1, which picks the colour-math source and
                // has nothing to do with which half-dots hires draws.
                palette_index: if matches!(sp.layer, PixelLayer::Backdrop) {
                    0
                } else {
                    sp.palette_index
                },
                layer: sp.layer,
                sprite_id: None,
                priority: 0,
            });
            pixels.push(left);
            // RIGHT half-dot: the main screen, unchanged. The main
            // screen's pixels stay accuracy-exact at their own positions;
            // hires interleaves them, it does not alter them.
            pixels.push(main.pixels[x]);

            // The overlay is per-dot too, or it would no longer line up
            // with `pixels` — its own contract is "same length as
            // pixels". A dropped sprite belongs to the MAIN screen, so
            // the left half-dot carries an empty entry rather than a
            // duplicate, which would double every dropped sprite's width.
            overlay.push(OverlayPixel {
                palette_index: 0,
                // `opaque: false` is "draw nothing here" — the documented
                // way to say a dropped sprite does not reach this x, and
                // NOT a sentinel index.
                opaque: false,
            });
            overlay.push(main.overlay[x]);
        }
        // Interleaved like the pixels: the sub screen's dot, then the main's.
        let any_direct = main.direct.is_some() || sub.iter().any(|sp| sp.direct.is_some());
        let direct = any_direct.then(|| {
            (0..width)
                .flat_map(|x| {
                    let left = sub.get(x).and_then(|sp| sp.direct);
                    [left, main.direct.as_ref().and_then(|d| d[x])]
                })
                .collect()
        });

        Scanline {
            pixels,
            overlay,
            direct,
        }
    }

    /// Compose one scanline from the live registers.
    ///
    /// `y` here is the **hardware scanline** (1-224), not a 0-based row —
    /// see [`Ppu::render_scanline`], which is the only caller and does the
    /// conversion. `clip` applies `$2130`'s "Force Main Screen Black",
    /// which only the main screen's own picture wants.
    fn render_scanline_live(
        &mut self,
        y: u16,
        phase: bg::HiresPhase,
        width: usize,
        clip: bool,
    ) -> Scanline {
        let backdrop = PpuPixel {
            palette_index: 0,
            layer: PixelLayer::Backdrop,
            sprite_id: None,
            priority: 0,
        };
        self.line_pad = (width - WIDTH) / 2;
        let mut pixels = vec![backdrop; width];
        let mut overlay = vec![
            OverlayPixel {
                palette_index: 0,
                opaque: false
            };
            width
        ];

        if self.forced_blank {
            // Forced blank shows the backdrop and, importantly, does NOT
            // evaluate sprites — so the limit flags do not accumulate
            // while the screen is off.
            return Scanline {
                pixels,
                overlay,
                direct: None,
            };
        }

        let bg_pixels = bg::render_backgrounds(self, y, phase, width, self.widen_mask.bg);
        // Sprites are evaluated one line ahead: line V=YLOC collects the
        // sprites of the next one (fullsnes "SNES PPU Interrupts, Events",
        // "V=YLOC: too many OBJs in next line"; V=0 prefetches the first),
        // so a sprite at Y 0 starts on the picture's first line, line 1.
        let objs = obj::render_objects(self, y - 1, width, self.widen_mask.obj);
        self.range_over |= objs.range_over;
        self.time_over |= objs.time_over;

        // Only a 256-colour layer can be direct color: BG1 in modes 3, 4, 7.
        let mut direct =
            (self.direct_color && matches!(self.bg_mode, 3 | 4 | 7)).then(|| vec![None; width]);

        for x in 0..width {
            if let Some(p) = self.compose(x, &bg_pixels, &objs) {
                pixels[x] = p;
            }
            // Colour math's "clip main screen to black" IS expressible on
            // an indexed path, because black is palette index 0. The
            // add/sub blend is not — see the window module doc.
            if clip && self.color_math.clip_to_black(self.window_hit(5, x)) {
                pixels[x] = backdrop;
            }
            if let Some(direct) = &mut direct {
                if pixels[x].layer == PixelLayer::Background(0) {
                    let palette = bg_pixels.layers[0].palette[x];
                    direct[x] = Some(bg::direct_color(pixels[x].palette_index, palette));
                }
            }

            if let Some(dropped) = objs.dropped[x] {
                // Only paint a dropped sprite where the real frame did not
                // already put an opaque sprite: the enhancement layer
                // restores what the CRT lost, it does not reorder what it
                // kept. A background in front of the sprite stays there.
                let (palette_index, priority) = dropped;
                let shown = match pixels[x].layer {
                    PixelLayer::Sprite => false,
                    PixelLayer::Background(n) => self
                        .priority_order()
                        .into_iter()
                        .find(|&slot| {
                            slot == Slot::Obj(priority) || slot == Slot::Bg(n, pixels[x].priority)
                        })
                        .is_some_and(|slot| slot == Slot::Obj(priority)),
                    _ => true,
                };
                if shown && !self.layer_masked(4, x) {
                    overlay[x] = OverlayPixel {
                        palette_index,
                        opaque: true,
                    };
                }
            }
        }

        Scanline {
            pixels,
            overlay,
            direct,
        }
    }

    /// Resolve one x against the mode's priority order.
    fn compose(
        &self,
        x: usize,
        bg_pixels: &bg::BgScanlines,
        objs: &obj::ObjScanline,
    ) -> Option<PpuPixel> {
        for slot in self.priority_order() {
            match slot {
                Slot::Obj(pri) => {
                    if self.layer_masked(4, x) {
                        continue;
                    }
                    if let Some((index, id)) = objs.pixels[x] {
                        if objs.priority[x] == pri {
                            return Some(PpuPixel {
                                palette_index: index,
                                layer: PixelLayer::Sprite,
                                sprite_id: Some(id),
                                priority: pri,
                            });
                        }
                    }
                }
                Slot::Bg(n, pri) => {
                    // A layer masked by its window is absent here, so the
                    // next slot down wins — windows remove a layer from
                    // the priority resolution rather than painting over
                    // its result.
                    if self.layer_masked(usize::from(n), x) {
                        continue;
                    }
                    let layer = &bg_pixels.layers[usize::from(n)];
                    if let Some(index) = layer.pixels[x] {
                        if layer.priority[x] == pri {
                            return Some(PpuPixel {
                                palette_index: index,
                                layer: PixelLayer::Background(n),
                                sprite_id: None,
                                priority: pri,
                            });
                        }
                    }
                }
            }
        }
        None
    }

    /// Is `layer` (0-3 = BG1-4, 4 = OBJ) masked out at `x` on the main
    /// screen?
    ///
    /// Two things must BOTH be true: the layer's window must cover `x`,
    /// and `$212E` must say this layer's mask applies to the main screen.
    /// Games routinely configure a window and leave it disabled on the
    /// main screen — checking only the first makes content vanish.
    #[must_use]
    fn layer_masked(&self, layer: usize, x: usize) -> bool {
        self.windows.main_mask & (1 << layer) != 0 && self.window_hit(layer, x)
    }

    /// Does `layer`'s window cover dot `x` of the line being composed? Under
    /// the bsnes-hd convention (ticket W32-03) positions are read as
    /// `2v - 128` against the picture's own coordinates; otherwise it is the
    /// 256-dot test, and a margin dot takes the state of the picture
    /// [`MARGIN_WINDOW_INSET`] dots in from the edge beside it.
    fn window_hit(&self, layer: usize, x: usize) -> bool {
        let pad = self.line_pad;
        if self.wide_convention && pad > 0 {
            return self.windows.masks_wide(layer, x as i32 - pad as i32);
        }
        let column = match x.checked_sub(pad) {
            None => MARGIN_WINDOW_INSET,
            Some(x) if x >= WIDTH => WIDTH - 1 - MARGIN_WINDOW_INSET,
            Some(x) => x,
        };
        self.windows.masks(layer, column as u8)
    }

    /// The mode's layer priority, front to back.
    ///
    /// These orders are the whole substance of "BG3 priority": in mode 1
    /// with `$2105` bit 3 set, BG3's high-priority tiles jump from near
    /// the BACK of the order to the very FRONT, above sprites. It is the
    /// piece a mode-0/1 renderer most often gets silently wrong, because
    /// most test content never sets the bit.
    fn priority_order(&self) -> Vec<Slot> {
        slot_order(self.bg_mode, self.bg3_priority)
    }
}

/// [`Ppu::priority_order`] for a mode: a free function so a presentation layer can ask what a LATCHED
/// line's order was (the live registers are whatever the frame ended with).
fn slot_order(bg_mode: u8, bg3_priority: bool) -> Vec<Slot> {
    use Slot::{Bg, Obj};
    match bg_mode {
        1 if bg3_priority => vec![
            Bg(2, 1),
            Obj(3),
            Bg(0, 1),
            Bg(1, 1),
            Obj(2),
            Bg(0, 0),
            Bg(1, 0),
            Obj(1),
            Obj(0),
            Bg(2, 0),
        ],
        1 => vec![
            Obj(3),
            Bg(0, 1),
            Bg(1, 1),
            Obj(2),
            Bg(0, 0),
            Bg(1, 0),
            Obj(1),
            Bg(2, 1),
            Obj(0),
            Bg(2, 0),
        ],
        // Modes 2-5 share one order: two layers, each with two
        // priority levels, interleaved with the four sprite levels.
        2..=5 => vec![
            Obj(3),
            Bg(0, 1),
            Obj(2),
            Bg(1, 1),
            Obj(1),
            Bg(0, 0),
            Obj(0),
            Bg(1, 0),
        ],
        // Mode 6 has BG1 only.
        6 => vec![Obj(3), Bg(0, 1), Obj(2), Obj(1), Bg(0, 0), Obj(0)],
        // Mode 7: BG1 has no priority bit; BG2 exists with EXTBG only
        // (fullsnes "Background Priority Chart").
        7 => vec![Obj(3), Obj(2), Bg(1, 1), Obj(1), Bg(0, 0), Obj(0), Bg(1, 0)],
        // Mode 0: four 2bpp layers, BG3/BG4 behind BG1/BG2.
        _ => vec![
            Obj(3),
            Bg(0, 1),
            Bg(1, 1),
            Obj(2),
            Bg(0, 0),
            Bg(1, 0),
            Obj(1),
            Bg(2, 1),
            Bg(3, 1),
            Obj(0),
            Bg(2, 0),
            Bg(3, 0),
        ],
    }
}

/// Ticket W37-06: a mode's priority order, front to back, as `(layer, priority)` pairs: layer `0..=3` is
/// BG1-BG4 and `4` is OBJ, priority is the tilemap bit (backgrounds, 0-1) or the sprite level (0-3).
/// fullsnes "SNES PPU Background Modes"/"SNES PPU Sprites"; `bg3_priority` is `$2105` bit 3.
#[must_use]
pub fn priority_slots(bg_mode: u8, bg3_priority: bool) -> Vec<(u8, u8)> {
    slot_order(bg_mode, bg3_priority)
        .into_iter()
        .map(|s| match s {
            Slot::Obj(p) => (4, p),
            Slot::Bg(n, p) => (n, p),
        })
        .collect()
}

/// Why a latched line cannot be moved layer by layer ([`LineFacts::hazards`] bits; W37-06).
pub mod line_hazard {
    /// BG mode 7 (the "layer" is an affine plane).
    pub const MODE7: u8 = 1;
    /// A 512-dot line (modes 5/6 or pseudo-hires).
    pub const HIRES: u8 = 2;
    /// Mosaic on a background (blocks that do not move with the scroll).
    pub const MOSAIC: u8 = 4;
    /// A window hides part of a layer on the main screen (fixed to the screen, not the layer).
    pub const WINDOW: u8 = 8;
    /// Interlace (the picture alternates fields).
    pub const INTERLACE: u8 = 16;
    /// A register was written during the line's active display (the scroll changes mid-line).
    pub const MIDLINE: u8 = 32;
    /// The line was force-blanked.
    pub const FORCED_BLANK: u8 = 64;
    /// Direct colour (pixel values are colours, not palette indices).
    pub const DIRECT_COLOR: u8 = 128;
}

/// What a presentation layer needs to know about how one picture line was drawn (ticket W37-06).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LineFacts {
    /// `$2105` bits 0-2 as latched for the line.
    pub bg_mode: u8,
    /// `$2105` bit 3 as latched.
    pub bg3_priority: bool,
    /// [`line_hazard`] bits.
    pub hazards: u8,
    /// Colour math can change a pixel on this line (carried by the pixel's colour, so informational).
    pub color_math: bool,
}

impl Ppu {
    /// Row `y`'s drawing facts (0-based visible row, as [`Ppu::line_registers`]). Metadata only: reads the
    /// same completed-frame record composition does, writes nothing, and is not part of a save state.
    #[must_use]
    pub fn line_facts(&self, y: u16) -> LineFacts {
        let idx = usize::from(y + 1);
        let completed = self.line_uses_completed(idx);
        let state = if completed {
            self.completed_line_state[idx]
        } else {
            self.line_state.get(idx).copied().flatten()
        };
        let Some(s) = state else {
            // A line the frame never latched: the live registers are all there is.
            return LineFacts {
                bg_mode: self.bg_mode,
                bg3_priority: self.bg3_priority,
                hazards: self.hazards_of(
                    self.bg_mode,
                    &self.windows,
                    &self.mosaic,
                    self.forced_blank,
                    false,
                ),
                color_math: self.line_color_math_active(y),
            };
        };
        let writes = if completed {
            self.completed_line_writes.get(idx)
        } else {
            self.line_writes.get(idx)
        };
        LineFacts {
            bg_mode: s.bg_mode,
            bg3_priority: s.bg3_priority,
            hazards: self.hazards_of(
                s.bg_mode,
                &s.windows,
                &s.mosaic,
                s.forced_blank,
                writes.is_some_and(|w| !w.is_empty()),
            ),
            color_math: self.line_color_math_active(y),
        }
    }

    fn hazards_of(
        &self,
        bg_mode: u8,
        windows: &window::Windows,
        mosaic: &window::Mosaic,
        forced_blank: bool,
        midline: bool,
    ) -> u8 {
        use line_hazard as hz;
        let mut h = 0;
        if bg_mode == 7 {
            h |= hz::MODE7;
        }
        if self.setini.hires_requested(bg_mode) || matches!(bg_mode, 5 | 6) {
            h |= hz::HIRES;
        }
        if mosaic.coarse_mask() != 0 {
            h |= hz::MOSAIC;
        }
        // A window matters only where it hides something: a layer masked on the main screen whose
        // window covers some dot of the line.
        if (0..5)
            .any(|l| windows.main_mask & (1 << l) != 0 && (0..=255u8).any(|x| windows.masks(l, x)))
        {
            h |= hz::WINDOW;
        }
        if self.setini.interlace || self.setini.obj_interlace {
            h |= hz::INTERLACE;
        }
        if midline {
            h |= hz::MIDLINE;
        }
        if forced_blank {
            h |= hz::FORCED_BLANK;
        }
        if self.direct_color {
            h |= hz::DIRECT_COLOR;
        }
        h
    }
}

/// One entry in a mode's priority order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    /// A sprite priority level, 0-3.
    Obj(u8),
    /// A background index and its tilemap priority bit.
    Bg(u8, u8),
}

impl Ppu {
    /// Serialise every PPU register (ticket W7-09).
    ///
    /// **`line_state` is deliberately absent** — see `crate::state`'s
    /// module doc. It is per-frame scratch, cleared at frame start, and
    /// states are taken at frame boundaries only.
    ///
    /// The write-twice state (`bgofs_latch`, `bghofs_latch`, and the held
    /// low byte plus first/second position of the CGRAM and OAM ports) IS
    /// saved: without it the next write to `$2122` or `$2104` lands as the
    /// wrong half of a word.
    pub(crate) fn save(
        &self,
        o: &mut crate::state::StateOut,
    ) -> Result<(), rf_core_api::StateError> {
        o.u8(self.bg_mode)?;
        o.bool(self.bg3_priority)?;
        for bg in &self.bgs {
            o.u16(bg.tilemap_base)?;
            o.u8(bg.tilemap_size)?;
            o.u16(bg.char_base)?;
            o.bool(bg.tile_size_16)?;
            o.u16(bg.hofs)?;
            o.u16(bg.vofs)?;
            o.bool(bg.enabled)?;
        }
        o.u8(self.obj_size)?;
        o.u16(self.obj_name_base)?;
        o.u16(self.obj_name_select)?;
        o.bool(self.obj_enabled)?;
        o.u16(self.oam_addr)?;
        o.bool(self.oam_priority_rotation)?;
        o.bool(self.forced_blank)?;
        o.u8(self.brightness)?;
        self.mode7.save(o)?;
        o.u8(self.setini.to_bits())?;
        o.bool(self.overscan_changed)?;
        self.windows.save(o)?;
        self.color_math.save(o)?;
        self.mosaic.save(o)?;
        o.bool(self.direct_color)?;
        o.bool(self.range_over)?;
        o.bool(self.time_over)?;
        o.u8(self.bgofs_latch)?;
        o.u8(self.bghofs_latch)?;
        o.u8(self.cgram_addr)?;
        o.bool(self.cgram_second)?;
        o.u8(self.cgram_low)?;
        o.u8(self.oam_low)?;
        // `$212D` TS: `PPU_` v5 (SNES only; see `migrate_ppu_payload`). It
        // was the one register `write_register` stored that this method
        // dropped, so a restored machine kept its pre-restore TS.
        o.u8(self.ts)?;
        // `PPU_` v6.
        o.u16(self.oam_reload)?;
        o.u8(self.open_bus1)?;
        o.u8(self.open_bus2)
    }

    pub(crate) fn load(
        &mut self,
        i: &mut crate::state::StateIn,
    ) -> Result<(), rf_core_api::StateError> {
        self.bg_mode = i.u8()?;
        self.bg3_priority = i.bool()?;
        for bg in &mut self.bgs {
            bg.tilemap_base = i.u16()?;
            bg.tilemap_size = i.u8()?;
            bg.char_base = i.u16()?;
            bg.tile_size_16 = i.bool()?;
            bg.hofs = i.u16()?;
            bg.vofs = i.u16()?;
            bg.enabled = i.bool()?;
        }
        self.obj_size = i.u8()?;
        self.obj_name_base = i.u16()?;
        self.obj_name_select = i.u16()?;
        self.obj_enabled = i.bool()?;
        self.oam_addr = i.u16()?;
        self.oam_priority_rotation = i.bool()?;
        self.forced_blank = i.bool()?;
        self.brightness = i.u8()?;
        self.mode7.load(i)?;
        self.setini.write_register(i.u8()?);
        self.overscan_changed = i.bool()?;
        self.windows.load(i)?;
        self.color_math.load(i)?;
        self.mosaic.load(i)?;
        self.direct_color = i.bool()?;
        self.range_over = i.bool()?;
        self.time_over = i.bool()?;
        self.bgofs_latch = i.u8()?;
        self.bghofs_latch = i.u8()?;
        self.cgram_addr = i.u8()?;
        self.cgram_second = i.bool()?;
        self.cgram_low = i.u8()?;
        self.oam_low = i.u8()?;
        self.ts = i.u8()?;
        self.oam_reload = i.u16()?;
        self.open_bus1 = i.u8()?;
        self.open_bus2 = i.u8()?;
        // A restored PPU must not serve last frame's latched lines, nor the
        // picture of the machine it replaced.
        self.clear_line_state();
        self.picture = None;
        Ok(())
    }
}

/// Upgrade an older SNES `PPU_` payload to the current version, for
/// `rf_state::MigrationRegistry::register_for_console`.
///
/// Version 4 is the payload before `$212D` TS was stored; version 5 appends
/// that one byte. A v4 state cannot say what TS was, so it is filled with
/// `0x00`: the register's power-on value here (`Ppu::new`; fullsnes lists
/// `$212D` TS among the write-only PPU registers) and exactly what loading
/// a v4 state into a fresh machine produced before. Older versions
/// were never loadable (no migration existed) and are refused by name.
///
/// Version 6 (ticket W43-01) splits the OAM address into its reload value
/// and a byte address. Version 5 had one word address, stepping by bytes
/// in the high table, plus a pending low byte with a present-flag. The
/// reload value was not kept, so the current address stands in for it: a
/// restored game sets it again when it next uploads its sprites. It also
/// adds the two open-bus values, which start at zero.
///
/// # Errors
/// A message naming the version when it cannot be upgraded.
pub fn migrate_ppu_payload(found_version: u16, payload: &[u8]) -> Result<Vec<u8>, String> {
    if !(4..=5).contains(&found_version) {
        return Err(format!(
            "SNES PPU_ version {found_version} cannot be upgraded; only 4 and 5 can"
        ));
    }
    let mut out = payload.to_vec();
    if found_version == 4 {
        out.push(0x00);
    }
    // v5: the word address sits at a fixed offset (mode, BG3 priority,
    // four 11-byte layers, five bytes of OBSEL, the OBJ enable); the
    // pending byte's flag and value come right before the final TS.
    const OAM_ADDR: usize = 2 + 4 * 11 + 5 + 1;
    let pending = out.len().wrapping_sub(3);
    if pending <= OAM_ADDR || pending > out.len() {
        return Err(format!(
            "SNES PPU_ payload is {} bytes, too short",
            out.len()
        ));
    }
    let word = u16::from_le_bytes([out[OAM_ADDR], out[OAM_ADDR + 1]]);
    let byte = if word >= 0x100 {
        0x200 | (word & 0x1F)
    } else {
        (word << 1) | u16::from(out[pending] != 0)
    };
    out[OAM_ADDR..OAM_ADDR + 2].copy_from_slice(&byte.to_le_bytes());
    out.remove(pending);
    out.extend_from_slice(&(byte >> 1).to_le_bytes());
    out.extend_from_slice(&[0, 0]);
    Ok(out)
}

impl SetIni {
    /// Re-encode as the `$2133` byte, so a save state stores the register
    /// the ROM wrote rather than six booleans that could drift from it.
    #[must_use]
    pub fn to_bits(self) -> u8 {
        u8::from(self.interlace)
            | (u8::from(self.obj_interlace) << 1)
            | (u8::from(self.overscan) << 2)
            | (u8::from(self.pseudo_hires) << 3)
            | (u8::from(self.extbg) << 6)
            | (u8::from(self.external_sync) << 7)
    }
}
