//! Indexed-pixels-in, RGBA-out frame accumulator (ticket W1-06).
//!
//! `rf-nes` (`NesBus::drain_video`) pushes one [`CoreSink::video_scanline`]
//! call per completed scanline, each carrying `PpuPixel`s that are
//! **indexed color + metadata, never RGB** (project law — see
//! `rf_core_api::video`'s module doc). [`FrameBuffer`] is the frontend-side
//! `CoreSink` that resolves those indices to RGBA via
//! [`crate::palette::palette_index_to_rgb`] and accumulates a whole frame
//! for the CPU-blit path acceptance criterion 1 allows ("CPU blit
//! acceptable pre-W3"). It does not touch the network, a GPU device, or
//! `egui` at all — the `retroforge` crate's app layer is the only thing
//! that turns [`FrameBuffer::rgba`] into an `egui::ColorImage`/texture.
use rf_core_api::{
    hires_main_dots, ColorMathOp, CoreEvent, CoreSink, LineColorChange, LineRegisters,
    OverlayPixel, PixelLayer, PpuPixel, SubPixel,
};

use crate::palette::{palette_index_to_rgb, resolve_index, LinePalette};

/// NES visible frame width in pixels (nesdev.org/wiki/PPU_rendering: 256
/// dots of visible output per scanline).
pub const NES_WIDTH: usize = 256;
/// NES visible frame height in pixels (240 visible scanlines;
/// nesdev.org/wiki/PPU_rendering).
pub const NES_HEIGHT: usize = 240;

/// One accumulated RGBA frame, `width * height * 4` bytes, row major,
/// top-to-bottom, alpha always opaque (`0xFF`) — the NES PPU has no
/// transparency concept at the frame-output boundary.
///
/// **The size is carried, not assumed** (ticket W11-08). Until then both
/// dimensions were the `NES_WIDTH`/`NES_HEIGHT` constants, and that one
/// fact blocked three separate features at once: widescreen needs more
/// than 256 columns, an HD pack needs a frame `HdPack::scale` times
/// larger, and SNES needs 256x224. A SNES hi-res line is folded into that
/// size here and kept whole in [`Self::hires_picture`] (ticket W43-02).
///
/// [`FrameBuffer::new`] still produces an NES-sized buffer, so every
/// existing caller keeps the frame it had.
pub struct FrameBuffer {
    rgba: Vec<u8>,
    width: usize,
    height: usize,
    /// Ticket W7-20: each row's written palette, when the core sent one
    /// (`CoreSink::palette_scanline`); `None` rows use the NES table.
    palettes: Vec<Option<LinePalette>>,
    /// Ticket W7-21: the sub-screen sent for each row this frame, with
    /// the row's fixed colour. Taken by that row's `video_scanline`, so a
    /// row the core sends no sub-screen for (math off) never blends with
    /// a previous frame's.
    subs: Vec<Option<(Vec<SubPixel>, u16)>>,
    /// Ticket W43-02: the hi-res lines at their own width; see [`Hires`].
    hires: Option<Hires>,
    /// Ticket W30-02: per pixel, "this is `PixelLayer::Background(0)` and
    /// no colour math touched it". `None` (the default) means capture is
    /// off: nothing is allocated or written.
    mode7_mask: Option<Vec<bool>>,
    /// Ticket W35-16: per pixel, the OAM index of the sprite that won it, `NO_SPRITE` for none.
    /// `None` (the default) means capture is off: nothing is allocated or written.
    sprite_ids: Option<Vec<u8>>,
    /// Ticket W37-06: per pixel, which layer produced it and its priority bits ([`layer_code`]).
    /// `None` (the default) means capture is off: nothing is allocated or written.
    layer_codes: Option<Vec<u8>>,
    /// Ticket W37-06: the register state each row was drawn with ([`CoreSink::line_registers`]).
    /// `None` (the default) means the sink does not ask for them, so the core never builds them.
    line_regs: Option<Vec<Option<LineRegisters>>>,
}

/// [`FrameBuffer::sprite_ids`] value for a dot no sprite won.
pub const NO_SPRITE: u8 = 0xFF;

/// [`layer_code`] low bits for a sprite dot (backgrounds are `0..=3`).
pub const LAYER_SPRITE: u8 = 4;
/// [`layer_code`] low bits for a dot nothing opaque covered (the backdrop).
pub const LAYER_BACKDROP: u8 = 5;

/// [`FrameBuffer::layer_codes`] flag (bit 5): the dot is the main screen's backdrop with a sub-screen
/// background added to it by colour math, so what is seen is that background (the layer in bits 0-2).
/// Super Mario World draws its far hills this way: the main screen shows the backdrop, the sub screen
/// the hills, and "add" shows them through.
pub const LAYER_SUB: u8 = 0x20;

/// What [`FrameBuffer::layer_codes`] records for a dot: the layer in bits 0-2 (`0..=3` a background,
/// [`LAYER_SPRITE`], [`LAYER_BACKDROP`]) and the pixel's priority (`PpuPixel::priority`, 0-3) in bits 3-4
/// (and [`LAYER_SUB`], set by [`FrameBuffer::video_scanline`] where it applies).
#[must_use]
pub fn layer_code(pixel: &PpuPixel) -> u8 {
    let layer = match pixel.layer {
        PixelLayer::Background(n) => n.min(3),
        PixelLayer::Sprite => LAYER_SPRITE,
        PixelLayer::Backdrop => LAYER_BACKDROP,
    };
    layer | ((pixel.priority & 3) << 3)
}

impl FrameBuffer {
    /// A buffer pre-filled with opaque black, matching what an unbooted
    /// display shows before the first scanline ever arrives.
    #[must_use]
    pub fn new() -> Self {
        Self::with_size(NES_WIDTH, NES_HEIGHT)
    }

    /// A buffer of an arbitrary size (ticket W11-08).
    ///
    /// Zero in either axis is clamped to one rather than producing an
    /// empty buffer: every consumer indexes by `row * width * 4`, and a
    /// zero-sized frame turns that into a silent no-op that looks
    /// exactly like a core emitting nothing.
    #[must_use]
    pub fn with_size(width: usize, height: usize) -> Self {
        let (width, height) = (width.max(1), height.max(1));
        let mut rgba = vec![0u8; width * height * 4];
        // Alpha channel only; RGB already zeroed by `vec!`.
        for px in rgba.chunks_exact_mut(4) {
            px[3] = 0xFF;
        }
        FrameBuffer {
            rgba,
            palettes: vec![None; height],
            subs: vec![None; height],
            hires: None,
            mode7_mask: None,
            sprite_ids: None,
            layer_codes: None,
            line_regs: None,
            width,
            height,
        }
    }

    /// Row-major RGBA bytes, `width() * height() * 4` long.
    #[must_use]
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    #[must_use]
    pub fn width(&self) -> usize {
        self.width
    }

    #[must_use]
    pub fn height(&self) -> usize {
        self.height
    }

    /// Ticket W7-20: the palette each row was resolved through (`None`
    /// for the NES table), so a consumer resolving the same indices again
    /// — the compare view's "original" — gets the same colours.
    #[must_use]
    pub fn line_palettes(&self) -> &[Option<LinePalette>] {
        &self.palettes
    }

    /// Ticket W30-02: turn per-pixel BG1 mask capture on or off. Off (the
    /// default) costs nothing; on, every `video_scanline` also records
    /// whether the pixel is the BG1 layer with no colour math applied --
    /// the pixels an HD Mode 7 layer may replace without discarding a
    /// blend (see [`Self::mode7_mask`]). Turning it on starts all-false.
    pub fn set_mode7_mask_capture(&mut self, on: bool) {
        self.mode7_mask = on.then(|| vec![false; self.width * self.height]);
    }

    /// Ticket W30-02: `width() * height()` flags, row major, when capture
    /// is on. `true` = the pixel is `PixelLayer::Background(0)` and its
    /// colour-math operation was a no-op (none requested, or no sub-screen
    /// sent for the row); a pixel the sub-screen blended, or forced to
    /// black, is `false`. Rows not yet drawn this frame keep last frame's
    /// flags, like [`Self::rgba`].
    #[must_use]
    pub fn mode7_mask(&self) -> Option<&[bool]> {
        self.mode7_mask.as_deref()
    }

    /// Ticket W35-16: turn per-pixel sprite capture on or off. Off (the default) costs nothing; on,
    /// every `video_scanline` also records which OAM entry won each dot. Turning it on starts
    /// all-[`NO_SPRITE`].
    pub fn set_sprite_id_capture(&mut self, on: bool) {
        self.sprite_ids = on.then(|| vec![NO_SPRITE; self.width * self.height]);
    }

    /// Ticket W35-16: `width() * height()` OAM indices, row major, when capture is on
    /// ([`NO_SPRITE`] where no sprite won the dot). Rows not yet drawn this frame keep last frame's.
    #[must_use]
    pub fn sprite_ids(&self) -> Option<&[u8]> {
        self.sprite_ids.as_deref()
    }

    /// Ticket W37-06: turn per-pixel layer capture on or off. Off (the default) costs nothing; on, every
    /// `video_scanline` also records which layer drew each dot and at what priority. Turning it on starts
    /// all-backdrop.
    pub fn set_layer_capture(&mut self, on: bool) {
        self.layer_codes = on.then(|| vec![LAYER_BACKDROP; self.width * self.height]);
    }

    /// Ticket W37-06: `width() * height()` [`layer_code`]s, row major, when capture is on. Rows not yet
    /// drawn this frame keep last frame's, like [`Self::rgba`].
    #[must_use]
    pub fn layer_codes(&self) -> Option<&[u8]> {
        self.layer_codes.as_deref()
    }

    /// Ticket W37-06: ask the core for each row's register state (scroll, brightness, backdrop colour) and
    /// keep it. Off (the default) means [`CoreSink::wants_line_registers`] stays false and the core builds
    /// nothing. Turning it on starts with every row unknown.
    pub fn set_line_register_capture(&mut self, on: bool) {
        self.line_regs = on.then(|| vec![None; self.height]);
    }

    /// Ticket W37-06: row `y`'s registers for the frame being drawn, when capture is on and the core sent
    /// them.
    #[must_use]
    pub fn line_regs(&self) -> Option<&[Option<LineRegisters>]> {
        self.line_regs.as_deref()
    }

    /// Ticket W43-02: the frame at twice its size when it has a hi-res line,
    /// else `None`. Hi-res lines show their half-dots, and both fields when
    /// interlaced; every other line is `base` doubled, the frame as it will
    /// be shown ([`Self::rgba`], or that with an enhancement applied).
    #[must_use]
    pub fn hires_picture(&self, base: &[u8]) -> Option<Vec<u8>> {
        let hires = self.hires.as_ref()?;
        if hires.rows.iter().all(|r| *r == HiresRow::Plain) || base.len() != self.rgba.len() {
            return None;
        }
        let mut out = hires.rgba.clone();
        let stride = self.width * 8;
        let rows = out
            .chunks_exact_mut(stride * 2)
            .zip(base.chunks_exact(stride / 2));
        for ((pair, line), _) in rows
            .zip(&hires.rows)
            .filter(|(_, r)| **r == HiresRow::Plain)
        {
            let (first, second) = pair.split_at_mut(stride);
            for (dots, px) in first.chunks_exact_mut(8).zip(line.chunks_exact(4)) {
                dots[..4].copy_from_slice(px);
                dots[4..].copy_from_slice(px);
            }
            second.copy_from_slice(first);
        }
        Some(out)
    }

    /// Copy of [`Self::rgba`] for callers (e.g. a cross-thread channel)
    /// that need an owned, 'static buffer rather than a borrow tied to
    /// this `FrameBuffer`'s lifetime.
    #[must_use]
    pub fn to_vec(&self) -> Vec<u8> {
        self.rgba.clone()
    }
}

impl Default for FrameBuffer {
    fn default() -> Self {
        Self::new()
    }
}

/// The hi-res lines of the frame, twice the buffer's width and height
/// (ticket W43-02). Allocated by the first such line, so a game without any
/// costs nothing.
struct Hires {
    /// RGBA8, `2 * width` by `2 * height`; only hi-res rows mean anything.
    rgba: Vec<u8>,
    rows: Vec<HiresRow>,
}

/// How a row of [`Hires`] was last drawn.
#[derive(Clone, Copy, PartialEq, Eq)]
enum HiresRow {
    /// An ordinary line.
    Plain,
    /// A hi-res line without interlace: both of its lines are the same.
    Doubled,
    /// Interlaced, only this field drawn yet: it fills both lines.
    Field(u8),
    /// Interlaced, each line from its own field.
    Woven,
}

impl HiresRow {
    /// The state after a hi-res line of `field`, and which of the two lines
    /// it draws (`None` for both).
    fn next(self, field: Option<u8>) -> (Self, Option<u8>) {
        match (self, field) {
            (_, None) => (Self::Doubled, None),
            (Self::Woven, Some(_)) => (Self::Woven, field),
            (Self::Field(g), Some(f)) if g != f => (Self::Woven, field),
            (_, Some(f)) => (Self::Field(f), None),
        }
    }
}

/// [`hires_main_dots`], centred in a line `width` dots wide.
pub(crate) fn centred_main_dots(pixels: &[PpuPixel], width: usize) -> Vec<PpuPixel> {
    let mut dots = vec![PpuPixel::BACKDROP; width.saturating_sub(pixels.len() / 2) / 2];
    dots.extend(hires_main_dots(pixels));
    dots
}

impl CoreSink for FrameBuffer {
    fn video_scanline(&mut self, y: u16, pixels: &[PpuPixel]) {
        let row = y as usize;
        if let Some(slot) = self.hires.as_mut().and_then(|h| h.rows.get_mut(row)) {
            *slot = HiresRow::Plain;
        }
        if row >= self.height {
            // A core emitting an out-of-range scanline index is a core
            // bug, not a reason for the renderer to panic/index out of
            // bounds — drop it silently, same "degrade, never crash"
            // stance as `palette_index_to_rgb`'s masking.
            return;
        }
        let row_start = row * self.width * 4;
        let palette = self.palettes[row].as_ref();
        let sub = self.subs[row].take();
        if let Some(mask) = &mut self.mode7_mask {
            // Pixels the core did not send this row are not BG1.
            mask[row * self.width..(row + 1) * self.width].fill(false);
        }
        if let Some(ids) = &mut self.sprite_ids {
            // Dots the core did not send this row are no sprite's.
            let row_ids = &mut ids[row * self.width..(row + 1) * self.width];
            row_ids.fill(NO_SPRITE);
            for (slot, pixel) in row_ids.iter_mut().zip(pixels) {
                if pixel.layer == PixelLayer::Sprite {
                    *slot = pixel.sprite_id.unwrap_or(NO_SPRITE);
                }
            }
        }
        if let Some(codes) = &mut self.layer_codes {
            // Dots the core did not send this row are the backdrop's.
            let row_codes = &mut codes[row * self.width..(row + 1) * self.width];
            row_codes.fill(LAYER_BACKDROP);
            for (x, (slot, pixel)) in row_codes.iter_mut().zip(pixels).enumerate() {
                *slot = layer_code(pixel);
                // A backdrop dot that colour math adds a sub-screen background to shows that background.
                if pixel.layer == PixelLayer::Backdrop {
                    let shown = sub.as_ref().and_then(|(s, _)| s.get(x)).and_then(|sp| {
                        match (sp.op != ColorMathOp::None && !sp.fixed, sp.layer) {
                            (true, PixelLayer::Background(n)) => Some(n.min(3)),
                            _ => None,
                        }
                    });
                    if let Some(n) = shown {
                        *slot = n | LAYER_SUB;
                    }
                }
            }
        }
        for (x, pixel) in pixels.iter().enumerate().take(self.width) {
            if let Some(mask) = &mut self.mode7_mask {
                // Colour math only runs when a palette AND a sub-screen
                // exist for the row (the arm below); a no-op op or an
                // absent sub-screen leaves the pixel unblended.
                let blended = palette.is_some()
                    && sub
                        .as_ref()
                        .and_then(|(s, _)| s.get(x))
                        .is_some_and(|sp| sp.op != ColorMathOp::None || sp.main_black);
                mask[row * self.width + x] = pixel.layer == PixelLayer::Background(0) && !blended;
            }
            let [r, g, b] = match palette {
                // Ticket W7-21: colour math, in BGR555, before brightness.
                Some(p) => p.dot(
                    pixel,
                    x,
                    self.width,
                    sub.as_ref().and_then(|(s, f)| Some((s.get(x)?, *f))),
                ),
                None => palette_index_to_rgb(pixel.palette_index),
            };
            let offset = row_start + x * 4;
            self.rgba[offset] = r;
            self.rgba[offset + 1] = g;
            self.rgba[offset + 2] = b;
            self.rgba[offset + 3] = 0xFF;
        }
    }

    /// Ticket W43-02: a hi-res line, centred when the buffer is widened.
    ///
    /// The buffer's own picture gets the mean of each pair of half-dots,
    /// which is about what a television shows ("non-continuous white pixels
    /// may appear as gray pixels", fullsnes "Hires Appearance") and what
    /// games that blend two screens this way count on. Every per-dot record
    /// is the main screen's. The half-dots themselves are kept for
    /// [`Self::hires_picture`].
    fn video_scanline_hires(&mut self, y: u16, pixels: &[PpuPixel], field: Option<u8>) {
        let row = usize::from(y);
        if row >= self.height {
            return;
        }
        let sub = self.subs[row].take();
        let palette = self.palettes[row].as_ref();
        let halves: Vec<[u8; 3]> = pixels
            .iter()
            .enumerate()
            .map(|(x, px)| match palette {
                Some(p) => p.dot(
                    px,
                    x,
                    pixels.len(),
                    sub.as_ref().and_then(|(s, f)| Some((s.get(x)?, *f))),
                ),
                None => palette_index_to_rgb(px.palette_index),
            })
            .collect();

        let pad = self.width.saturating_sub(pixels.len() / 2) / 2;
        self.subs[row] = sub.map(|(s, fixed)| {
            let mut dots = vec![SubPixel::default(); pad];
            dots.extend(s.iter().skip(1).step_by(2));
            (dots, fixed)
        });
        let before = self.hires.as_ref().map_or(HiresRow::Plain, |h| h.rows[row]);
        self.video_scanline(y, &centred_main_dots(pixels, self.width));

        let width = self.width;
        let start = row * width + pad;
        for (out, pair) in self.rgba[start * 4..(row + 1) * width * 4]
            .chunks_exact_mut(4)
            .zip(halves.chunks_exact(2))
        {
            for c in 0..3 {
                out[c] = ((u16::from(pair[0][c]) + u16::from(pair[1][c])) / 2) as u8;
            }
        }

        let height = self.height;
        let hires = self.hires.get_or_insert_with(|| Hires {
            rgba: vec![0xFF; width * height * 16],
            rows: vec![HiresRow::Plain; height],
        });
        let (state, only) = before.next(field);
        hires.rows[row] = state;
        for line in (0..2u8).filter(|l| only.is_none_or(|o| o == *l)) {
            let line_start = (row * 2 + usize::from(line)) * width * 2;
            for (out, rgb) in hires.rgba[(line_start + pad * 2) * 4..(line_start + width * 2) * 4]
                .chunks_exact_mut(4)
                .zip(&halves)
            {
                out[..3].copy_from_slice(rgb);
            }
        }
    }

    /// Ticket W37-06: only when capture is on, so the core builds the registers for nobody else.
    fn wants_line_registers(&self) -> bool {
        self.line_regs.is_some()
    }

    fn line_registers(&mut self, y: u16, regs: &LineRegisters) {
        if let Some(slot) = self
            .line_regs
            .as_mut()
            .and_then(|r| r.get_mut(usize::from(y)))
        {
            *slot = Some(*regs);
        }
    }

    /// Ticket W7-21: keep row `y`'s sub-screen for its `video_scanline`.
    fn sub_scanline(&mut self, y: u16, pixels: &[SubPixel], fixed_color: u16) {
        if let Some(slot) = self.subs.get_mut(usize::from(y)) {
            *slot = Some((pixels.to_vec(), fixed_color));
        }
    }

    /// Ticket W43-04: row `y`'s direct colours, kept with its palette.
    fn direct_color_scanline(&mut self, y: u16, colors: &[Option<u16>]) {
        if let Some(Some(palette)) = self.palettes.get_mut(usize::from(y)) {
            palette.direct = Some(colors.to_vec());
        }
    }

    /// Ticket W43-05: row `y`'s changes along the line, kept with its palette.
    fn color_changes(&mut self, y: u16, changes: &[LineColorChange]) {
        if let Some(Some(palette)) = self.palettes.get_mut(usize::from(y)) {
            palette.changes = changes.to_vec();
        }
    }

    /// Ticket W7-20: remember the palette row `y` is resolved through.
    /// Arrives before that row's `video_scanline` (`rf_snes::core`).
    fn palette_scanline(&mut self, y: u16, palette: &[u16], brightness: u8) {
        if let Some(slot) = self.palettes.get_mut(usize::from(y)) {
            *slot = Some(LinePalette::from_words(palette, brightness));
        }
    }

    /// Ticket W3-05a: composite the sprite-limit-bypass overlay on top of
    /// whatever [`Self::video_scanline`] already resolved for this same row
    /// — `drain()`'s call ordering (`crate::ppu`'s `Ppu::drain`) guarantees
    /// `video_scanline` for row `y` always runs first, so this always has
    /// the accuracy pixel already in place to paint over. Only `opaque`
    /// pixels write anything; a transparent one leaves the accuracy pixel
    /// (background or backdrop — never a real sprite, `Ppu::overlay_pixel`'s
    /// own priority rules already guarantee that) untouched.
    fn overlay_scanline(&mut self, y: u16, pixels: &[OverlayPixel]) {
        let row = y as usize;
        if row >= self.height {
            return; // same "degrade, never crash" stance as video_scanline.
        }
        let width = self.width;
        // A hi-res row is centred like its pixels, and shown at twice the size.
        let mut hires = self
            .hires
            .as_mut()
            .filter(|h| h.rows[row] != HiresRow::Plain);
        let pad = match hires {
            Some(_) => width.saturating_sub(pixels.len()) / 2,
            None => 0,
        };
        for (x, pixel) in pixels.iter().enumerate().take(width) {
            if !pixel.opaque {
                continue;
            }
            let x = x + pad;
            let [r, g, b] = resolve_index(pixel.palette_index, self.palettes[row].as_ref());
            let rgba = [r, g, b, 0xFF];
            let offset = (row * width + x) * 4;
            self.rgba[offset..offset + 4].copy_from_slice(&rgba);
            if let Some(h) = &mut hires {
                for line in 0..2 {
                    let at = ((row * 2 + line) * width * 2 + x * 2) * 4;
                    h.rgba[at..at + 4].copy_from_slice(&rgba);
                    h.rgba[at + 4..at + 8].copy_from_slice(&rgba);
                }
            }
        }
    }

    fn audio(&mut self, _samples: &[i16]) {
        // Video-only sink (ticket W1-06 scope); audio output is a later
        // ticket (rf-audio).
    }

    fn event(&mut self, _ev: CoreEvent) {
        // No subscriber (`EventMask::NONE` default, `CoreConfig::default`)
        // — `rf-nes` never constructs a `CoreEvent` for us to receive
        // unless something opts in, so this is intentionally inert.
    }
}

#[cfg(test)]
mod tests {
    /// Ticket W37-06: with layer capture on, a dot records the layer that drew it and its priority, a dot
    /// the core did not send is the backdrop, and capture never changes the picture.
    #[test]
    fn layer_capture_records_layer_and_priority_and_leaves_the_picture_alone() {
        let px = |layer, priority| PpuPixel {
            palette_index: 0x20,
            layer,
            sprite_id: None,
            priority,
        };
        let row: Vec<PpuPixel> = (0..NES_WIDTH)
            .map(|x| match x % 4 {
                0 => px(PixelLayer::Background(2), 1),
                1 => px(PixelLayer::Sprite, 3),
                2 => px(PixelLayer::Backdrop, 0),
                _ => px(PixelLayer::Background(0), 0),
            })
            .collect();
        let mut plain = FrameBuffer::new();
        let mut capturing = FrameBuffer::new();
        assert!(capturing.layer_codes().is_none(), "off by default");
        capturing.set_layer_capture(true);
        for fb in [&mut plain, &mut capturing] {
            fb.video_scanline(3, &row);
        }
        assert_eq!(
            plain.rgba(),
            capturing.rgba(),
            "capture must not touch the picture"
        );
        let codes = capturing.layer_codes().expect("on");
        let at = |x: usize| codes[3 * NES_WIDTH + x];
        assert_eq!(at(0), 2 | (1 << 3));
        assert_eq!(at(1), LAYER_SPRITE | (3 << 3));
        assert_eq!(at(2), LAYER_BACKDROP);
        assert_eq!(at(3), 0);
        assert!(codes[..3 * NES_WIDTH].iter().all(|&c| c == LAYER_BACKDROP));
        // A short row leaves the rest of the row backdrop.
        capturing.video_scanline(4, &row[..8]);
        assert_eq!(codes_at(&capturing, 4, 9), LAYER_BACKDROP);
        capturing.set_layer_capture(false);
        assert!(capturing.layer_codes().is_none());
    }

    /// `width` dots of one index, the layer saying which screen they are.
    fn dots(index: u8, width: usize) -> Vec<PpuPixel> {
        let px = PpuPixel {
            palette_index: index,
            layer: PixelLayer::Background(0),
            sprite_id: None,
            priority: 0,
        };
        vec![px; width]
    }

    /// A 512 half-dot line: `sub` on the left of each pair, `main` right.
    fn half_dots(sub: u8, main: u8) -> Vec<PpuPixel> {
        let pair = [dots(sub, 1), dots(main, 1)].concat();
        pair.iter().copied().cycle().take(512).collect()
    }

    fn at(rgba: &[u8], width: usize, x: usize, y: usize) -> [u8; 3] {
        let i = (y * width + x) * 4;
        [rgba[i], rgba[i + 1], rgba[i + 2]]
    }

    /// Ticket W43-05: brightness and fixed colour may change along a line,
    /// and the next frame's line starts afresh.
    #[test]
    fn a_line_may_get_darker_part_way_along() {
        let mut fb = FrameBuffer::with_size(256, 2);
        let mut words = [0u16; 256];
        words[1] = 0x001F;
        let sub = SubPixel {
            fixed: true,
            op: ColorMathOp::Add,
            ..SubPixel::default()
        };
        let change = |x, brightness, fixed_color| LineColorChange {
            x,
            brightness,
            fixed_color,
        };
        fb.palette_scanline(0, &words, 15);
        fb.color_changes(0, &[change(100, 7, 0), change(200, 7, 0x7C00)]);
        fb.sub_scanline(0, &[sub; 256], 0);
        fb.video_scanline(0, &dots(1, 256));
        for (x, blue, brightness) in [(0, 0, 15), (99, 0, 15), (100, 0, 7), (199, 0, 7)] {
            let want = crate::bgr555_to_rgb(0x001F | blue, brightness);
            assert_eq!(at(fb.rgba(), 256, x, 0), want, "dot {x}");
        }
        assert_eq!(at(fb.rgba(), 256, 200, 0), crate::bgr555_to_rgb(0x7C1F, 7));

        fb.palette_scanline(0, &words, 15);
        fb.video_scanline(0, &dots(1, 256));
        assert_eq!(at(fb.rgba(), 256, 255, 0), crate::bgr555_to_rgb(0x001F, 15));
    }

    /// Ticket W43-02: a frame that mixes ordinary and hi-res lines. The
    /// ordinary ones are what a frame without any would have, to the byte;
    /// the hi-res ones reach the right edge, folded at the console's size
    /// and whole at twice it.
    #[test]
    fn a_frame_may_mix_ordinary_and_hires_lines() {
        let (black, white) = (0x0F, 0x20);
        let mut plain = FrameBuffer::with_size(256, 4);
        let mut mixed = FrameBuffer::with_size(256, 4);
        for y in 0..4 {
            plain.video_scanline(y, &dots(0x16, 256));
        }
        assert!(plain.hires_picture(plain.rgba()).is_none());

        mixed.set_layer_capture(true);
        mixed.video_scanline(0, &dots(0x16, 256));
        mixed.video_scanline_hires(1, &half_dots(black, white), None);
        mixed.video_scanline(2, &dots(0x16, 256));
        mixed.video_scanline(3, &dots(0x16, 256));
        let row = 256 * 4;
        assert_eq!(mixed.rgba()[..row], plain.rgba()[..row]);
        assert_eq!(mixed.rgba()[2 * row..], plain.rgba()[2 * row..]);
        let (b, w) = (palette_index_to_rgb(black), palette_index_to_rgb(white));
        let grey = [0, 1, 2].map(|c| ((u16::from(b[c]) + u16::from(w[c])) / 2) as u8);
        for x in [0, 127, 128, 255] {
            assert_eq!(at(mixed.rgba(), 256, x, 1), grey, "dot {x}");
        }
        assert!(mixed.layer_codes().expect("on")[256..512]
            .iter()
            .all(|&c| c == 0));

        // The doubled picture shows what it is given on the ordinary lines.
        let mut shown = mixed.to_vec();
        shown[..4].copy_from_slice(&[1, 2, 3, 0xFF]);
        let big = mixed.hires_picture(&shown).expect("has a hi-res line");
        assert_eq!(big.len(), 512 * 8 * 4);
        for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
            assert_eq!(at(&big, 512, x, y), [1, 2, 3]);
        }
        for y in [2, 3] {
            for x in 0..512 {
                let want = if x % 2 == 0 { b } else { w };
                assert_eq!(at(&big, 512, x, y), want, "half-dot {x}, line {y}");
            }
        }
        for y in [4, 7] {
            assert_eq!(at(&big, 512, 511, y), palette_index_to_rgb(0x16));
        }

        // The next frame without hi-res lines is an ordinary one again.
        mixed.video_scanline(1, &dots(0x16, 256));
        assert_eq!(mixed.rgba(), plain.rgba());
        assert!(mixed.hires_picture(mixed.rgba()).is_none());
    }

    /// Ticket W43-02: one field fills both lines until the other arrives;
    /// from then on each field draws its own.
    #[test]
    fn interlaced_fields_are_woven() {
        let mut fb = FrameBuffer::with_size(256, 1);
        let lines = |fb: &FrameBuffer| {
            let big = fb.hires_picture(fb.rgba()).expect("hi-res");
            [at(&big, 512, 0, 0), at(&big, 512, 0, 1)]
        };
        let rgb = palette_index_to_rgb;
        fb.video_scanline_hires(0, &half_dots(0x16, 0x16), Some(0));
        assert_eq!(lines(&fb), [rgb(0x16); 2]);
        fb.video_scanline_hires(0, &half_dots(0x20, 0x20), Some(1));
        assert_eq!(lines(&fb), [rgb(0x16), rgb(0x20)]);
        fb.video_scanline_hires(0, &half_dots(0x12, 0x12), Some(0));
        assert_eq!(lines(&fb), [rgb(0x12), rgb(0x20)]);
        fb.video_scanline_hires(0, &half_dots(0x2A, 0x2A), None);
        assert_eq!(lines(&fb), [rgb(0x2A); 2]);
    }

    /// Ticket W43-02: in a widened buffer a hi-res line sits in the middle,
    /// with its dropped sprites.
    #[test]
    fn a_hires_line_is_centred_in_a_widened_buffer() {
        let mut fb = FrameBuffer::with_size(320, 1);
        fb.video_scanline_hires(0, &half_dots(0x20, 0x20), None);
        let mut overlay = [OverlayPixel {
            palette_index: 0,
            opaque: false,
        }; 256];
        overlay[255] = OverlayPixel {
            palette_index: 0x16,
            opaque: true,
        };
        fb.overlay_scanline(0, &overlay);
        let white = palette_index_to_rgb(0x20);
        assert_ne!(at(fb.rgba(), 320, 31, 0), white);
        assert_eq!(at(fb.rgba(), 320, 32, 0), white);
        assert_eq!(at(fb.rgba(), 320, 287, 0), palette_index_to_rgb(0x16));
        assert_ne!(at(fb.rgba(), 320, 288, 0), white);
        let big = fb.hires_picture(fb.rgba()).expect("hi-res");
        assert_eq!(at(&big, 640, 64, 1), white);
        assert_eq!(at(&big, 640, 575, 1), palette_index_to_rgb(0x16));
    }

    /// Ticket W37-06: line registers are asked for only while capture is on, and kept per row.
    #[test]
    fn line_register_capture_is_off_until_asked_for() {
        let mut fb = FrameBuffer::with_size(256, 224);
        assert!(!fb.wants_line_registers() && fb.line_regs().is_none());
        let regs = LineRegisters {
            hofs: [7, 0, 0, 0],
            brightness: 15,
            ..LineRegisters::default()
        };
        fb.line_registers(3, &regs); // ignored while off
        fb.set_line_register_capture(true);
        assert!(fb.wants_line_registers());
        assert!(fb.line_regs().expect("on").iter().all(Option::is_none));
        fb.line_registers(3, &regs);
        fb.line_registers(999, &regs); // out of range: dropped, not a panic
        assert_eq!(fb.line_regs().expect("on")[3], Some(regs));
        fb.set_line_register_capture(false);
        assert!(!fb.wants_line_registers());
    }

    /// Ticket W37-06: a backdrop dot that colour math adds a sub-screen BACKGROUND to is recorded as that
    /// background (flagged), so it can move with it; fixed-colour math, a transparent sub screen and
    /// "no math" leave it the backdrop.
    #[test]
    fn a_backdrop_dot_with_a_sub_screen_background_added_is_that_background() {
        let main = |layer| PpuPixel {
            palette_index: 0,
            layer,
            sprite_id: None,
            priority: 0,
        };
        let sub = |op, fixed, layer| SubPixel {
            palette_index: 5,
            layer,
            op,
            fixed,
            main_black: false,
            direct: None,
        };
        let mut fb = FrameBuffer::with_size(256, 224);
        fb.set_layer_capture(true);
        let row: Vec<PpuPixel> = (0..256)
            .map(|x| match x {
                4 => main(PixelLayer::Background(0)), // a main-screen layer keeps its own code
                _ => main(PixelLayer::Backdrop),
            })
            .collect();
        let subs: Vec<SubPixel> = (0..256)
            .map(|x| match x {
                0 => sub(ColorMathOp::Add, false, PixelLayer::Background(1)),
                1 => sub(ColorMathOp::Add, true, PixelLayer::Background(1)), // the fixed colour
                2 => sub(ColorMathOp::None, false, PixelLayer::Background(1)), // no math here
                3 => sub(ColorMathOp::Add, false, PixelLayer::Backdrop), // a transparent sub screen
                4 => sub(ColorMathOp::Add, false, PixelLayer::Background(1)),
                _ => sub(ColorMathOp::None, true, PixelLayer::Backdrop),
            })
            .collect();
        fb.sub_scanline(7, &subs, 0);
        fb.video_scanline(7, &row);
        let at = |x: usize| fb.layer_codes().expect("on")[7 * 256 + x];
        assert_eq!(at(0), 1 | LAYER_SUB);
        assert_eq!(at(1), LAYER_BACKDROP);
        assert_eq!(at(2), LAYER_BACKDROP);
        assert_eq!(at(3), LAYER_BACKDROP);
        assert_eq!(at(4), 0, "the main screen's own layer is not replaced");
    }

    fn codes_at(fb: &FrameBuffer, y: usize, x: usize) -> u8 {
        fb.layer_codes().expect("on")[y * fb.width() + x]
    }

    /// Ticket W35-16: with sprite capture on, a dot records the OAM index of the sprite that won it
    /// (255 for a background dot), and capture never changes the picture.
    #[test]
    fn sprite_capture_records_the_winner_and_leaves_the_picture_alone() {
        let row = |sprite: Option<u8>| -> Vec<PpuPixel> {
            (0..NES_WIDTH)
                .map(|x| PpuPixel {
                    palette_index: 0x20,
                    layer: if sprite.is_some() && x % 2 == 0 {
                        PixelLayer::Sprite
                    } else {
                        PixelLayer::Background(0)
                    },
                    sprite_id: sprite.filter(|_| x % 2 == 0),
                    priority: 0,
                })
                .collect()
        };
        let mut plain = FrameBuffer::new();
        let mut capturing = FrameBuffer::new();
        assert!(capturing.sprite_ids().is_none(), "off by default");
        capturing.set_sprite_id_capture(true);
        for fb in [&mut plain, &mut capturing] {
            fb.video_scanline(3, &row(Some(9)));
            fb.video_scanline(4, &row(None));
        }
        assert_eq!(
            plain.rgba(),
            capturing.rgba(),
            "capture must not touch the picture"
        );
        let ids = capturing.sprite_ids().expect("on");
        assert_eq!(ids[3 * NES_WIDTH], 9);
        assert_eq!(ids[3 * NES_WIDTH + 1], NO_SPRITE);
        assert!(ids[4 * NES_WIDTH..5 * NES_WIDTH]
            .iter()
            .all(|&i| i == NO_SPRITE));
        // A row redrawn without the sprite forgets it.
        capturing.video_scanline(3, &row(None));
        assert_eq!(
            capturing.sprite_ids().expect("on")[3 * NES_WIDTH],
            NO_SPRITE
        );
        capturing.set_sprite_id_capture(false);
        assert!(capturing.sprite_ids().is_none());
    }

    use super::*;
    use crate::palette::palette_index_to_rgb;

    fn solid_row(index: u8) -> Vec<PpuPixel> {
        vec![
            PpuPixel {
                palette_index: index,
                layer: PixelLayer::Background(0),
                sprite_id: None,
                priority: 0,
            };
            NES_WIDTH
        ]
    }

    #[test]
    fn new_buffer_is_opaque_black() {
        let fb = FrameBuffer::new();
        assert_eq!(fb.rgba().len(), NES_WIDTH * NES_HEIGHT * 4);
        for px in fb.rgba().chunks_exact(4) {
            assert_eq!(px, [0, 0, 0, 0xFF]);
        }
    }

    #[test]
    fn video_scanline_writes_resolved_rgb_into_the_right_row() {
        let mut fb = FrameBuffer::new();
        fb.video_scanline(5, &solid_row(0x20)); // $20 = white
        let row_start = 5 * NES_WIDTH * 4;
        assert_eq!(&fb.rgba()[row_start..row_start + 4], &[255, 255, 255, 255]);
        // Row 0 (untouched) must still be black.
        assert_eq!(&fb.rgba()[0..4], &[0, 0, 0, 255]);
    }

    #[test]
    fn out_of_range_scanline_is_dropped_not_panicking() {
        let mut fb = FrameBuffer::new();
        fb.video_scanline(NES_HEIGHT as u16, &solid_row(0x20)); // one past the last row
        fb.video_scanline(u16::MAX, &solid_row(0x20));
        // No panic reaching here is the assertion; buffer stays untouched.
        assert_eq!(fb.rgba()[3], 0xFF);
    }

    #[test]
    fn extra_pixels_past_nes_width_are_ignored() {
        let mut fb = FrameBuffer::new();
        let mut row = solid_row(0x20);
        row.push(PpuPixel {
            palette_index: 0x16,
            layer: PixelLayer::Background(0),
            sprite_id: None,
            priority: 0,
        });
        // Must not panic despite `row.len() == NES_WIDTH + 1`.
        fb.video_scanline(0, &row);
    }

    fn transparent_overlay_row() -> Vec<OverlayPixel> {
        vec![
            OverlayPixel {
                palette_index: 0,
                opaque: false
            };
            NES_WIDTH
        ]
    }

    /// Ticket W3-05a: an opaque overlay pixel must paint OVER whatever
    /// `video_scanline` already resolved for that row — the visible
    /// "de-flicker" behavior this whole ticket exists for.
    #[test]
    fn overlay_scanline_paints_opaque_pixels_over_the_accuracy_frame() {
        let mut fb = FrameBuffer::new();
        fb.video_scanline(5, &solid_row(0x20)); // accuracy frame: white
        let mut overlay = transparent_overlay_row();
        overlay[3] = OverlayPixel {
            palette_index: 0x16,
            opaque: true,
        };
        fb.overlay_scanline(5, &overlay);

        let row_start = 5 * NES_WIDTH * 4;
        let expected = palette_index_to_rgb(0x16);
        assert_eq!(
            &fb.rgba()[row_start + 3 * 4..row_start + 3 * 4 + 3],
            &expected,
            "the one opaque overlay pixel must overwrite the accuracy pixel underneath"
        );
        // Every other x on the row is untouched (still the accuracy white).
        assert_eq!(&fb.rgba()[row_start..row_start + 4], &[255, 255, 255, 255]);
        assert_eq!(
            &fb.rgba()[row_start + 4 * 4..row_start + 4 * 4 + 4],
            &[255, 255, 255, 255]
        );
    }

    /// An all-transparent overlay row (the default when the overlay is
    /// disabled — `Ppu`'s own module doc) must leave the accuracy frame
    /// completely unchanged, proving `opaque: false` never becomes a
    /// sentinel color drawn anyway.
    #[test]
    fn overlay_scanline_all_transparent_leaves_the_accuracy_frame_untouched() {
        let mut fb = FrameBuffer::new();
        fb.video_scanline(5, &solid_row(0x20));
        let before = fb.to_vec();
        fb.overlay_scanline(5, &transparent_overlay_row());
        assert_eq!(
            fb.to_vec(),
            before,
            "an all-transparent overlay row must not change a single byte"
        );
    }

    #[test]
    fn overlay_scanline_out_of_range_is_dropped_not_panicking() {
        let mut fb = FrameBuffer::new();
        let mut overlay = transparent_overlay_row();
        overlay[0] = OverlayPixel {
            palette_index: 0x16,
            opaque: true,
        };
        fb.overlay_scanline(NES_HEIGHT as u16, &overlay);
        fb.overlay_scanline(u16::MAX, &overlay);
        // No panic reaching here is the assertion; buffer stays untouched.
        assert_eq!(fb.rgba()[3], 0xFF);
    }
}

/// Ticket W11-08's own tests: the buffer carries its size.
#[cfg(test)]
mod variable_size_tests {
    use super::*;
    use crate::palette::palette_index_to_rgb;
    use rf_core_api::PixelLayer;

    /// **The default is unchanged.** Every existing caller uses `new()`,
    /// and this change must not move the NES frame by a byte — the
    /// determinism goldens and the blargg/nestest suites all flow through
    /// this buffer.
    #[test]
    fn new_is_still_exactly_an_nes_frame() {
        let fb = FrameBuffer::new();
        assert_eq!((fb.width(), fb.height()), (NES_WIDTH, NES_HEIGHT));
        assert_eq!(fb.rgba().len(), NES_WIDTH * NES_HEIGHT * 4);
        assert!(
            fb.rgba().chunks_exact(4).all(|p| p == [0, 0, 0, 0xFF]),
            "an unbooted display is opaque black, as it was before W11-08"
        );
    }

    /// A SNES frame: 256x224, the size the app could not represent.
    #[test]
    fn a_snes_sized_buffer_addresses_its_own_last_row() {
        let mut fb = FrameBuffer::with_size(256, 224);
        assert_eq!((fb.width(), fb.height()), (256, 224));
        let row: Vec<PpuPixel> = (0..256)
            .map(|_| PpuPixel {
                palette_index: 0x16,
                layer: PixelLayer::Background(0),
                sprite_id: None,
                priority: 0,
            })
            .collect();
        // Row 223 exists here and does NOT in a 240-high buffer's terms —
        // the point being that the bound is the buffer's own, not a
        // constant.
        fb.video_scanline(223, &row);
        let want = palette_index_to_rgb(0x16);
        let o = 223 * 256 * 4;
        assert_eq!([fb.rgba()[o], fb.rgba()[o + 1], fb.rgba()[o + 2]], want);
    }

    /// A hires SNES frame is 512 dots wide — the width the SNES core has
    /// emitted since W7-06 while the shell could not hold it.
    #[test]
    fn a_hires_width_buffer_accepts_a_512_dot_scanline() {
        let mut fb = FrameBuffer::with_size(512, 224);
        let row: Vec<PpuPixel> = (0..512)
            .map(|i| PpuPixel {
                palette_index: u8::try_from(i % 64).unwrap_or(0),
                layer: PixelLayer::Background(0),
                sprite_id: None,
                priority: 0,
            })
            .collect();
        fb.video_scanline(0, &row);
        // The 511th dot must have landed: a 256-wide buffer would have
        // dropped everything past 255 and this is what would have caught
        // that silently-halved frame.
        let want = palette_index_to_rgb(u8::try_from(511 % 64).unwrap());
        let o = 511 * 4;
        assert_eq!([fb.rgba()[o], fb.rgba()[o + 1], fb.rgba()[o + 2]], want);
    }

    /// An HD-pack-scale frame: 4x an NES frame.
    #[test]
    fn an_hd_pack_scale_buffer_is_the_size_it_says() {
        let fb = FrameBuffer::with_size(NES_WIDTH * 4, NES_HEIGHT * 4);
        assert_eq!(fb.rgba().len(), 1024 * 960 * 4);
    }

    /// Zero is clamped rather than producing an empty buffer, because
    /// every consumer indexes by `row * width * 4` and a zero-sized frame
    /// turns that into a silent no-op indistinguishable from a core
    /// emitting nothing.
    #[test]
    fn a_zero_sized_request_is_clamped_not_empty() {
        let fb = FrameBuffer::with_size(0, 0);
        assert_eq!((fb.width(), fb.height()), (1, 1));
        assert_eq!(fb.rgba().len(), 4);
    }

    /// Ticket W30-02: the BG1 mask is opt-in, and a blended pixel is not in it.
    #[test]
    fn mode7_mask_is_off_by_default_and_excludes_blended_pixels() {
        let row = |layer| {
            vec![
                PpuPixel {
                    palette_index: 1,
                    layer,
                    sprite_id: None,
                    priority: 0,
                };
                NES_WIDTH
            ]
        };
        let sub = |op| {
            vec![
                SubPixel {
                    palette_index: 2,
                    layer: PixelLayer::Backdrop,
                    op,
                    fixed: false,
                    main_black: false,
                    direct: None,
                };
                NES_WIDTH
            ]
        };
        let mut fb = FrameBuffer::new();
        assert!(fb.mode7_mask().is_none(), "off by default");
        fb.video_scanline(0, &row(PixelLayer::Background(0)));
        assert!(fb.mode7_mask().is_none(), "no capture while off");

        fb.set_mode7_mask_capture(true);
        let words = [0u16; 256];
        for y in 0..4 {
            fb.palette_scanline(y, &words, 15);
        }
        // Row 0: BG1, no sub-screen. Row 1: BG2. Row 2: BG1 with a
        // blending op. Row 3: BG1 with a sub-screen whose op is a no-op.
        fb.video_scanline(0, &row(PixelLayer::Background(0)));
        fb.video_scanline(1, &row(PixelLayer::Background(1)));
        fb.sub_scanline(2, &sub(ColorMathOp::Add), 0);
        fb.video_scanline(2, &row(PixelLayer::Background(0)));
        fb.sub_scanline(3, &sub(ColorMathOp::None), 0);
        fb.video_scanline(3, &row(PixelLayer::Background(0)));
        let mask = fb.mode7_mask().expect("capture on");
        assert_eq!(mask.len(), NES_WIDTH * NES_HEIGHT);
        let at = |y: usize| mask[y * NES_WIDTH];
        assert!(at(0), "unblended BG1");
        assert!(!at(1), "not BG1");
        assert!(!at(2), "colour math applied");
        assert!(at(3), "no-op colour math counts as unblended");

        fb.set_mode7_mask_capture(false);
        assert!(fb.mode7_mask().is_none());
    }
}
