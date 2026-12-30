//! Indexed video output types (FR-CORE-004).
//!
//! Pixels cross the core boundary as **indexed color + source metadata**,
//! never pre-composed RGB (ARCHITECTURE §5, ADR-4). No RGB type may appear
//! anywhere in this module or in [`crate::CoreSink::video_scanline`]'s
//! signature — palette-to-RGB resolution happens downstream in the
//! renderer, using a profile/palette the core knows nothing about.

/// Source layer a pixel was drawn from.
///
/// Console PPUs differ in background-plane topology (NES: one BG plane;
/// SNES: up to four BG planes depending on the active mode), so this is not
/// a fixed enumeration of console-specific planes — `Background(n)` is a
/// core-defined plane index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PixelLayer {
    /// The PPU's universal backdrop color: no background or sprite pixel is
    /// opaque at this position.
    ///
    /// The `Default`, and the only defensible one: a zero-valued pixel is
    /// one nothing has claimed, which is precisely the backdrop.
    #[default]
    Backdrop,
    /// A background/tilemap plane. `n` is core-defined (NES: always 0;
    /// SNES: 0-3 depending on the active BG mode).
    Background(u8),
    /// A sprite/OBJ layer pixel.
    Sprite,
}

/// One pixel of indexed video output plus the source metadata needed for
/// layer extraction, HUD separation, de-flicker, and palette-aware upscaling
/// without heuristics on RGB (ARCHITECTURE §5; FR-CORE-004).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PpuPixel {
    /// Index into the active palette/CGRAM. Not an RGB value — resolving to
    /// a display color is the renderer's job, using palette data obtained
    /// separately via [`crate::StateView`] or a profile.
    pub palette_index: u8,
    /// Which layer produced this pixel.
    pub layer: PixelLayer,
    /// OAM index of the sprite that produced this pixel, if `layer` is
    /// [`PixelLayer::Sprite`]. `None` for background/backdrop pixels.
    pub sprite_id: Option<u8>,
    /// Core-defined priority value used to resolve BG/sprite overlap
    /// (hardware priority bits, not a rendering hint).
    pub priority: u8,
}

impl PpuPixel {
    /// A dot nothing was drawn on.
    pub const BACKDROP: Self = Self {
        palette_index: 0,
        layer: PixelLayer::Backdrop,
        sprite_id: None,
        priority: 0,
    };
}

/// How colour math combines a [`SubPixel`] with the main-screen
/// [`PpuPixel`] at the same x (ticket W7-16).
///
/// The core decides WHICH operation applies at each x — that is hardware
/// state ($2130-$2132, the colour window, per-layer enables) — and the
/// renderer performs it. Splitting it that way is what keeps law 4 intact:
/// a core still emits palette indices, and the RGB that colour math
/// produces (which need not exist anywhere in CGRAM) is computed by the
/// only layer allowed to know about colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorMathOp {
    /// No math at this x: the main-screen pixel stands alone.
    #[default]
    None,
    /// `main + sub`, clamped.
    Add,
    /// `(main + sub) / 2`.
    AddHalf,
    /// `main - sub`, clamped at zero.
    Subtract,
    /// `(main - sub) / 2`.
    SubtractHalf,
}

/// One sub-screen pixel, and how it combines with the main screen.
///
/// **A parallel channel, never a replacement.** Same rule as
/// [`OverlayPixel`]: [`crate::CoreSink::video_scanline`] carries the
/// accuracy-exact hardware framebuffer and nothing here may displace it
/// (the W1-05a ruling on [`PpuPixel::palette_index`]). A consumer that
/// ignores [`crate::CoreSink::sub_scanline`] still gets a correct main
/// screen; it just cannot draw the blend.
///
/// ## Why this exists
///
/// Ticket W7-05 implemented colour math and could not deliver it. The
/// blend produces an RGB value that need not exist in CGRAM, so it cannot
/// travel through an indexed [`PpuPixel`], and a golden hash over palette
/// indices could not see it if it did. W7-06 then found the same wall from
/// the other side: hires modes 5/6 work because "the main/subscreen pixels
/// are rendered as half-pixels of the high-resolution image" (fullsnes), so
/// a core with no sub-screen draws half the picture. Both wanted this.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SubPixel {
    /// Raw palette-RAM value, exactly as [`PpuPixel::palette_index`].
    /// Meaningless when `fixed` is set.
    pub palette_index: u8,
    /// Which layer produced this sub-screen pixel.
    pub layer: PixelLayer,
    /// How to combine with the main-screen pixel at this x.
    pub op: ColorMathOp,
    /// When set, the sub-screen source at this x is the scanline's fixed
    /// colour (`$2132`, passed alongside the slice) rather than
    /// `palette_index`.
    ///
    /// A flag rather than a sentinel index because every index 0-255 is a
    /// legitimate colour, so there is no value left over to mean "not an
    /// index".
    pub fixed: bool,
    /// `$2130` "Force Main Screen Black" applies at this x (ticket W7-21):
    /// the main-screen colour is black before any math. The main pixel
    /// still carries its index (it is backdrop, index 0), but since W7-20
    /// index 0 resolves to CGRAM[0], which need not be black — so the
    /// renderer is told rather than left to guess.
    pub main_black: bool,
    /// The BGR555 colour itself, for a pixel that does not look one up:
    /// SNES direct color, where a 256-colour background's 8-bit pixel IS
    /// the colour (see [`crate::CoreSink::direct_color_scanline`]).
    /// `palette_index` still holds the raw pixel.
    pub direct: Option<u16>,
}

/// What a scanline has one of, but a program changed while the line was being
/// drawn: from dot `x` on, `brightness` stands for the one
/// [`crate::CoreSink::palette_scanline`] gave and `fixed_color` for the one
/// of [`crate::CoreSink::sub_scanline`] (ticket W43-05).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineColorChange {
    /// The first dot, counted in the line the core sends.
    pub x: u16,
    pub brightness: u8,
    pub fixed_color: u16,
}

/// One scanline's sub-screen, as [`crate::CoreSink::sub_scanline`] delivered
/// it, kept whole by a consumer that wants to know what the sub screen
/// showed (ticket W33-01: `FrameBundle::sub`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SubLine {
    /// The line's sub-screen pixels, exactly `SubPixel`'s contract. In a
    /// `FrameBundle` these are the console's own 256 dots (a widened line's
    /// margins are cut off, as for `FrameBundle::video`).
    pub pixels: Vec<SubPixel>,
    /// `$2132` fixed colour for the line, BGR555.
    pub fixed_color: u16,
}

/// The register state one scanline was drawn with, for a consumer that
/// wants to REPRODUCE how the line was composed rather than only see its
/// pixels (ticket W33-01; the widescreen stitcher places each layer by its
/// own per-line scroll and rebuilds colour math in the margins).
///
/// Pure metadata, law 4: a core emits what it latched, the consumer does the
/// arithmetic. It is a separate channel from the pixels
/// ([`crate::CoreSink::line_registers`]), sent only to a sink that asked
/// ([`crate::CoreSink::wants_line_registers`]), so Accuracy Mode pays
/// nothing and `FrameBundle::video` is untouched.
///
/// Field semantics follow fullsnes: `$210D-$2114` BGnHOFS/BGnVOFS,
/// `$212C/$212D` TM/TS, `$2130-$2132` colour math, `$2100` INIDISP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LineRegisters {
    /// Per-layer scroll in force on this line (BG1-BG4), as latched: the
    /// 10-bit register values, not wrapped to any tilemap.
    pub hofs: [u16; 4],
    pub vofs: [u16; 4],
    /// `$212C` main-screen designation: BG1-4 in bits 0-3, OBJ in bit 4.
    pub tm: u8,
    /// `$212D` sub-screen designation, same layout.
    pub ts: u8,
    /// `$2131` bits 0-5: colour math enabled per layer (BG1-4, OBJ,
    /// backdrop), as written.
    pub math_enable: u8,
    /// `$2131` bit 7: subtract instead of add.
    pub subtract: bool,
    /// `$2131` bit 6: halve the result.
    pub half: bool,
    /// `$2130` bit 1: the sub screen is the second operand (else the fixed
    /// colour).
    pub use_subscreen: bool,
    /// `$2130` bits 4-5 (0 always, 1 inside the colour window, 2 outside,
    /// 3 never): when colour math is prevented.
    pub prevent_mode: u8,
    /// `$2130` bits 6-7 (0 never, 1 outside, 2 inside, 3 always): when the
    /// main screen is forced to black before math.
    pub clip_mode: u8,
    /// `$2106`: the backgrounds the line drew in blocks larger than one dot
    /// (BG1 = bit 0). Their pixels are not the layer's own dots, so nothing
    /// may remember them as such (W43-05).
    pub mosaic: u8,
    /// `$2132` fixed colour, BGR555.
    pub fixed_color: u16,
    /// CGRAM entry 0 (the backdrop colour) as the line was drawn, BGR555.
    pub backdrop_color: u16,
    /// Master brightness in force on the line, `0..=15` (`0` when the line
    /// is force-blanked).
    pub brightness: u8,
}

/// One console's Mode 7 affine-transform register file for one frame
/// (ticket W16-09; `docs/design/ENHANCEMENT_WAVE_16.md` §9; snesdev wiki
/// "Mode 7" for the matrix/offset semantics; `rf_snes::ppu::mode7::Mode7`
/// for the hardware write-twice-latch behaviour these values are read
/// back from).
///
/// **A cross-console field, not an SNES-only one bolted onto a generic
/// type by name alone.** This struct carries no reference to SNES at all
/// — just the eight signed values and two flip bits a Mode 7-shaped
/// affine ground transform needs — so a future console with an analogous
/// per-scanline affine background (there is none today) could populate it
/// too. A core that never has Mode 7 (NES, and SNES whenever BG mode is
/// not 7) never constructs one — see [`crate::CoreEvent::Mode7`]'s own
/// doc for the zero-cost-when-unsubscribed mechanism this rides on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mode7Registers {
    /// `$211B`/`$211C`/`$211D`/`$211E` — signed 8.8 fixed point matrix.
    pub a: i16,
    pub b: i16,
    pub c: i16,
    pub d: i16,
    /// `$211F`/`$2120` — signed 13-bit centre of rotation.
    pub x0: i16,
    pub y0: i16,
    /// `$210D`/`$210E`'s Mode-7 half — signed 13-bit scroll.
    pub hofs: i16,
    pub vofs: i16,
    /// `$211A` bits 0/1.
    pub flip_x: bool,
    pub flip_y: bool,
}

/// One frame's Mode 7 register history (ticket W16-14;
/// `docs/design/ENHANCEMENT_WAVE_16.md` §9).
///
/// **The smaller honest shape, picked over `Vec<Mode7Registers>` per
/// line.** `top`/`bottom` are the registers latched at the first and last
/// visible scanline — always present, `Copy`-cheap, and enough on their
/// own to derive a perspective (`rf_renderer::mode7_plane::
/// derive_pitch_deg`). `lines` is the FULL per-visible-line table, but
/// only `Some` when at least one visible line's captured matrix differs
/// from `top` — i.e. only when HDMA actually touched the registers
/// mid-frame. The overwhelmingly common case (a static matrix, or no
/// Mode 7 ramp at all) carries `top == bottom` and `lines: None`, costing
/// nothing beyond two `Mode7Registers` copies — no allocation
/// (acceptance criterion 1: "the emitted event must not allocate when no
/// HDMA touches the registers").
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Mode7Frame {
    /// Registers latched at the first visible scanline.
    pub top: Mode7Registers,
    /// Registers latched at the last visible scanline.
    pub bottom: Mode7Registers,
    /// One entry per visible scanline, present only when some line's
    /// registers differ from `top` (a genuine HDMA ramp) — `None`
    /// otherwise, so a static frame allocates nothing.
    pub lines: Option<Vec<Mode7Registers>>,
}

/// One overlay-only pixel: a sprite the hardware's per-scanline sprite limit
/// dropped, recorded separately from the accuracy-exact [`PpuPixel`] sink so
/// it can never displace a real pixel (see [`PpuPixel::dropped_by_limit`]'s
/// doc for why that displacement is forbidden). Carried through
/// [`crate::CoreSink::overlay_scanline`], a channel independent of
/// [`crate::CoreSink::video_scanline`] — ticket W3-05a.
///
/// Unlike [`PpuPixel`], this carries no layer/priority/sprite-id: by the
/// time a core emits one, it has already resolved sprite-vs-sprite (lower
/// OAM index wins) and sprite-behind-background priority against the real,
/// already-rendered frame — the same rules [`PixelLayer`]/`PpuPixel`
/// document, applied by the core before this struct exists at all. A
/// consumer's only remaining job is: if `opaque`, paint `palette_index` over
/// whatever [`PpuPixel`] already resolved at this position; if not, leave it
/// alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OverlayPixel {
    /// Same semantics as [`PpuPixel::palette_index`] (raw 6-bit palette-RAM
    /// value, not an address) — meaningless when `opaque` is `false`.
    pub palette_index: u8,
    /// Whether a dropped sprite actually won this pixel. `false` means
    /// "draw nothing here" (either no dropped sprite reaches this x, its
    /// pattern bit is transparent, a higher-priority real sprite already
    /// claims it, or an opaque background pixel outranks a
    /// behind-background dropped sprite) — never a sentinel palette index.
    pub opaque: bool,
}

/// The main screen's dots of a hi-res line
/// ([`crate::CoreSink::video_scanline_hires`]): the right half of each
/// pair. They line up with the 256-dot picture, so they stand for the line
/// wherever a sink records one entry per dot.
#[must_use]
pub fn hires_main_dots(pixels: &[PpuPixel]) -> Vec<PpuPixel> {
    pixels.iter().skip(1).step_by(2).copied().collect()
}
