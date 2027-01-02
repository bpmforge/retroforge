//! Shared by the W36-10 tests: the SMW Yoshi's Island 1 drive script (the
//! W36-08b/09 session) as pad words, and a few small helpers. Not a test.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use rf_core_api::{CoreEvent, CoreSink, InputFrame, PpuPixel};
use rf_input::SnesButton;

/// Only for the shared script constants.
#[allow(unused_imports)]
#[path = "../w33_07_common/mod.rs"]
pub mod discovery;

pub const SMW_FILE: &str = "Super Mario World (USA).zip";
pub const GAME_MODE: u32 = 0x7E_0100;
pub const IN_LEVEL: u8 = 0x14;
pub const PLAY_FRAMES: usize = 1500;

pub fn roms_root() -> String {
    std::env::var("RF_SCREENS_ROMS_DIR").unwrap_or_else(|_| "/Users/bmatthews/Games/Roms".into())
}

pub fn smw_path() -> Option<PathBuf> {
    let p = Path::new(&roms_root()).join("snes").join(SMW_FILE);
    p.exists().then_some(p)
}

/// `wN` idle N frames, `<buttons>N` hold N frames (`A B X Y S E U D L R`
/// joined by `+`).
pub fn frames_of(text: &str) -> Vec<u16> {
    let mut out = Vec::new();
    for tok in text.split_whitespace() {
        let (mask, n) = if let Some(n) = tok.strip_prefix('w') {
            (0u16, n.parse::<usize>().expect("wN"))
        } else {
            let split = tok.find(|c: char| c.is_ascii_digit()).expect("button+N");
            let (b, n) = tok.split_at(split);
            (button_mask(b), n.parse().expect("N"))
        };
        out.extend(std::iter::repeat_n(mask, n));
    }
    out
}

pub fn button_mask(buttons: &str) -> u16 {
    buttons.split('+').fold(0u16, |m, c| {
        let bit = match c {
            "A" => SnesButton::A.bit(),
            "B" => SnesButton::B.bit(),
            "X" => SnesButton::X.bit(),
            "Y" => SnesButton::Y.bit(),
            "S" => SnesButton::Start.bit(),
            "E" => SnesButton::Select.bit(),
            "U" => SnesButton::Up.bit(),
            "D" => SnesButton::Down.bit(),
            "L" => SnesButton::Left.bit(),
            "R" => SnesButton::Right.bit(),
            other => panic!("button {other}"),
        };
        m | (1 << bit)
    })
}

/// The W36-08/09 session: menus to the level, the play script, then
/// jump-and-run to `PLAY_FRAMES` level frames.
pub fn smw_session() -> Vec<u16> {
    let mut pad = discovery::smw_level_pad();
    let level_start = pad.len();
    pad.extend(frames_of(discovery::SMW_PLAY));
    let more = frames_of("R+B14 R22");
    while pad.len() < level_start + PLAY_FRAMES {
        pad.extend(&more);
    }
    pad
}

/// The pre-W37-00b frame-timed menu script. For `w36_10_rom_hacks` it is a fixed stimulus fed to hack
/// ROMs (other games on the same engine, for which the generic drive found no level), not a drive of
/// the base game; it stays as it was so the hooked-versus-plain counts compare the same run.
const SMW_FIXED_TO_LEVEL: &str = "w200 S6 w108 A6 w108 S6 w108 A6 w108 S6 w108 A6 w108 S6 w108 A6 w108 S6 w108 A6 w108 w300 A8 w408 A8 w200 R40 w20 L40 w20 R40 w20 L40 w20 R40 w20 L40 w20 R60 w20 R200 w300 L8 w158 A8 w158";

/// [`smw_session`] with the fixed frame-timed menu script (a stimulus for hack ROMs, see above).
pub fn smw_fixed_session() -> Vec<u16> {
    let mut pad = frames_of(SMW_FIXED_TO_LEVEL);
    let level_start = pad.len();
    pad.extend(frames_of(discovery::SMW_PLAY));
    let more = frames_of("R+B14 R22");
    while pad.len() < level_start + PLAY_FRAMES {
        pad.extend(&more);
    }
    pad
}

pub fn inputs(pad: &[u16]) -> Vec<InputFrame> {
    pad.iter()
        .map(|&mask| {
            let mut f = InputFrame::empty();
            f.ports[0] = mask;
            f
        })
        .collect()
}

pub struct Null;
impl CoreSink for Null {
    fn video_scanline(&mut self, _y: u16, _p: &[PpuPixel]) {}
    fn audio(&mut self, _s: &[i16]) {}
    fn event(&mut self, _e: CoreEvent) {}
}

/// Ticket W44-04: the object list row of the SMW recipe. Found and checked by
/// `crates/rf-harness/tests/w38_02_object_tables_smw.rs` and `w44_04_smw_objects.rs`.
pub fn smw_objects() -> rf_rebuild::ObjectTable {
    rf_rebuild::ObjectTable {
        name: "objects".into(),
        base: 0x7E_009E,
        slots: 12,
        stride: 1,
        x_lo: Some(0x46),
        x_hi: Some(0x1442),
        y: Some(0x3A),
        y_hi: Some(0x1436),
        kind: Some(0),
        state: Some(0x142A),
        source: SMW_OBJECTS_SOURCE.into(),
        grade: rf_rebuild::Grade::Observed,
    }
}

const SMW_OBJECTS_SOURCE: &str = "observed: the W38-02 finder on Yoshi's Island 1 (x, low y, state: 99% of the live slots match a sprite); y_hi is the only column that puts every live slot on the screen's rows (827 of 827); the columns lie 12 bytes apart; kind keeps one value while an object keeps its look and differs between looks";

/// Ticket W44-10: what the blocks of a level do, as (class, first, last, how far
/// below the block's top edge its surface lies at the left and right edge).
/// Found and checked by `crates/rf-harness/tests/w44_10_smw_blocks.rs`.
const SMW_BLOCKS: &[(rf_rebuild::TileClass, u32, u32, Option<[u8; 2]>)] = {
    use rf_rebuild::TileClass::{OneWay, Solid};
    &[
        (OneWay, 0x005, 0x005, Some([1, 1])),
        (Solid, 0x0EC, 0x0FB, None),
        (OneWay, 0x100, 0x110, None),
        (Solid, 0x112, 0x112, None),
        (Solid, 0x114, 0x114, None),
        (Solid, 0x117, 0x12E, None),
        (Solid, 0x12F, 0x12F, Some([1, 1])),
        (Solid, 0x130, 0x16D, None),
        (OneWay, 0x16E, 0x172, Some([16, 12])),
        (OneWay, 0x173, 0x177, Some([12, 8])),
        (OneWay, 0x178, 0x17C, Some([8, 4])),
        (OneWay, 0x17D, 0x181, Some([4, 0])),
        (OneWay, 0x182, 0x186, Some([0, 4])),
        (OneWay, 0x187, 0x18B, Some([4, 8])),
        (OneWay, 0x18C, 0x190, Some([8, 12])),
        (OneWay, 0x191, 0x195, Some([12, 16])),
        (OneWay, 0x196, 0x19A, Some([16, 8])),
        (OneWay, 0x19B, 0x19F, Some([8, 0])),
        (OneWay, 0x1A0, 0x1A4, Some([0, 8])),
        (OneWay, 0x1A5, 0x1A9, Some([8, 16])),
        (OneWay, 0x1AA, 0x1AE, Some([16, 0])),
        (OneWay, 0x1AF, 0x1B3, Some([0, 16])),
        (OneWay, 0x1B4, 0x1B4, Some([16, 0])),
        (OneWay, 0x1B5, 0x1B5, Some([0, 16])),
        (OneWay, 0x1B6, 0x1B6, Some([5, 0])),
        (OneWay, 0x1B7, 0x1B7, Some([0, 5])),
        (OneWay, 0x1B8, 0x1B9, Some([4, 0])),
        (OneWay, 0x1BA, 0x1BB, Some([0, 4])),
        (OneWay, 0x1BC, 0x1BD, Some([8, 0])),
        (OneWay, 0x1BE, 0x1BF, Some([0, 8])),
        (OneWay, 0x1C0, 0x1C1, Some([16, 0])),
        (OneWay, 0x1C2, 0x1C3, Some([0, 16])),
        (OneWay, 0x1C4, 0x1C4, Some([16, 0])),
        (OneWay, 0x1C5, 0x1C6, Some([0, 16])),
        (OneWay, 0x1C7, 0x1C7, Some([16, 0])),
        (OneWay, 0x1CE, 0x1CE, Some([16, 0])),
        (OneWay, 0x1CF, 0x1D0, Some([0, 16])),
        (OneWay, 0x1D1, 0x1D1, Some([16, 0])),
        (OneWay, 0x1D2, 0x1D2, Some([16, 8])),
        (OneWay, 0x1D3, 0x1D3, Some([8, 0])),
        (OneWay, 0x1D4, 0x1D4, Some([0, 8])),
        (OneWay, 0x1D5, 0x1D5, Some([8, 16])),
        (OneWay, 0x1D6, 0x1D6, Some([16, 0])),
        (OneWay, 0x1D7, 0x1D7, Some([0, 16])),
        (OneWay, 0x1FB, 0x1FF, Some([1, 1])),
    ]
};

pub fn smw_blocks() -> Vec<rf_rebuild::TileSemantics> {
    SMW_BLOCKS
        .iter()
        .map(|&(class, first, last, surface)| rf_rebuild::TileSemantics {
            class,
            first,
            last,
            layer: None,
            tileset: None,
            surface,
            source: "observed: the block was put in the air, Mario fell on it at four places and jumped into it from below (W44-10)".into(),
            grade: rf_rebuild::Grade::Observed,
        })
        .collect()
}

/// Ticket W44-10: where the running level's blocks are.
pub fn smw_level_map() -> rf_rebuild::TileMap {
    rf_rebuild::TileMap {
        name: "blocks".into(),
        base: 0x7E_C800,
        high: Some(0x7F_C800),
        tile_px: 16,
        cols: 16,
        rows: 27,
        screens: 32,
        source: "observed: a block id written at a place of this map holds Mario at that place of the level (W44-10, horizontal levels)".into(),
        grade: rf_rebuild::Grade::Observed,
    }
}

/// RAM meaning rows for the SMW recipe: (addr, width, name, where from). Every
/// address is one the SMW profile already records as observed.
pub const SMW_RAM: &[(u32, u8, &str, &str)] = &[
    (0x7E_0100, 1, "game_mode", "profile.toml [[scout.addr]] start_when: stepped 0x00..0x13 through boot, menus and the level load, held 0x14 in a level, 0x0e on the map"),
    (0x7E_0014, 1, "tick_counter", "profile.toml [[memory_map]] tick_counter: +1 on every in-level frame"),
    (0x7E_001A, 2, "camera_x", "profile.toml [camera] x; [[scout.addr]] camera_x: equals BG1HOFS"),
    (0x7E_001C, 2, "camera_y", "profile.toml [camera] y"),
    (0x7E_0094, 2, "player_x", "profile.toml [[scout.addr]] player_x: poking it moves Mario"),
    (0x7E_0096, 2, "player_y", "profile.toml [[scout.addr]] player_y"),
    (0x7E_0071, 1, "player_state", "profile.toml [[scout.addr]] start_when: 0 walking, 9 hit"),
    (0x7E_0057, 1, "level_id", "profile.toml [[scene.level_id]]: 0 on the title and map, non-zero in a level"),
    (0x7E_0DBE, 1, "lives", "profile.toml [[memory_map]] lives (minus one)"),
    (0x7E_0DBF, 1, "coins", "profile.toml [[memory_map]] coins"),
    (0x7E_0F25, 3, "timer_digits", "profile.toml [[memory_map]] timer_digits"),
];
