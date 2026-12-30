//! S-DSP skeleton: BRR decoding and basic voice mixing (ticket W6-04b;
//! `docs/design/EMULATION_CORES.md` §3.4).
//!
//! ## Scope: NO LONGER A SKELETON — this doc was stale
//!
//! **The paragraph that used to be here said this module "does NOT
//! implement the Gaussian interpolation filter, ADSR/GAIN envelopes,
//! echo, pitch modulation or noise". Every one of those is implemented
//! and wired into [`Dsp::mix`], and `crates/rf-snes/src/tests/dsp.rs`
//! carries 14 tests over them.** The claim was true of W6-04b, whose
//! acceptance was "BRR decode + basic voice mixing" with sample-exactness
//! deferred; it stopped being true when the features landed and nobody
//! updated this doc.
//!
//! That mattered: W7-08's own notes repeated the absence as fact and
//! scoped its remaining work around it, which is how a stale doc turns
//! into a stale plan. What is genuinely NOT established is
//! **sample-exactness** — that the numbers these produce match hardware —
//! which is exactly what W7-08's criteria 2 and 3 (BRR sample-exactness,
//! and an audio RMS comparison against a reference SPC set) exist to
//! check. Implemented and tested is not the same as verified against the
//! machine, and this module should not claim the stronger thing.
//!
//! What "clean audio" means for this ticket: the mixer must not clip
//! wrongly, must not produce discontinuities at loop points, and must
//! produce silence when nothing is keyed on. Those are asserted.
//!
//! ## BRR
//!
//! Samples are 9-byte blocks: one header, then eight bytes holding
//! sixteen 4-bit nibbles.
//!
//! * header bits 4-7 — **range**: a left shift applied to each nibble.
//!   Range 13-15 are invalid and behave as a special case rather than
//!   shifting further, which is the detail most decoders miss.
//! * header bits 2-3 — **filter**: 0-3, an IIR predictor over the two
//!   previously decoded samples.
//! * header bit 1 — loop, bit 0 — end of sample.
//!
//! The filters are the whole reason BRR sounds better than plain 4-bit
//! ADPCM: each is a fixed-point approximation of a low-pass predictor,
//! and the coefficients are exact integers, not tuned constants.

/// A decoded BRR block: 16 samples plus the flags from its header.
#[derive(Debug, Clone, Copy)]
pub struct BrrBlock {
    pub samples: [i16; 16],
    pub loops: bool,
    pub end: bool,
}

/// Decode one 9-byte BRR block.
///
/// `prev` is the two most recently decoded samples, newest first; the
/// filters need them, and passing them in rather than keeping them in a
/// decoder struct makes a single block independently testable.
#[must_use]
pub fn decode_brr(block: &[u8; 9], prev: [i16; 2]) -> BrrBlock {
    let header = block[0];
    let range = header >> 4;
    let filter = (header >> 2) & 0x03;
    let mut samples = [0i16; 16];
    let (mut p1, mut p2) = (i32::from(prev[0]), i32::from(prev[1]));

    for i in 0..16 {
        let byte = block[1 + i / 2];
        // High nibble first.
        let nibble = if i % 2 == 0 { byte >> 4 } else { byte & 0x0F };
        // Sign-extend the 4-bit sample.
        let mut s = i32::from((nibble as i8) << 4 >> 4);

        if range <= 12 {
            s = (s << range) >> 1;
        } else {
            // Ranges 13-15 do not shift further; they collapse to the
            // sign. Decoders that keep shifting produce loud garbage on
            // the rare samples that use them.
            s = (s >> 3) << 12;
        }

        s += match filter {
            0 => 0,
            1 => p1 + ((-p1) >> 4),
            2 => (p1 << 1) + ((-((p1 << 1) + p1)) >> 5) - p2 + (p2 >> 4),
            _ => (p1 << 1) + ((-(p1 * 13)) >> 6) - p2 + ((p2 * 3) >> 4),
        };

        // FR-CORE-036 sample-exactness: two sequential hardware steps, per
        // fullsnes "Bit Rate Reduction (BRR) Format" ("When creating BRR
        // data, take care that 'new' does never exceed -3FFAh..+3FF8h,
        // otherwise a number of hardware glitches will occur"), not one
        // plain clamp.
        //
        // (1) 16-bit clamp: "If new>+7FFFh then new=+7FFFh" / "If
        // new<-8000h then new=-8000h".
        let clamped16 = s.clamp(-0x8000, 0x7FFF);
        // (2) 15-bit "lost sign" clip applied to the ALREADY 16-bit-
        // clamped value: "If new=(+4000h..+7FFFh) then new=(-4000h..-1)"
        // / "If new=(-8000h..-4001h) then new=(-0..-3FFFh)" — i.e. a
        // value outside the legal 15-bit range wraps by +/-0x8000 rather
        // than saturating at the 15-bit boundary. Well-formed BRR data
        // (the encoder's own "never exceed -3FFAh..+3FF8h" contract)
        // never reaches this branch; only out-of-spec data does, and the
        // wrap (not a clamp) is the documented hardware behaviour.
        let clipped15 = if (0x4000..=0x7FFF).contains(&clamped16) {
            clamped16 - 0x8000
        } else if (-0x8000..=-0x4001).contains(&clamped16) {
            clamped16 + 0x8000
        } else {
            clamped16
        };
        let clamped = clipped15 as i16;
        samples[i] = clamped;
        p2 = p1;
        p1 = i32::from(clamped);
    }

    BrrBlock {
        samples,
        loops: header & 0x02 != 0,
        end: header & 0x01 != 0,
    }
}

/// The S-DSP's 4-tap Gaussian resampling kernel — the hardware's own
/// 512-entry ROM table, transcribed value-for-value (FR-CORE-036).
///
/// The four taps for a fraction `i` (bits 4-11 of the pitch counter) are
/// read at `0xFF-i`, `0x1FF-i`, `0x100+i` and `i` — the exact indexing
/// [`gaussian`] uses below.
///
/// Source: Nocash's fullsnes, "4-Point Gaussian Interpolation" (SNES APU
/// DSP chapter), which prints the ROM contents in full ("The Gauss table
/// contains the following values (in hex)"). Transcribed from that
/// published table, not from emulator source (NFR-011).
///
/// **The table is not a clean partition of unity.** fullsnes names this
/// explicitly: "Theoretically, each four values ... should sum up to
/// 800h, but in practice they do sum up to 7FFh..801h." That is a real
/// hardware quirk (and 801h can overflow 16-bit interpolation math), so
/// `the_gaussian_kernel_sums_within_the_documented_hardware_tolerance`
/// checks against that documented `0x7FF..=0x801` range rather than
/// exact 0x800 — the previous table here (a cubic B-spline, chosen for
/// exact unity gain before this ROM table was transcribed) does not
/// reproduce this quirk and has been replaced rather than kept as an
/// approximation.
pub const GAUSS: [i16; 512] = [
    0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000, 0x000,
    0x000, 0x000, 0x000, 0x001, 0x001, 0x001, 0x001, 0x001, 0x001, 0x001, 0x001, 0x001, 0x001,
    0x001, 0x002, 0x002, 0x002, 0x002, 0x002, 0x002, 0x002, 0x003, 0x003, 0x003, 0x003, 0x003,
    0x004, 0x004, 0x004, 0x004, 0x004, 0x005, 0x005, 0x005, 0x005, 0x006, 0x006, 0x006, 0x006,
    0x007, 0x007, 0x007, 0x008, 0x008, 0x008, 0x009, 0x009, 0x009, 0x00A, 0x00A, 0x00A, 0x00B,
    0x00B, 0x00B, 0x00C, 0x00C, 0x00D, 0x00D, 0x00E, 0x00E, 0x00F, 0x00F, 0x00F, 0x010, 0x010,
    0x011, 0x011, 0x012, 0x013, 0x013, 0x014, 0x014, 0x015, 0x015, 0x016, 0x017, 0x017, 0x018,
    0x018, 0x019, 0x01A, 0x01B, 0x01B, 0x01C, 0x01D, 0x01D, 0x01E, 0x01F, 0x020, 0x020, 0x021,
    0x022, 0x023, 0x024, 0x024, 0x025, 0x026, 0x027, 0x028, 0x029, 0x02A, 0x02B, 0x02C, 0x02D,
    0x02E, 0x02F, 0x030, 0x031, 0x032, 0x033, 0x034, 0x035, 0x036, 0x037, 0x038, 0x03A, 0x03B,
    0x03C, 0x03D, 0x03E, 0x040, 0x041, 0x042, 0x043, 0x045, 0x046, 0x047, 0x049, 0x04A, 0x04C,
    0x04D, 0x04E, 0x050, 0x051, 0x053, 0x054, 0x056, 0x057, 0x059, 0x05A, 0x05C, 0x05E, 0x05F,
    0x061, 0x063, 0x064, 0x066, 0x068, 0x06A, 0x06B, 0x06D, 0x06F, 0x071, 0x073, 0x075, 0x076,
    0x078, 0x07A, 0x07C, 0x07E, 0x080, 0x082, 0x084, 0x086, 0x089, 0x08B, 0x08D, 0x08F, 0x091,
    0x093, 0x096, 0x098, 0x09A, 0x09C, 0x09F, 0x0A1, 0x0A3, 0x0A6, 0x0A8, 0x0AB, 0x0AD, 0x0AF,
    0x0B2, 0x0B4, 0x0B7, 0x0BA, 0x0BC, 0x0BF, 0x0C1, 0x0C4, 0x0C7, 0x0C9, 0x0CC, 0x0CF, 0x0D2,
    0x0D4, 0x0D7, 0x0DA, 0x0DD, 0x0E0, 0x0E3, 0x0E6, 0x0E9, 0x0EC, 0x0EF, 0x0F2, 0x0F5, 0x0F8,
    0x0FB, 0x0FE, 0x101, 0x104, 0x107, 0x10B, 0x10E, 0x111, 0x114, 0x118, 0x11B, 0x11E, 0x122,
    0x125, 0x129, 0x12C, 0x130, 0x133, 0x137, 0x13A, 0x13E, 0x141, 0x145, 0x148, 0x14C, 0x150,
    0x153, 0x157, 0x15B, 0x15F, 0x162, 0x166, 0x16A, 0x16E, 0x172, 0x176, 0x17A, 0x17D, 0x181,
    0x185, 0x189, 0x18D, 0x191, 0x195, 0x19A, 0x19E, 0x1A2, 0x1A6, 0x1AA, 0x1AE, 0x1B2, 0x1B7,
    0x1BB, 0x1BF, 0x1C3, 0x1C8, 0x1CC, 0x1D0, 0x1D5, 0x1D9, 0x1DD, 0x1E2, 0x1E6, 0x1EB, 0x1EF,
    0x1F3, 0x1F8, 0x1FC, 0x201, 0x205, 0x20A, 0x20F, 0x213, 0x218, 0x21C, 0x221, 0x226, 0x22A,
    0x22F, 0x233, 0x238, 0x23D, 0x241, 0x246, 0x24B, 0x250, 0x254, 0x259, 0x25E, 0x263, 0x267,
    0x26C, 0x271, 0x276, 0x27B, 0x280, 0x284, 0x289, 0x28E, 0x293, 0x298, 0x29D, 0x2A2, 0x2A6,
    0x2AB, 0x2B0, 0x2B5, 0x2BA, 0x2BF, 0x2C4, 0x2C9, 0x2CE, 0x2D3, 0x2D8, 0x2DC, 0x2E1, 0x2E6,
    0x2EB, 0x2F0, 0x2F5, 0x2FA, 0x2FF, 0x304, 0x309, 0x30E, 0x313, 0x318, 0x31D, 0x322, 0x326,
    0x32B, 0x330, 0x335, 0x33A, 0x33F, 0x344, 0x349, 0x34E, 0x353, 0x357, 0x35C, 0x361, 0x366,
    0x36B, 0x370, 0x374, 0x379, 0x37E, 0x383, 0x388, 0x38C, 0x391, 0x396, 0x39B, 0x39F, 0x3A4,
    0x3A9, 0x3AD, 0x3B2, 0x3B7, 0x3BB, 0x3C0, 0x3C5, 0x3C9, 0x3CE, 0x3D2, 0x3D7, 0x3DC, 0x3E0,
    0x3E5, 0x3E9, 0x3ED, 0x3F2, 0x3F6, 0x3FB, 0x3FF, 0x403, 0x408, 0x40C, 0x410, 0x415, 0x419,
    0x41D, 0x421, 0x425, 0x42A, 0x42E, 0x432, 0x436, 0x43A, 0x43E, 0x442, 0x446, 0x44A, 0x44E,
    0x452, 0x455, 0x459, 0x45D, 0x461, 0x465, 0x468, 0x46C, 0x470, 0x473, 0x477, 0x47A, 0x47E,
    0x481, 0x485, 0x488, 0x48C, 0x48F, 0x492, 0x496, 0x499, 0x49C, 0x49F, 0x4A2, 0x4A6, 0x4A9,
    0x4AC, 0x4AF, 0x4B2, 0x4B5, 0x4B7, 0x4BA, 0x4BD, 0x4C0, 0x4C3, 0x4C5, 0x4C8, 0x4CB, 0x4CD,
    0x4D0, 0x4D2, 0x4D5, 0x4D7, 0x4D9, 0x4DC, 0x4DE, 0x4E0, 0x4E3, 0x4E5, 0x4E7, 0x4E9, 0x4EB,
    0x4ED, 0x4EF, 0x4F1, 0x4F3, 0x4F5, 0x4F6, 0x4F8, 0x4FA, 0x4FB, 0x4FD, 0x4FF, 0x500, 0x502,
    0x503, 0x504, 0x506, 0x507, 0x508, 0x50A, 0x50B, 0x50C, 0x50D, 0x50E, 0x50F, 0x510, 0x511,
    0x511, 0x512, 0x513, 0x514, 0x514, 0x515, 0x516, 0x516, 0x517, 0x517, 0x517, 0x518, 0x518,
    0x518, 0x518, 0x518, 0x519, 0x519,
];

/// The S-DSP's global counter, and the rate tables the envelope and noise
/// generators consult through it.
///
/// **The counter is not a per-voice divider.** One counter, shared by all
/// eight envelopes and the noise LFSR, counts DOWN from `0x77FF` to zero,
/// one step per sample, and is updated at cycle 29 of the sample loop. A
/// rate `R` fires when
///
/// ```text
/// (counter + COUNTER_OFFSETS[R]) % COUNTER_RATES[R] == 0
/// ```
///
/// The offsets are the part that is easy to miss and impossible to guess:
/// rates are NOT all aligned at zero, so two voices set to different rates
/// stay in a fixed relative phase, and a voice that changes rate mid-note
/// gets a first period that is short by exactly the right amount. A plain
/// "every N samples" divider gets the average rate right and that phase
/// relationship wrong.
///
/// Source: anomie's S-DSP Doc (`apudsp.txt`, `$Revision: 1212$`,
/// 2015-09-28, with updates by jwdonal), section COUNTERS. Cited the way
/// nesdev/fullsnes are cited elsewhere in this crate; transcribed from the
/// published document, not from emulator source (NFR-011).
pub const COUNTER_MAX: u16 = 0x77FF;

/// Samples per counter event, indexed by rate. Index 0 means NEVER.
pub const COUNTER_RATES: [u16; 32] = [
    0, 2048, 1536, 1280, 1024, 768, 640, 512, 384, 320, 256, 192, 160, 128, 96, 80, 64, 48, 40, 32,
    24, 20, 16, 12, 10, 8, 6, 5, 4, 3, 2, 1,
];

/// Per-rate phase offset. Index 0 is unused (rate 0 never fires).
pub const COUNTER_OFFSETS: [u16; 32] = [
    0, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040,
    536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 0, 0,
];

/// Does rate `rate` fire on this counter value?
///
/// Rate 0 is `Inf` in the source table — it never fires, which is how a
/// voice holds a level indefinitely.
#[must_use]
pub fn counter_fires(counter: u16, rate: u8) -> bool {
    let r = usize::from(rate & 0x1F);
    let period = COUNTER_RATES[r];
    if period == 0 {
        return false;
    }
    (counter.wrapping_add(COUNTER_OFFSETS[r])).is_multiple_of(period)
}

/// ADSR / GAIN envelope state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum EnvelopeStage {
    #[default]
    Release,
    Attack,
    Decay,
    Sustain,
}

/// How one counter event moves the envelope.
///
/// These are the five behaviours `$x7` GAIN selects between, and ADSR
/// mode reaches them by *pretending* GAIN holds a particular byte — see
/// [`Envelope::effective_gain`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Adjust {
    /// Direct Gain: the level is simply set, and the rate does not matter.
    Direct(i16),
    /// `E -= 32`
    LinearDecrease,
    /// `E -= ((E - 1) >> 8) + 1`
    ExpDecrease,
    /// `E += 32`
    LinearIncrease,
    /// `E += (E < 0x600) ? 32 : 8`
    BentIncrease,
    /// Attack with `aaaa == %1111`: `E += 1024` at rate 31.
    FastAttack,
}

/// One voice's envelope generator.
#[derive(Debug, Clone, Copy, Default)]
pub struct Envelope {
    pub stage: EnvelopeStage,
    /// 0-2047, the DSP's 11-bit envelope level.
    pub level: i16,
    /// `$x5` ADSR1 bit 7: ADSR mode rather than GAIN.
    pub adsr_enabled: bool,
    pub attack_rate: u8,
    pub decay_rate: u8,
    pub sustain_rate: u8,
    /// 0-7; Decay ends when the top 3 bits of the level reach this.
    pub sustain_level: u8,
    /// `$x7` GAIN, used when `adsr_enabled` is false.
    pub gain: u8,
    /// The last computed level BEFORE clamping.
    ///
    /// Bent Increase chooses its step from the level it is starting at,
    /// and the document is explicit that the *pre-clamp* value is what
    /// carries to the next sample (rule 4). Storing the clamped value
    /// instead makes a bend that overshoots settle one step early.
    pub(crate) pre_clamp: i16,
}

impl Envelope {
    pub const MAX: i16 = 0x7FF;

    pub fn key_on(&mut self) {
        self.stage = EnvelopeStage::Attack;
        self.level = 0;
        self.pre_clamp = 0;
    }

    pub fn key_off(&mut self) {
        self.stage = EnvelopeStage::Release;
    }

    /// The GAIN byte this envelope behaves as, and the rate it runs at.
    ///
    /// **ADSR is not a separate mechanism.** The document describes it as
    /// loading `VxGAIN` with different values depending on the stage —
    /// "VxGAIN is not actually altered, however" — and the pretend-bytes
    /// decode to exactly the rates the register table documents:
    ///
    /// | stage   | pretend GAIN | mode          | rate       |
    /// |---------|--------------|---------------|------------|
    /// | Attack  | `%110aaaa1`  | Linear Inc    | `a*2 + 1`  |
    /// | Decay   | `%1011ddd0`  | Exp Decrease  | `d*2 + 16` |
    /// | Sustain | `%101rrrrr`  | Exp Decrease  | `r`        |
    ///
    /// Implementing it as one decode rather than three special cases is
    /// not a tidiness choice — it is what makes the rates come out right
    /// without transcribing a second table that could disagree with the
    /// first.
    fn effective_gain(&self) -> (u8, Adjust) {
        let byte = if self.adsr_enabled {
            match self.stage {
                EnvelopeStage::Attack => {
                    if self.attack_rate == 0x0F {
                        return (31, Adjust::FastAttack);
                    }
                    0xC0 | (self.attack_rate << 1) | 1
                }
                EnvelopeStage::Decay => 0xB0 | (self.decay_rate << 1),
                EnvelopeStage::Sustain => 0xA0 | self.sustain_rate,
                // Release overrides all of these; handled by the caller.
                EnvelopeStage::Release => 0,
            }
        } else {
            self.gain
        };

        if byte & 0x80 == 0 {
            // Direct Gain: E = %GGGGGGG0000.
            return (0, Adjust::Direct(i16::from(byte & 0x7F) << 4));
        }
        let mode = match (byte >> 5) & 0x03 {
            0 => Adjust::LinearDecrease,
            1 => Adjust::ExpDecrease,
            2 => Adjust::LinearIncrease,
            _ => Adjust::BentIncrease,
        };
        (byte & 0x1F, mode)
    }

    /// Advance one sample, given the DSP's global counter.
    ///
    /// The order of operations is the document's, and each numbered rule
    /// below is one of its four:
    ///
    /// 1. the counter decides whether the level moves at all, and nothing
    ///    else: the rules below look at the value of the next move in every
    ///    sample (measured against the reference, W43-11);
    /// 2. Decay hands over to Sustain when the top 3 bits match `lll`;
    /// 3. Attack hands over to Decay when the new value exceeds `0x7FF`
    ///    **pre-clamp — negative values trigger it too**, which is the
    ///    non-obvious half and the reason an overflowing step does not
    ///    silently wrap into a quiet note;
    /// 4. the pre-clamp value is what Bent Increase reads next sample.
    ///
    /// Source: anomie's `apudsp.txt` `$Revision: 1212$`, the `$x5`-`$x7`
    /// register entries.
    pub fn step(&mut self, counter: u16) {
        // Release overrides every setting of these registers: rate 31
        // (every sample), and E -= 8.
        if self.stage == EnvelopeStage::Release {
            if counter_fires(counter, 31) {
                self.level = (self.level - 8).max(0);
                self.pre_clamp = self.level;
            }
            return;
        }

        let (rate, adjust) = self.effective_gain();

        // Direct Gain ignores the counter entirely — "R does not matter".
        if let Adjust::Direct(level) = adjust {
            self.level = level.clamp(0, Self::MAX);
            self.pre_clamp = self.level;
            return;
        }

        let e = i32::from(self.level);
        let next = match adjust {
            Adjust::FastAttack => e + 1024,
            Adjust::LinearDecrease => e - 32,
            Adjust::ExpDecrease => e - (((e - 1) >> 8) + 1),
            Adjust::LinearIncrease => e + 32,
            Adjust::BentIncrease => {
                // The bend reads the PRE-CLAMP level from last time.
                if i32::from(self.pre_clamp) < 0x600 {
                    e + 32
                } else {
                    e + 8
                }
            }
            Adjust::Direct(_) => unreachable!("handled above"),
        };

        // Rule 1: only the level waits for the counter. The rest looks at
        // the value the next move would give, in every sample.
        self.pre_clamp = next.clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
        if counter_fires(counter, rate) {
            self.level = next.clamp(0, i32::from(Self::MAX)) as i16;
        }

        match self.stage {
            // Rule 3. `next > 0x7FF` OR negative — a step that overflows
            // 11 bits in either direction ends the attack.
            EnvelopeStage::Attack => {
                if next > i32::from(Self::MAX) || next < 0 {
                    self.stage = EnvelopeStage::Decay;
                }
            }
            // Rule 2. "the upper 3 bits of E equal the Sustain Level".
            EnvelopeStage::Decay => {
                if next >> 8 == i32::from(self.sustain_level) {
                    self.stage = EnvelopeStage::Sustain;
                }
            }
            _ => {}
        }
    }
}

/// Ticket W30-09: how a voice's decoded samples are interpolated up to its
/// pitch, for the MAIN L/R mix only.
///
/// [`Interpolation::Gaussian`] is the hardware's 4-point filter
/// ([`gaussian`], fullsnes "4-Point Gaussian Interpolation") and the
/// default. The others are presentation alternatives: the machine stays
/// exact whichever is chosen, because the voice's hardware sample (what
/// the echo send, `OUTX`, and the next voice's pitch modulation read)
/// is still the Gaussian one — see [`Voice::present`]. The hardware has no
/// such modes; this is an opt-in sound-quality choice, not accuracy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Interpolation {
    /// The hardware filter.
    #[default]
    Gaussian,
    /// Straight line between the two samples bracketing the position.
    Linear,
    /// Catmull-Rom cubic through the same four-sample window.
    Cubic,
    /// The nearer of the two bracketing samples (sample-and-hold).
    Nearest,
}

impl Interpolation {
    /// The name the per-game settings file stores.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Gaussian => "gaussian",
            Self::Linear => "linear",
            Self::Cubic => "cubic",
            Self::Nearest => "none",
        }
    }

    /// The inverse of [`Self::name`]; `None` for an unknown name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "gaussian" => Some(Self::Gaussian),
            "linear" => Some(Self::Linear),
            "cubic" => Some(Self::Cubic),
            "none" => Some(Self::Nearest),
            _ => None,
        }
    }
}

/// Interpolate a voice's four-sample window at the 12-bit `fraction`.
///
/// Alignment matters: the Gaussian kernel's dominant tap is `GAUSS[511]`
/// on `history[1]` at fraction 0 and moves to `history[2]` as the fraction
/// approaches 1, so the interval being interpolated is `history[1]` to
/// `history[2]` and `history[0]`/`history[3]` are its outer neighbours.
/// Every mode uses that same interval, so switching modes does not shift
/// the voice by a sample.
#[must_use]
pub fn interpolate(mode: Interpolation, history: &[i16; 4], fraction: u16) -> i16 {
    let f = i64::from(fraction & 0x0FFF);
    let [h0, h1, h2, h3] = history.map(i64::from);
    match mode {
        Interpolation::Gaussian => gaussian(history, fraction),
        Interpolation::Linear => (h1 + (((h2 - h1) * f) >> 12)) as i16,
        Interpolation::Nearest => (if f < 0x800 { h1 } else { h2 }) as i16,
        Interpolation::Cubic => {
            // Catmull-Rom: 0.5 * (2*h1 + c*t + b*t^2 + a*t^3), t = f/4096.
            let a = -h0 + 3 * h1 - 3 * h2 + h3;
            let b = 2 * h0 - 5 * h1 + 4 * h2 - h3;
            let c = h2 - h0;
            let t3 = 1i64 << 36;
            let sum = 2 * h1 * t3 + c * f * (1 << 24) + b * f * f * (1 << 12) + a * f * f * f;
            (sum >> 37).clamp(-0x8000, 0x7FFF) as i16
        }
    }
}

/// Samples between a key-on and the first sample of the note. This and
/// [`BLOCK_LEFT`] are measured against the reference, which passes the timing
/// tests of blargg's `spc_dsp6` (docs/TESTING.md, W43-11).
const KEY_ON_DELAY: usize = 5;

/// The DSP decodes 12 samples ahead and the filter's window holds 4 of them:
/// when a voice has taken this many samples of a block, the DSP is done with
/// the block and reads the header of the next one.
const BLOCK_LEFT: usize = 8;

/// One of the eight voices.
#[derive(Debug, Clone, Copy, Default)]
pub struct Voice {
    /// `$x4` SRCN — index into the sample directory at `$5D` DIR. The
    /// register holds the INDEX; `start`/`loop_addr` below are what that
    /// index resolves to, and the resolution happens at key-on because
    /// that is when hardware reads the directory.
    pub srcn: u8,
    /// `$x9` OUTX — the voice's most recent output, latched so a program
    /// can read it back. Hardware exposes the high byte.
    pub last_output: i16,
    /// Start of the sample's BRR data in ARAM.
    pub start: u16,
    /// Where to go on after a block with the end flag. The DSP reads it from
    /// the directory all the time: a new `SRCN` or `DIR` counts from the next
    /// loop on (fullsnes, "SNES APU DSP BRR Samples").
    pub loop_addr: u16,
    /// Ticket W30-09: the voice's sample as the MAIN mix hears it — equal to
    /// [`Self::last_output`] unless a non-Gaussian [`Interpolation`] is
    /// selected. Presentation only: never saved, never read by the echo
    /// send, `OUTX` or pitch modulation, which keep using the hardware
    /// sample.
    pub present: i16,
    /// Left/right volume, signed.
    pub vol_left: i8,
    pub vol_right: i8,
    /// Keyed on, and no sample has ended the note since.
    pub keyed_on: bool,
    /// `$x2`/`$x3` PITCH — 14-bit; $1000 is 1.0 (32 kHz playback).
    pub pitch: u16,
    pub envelope: Envelope,
    /// Pitch modulation computed at S3a, consumed at S3c.
    ///
    /// The two steps are two cycles apart for voices 1-7 and eight cycles
    /// apart for voice 0, so the bent value has to be carried rather than
    /// recomputed — `PMON` or the modulating voice's output can change in
    /// between.
    pitch_bent: Option<u16>,
    /// Fractional position within the current sample, 12-bit.
    pitch_counter: u16,
    /// The four most recent decoded samples, newest last — the Gaussian
    /// filter's window.
    history: [i16; 4],
    /// Current BRR block address.
    cursor: u16,
    /// Position within the current block; before the first one, how many
    /// samples of [`KEY_ON_DELAY`] have passed.
    index: usize,
    block: Option<BrrBlock>,
    prev: [i16; 2],
    /// The decoder left a block with the end flag in this step
    /// ([`Self::take_end`]).
    ended: bool,
}

impl Voice {
    /// Key on: restart from the sample's beginning.
    ///
    /// Resetting `prev` matters — a voice that kept the previous sample's
    /// filter history would start with a click, which is exactly the kind
    /// of "not clean" this ticket's acceptance rules out.
    pub fn key_on(&mut self) {
        self.keyed_on = true;
        self.cursor = self.start;
        self.index = 0;
        self.block = None;
        self.prev = [0, 0];
        self.pitch_counter = 0;
        self.history = [0; 4];
        self.envelope.key_on();
    }

    pub fn key_off(&mut self) {
        self.envelope.key_off();
    }

    /// Did the decoder leave a block with the end flag since the last call?
    /// Drives ENDX (`$7C`), once for each time: a program that clears it sees
    /// the next loop and not the rest of this one. Clay Fighter 2 asks for the
    /// next piece of a sample by it (W43-04). fullsnes "7Ch - ENDX" has the
    /// bit set at the start of that block; the reference sets it at the end.
    fn take_end(&mut self) -> bool {
        std::mem::take(&mut self.ended)
    }

    /// What a block with the end flag and no loop flag does to the note.
    fn silence(&mut self) {
        self.keyed_on = false;
        self.envelope.stage = EnvelopeStage::Release;
        self.envelope.level = 0;
    }

    /// Produce the next output sample: resampled at the voice's pitch
    /// through the Gaussian filter, then scaled by the envelope.
    ///
    /// `noise` replaces the sample when the voice's noise bit is set, but
    /// the sample goes on underneath and its end still ends the note. The
    /// pitch does not change noise, and it is not interpolated (fullsnes
    /// "3Dh - NON").
    pub fn next_output(
        &mut self,
        aram: &[u8],
        noise: i16,
        use_noise: bool,
        counter: u16,
        interp: Interpolation,
    ) -> i16 {
        // The DSP reads the header of its block for every sample, and one
        // that ends the note silences it from the next sample on.
        let at_header = self.block.is_none() || self.index >= BLOCK_LEFT;
        let ends = at_header && aram[usize::from(self.cursor) % aram.len()] & 0x03 == 0x01;
        if self.block.is_none() {
            self.present = 0;
            if !self.keyed_on && self.index == 0 {
                return 0;
            }
            if ends {
                self.silence();
            }
            if self.index < KEY_ON_DELAY {
                self.index += 1;
                return 0;
            }
            // The window is full before the pitch counter runs, so with pitch
            // 0 the note holds its first sample. A sound program can then play
            // its own waveform through GAIN (W43-09).
            for i in 0..self.history.len() {
                self.history[i] = self.next_raw(aram);
            }
        } else {
            // Advance the pitch counter; every overflow of the 12-bit
            // fraction consumes one source sample.
            let step = self.pitch & 0x3FFF;
            let next = u32::from(self.pitch_counter) + u32::from(step);
            let consumed = next >> 12;
            self.pitch_counter = (next & 0x0FFF) as u16;
            for _ in 0..consumed {
                let s = self.next_raw(aram);
                self.history.rotate_left(1);
                self.history[3] = s;
            }
        }

        self.envelope.step(counter);
        let level = i32::from(self.envelope.level);
        if ends {
            self.silence();
        }
        if level == 0 {
            self.present = 0;
            return 0;
        }
        let filtered = if use_noise {
            noise
        } else {
            gaussian(&self.history, self.pitch_counter)
        };
        let out = ((i32::from(filtered) * level) >> 11) as i16;
        // Ticket W30-09: the presentation sample. Noise is not resampled,
        // so it has nothing to interpolate.
        self.present = if use_noise || interp == Interpolation::Gaussian {
            out
        } else {
            let alt = interpolate(interp, &self.history, self.pitch_counter);
            ((i32::from(alt) * level) >> 11) as i16
        };
        out
    }

    /// Decode the next raw BRR sample, reading through `aram`. This goes on
    /// after the note has ended: "BRR processing [...] continues even for
    /// voices in the Release state" (fullsnes "7Ch - ENDX").
    fn next_raw(&mut self, aram: &[u8]) -> i16 {
        if self.block.is_none() || self.index >= 16 {
            let mut raw = [0u8; 9];
            for (i, b) in raw.iter_mut().enumerate() {
                *b = aram[usize::from(self.cursor.wrapping_add(i as u16)) % aram.len()];
            }
            let decoded = decode_brr(&raw, self.prev);
            self.prev = [decoded.samples[15], decoded.samples[14]];
            self.cursor = self.cursor.wrapping_add(9);
            self.block = Some(decoded);
            self.index = 0;
        }
        let s = self.block.expect("just decoded").samples[self.index];
        self.index += 1;
        if self.index == BLOCK_LEFT {
            self.ended |= self.leave_block();
        }
        s
    }

    /// The decoder is done with the block. After one with the end flag it goes
    /// on at the loop address; says whether this was one.
    fn leave_block(&mut self) -> bool {
        let end = self
            .block
            .as_mut()
            .is_some_and(|b| std::mem::take(&mut b.end));
        if end {
            self.cursor = self.loop_addr;
        }
        end
    }
}

/// Pitch-modulated step for one sample: integer, bit-exact.
///
/// fullsnes, "SNES APU DSP", `2Dh - PMON`, "Pitch Counter":
/// `Factor = (VxOUTX(x-1) SAR 4) + 400h` (0..7FFh), then
/// `Step = (Step * Factor) SAR 10`. The source flags the final cropping to
/// 128 kHz as unresolved ("XXX ... cropped to 128kHz max"); the 14-bit
/// clamp here is the register's own range and is the documented ceiling.
#[must_use]
pub fn pmon_step(pitch: u16, prev_out: i16) -> u16 {
    let factor = i32::from(prev_out >> 4) + 0x400;
    ((i32::from(pitch) * factor) >> 10).clamp(0, 0x3FFF) as u16
}

/// Apply the 4-tap Gaussian kernel to a voice's sample window.
///
/// The taps are read at four mirrored offsets into [`GAUSS`], which is
/// how the hardware ROM is indexed. Each product is rounded by itself, to 16
/// bits; the sum of the first three wraps and only the last addition is
/// limited. Four samples of -$4000 therefore come out as +$3FF8, the hardware
/// bug fullsnes lists under "4-Point Gaussian Interpolation" (W43-11).
#[must_use]
pub fn gaussian(history: &[i16; 4], fraction: u16) -> i16 {
    let f = usize::from(fraction >> 4) & 0xFF;
    let tap = |weight: usize, sample: i16| (i32::from(GAUSS[weight]) * i32::from(sample)) >> 10;
    let first = tap(255 - f, history[0]) + tap(511 - f, history[1]) + tap(256 + f, history[2]);
    let sum = i32::from(first as i16) + tap(f, history[3]);
    (sum.clamp(-0x8000, 0x7FFF) >> 1) as i16
}

/// The shared noise generator: a 15-bit LFSR, as on hardware.
#[derive(Debug, Clone, Copy)]
pub struct Noise {
    state: u16,
}

impl Default for Noise {
    fn default() -> Self {
        // Seeded non-zero: an all-zero LFSR is a fixed point and would
        // produce silence forever.
        Self { state: 0x4000 }
    }
}

impl Noise {
    /// The current noise sample, without advancing the LFSR.
    #[must_use]
    pub fn current(&self) -> i16 {
        ((self.state as i16) << 1) >> 1
    }

    /// Advance only when the global counter says so.
    ///
    /// `FLG` bits 0-4 pick a rate out of the SAME table the envelopes
    /// use, so noise pitch and envelope timing share one clock — which is
    /// why a program can hear noise change pitch by writing `FLG` alone.
    pub fn step_if(&mut self, counter: u16, rate: u8) -> i16 {
        if counter_fires(counter, rate) {
            self.step()
        } else {
            self.current()
        }
    }

    pub fn step(&mut self) -> i16 {
        let bit = (self.state ^ (self.state >> 1)) & 1;
        self.state = (self.state >> 1) | (bit << 14);
        // Sign-extend the 15-bit state to a signed sample.
        ((self.state as i16) << 1) >> 1
    }
}

/// The echo unit: a ring buffer in ARAM plus an 8-tap FIR.
#[derive(Debug, Clone, Copy)]
pub struct Echo {
    /// `$6D` ESA — buffer base, in 256-byte pages.
    pub base_page: u8,
    /// `$7D` EDL — delay, in 16 ms units. 0 means a 4-sample minimum.
    pub delay: u8,
    /// `$0D` EFB — feedback, signed.
    pub feedback: i8,
    /// `$0F+x*$10` — the eight FIR coefficients, signed.
    pub fir: [i8; 8],
    /// `$2C`/`$3C` — echo volume, signed, per channel.
    pub vol_left: i8,
    pub vol_right: i8,
    /// `$6C` FLG bit 5: writing to the buffer is DISABLED when set.
    pub write_disabled: bool,
    offset: usize,
    history: [(i16, i16); 8],
    /// The ARAM byte offset this sample reads and writes.
    ///
    /// The read happens at cycle 22/23 and the write-back at 29/30, so
    /// the pointer computed at 22 has to survive until 30 — the document
    /// says as much ("Apply ESA using the previously loaded value along
    /// with the previously calculated echo offset").
    at: usize,
    /// The FIR output computed at cycles 22-25, consumed by the DAC at
    /// 26/27 and by the write-back at 29/30.
    last_fir: (i16, i16),
    /// `ESA` as latched at cycle 29, for the NEXT sample's read.
    esa_latched: u8,
    /// The ring length in bytes, latched only when the offset wraps.
    len_latched: usize,
}

impl Default for Echo {
    fn default() -> Self {
        Self {
            base_page: 0,
            delay: 0,
            feedback: 0,
            fir: [0; 8],
            vol_left: 0,
            vol_right: 0,
            write_disabled: true,
            offset: 0,
            history: [(0, 0); 8],
            at: 0,
            last_fir: (0, 0),
            esa_latched: 0,
            len_latched: 4,
        }
    }
}

impl Echo {
    /// Buffer length in bytes from the CURRENT `EDL`.
    ///
    /// **Only the low four bits count.** `EDL` is `----dddd`; treating the
    /// whole byte as a delay lets a program specify a 512 KiB ring inside
    /// a 64 KiB ARAM, which is not a rounding difference but a different
    /// buffer.
    ///
    /// This is the length as of right now. What the ring actually wraps
    /// on is [`Echo::len_latched`], sampled only when the offset is zero
    /// — see [`Echo::latch`].
    #[must_use]
    pub fn buffer_len(&self) -> usize {
        if self.delay & 0x0F == 0 {
            // **EDL=0 is FOUR bytes — one stereo sample — not zero and not
            // four samples.** An earlier version returned 4*4 on the
            // assumption of "a 4-sample minimum"; that was written down
            // rather than checked. The buffer is `EDL << 11` bytes, and at
            // EDL=0 hardware still reserves one sample's worth so the ring
            // has somewhere to live.
            4
        } else {
            usize::from(self.delay & 0x0F) * 2048
        }
    }

    /// Cycle 29: latch `EDL` (only at a wrap) and `ESA` (for next sample).
    ///
    /// Both halves are documented and both are observable:
    ///
    /// * `EDL` — "If idx==0, set idx_max = EDL<<9". A new delay does NOT
    ///   take effect until the ring next comes back round, so the
    ///   document notes it "can take up to .24s for a newly written value
    ///   to actually take effect". Reading `EDL` live instead makes the
    ///   buffer resize mid-flight, which no hardware ever does.
    /// * `ESA` — "the register is accessed 32 cycles before the value is
    ///   used for a write; at a sample level, this causes writes to
    ///   appear to be delayed by at least a full sample".
    pub fn latch(&mut self) {
        if self.offset == 0 {
            self.len_latched = self.buffer_len().max(4);
        }
        self.esa_latched = self.base_page;
    }

    /// The 8-tap FIR, exactly as the hardware sequences it.
    ///
    /// **The order and the intermediate width both matter**, and doing the
    /// obvious thing instead — accumulate all eight taps in a wide
    /// register and clamp once — is measurably different:
    ///
    /// ```text
    /// S  = sum(i=0..6) (FIR[i] * x[n-7+i] >> 6)
    /// S  = S & 0xFFFF                 // WRAPAROUND, not saturation
    /// S += (FIR[7] * x[n] >> 6)
    /// S  = clamp(S, -32768, 32767)    // and THIS one saturates
    /// ```
    ///
    /// Two things that are easy to get wrong and were: the shift is
    /// **per tap** (`>> 6`) and not one `>> 7` over the sum, and taps 0-6
    /// CLIP by wrapping at 16 bits while tap 7 CLAMPS.
    ///
    /// `FIR[0]` (`$0F`) multiplies the OLDEST sample and `FIR[7]` (`$7F`)
    /// the newest — which this implementation already had right.
    ///
    /// **This `sum` is NOT the value that goes to the echo buffer**, and
    /// used to be masked here — that was a real bug (found via
    /// spc_dsp6.sfc's Echo/echo calc subtest, W7-08). fullsnes ("SNES APU
    /// DSP", "xFh - FIRx" section) keeps `sum` and the write-back value
    /// as two separate quantities:
    ///
    /// ```text
    /// audio_output = NormalVoices + ((sum*EVOLx) SAR 7)   // uses sum AS-IS
    /// echo_input   = EchoVoices   + ((sum*EFB) SAR 7)     // separate calc
    /// echo_input   = echo_input AND FFFEh                 // masked HERE
    /// ```
    ///
    /// `sum` (this function's return value, [`Echo::last_fir`]) feeds
    /// `audio_output` via [`Echo::out`] and is never bit-0-masked; the
    /// AND `FFFEh` belongs on `echo_input` alone, applied in
    /// [`Echo::write_back`].
    fn fir_tap(history: [i16; 8], coef: [i8; 8]) -> i16 {
        let mut acc = 0i32;
        for i in 0..7 {
            acc += (i32::from(history[i]) * i32::from(coef[i])) >> 6;
        }
        // Wraparound to 16 bits. `as i16` is the truncation hardware does;
        // clamping here instead would hide exactly the overflow this step
        // is modelling.
        acc = i32::from(acc as i16);
        acc += (i32::from(history[7]) * i32::from(coef[7])) >> 6;
        acc.clamp(-0x8000, 0x7FFF) as i16
    }

    /// Cycles 22-25: compute the pointer, read the delayed sample, run
    /// the FIR.
    ///
    /// The document splits the echo across the sample loop rather than
    /// doing it in one place: the pointer and left sample at cycle 22
    /// (with `FFC0`), the right sample at 23 (`FFC1`/`FFC2`), then
    /// `FFC3`-`FFC5` at 24 and `FFC6`/`FFC7` at 25. Coefficients are
    /// therefore read AFTER the samples they multiply, which is why a
    /// program can rewrite `FFC7` between two samples and hear the change
    /// one sample earlier than a naive model predicts.
    ///
    /// **The 16-bit word read out of ARAM is halved (`SAR 1`) before it
    /// enters the FIR history.** fullsnes, same section: "buf[(i-0) AND
    /// 7] = EchoRAM[addr] SAR 1 ;-input 15bit from Echo RAM" — the echo
    /// buffer's 16-bit word holds a 15-bit sample with bit 0 always zero
    /// (see the `6Dh - ESA` register description: "Byte 0: Lower 7bit of
    /// Left sample (stored in bit1-7) (bit0=unused/zero)"), so an
    /// arithmetic shift right by one is what turns the stored word back
    /// into the sample value the FIR operates on. This was missing
    /// entirely — the delay line ran on the raw 16-bit word, doubling the
    /// echo's effective amplitude every pass through the buffer — and is
    /// what spc_dsp6.sfc's Echo/echo calc subtest measures.
    pub fn read_and_filter(&mut self, aram: &[u8]) -> (i16, i16) {
        // The LATCHED page, not the live register: a write to `$6D`
        // reaches the buffer a sample later than the program made it.
        let base = usize::from(self.esa_latched) * 256;
        // "The echo buffer will wrap within 16 bits" — ARAM is 64 KiB, so
        // the modulo is that wrap rather than a safety net bolted on.
        self.at = (base + self.offset) % aram.len().max(1);

        // `>> 1` on `i16` is an arithmetic shift in Rust (sign-extending),
        // which is exactly the documented `SAR 1`.
        let read = |a: &[u8], i: usize| -> i16 {
            let lo = a[i % a.len()];
            let hi = a[(i + 1) % a.len()];
            ((u16::from(lo) | (u16::from(hi) << 8)) as i16) >> 1
        };
        let delayed = (read(aram, self.at), read(aram, self.at + 2));

        self.history.rotate_left(1);
        self.history[7] = delayed;
        self.last_fir = (
            Self::fir_tap(core::array::from_fn(|i| self.history[i].0), self.fir),
            Self::fir_tap(core::array::from_fn(|i| self.history[i].1), self.fir),
        );
        self.last_fir
    }

    /// The echo contribution to the main output, scaled by `EVOL`.
    ///
    /// Applied at cycles 26 (left) and 27 (right), where the document
    /// puts "Load and apply EVOLL/EVOLR".
    #[must_use]
    pub fn out(&self) -> (i16, i16) {
        (
            ((i32::from(self.last_fir.0) * i32::from(self.vol_left)) >> 7) as i16,
            ((i32::from(self.last_fir.1) * i32::from(self.vol_right)) >> 7) as i16,
        )
    }

    /// Cycles 29-30: mix feedback into the dry send and write it back.
    ///
    /// `channel` selects which half runs — the document writes the left
    /// channel at cycle 29 and the right at 30, each gated on its own
    /// re-read of `FLG` bit 5, so a program that flips `ECEN` between
    /// those two cycles freezes one channel and not the other.
    ///
    /// **The `AND FFFEh` mask belongs HERE, on `echo_input`, not on the
    /// FIR `sum`.** fullsnes: `echo_input=EchoVoices+((sum*EFB) SAR 7)`
    /// then `echo_input=echo_input AND FFFEh`. It moved off
    /// [`Echo::fir_tap`] as part of the same fix that added the matching
    /// `SAR 1` on read in [`Echo::read_and_filter`] — the two are one
    /// hardware quirk (the echo buffer stores 15 significant bits with
    /// bit 0 always zero) seen from its two sides, and getting only one
    /// of them right still fails spc_dsp6.sfc's Echo/echo calc subtest.
    pub fn write_back(&mut self, aram: &mut [u8], dry: i16, channel: EchoChannel) {
        if self.write_disabled {
            return;
        }
        let fir = match channel {
            EchoChannel::Left => self.last_fir.0,
            EchoChannel::Right => self.last_fir.1,
        };
        let v = ((i32::from(dry) + ((i32::from(fir) * i32::from(self.feedback)) >> 7))
            .clamp(-0x8000, 0x7FFF) as i16)
            & !1;
        let i = match channel {
            EchoChannel::Left => self.at,
            EchoChannel::Right => self.at + 2,
        };
        let b = v.to_le_bytes();
        let n = aram.len();
        aram[i % n] = b[0];
        aram[(i + 1) % n] = b[1];
    }

    /// Cycle 30: "Increment the echo offset, and set to 0 if it exceeds
    /// the buffer length."
    ///
    /// Against the LATCHED length, and as an increment-then-compare
    /// rather than a modulo. The two differ whenever `EDL` shrank since
    /// the last wrap: a modulo against the new length would snap the
    /// offset back immediately, where hardware runs on to the end of the
    /// buffer it started.
    pub fn advance(&mut self) {
        // `offset` grows by a positive constant and is reset to 0 the
        // moment it reaches the (positive) latched length, so it cannot
        // fail to make progress (law 8).
        self.offset += 4;
        if self.offset >= self.len_latched.max(4) {
            self.offset = 0;
        }
    }

    /// Process one stereo sample in one call.
    ///
    /// This is the sample-granular form, kept because it is what the DSP
    /// unit tests drive directly. [`Dsp::tick`] does NOT use it — it
    /// calls the three phases above at their documented cycles.
    pub fn process(&mut self, aram: &mut [u8], dry: (i16, i16)) -> (i16, i16) {
        // Stand in for the PREVIOUS sample's cycle 29, so a caller that
        // sets `ESA`/`EDL` and immediately mixes sees them take effect —
        // which is what every sample-granular caller means. `Dsp::tick`
        // does the latch at its real cycle instead.
        self.latch();
        self.read_and_filter(aram);
        self.write_back(aram, dry.0, EchoChannel::Left);
        self.write_back(aram, dry.1, EchoChannel::Right);
        self.advance();
        self.out()
    }
}

/// Which half of the stereo echo write-back is running.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EchoChannel {
    Left,
    Right,
}

/// One voice's step within the interleaved sample loop.
///
/// Voices 1-7 run `S3` as a single step; **voice 0 alone has it split**
/// into `S3a`/`S3b`/`S3c` at cycles 22, 25 and 30. That asymmetry is in
/// the source table, not an artefact of this transcription: voice 0's
/// processing straddles the echo and DAC work that occupies cycles 22-30,
/// so its three sub-steps are pushed apart to make room.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum VStep {
    S1,
    S2,
    /// The whole of S3, for voices 1-7.
    S3,
    S3a,
    S3b,
    S3c,
    S4,
    S5,
    S6,
    S7,
    S8,
    S9,
}

/// The 32-cycle sample generation loop, transcribed from anomie's S-DSP
/// Doc (`apudsp.txt`, `$Revision: 1212$`, 2015-09-28, updates by jwdonal),
/// section SOUND GENERATION — "The full sample generation loop is as
/// follows".
///
/// **This table is the whole point of ticket W7-08's second half.**
/// blargg's `spc_dsp6.sfc` does not test whether the DSP produces the
/// right numbers; it tests *when* each register becomes readable, by
/// writing a value and counting how many reads survive before the DSP
/// lands on it. A sample-granular mixer updates all eight voices at once
/// and cannot produce that count at all, however correct its arithmetic.
///
/// Entries are `(voice, step)`. Cycles 26-29 carry no voice steps — they
/// are the DAC and echo write-back window, handled in [`Dsp::tick`].
///
/// PROVENANCE: transcribed from the published document. No emulator
/// source was read to produce it (NFR-011); anomie's doc is path (a) of
/// the four unblock routes recorded on the ticket, and it is the one that
/// landed.
#[rustfmt::skip]
const SCHEDULE: [&[(u8, VStep)]; 32] = [
    /*  0 */ &[(0, VStep::S5), (1, VStep::S2)],
    /*  1 */ &[(0, VStep::S6), (1, VStep::S3)],
    /*  2 */ &[(0, VStep::S7), (1, VStep::S4), (3, VStep::S1)],
    /*  3 */ &[(0, VStep::S8), (1, VStep::S5), (2, VStep::S2)],
    /*  4 */ &[(0, VStep::S9), (1, VStep::S6), (2, VStep::S3)],
    /*  5 */ &[(1, VStep::S7), (2, VStep::S4), (4, VStep::S1)],
    /*  6 */ &[(1, VStep::S8), (2, VStep::S5), (3, VStep::S2)],
    /*  7 */ &[(1, VStep::S9), (2, VStep::S6), (3, VStep::S3)],
    /*  8 */ &[(2, VStep::S7), (3, VStep::S4), (5, VStep::S1)],
    /*  9 */ &[(2, VStep::S8), (3, VStep::S5), (4, VStep::S2)],
    /* 10 */ &[(2, VStep::S9), (3, VStep::S6), (4, VStep::S3)],
    /* 11 */ &[(3, VStep::S7), (4, VStep::S4), (6, VStep::S1)],
    /* 12 */ &[(3, VStep::S8), (4, VStep::S5), (5, VStep::S2)],
    /* 13 */ &[(3, VStep::S9), (4, VStep::S6), (5, VStep::S3)],
    /* 14 */ &[(4, VStep::S7), (5, VStep::S4), (7, VStep::S1)],
    /* 15 */ &[(4, VStep::S8), (5, VStep::S5), (6, VStep::S2)],
    /* 16 */ &[(4, VStep::S9), (5, VStep::S6), (6, VStep::S3)],
    /* 17 */ &[(0, VStep::S1), (5, VStep::S7), (6, VStep::S4)],
    /* 18 */ &[(5, VStep::S8), (6, VStep::S5), (7, VStep::S2)],
    /* 19 */ &[(5, VStep::S9), (6, VStep::S6), (7, VStep::S3)],
    /* 20 */ &[(1, VStep::S1), (6, VStep::S7), (7, VStep::S4)],
    /* 21 */ &[(0, VStep::S2), (6, VStep::S8), (7, VStep::S5)],
    /* 22 */ &[(0, VStep::S3a), (6, VStep::S9), (7, VStep::S6)],
    /* 23 */ &[(7, VStep::S7)],
    /* 24 */ &[(7, VStep::S8)],
    /* 25 */ &[(0, VStep::S3b), (7, VStep::S9)],
    /* 26 */ &[],
    /* 27 */ &[],
    /* 28 */ &[],
    /* 29 */ &[],
    /* 30 */ &[(0, VStep::S3c)],
    /* 31 */ &[(0, VStep::S4), (2, VStep::S1)],
];

/// What one SPC cycle of the DSP produced.
///
/// The timer flags are here rather than on `Apu` because the timers are
/// clocked BY the DSP: they are edges of the shared clock, and the DSP is
/// what knows where in the loop it is. `Apu` applies them — the DSP does
/// not reach up into the timers itself, which would invert the layering.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DspTick {
    /// The stereo sample, when the DAC completed one this cycle.
    pub sample: Option<(i16, i16)>,
    /// The 64 kHz stage-1 edge: T2. Cycles 0 and 16.
    pub tick_fast: bool,
    /// The 8 kHz stage-1 edge: T0 and T1. Cycle 0 of every fourth sample.
    pub tick_slow: bool,
}

/// The loop is 64 cycles long, not 32.
///
/// Everything except the KON/KOFF poll repeats at T+32; those two steps
/// run every OTHER sample, and the internal KON bits are not cleared
/// until 63 cycles after they are loaded. Modelling this as a 32-cycle
/// loop gets key-on behaviour right half the time, which is worse than
/// getting it wrong consistently because it looks like a race.
pub const LOOP_CYCLES: u16 = 64;

/// The eight-voice mixer.
#[derive(Debug, Clone)]
pub struct Dsp {
    pub voices: [Voice; 8],
    pub noise: Noise,
    pub echo: Echo,
    /// `$3D` NON — per-voice noise enable.
    pub noise_enable: u8,
    /// `$2D` PMON — per-voice pitch modulation by the previous voice.
    pub pitch_mod: u8,
    /// `$4D` EON — per-voice echo send.
    pub echo_enable: u8,
    /// Master volume, signed, per channel.
    pub main_vol_left: i8,
    pub main_vol_right: i8,

    /// The raw 128-byte register file.
    ///
    /// **This is the only way an SPC700 program can reach the DSP**: `$F2`
    /// selects a register and `$F3` reads or writes it. Before this
    /// existed, `Apu::write_register` had no `$F3` arm at all and its read
    /// arm was a literal `0`, so no game and no test ROM could program a
    /// single DSP register — blargg's `spc_dsp6.sfc` stalled forever on
    /// `Echo/basics` writing into the void (ticket W7-08).
    ///
    /// Hardware reads back what was written for almost every register, so
    /// this array is authoritative for reads and the decoded fields above
    /// are the view [`Dsp::mix`] actually runs on. Keeping both is a
    /// deliberate second copy, and the direction of truth is one-way:
    /// [`Dsp::write_register`] is the ONLY writer of the decoded fields
    /// from register data, so they cannot drift apart the way two
    /// independently-maintained sources would.
    ///
    /// The exceptions — registers whose read does NOT come from here —
    /// are listed on [`Dsp::read_register`].
    pub regs: [u8; REG_COUNT],
    /// `$5D` DIR — page of the sample directory in ARAM.
    pub dir: u8,
    /// `$7C` ENDX — per-voice "the sample hit its end block" flags. Set by
    /// the mixer, cleared by ANY write to `$7C` (hardware ignores the
    /// value written).
    pub endx: u8,

    // ---- the 64-cycle sample loop (ticket W7-08) ----
    /// Position in the loop, 0-63. See [`LOOP_CYCLES`].
    cycle: u16,
    /// The global counter that clocks every envelope and the noise LFSR.
    /// Counts DOWN from [`COUNTER_MAX`]; **initialised to 0, not to the
    /// maximum**, which the source document calls out explicitly.
    counter: u16,
    /// ENDX as the DSP is building it, before S7 makes it readable.
    endx_pending: u8,
    /// Per-voice OUTX/ENVX prepared at S6/S7, readable at S8/S9.
    ///
    /// **This pair of latches is what `spc_dsp6` "Failed 03" measures.**
    /// The ROM writes `$88` to ENVX and counts how many reads return it
    /// before the DSP overwrites it; that count is precisely the
    /// prepared-to-visible distance. With a single field per register the
    /// schedule can be perfect and the count still wrong.
    outx_pending: [u8; 8],
    envx_pending: [u8; 8],
    /// This sample's accumulators, reset at the top of the loop.
    acc: (i32, i32),
    /// Ticket W30-09: the same sum built from each voice's
    /// [`Voice::present`] sample. Only the DAC reads it, and only when
    /// [`Self::interpolation`] is not Gaussian; the echo send never does.
    acc_present: (i32, i32),
    /// Ticket W30-09: how voices are interpolated for the main mix. Not
    /// part of the saved state (it is a presentation choice, not
    /// machine state) and not a DSP register.
    pub interpolation: Interpolation,
    echo_send: (i32, i32),
    /// The DAC output latched at cycles 26 and 27.
    dac: (i16, i16),
    /// Ticket W30-09: the sample actually handed to the host — `dac` itself
    /// unless a non-Gaussian [`Interpolation`] is set, in which case the
    /// DAC value rebuilt from the presentation sum. `dac` stays the
    /// hardware value because it is saved state.
    dac_present: (i16, i16),
    /// The previous voice's output, for pitch modulation.
    prev_out: i16,
    /// The noise sample, regenerated at cycle 30.
    noise_out: i16,
    /// KON/KOFF as written by the CPU, and as latched at cycle 30.
    kon_written: u8,
    koff_written: u8,
    kon_internal: u8,
    koff_internal: u8,
    /// `$6C` FLG bits 0-4 — the noise generator's rate.
    noise_rate: u8,
    /// `$6C` FLG bit 6 — mute the amplifier.
    ///
    /// fullsnes ("SNES APU DSP Control Registers", `6Ch - FLG`): "6 Mute
    /// Amplifier (0=Normal, 1=Mute) (doesn't stop internal processing)".
    /// It zeroes only the DAC sample at cycles 26/27 — `acc`, `echo_send`
    /// and the echo write-back all keep running, which is why a game can
    /// mute the speaker output and still hear its echo tail resume the
    /// instant it unmutes.
    mute: bool,
    /// `$6C` FLG bit 7 — soft reset.
    ///
    /// fullsnes, same register: "7 Soft Reset (0=Normal, 1=KeyOff all
    /// voices, and set Envelopes=0)", and the "KON/KOFF Notes" section:
    /// "FLG bit 7, however, is polled every sample and polled for each
    /// voice... If FLG bit 7 or the KOFF bit for the channel is set,
    /// transition to the Release state. If FLG bit 7 is set, also set the
    /// envelope to 0." Unlike `koff_internal` (latched every OTHER
    /// sample from the CPU-written `$5C`), this is read LIVE every sample
    /// in `voice_step`'s `S3c` — the register value itself, not a copy
    /// polled on a delay, which is what "polled every sample" means as
    /// distinct from KON/KOFF's own polling cadence.
    ///
    /// **Missing entirely was a real bug, not a documentation gap** —
    /// found (register-poke trace of `$F2`/`$F3`, not ROM disassembly,
    /// NFR-011) while investigating why spc_dsp6.sfc's `Echo/echo calc`
    /// subtest fails at check `0x0A`: the ROM writes FLG `$E0` (soft
    /// reset + mute + echo-write-disable all set) between its
    /// per-channel coefficient sweeps, and this bit combination had NO
    /// effect at all before this fix. **This did NOT turn out to be
    /// check `0x0A`'s cause** — a separate trace confirmed `echo_send`
    /// is exactly zero at every `write_back` call across the whole ROM
    /// run, before and after this fix, so no voice was ever contributing
    /// a stray signal for soft reset to have silenced. The gap is real
    /// and cited regardless (see `docs/TESTING.md` section 5b for the
    /// full account of what was ruled out and what remains open).
    soft_reset: bool,
    /// Which of the four samples of the 8 kHz timer period this is.
    sample_in_four: u8,
}

/// The S-DSP has 128 registers, `$00`-`$7F`.
pub const REG_COUNT: usize = 128;

impl Default for Dsp {
    fn default() -> Self {
        Self::new()
    }
}

impl Dsp {
    #[must_use]
    pub fn new() -> Self {
        Self {
            voices: [Voice::default(); 8],
            noise: Noise::default(),
            echo: Echo::default(),
            noise_enable: 0,
            pitch_mod: 0,
            echo_enable: 0,
            main_vol_left: 0x7F,
            main_vol_right: 0x7F,
            regs: [0; REG_COUNT],
            dir: 0,
            endx: 0,
            cycle: 0,
            // "the counter is initialized to zero (not 0x77FF) on reset".
            counter: 0,
            endx_pending: 0,
            outx_pending: [0; 8],
            envx_pending: [0; 8],
            acc: (0, 0),
            acc_present: (0, 0),
            interpolation: Interpolation::Gaussian,
            echo_send: (0, 0),
            dac: (0, 0),
            dac_present: (0, 0),
            prev_out: 0,
            noise_out: 0,
            kon_written: 0,
            koff_written: 0,
            kon_internal: 0,
            koff_internal: 0,
            noise_rate: 0,
            // "The initial value on Reset is E0h" — bit 7 (soft reset)
            // and bit 6 (mute) both set, matching `Echo::write_disabled`
            // defaulting to `true` for the same byte's bit 5.
            mute: true,
            soft_reset: true,
            sample_in_four: 0,
        }
    }

    /// Read one DSP register (`$F3` with `$F2` selecting `addr`).
    ///
    /// Addresses are 7-bit: `$80`-`$FF` mirror `$00`-`$7F`, which is what
    /// the hardware does and what a program that leaves the high bit set
    /// depends on.
    ///
    /// **Everything reads back out of the register file**, including
    /// `$x8` ENVX and `$x9` OUTX — they are ordinary storage that the DSP
    /// overwrites on its own schedule, not computed-live values. `$7C`
    /// ENDX is the one value read from a field rather than the array,
    /// because its eight bits are per-voice flags the mixer maintains.
    ///
    /// The timing is the substance here, and it is what these reads are
    /// FOR. Each of the three becomes visible at its own cycle — ENDX at
    /// `S7`, OUTX at `S8`, ENVX at `S9` — one, two and three steps after
    /// the value was prepared. A program that writes ENVX and reads it
    /// back sees its own value until the DSP reaches that voice's `S9`,
    /// and how many reads fit in that window is exactly what blargg's
    /// `spc_dsp6` counts. See [`Dsp::tick`].
    #[must_use]
    pub fn read_register(&self, addr: u8) -> u8 {
        let a = addr & 0x7F;
        let voice = usize::from(a >> 4);
        match a & 0x0F {
            0xC if voice == 7 => self.endx,
            // **ENVX and OUTX read out of the register FILE, not from live
            // state** — they are ordinary storage that the DSP happens to
            // overwrite once per sample (see `Dsp::mix`).
            //
            // An earlier version computed them live and ignored writes, on
            // the reasoning that "returning the written value would be a
            // convincing lie". That reasoning was wrong, and blargg's
            // spc_dsp6 is what caught it: its very first check writes $88
            // to `$08` and reads it straight back. SNESdev is explicit —
            // "VxENVX is technically writable and not intended to be
            // written to. The S-DSP updates this register once per
            // sample." Between samples, a written value stands.
            _ => self.regs[usize::from(a)],
        }
    }

    /// Write one DSP register (`$F3` with `$F2` selecting `addr`).
    ///
    /// `aram` is now unused and kept only so the call sites — including
    /// `Apu`'s `$F3` arm — do not have to change shape.
    ///
    /// It used to be needed because key-on resolved the sample address
    /// here. **It no longer does, and that is a correctness fix, not a
    /// refactor:** `$x4` SRCN indexes the directory at `$5D` DIR, and
    /// hardware reads that directory during the voice's own `S3c`, one
    /// KON poll after the write. Resolving at write time used whatever
    /// DIR happened to hold at that instant, which is a stale value for
    /// any program that writes KON before DIR.
    pub fn write_register(&mut self, addr: u8, value: u8, _aram: &[u8]) {
        let a = addr & 0x7F;
        self.regs[usize::from(a)] = value;
        let voice = usize::from(a >> 4);
        let signed = value as i8;

        match a & 0x0F {
            0x0 => self.voices[voice].vol_left = signed,
            0x1 => self.voices[voice].vol_right = signed,
            // PITCH is 14 bits across two registers, so each write has to
            // preserve the other half rather than assume both arrive.
            0x2 => {
                let hi = self.voices[voice].pitch & 0x3F00;
                self.voices[voice].pitch = hi | u16::from(value);
            }
            0x3 => {
                let lo = self.voices[voice].pitch & 0x00FF;
                self.voices[voice].pitch = (u16::from(value & 0x3F) << 8) | lo;
            }
            0x4 => self.voices[voice].srcn = value,
            0x5 => {
                // ADSR1: bit 7 selects ADSR over GAIN, bits 4-6 decay,
                // bits 0-3 attack.
                let env = &mut self.voices[voice].envelope;
                env.adsr_enabled = value & 0x80 != 0;
                env.decay_rate = (value >> 4) & 0x07;
                env.attack_rate = value & 0x0F;
            }
            0x6 => {
                // ADSR2: bits 5-7 sustain LEVEL, bits 0-4 sustain RATE.
                let env = &mut self.voices[voice].envelope;
                env.sustain_level = (value >> 5) & 0x07;
                env.sustain_rate = value & 0x1F;
            }
            0x7 => self.voices[voice].envelope.gain = value,
            // ENVX and OUTX need no decode: they are storage. The write
            // already landed in `regs` above, which is what a read
            // returns until the next sample overwrites it.
            0x8 | 0x9 => {}
            // The eight FIR coefficients live one per voice row.
            0xF => self.echo.fir[voice] = signed,
            0xC => match voice {
                0 => self.main_vol_left = signed,
                1 => self.main_vol_right = signed,
                2 => self.echo.vol_left = signed,
                3 => self.echo.vol_right = signed,
                // **KON and KOFF are LATCHED, not acted on here.** The
                // DSP polls them at cycle 30 and each voice acts at its
                // own S3c "using previously loaded values", so a key-on
                // takes effect one poll later — and the poll runs every
                // OTHER sample. Keying on immediately was the old
                // behaviour and it made key-on look instantaneous, which
                // is precisely the timing these test ROMs measure.
                4 => self.kon_written = value,
                5 => self.koff_written = value,
                6 => {
                    // FLG. Bit 5 disables echo WRITES while still reading,
                    // which is how a game freezes an echo tail without
                    // clearing it. Bits 0-4 are the noise rate, read
                    // through the same counter table as the envelopes.
                    // Bit 6 (mute) and bit 7 (soft reset) are decoded here
                    // too but ACTED ON elsewhere: mute at the DAC stage
                    // (`Dsp::tick`, cycles 26/27) and soft reset every
                    // sample in `voice_step`'s `S3c` — see their doc
                    // comments on the `mute`/`soft_reset` fields for why
                    // a one-time decode here is not enough for either.
                    self.echo.write_disabled = value & 0x20 != 0;
                    self.noise_rate = value & 0x1F;
                    self.mute = value & 0x40 != 0;
                    self.soft_reset = value & 0x80 != 0;
                }
                // ENDX: hardware clears every flag on ANY write and
                // ignores the value, so this must not store `value`.
                // Both copies clear — the visible one and the one the
                // mixer is building — or the next S7 would restore it.
                _ => {
                    self.endx = 0;
                    self.endx_pending = 0;
                }
            },
            0xD => match voice {
                0 => self.echo.feedback = signed,
                2 => self.pitch_mod = value,
                3 => self.noise_enable = value,
                4 => self.echo_enable = value,
                5 => self.dir = value,
                6 => self.echo.base_page = value,
                7 => self.echo.delay = value,
                _ => {}
            },
            _ => {}
        }
    }

    /// Run one voice's step of the interleaved loop.
    ///
    /// A directory entry is four bytes — start address then loop address,
    /// both little-endian — at `DIR * $100 + SRCN * 4`, and `S3c` resolves
    /// it. The reads are bounds-checked against ARAM rather than trusted:
    /// `dir` and `srcn` are both fully program-controlled, and `DIR = $FF`
    /// with a high SRCN addresses past the end of a 64 KiB ARAM.
    ///
    /// The arithmetic for a voice's sample happens once, at `S3c`, where
    /// the document puts "Apply the volume envelope"; the steps around it
    /// place each REGISTER-VISIBLE event at its own cycle. That split is
    /// deliberate and is stated here rather than left to be inferred: the
    /// test suite this implements measures when values become readable,
    /// not when they are computed, so the visibility latches are modelled
    /// exactly and the internal ordering of the maths is not.
    fn voice_step(&mut self, v: usize, step: VStep, aram: &mut [u8]) {
        let bit = 1u8 << v;
        match step {
            // S1: load VxSRCN.
            VStep::S1 => self.voices[v].srcn = self.regs[v * 0x10 + 0x4],

            // S2: sample pointer (resolved at key-on), VxPITCHL, VxADSR1.
            // Those three are decoded eagerly by `write_register`, so
            // there is nothing to move here.
            VStep::S2 => {}

            // S3 for voices 1-7 is a single step; voice 0's is split.
            VStep::S3 => {
                self.voice_step(v, VStep::S3a, aram);
                self.voice_step(v, VStep::S3b, aram);
                self.voice_step(v, VStep::S3c, aram);
            }

            // S3a: load VxPITCHH, apply pitch modulation.
            VStep::S3a => {
                if v > 0 && self.pitch_mod & bit != 0 {
                    self.voices[v].pitch_bent =
                        Some(pmon_step(self.voices[v].pitch, self.prev_out));
                }
            }

            // S3b: load the BRR header and the first of the two bytes to
            // decode. Both happen inside `Voice::next_raw`, which S3c
            // drives.
            VStep::S3b => {}

            // S3c: FLG.7/KOFF/KON on the PREVIOUSLY loaded values, then
            // the envelope and this voice's output.
            //
            // **FLG bit 7 (soft reset) is read LIVE here, not through
            // `koff_internal`'s latch.** fullsnes ("KON/KOFF Notes"):
            // "FLG bit 7, however, is polled every sample and polled for
            // each voice" — unlike KON/KOFF, which are polled only every
            // OTHER sample via `kon_internal`/`koff_internal`. "If FLG
            // bit 7 or the KOFF bit for the channel is set, transition to
            // the Release state. If FLG bit 7 is set, also set the
            // envelope to 0" — so soft reset does strictly more than
            // `key_off` alone (which only changes `stage`, not `level`).
            VStep::S3c => {
                if self.soft_reset {
                    self.voices[v].key_off();
                    self.voices[v].envelope.level = 0;
                } else if self.koff_internal & bit != 0 {
                    self.voices[v].key_off();
                }
                let dir = usize::from(self.dir) * 256 + usize::from(self.voices[v].srcn) * 4;
                let rd = |i: usize| -> u16 {
                    let n = aram.len().max(1);
                    u16::from(aram[i % n]) | (u16::from(aram[(i + 1) % n]) << 8)
                };
                self.voices[v].loop_addr = rd(dir + 2);
                if self.kon_internal & bit != 0 {
                    self.voices[v].start = rd(dir);
                    self.voices[v].key_on();
                    // "If KON, ENDX.x will be cleared in step S7."
                    self.endx_pending &= !bit;
                }

                let use_noise = self.noise_enable & bit != 0;
                let saved = self.voices[v].pitch;
                if let Some(bent) = self.voices[v].pitch_bent.take() {
                    self.voices[v].pitch = bent;
                }
                let out = self.voices[v].next_output(
                    aram,
                    self.noise_out,
                    use_noise,
                    self.counter,
                    self.interpolation,
                );
                self.voices[v].pitch = saved;
                self.voices[v].last_output = out;
                // "This is the value used for modulating the next voice's
                // pitch, if applicable."
                self.prev_out = out;

                if self.voices[v].take_end() {
                    self.endx_pending |= bit;
                }
            }

            // S4: load and apply VxVOLL.
            VStep::S4 => {
                let s = i32::from(self.voices[v].last_output);
                let sl = (s * i32::from(self.voices[v].vol_left)) >> 7;
                self.acc.0 += sl;
                self.acc_present.0 +=
                    (i32::from(self.voices[v].present) * i32::from(self.voices[v].vol_left)) >> 7;
                if self.echo_enable & bit != 0 {
                    self.echo_send.0 += sl;
                }
            }

            // S5: load and apply VxVOLR; prepare the new ENDX.
            VStep::S5 => {
                let s = i32::from(self.voices[v].last_output);
                let sr = (s * i32::from(self.voices[v].vol_right)) >> 7;
                self.acc.1 += sr;
                self.acc_present.1 +=
                    (i32::from(self.voices[v].present) * i32::from(self.voices[v].vol_right)) >> 7;
                if self.echo_enable & bit != 0 {
                    self.echo_send.1 += sr;
                }
                // "The new ENDX.x value is prepared, and can be
                // overwritten. Reads will not see it yet."
            }

            // S6: prepare the new VxOUTX. Not readable yet.
            VStep::S6 => self.outx_pending[v] = (self.voices[v].last_output >> 7) as u8,

            // S7: ENDX becomes readable; prepare the new VxENVX.
            VStep::S7 => {
                self.endx = self.endx_pending;
                self.envx_pending[v] = (self.voices[v].envelope.level >> 4) as u8;
            }

            // S8: OUTX becomes readable.
            VStep::S8 => self.regs[v * 0x10 + 0x9] = self.outx_pending[v],

            // S9: ENVX becomes readable.
            VStep::S9 => self.regs[v * 0x10 + 0x8] = self.envx_pending[v],
        }
    }

    /// The voice sum the DAC scales by MVOL: the hardware accumulators, or
    /// the presentation ones when a non-Gaussian [`Interpolation`] is set
    /// (ticket W30-09).
    fn main_sum(&self) -> (i32, i32) {
        // (Gaussian: the hardware accumulators, as they always were.)
        if self.interpolation == Interpolation::Gaussian {
            self.acc
        } else {
            self.acc_present
        }
    }

    /// Advance the DSP by ONE SPC cycle.
    ///
    /// **This is the engine; [`Dsp::mix`] is a wrapper that runs 32 of
    /// them.** The order below is anomie's, cycle for cycle — see
    /// [`SCHEDULE`] for the voice interleave and the provenance note.
    ///
    /// Returns what this cycle produced: a stereo sample when the DAC
    /// output completed, and the SPC700 timer edges when the shared clock
    /// reached them.
    pub fn tick(&mut self, aram: &mut [u8]) -> DspTick {
        let c = self.cycle % 32;
        // The first half of the loop's 64 cycles; the KON/KOFF poll runs
        // only there, which is what "every other sample" means.
        let first_half = self.cycle < 32;

        if c == 31 {
            // The accumulators for the NEXT sample open here, because
            // voice 0's S4 lands on this cycle and belongs to it.
            self.acc = (0, 0);
            self.acc_present = (0, 0);
            self.echo_send = (0, 0);
        }

        for &(v, step) in SCHEDULE[usize::from(c)] {
            self.voice_step(usize::from(v), step, aram);
        }

        let mut out = DspTick::default();

        // **The SPC700 timers are clocked by the DSP, not alongside it.**
        // fullsnes: "The SPC and DSP chips are started via same /RESET and
        // clocked via same 2.048MHz signal, causing the SPC Timers to be
        // incremented in sync with DSP timings: at T1 and T17". Its `T1`
        // and `T17` are this table's cycles 0 and 16 — fullsnes numbers
        // the loop one higher throughout (its `T23` is the echo-left read
        // that anomie puts at 22), and the two agree once that constant
        // offset is applied. anomie states the same placement from the
        // other side: cycle 0 "Tick the SPC700 Stage 1 timers, always for
        // T2 and every 4 samples for T0 and T1", cycle 16 "Tick the
        // SPC700 Stage 1 timer for T2".
        //
        // The RATES were already right (128 cycles for T0/T1, 16 for T2).
        // What was wrong is that they ran on a free accumulator of
        // instruction cycles, so their PHASE against the DSP was
        // arbitrary — and a timer whose phase is arbitrary is exactly
        // what a read-vs-write test measures.
        if c == 0 {
            out.tick_fast = true;
            if self.sample_in_four == 0 {
                out.tick_slow = true;
            }
            self.sample_in_four = (self.sample_in_four + 1) % 4;
        } else if c == 16 {
            out.tick_fast = true;
        }

        match c {
            // "Apply ESA ... Load left channel sample from the echo
            // buffer. Load FFC0." The right sample and the remaining
            // coefficients follow at 23-25; this implementation reads all
            // of it here and the doc comment on `read_and_filter` says so.
            22 => {
                self.echo.read_and_filter(aram);
            }
            // "Load and apply MVOLL. Load and apply EVOLL. Output the
            // left sample to the DAC. Load and apply EFB."
            //
            // FLG bit 6 (mute) zeroes ONLY this DAC sample — fullsnes:
            // "if FLG.MUTE then sum = 0000h", applied after the MVOL/EVOL
            // sum quoted on `Dsp::mute`'s doc comment, and "(doesn't stop
            // internal processing)" on the register description itself.
            // `acc`/`echo_send`/the echo write-back all still ran this
            // cycle; only the value that would have reached the speaker
            // is replaced.
            26 => {
                let echo = i32::from(self.echo.out().0);
                let dac = |sum: i32, vol: i8| {
                    if self.mute {
                        0
                    } else {
                        (((sum * i32::from(vol)) >> 7) + echo).clamp(-0x8000, 0x7FFF) as i16
                    }
                };
                self.dac.0 = dac(self.acc.0, self.main_vol_left);
                self.dac_present.0 = dac(self.main_sum().0, self.main_vol_left);
            }
            // Same for the right channel, plus PMON.
            27 => {
                let echo = i32::from(self.echo.out().1);
                let dac = |sum: i32, vol: i8| {
                    if self.mute {
                        0
                    } else {
                        (((sum * i32::from(vol)) >> 7) + echo).clamp(-0x8000, 0x7FFF) as i16
                    }
                };
                self.dac.1 = dac(self.acc.1, self.main_vol_right);
                self.dac_present.1 = dac(self.main_sum().1, self.main_vol_right);
                out.sample = Some(if self.interpolation == Interpolation::Gaussian {
                    self.dac
                } else {
                    self.dac_present
                });
            }
            // "Load NON, EON, and DIR." Eagerly decoded on write.
            28 => {}
            29 => {
                // "Update global counter." It counts DOWN, wrapping at 0.
                self.counter = if self.counter == 0 {
                    COUNTER_MAX
                } else {
                    self.counter - 1
                };
                self.echo.write_back(
                    aram,
                    self.echo_send.0.clamp(-0x8000, 0x7FFF) as i16,
                    EchoChannel::Left,
                );
                // "Load EDL - if the current echo offset is 0, apply
                // EDL. Load ESA for future use." AFTER the write above,
                // which still belongs to the buffer being left behind.
                self.echo.latch();
                if first_half {
                    // "Clear internal KON bits for any channels keyed on
                    // in the previous 2 samples."
                    self.kon_internal = 0;
                }
            }
            30 => {
                self.echo.write_back(
                    aram,
                    self.echo_send.1.clamp(-0x8000, 0x7FFF) as i16,
                    EchoChannel::Right,
                );
                self.echo.advance();
                self.noise_out = self.noise.step_if(self.counter, self.noise_rate);
                if first_half {
                    // "Load KOFF and internal KON."
                    self.koff_internal = self.koff_written;
                    self.kon_internal = self.kon_written;
                    // fullsnes, "KON/KOFF Notes": KON "effectively takes effect
                    // 'on write', even though a non-zero value can be read
                    // back much later". The latch is consumed by the poll
                    // (the readable value lives on in `regs`); KOFF, by
                    // contrast, is a level and stays. Without this a
                    // standing KON value re-keys the voice every poll.
                    self.kon_written = 0;
                }
            }
            _ => {}
        }

        // Advances by exactly 1 on every path and wraps at a positive
        // constant, so the loop that drives it terminates (law 8).
        self.cycle = (self.cycle + 1) % LOOP_CYCLES;
        out
    }

    /// Produce one stereo sample by running 32 cycles of the loop.
    ///
    /// Kept as the sample-granular entry point the DSP unit tests drive.
    /// It is now a WRAPPER over [`Dsp::tick`] rather than a second
    /// implementation, so the two cannot drift: there is exactly one
    /// model of what a sample is.
    pub fn mix(&mut self, aram: &mut [u8]) -> (i16, i16) {
        let mut out = if self.interpolation == Interpolation::Gaussian {
            self.dac
        } else {
            self.dac_present
        };
        for _ in 0..32 {
            // Fixed trip count: terminates by construction (law 8).
            if let Some(s) = self.tick(aram).sample {
                out = s;
            }
        }
        out
    }

    /// Key on the voices selected by a `KON`-style bitmask.
    pub fn key_on(&mut self, mask: u8) {
        for (i, v) in self.voices.iter_mut().enumerate() {
            if mask & (1 << i) != 0 {
                v.key_on();
            }
        }
    }

    pub fn key_off(&mut self, mask: u8) {
        for (i, v) in self.voices.iter_mut().enumerate() {
            if mask & (1 << i) != 0 {
                v.key_off();
            }
        }
    }
}

impl EnvelopeStage {
    fn to_bits(self) -> u8 {
        match self {
            EnvelopeStage::Release => 0,
            EnvelopeStage::Attack => 1,
            EnvelopeStage::Decay => 2,
            EnvelopeStage::Sustain => 3,
        }
    }

    fn from_bits(v: u8) -> Result<Self, rf_core_api::StateError> {
        Ok(match v {
            0 => EnvelopeStage::Release,
            1 => EnvelopeStage::Attack,
            2 => EnvelopeStage::Decay,
            3 => EnvelopeStage::Sustain,
            other => {
                return Err(rf_core_api::StateError::Corrupt(format!(
                    "envelope stage {other} is not one of release/attack/decay/sustain"
                )))
            }
        })
    }
}

impl Dsp {
    /// Serialise the whole S-DSP (ticket W7-09).
    ///
    /// **The BRR decode cursor is state, not a cache.** `block`, `cursor`,
    /// `index`, `prev` and the four-sample `history` are where a voice is
    /// *inside* a compressed block; BRR is a delta format, so a restore
    /// that dropped `prev` would decode the next block against silence and
    /// produce a click, and one that dropped `history` would restart the
    /// Gaussian interpolator mid-note.
    ///
    /// The echo ring is saved as its own history plus the offset into it,
    /// for the same reason: it is a delay line, and its contents are
    /// audible for `delay` milliseconds after the restore.
    pub(crate) fn save(
        &self,
        o: &mut crate::state::StateOut,
    ) -> Result<(), rf_core_api::StateError> {
        for v in &self.voices {
            o.u16(v.start)?;
            o.u16(v.loop_addr)?;
            o.i8(v.vol_left)?;
            o.i8(v.vol_right)?;
            o.bool(v.keyed_on)?;
            o.u16(v.pitch)?;
            o.u8(v.envelope.stage.to_bits())?;
            o.i16(v.envelope.level)?;
            o.bool(v.envelope.adsr_enabled)?;
            o.u8(v.envelope.attack_rate)?;
            o.u8(v.envelope.decay_rate)?;
            o.u8(v.envelope.sustain_rate)?;
            o.u8(v.envelope.sustain_level)?;
            o.u8(v.envelope.gain)?;
            o.u16(v.pitch_counter)?;
            for h in v.history {
                o.i16(h)?;
            }
            o.u16(v.cursor)?;
            o.usize(v.index)?;
            match &v.block {
                None => o.bool(false)?,
                Some(b) => {
                    o.bool(true)?;
                    for s in b.samples {
                        o.i16(s)?;
                    }
                    o.bool(b.loops)?;
                    o.bool(b.end)?;
                }
            }
            for p in v.prev {
                o.i16(p)?;
            }
        }
        o.u16(self.noise.state)?;
        o.u8(self.echo.base_page)?;
        o.u8(self.echo.delay)?;
        o.i8(self.echo.feedback)?;
        for f in self.echo.fir {
            o.i8(f)?;
        }
        o.i8(self.echo.vol_left)?;
        o.i8(self.echo.vol_right)?;
        o.bool(self.echo.write_disabled)?;
        o.usize(self.echo.offset)?;
        for (l, r) in self.echo.history {
            o.i16(l)?;
            o.i16(r)?;
        }
        o.u8(self.noise_enable)?;
        o.u8(self.pitch_mod)?;
        o.u8(self.echo_enable)?;
        o.i8(self.main_vol_left)?;
        o.i8(self.main_vol_right)?;
        // **Mid-sample state, and it has to travel.** The DSP is now a
        // 64-cycle state machine, so a save taken between two cycles
        // resumes at the wrong point in the loop unless the position,
        // the global counter, the pending register latches and the
        // accumulators all come with it. Determinism is an invariant
        // here, not a nicety (ARCHITECTURE.md §3).
        o.u16(self.cycle)?;
        o.u16(self.counter)?;
        o.u8(self.endx_pending)?;
        for b in self.outx_pending {
            o.u8(b)?;
        }
        for b in self.envx_pending {
            o.u8(b)?;
        }
        o.u32(self.acc.0 as u32)?;
        o.u32(self.acc.1 as u32)?;
        o.u32(self.echo_send.0 as u32)?;
        o.u32(self.echo_send.1 as u32)?;
        o.i16(self.dac.0)?;
        o.i16(self.dac.1)?;
        o.i16(self.prev_out)?;
        o.i16(self.noise_out)?;
        o.u8(self.kon_written)?;
        o.u8(self.koff_written)?;
        o.u8(self.kon_internal)?;
        o.u8(self.koff_internal)?;
        o.u8(self.noise_rate)?;
        o.bool(self.mute)?;
        o.bool(self.soft_reset)?;
        o.u8(self.sample_in_four)?;
        o.usize(self.echo.at)?;
        o.i16(self.echo.last_fir.0)?;
        o.i16(self.echo.last_fir.1)?;
        o.u8(self.echo.esa_latched)?;
        o.usize(self.echo.len_latched)?;
        for v in &self.voices {
            o.i16(v.last_output)?;
            o.u8(v.srcn)?;
            match v.pitch_bent {
                None => o.bool(false)?,
                Some(b) => {
                    o.bool(true)?;
                    o.u16(b)?;
                }
            }
            o.i16(v.envelope.pre_clamp)?;
        }
        // The register file itself was never saved, which meant a
        // restored state read back zeros for every register a program
        // had written.
        for b in self.regs {
            o.u8(b)?;
        }
        o.u8(self.dir)?;
        o.u8(self.endx)
    }

    pub(crate) fn load(
        &mut self,
        i: &mut crate::state::StateIn,
    ) -> Result<(), rf_core_api::StateError> {
        for v in &mut self.voices {
            v.start = i.u16()?;
            v.loop_addr = i.u16()?;
            v.vol_left = i.i8()?;
            v.vol_right = i.i8()?;
            v.keyed_on = i.bool()?;
            v.pitch = i.u16()?;
            v.envelope.stage = EnvelopeStage::from_bits(i.u8()?)?;
            v.envelope.level = i.i16()?;
            v.envelope.adsr_enabled = i.bool()?;
            v.envelope.attack_rate = i.u8()?;
            v.envelope.decay_rate = i.u8()?;
            v.envelope.sustain_rate = i.u8()?;
            v.envelope.sustain_level = i.u8()?;
            v.envelope.gain = i.u8()?;
            v.pitch_counter = i.u16()?;
            for h in &mut v.history {
                *h = i.i16()?;
            }
            v.cursor = i.u16()?;
            v.index = i.usize()?;
            v.block = if i.bool()? {
                let mut samples = [0i16; 16];
                for s in &mut samples {
                    *s = i.i16()?;
                }
                Some(BrrBlock {
                    samples,
                    loops: i.bool()?,
                    end: i.bool()?,
                })
            } else {
                None
            };
            for p in &mut v.prev {
                *p = i.i16()?;
            }
            // Before W43-11 a voice went to its loop address at the end of
            // the block, so a state from then can still have that to do.
            if v.index >= BLOCK_LEFT {
                v.leave_block();
            }
        }
        self.noise.state = i.u16()?;
        self.echo.base_page = i.u8()?;
        self.echo.delay = i.u8()?;
        self.echo.feedback = i.i8()?;
        for f in &mut self.echo.fir {
            *f = i.i8()?;
        }
        self.echo.vol_left = i.i8()?;
        self.echo.vol_right = i.i8()?;
        self.echo.write_disabled = i.bool()?;
        self.echo.offset = i.usize()?;
        for h in &mut self.echo.history {
            *h = (i.i16()?, i.i16()?);
        }
        self.noise_enable = i.u8()?;
        self.pitch_mod = i.u8()?;
        self.echo_enable = i.u8()?;
        self.main_vol_left = i.i8()?;
        self.main_vol_right = i.i8()?;
        // Mirrors `save` exactly; see the note there on why mid-sample
        // state has to round-trip.
        self.cycle = i.u16()?;
        self.counter = i.u16()?;
        self.endx_pending = i.u8()?;
        for b in &mut self.outx_pending {
            *b = i.u8()?;
        }
        for b in &mut self.envx_pending {
            *b = i.u8()?;
        }
        self.acc = (i.u32()? as i32, i.u32()? as i32);
        self.echo_send = (i.u32()? as i32, i.u32()? as i32);
        self.dac = (i.i16()?, i.i16()?);
        self.prev_out = i.i16()?;
        self.noise_out = i.i16()?;
        self.kon_written = i.u8()?;
        self.koff_written = i.u8()?;
        self.kon_internal = i.u8()?;
        self.koff_internal = i.u8()?;
        self.noise_rate = i.u8()?;
        self.mute = i.bool()?;
        self.soft_reset = i.bool()?;
        self.sample_in_four = i.u8()?;
        self.echo.at = i.usize()?;
        self.echo.last_fir = (i.i16()?, i.i16()?);
        self.echo.esa_latched = i.u8()?;
        self.echo.len_latched = i.usize()?;
        for v in &mut self.voices {
            v.last_output = i.i16()?;
            v.srcn = i.u8()?;
            v.pitch_bent = if i.bool()? { Some(i.u16()?) } else { None };
            v.envelope.pre_clamp = i.i16()?;
        }
        for b in &mut self.regs {
            *b = i.u8()?;
        }
        self.dir = i.u8()?;
        self.endx = i.u8()?;
        Ok(())
    }
}
