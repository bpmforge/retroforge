//! **W44-04: the object list in the Super Mario World recipe, against the
//! picture** (ROM-gated, law 5).
//!
//! Plays Yoshi's Island 1 and asks of every slot the recipe's row calls active
//! whether the console shows a sprite where the row says the object is. The
//! same question 64 dots to the side is the control: a row that answered yes
//! to that as well would say nothing.
//!
//! ```text
//! cargo test --release -p rf-harness --test w44_04_smw_objects -- --ignored --nocapture
//! ```

use std::collections::{BTreeMap, VecDeque};
use std::io::Read as _;
use std::path::Path;

use rf_core_api::{CoreEvent, CoreSink, EmulatorCore, InputFrame, PpuPixel, ResetKind};
use rf_snes::core::SnesCore;

mod smw_drive;
use smw_drive::{level_pad, mask, IN_LEVEL, MODE};

const FILE: &str = "Super Mario World (USA).zip";
/// Frames of the level that are played.
const FRAMES: usize = 1_500;
/// How many frames the picture may lag behind the numbers.
const LAGS: usize = 3;

fn load_rom() -> Option<Vec<u8>> {
    let root = std::env::var("RF_SCREENS_ROMS_DIR")
        .unwrap_or_else(|_| "/Users/bmatthews/Games/Roms".to_string());
    let bytes = std::fs::read(Path::new(&root).join("snes").join(FILE)).ok()?;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).ok()?;
    let mut rom = Vec::new();
    archive.by_index(0).ok()?.read_to_end(&mut rom).ok()?;
    Some(rom)
}

struct Null;
impl CoreSink for Null {
    fn video_scanline(&mut self, _y: u16, _p: &[PpuPixel]) {}
    fn audio(&mut self, _s: &[i16]) {}
    fn event(&mut self, _e: CoreEvent) {}
}

/// An active slot: kind, and where on the picture it says it is.
type Live = (u8, i32, i32);

#[test]
#[ignore = "needs Super Mario World (USA) (RF_SCREENS_ROMS_DIR)"]
fn the_objects_of_the_recipe_stand_where_the_picture_has_sprites() {
    let Some(raw) = load_rom() else {
        println!("SKIP: {FILE} not found");
        return;
    };
    let recipe = rf_profiles::load_recipe_file(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../profiles/snes/super-mario-world/recipe.toml"),
    )
    .expect("recipe");
    let table = &recipe.object_tables[0];
    let camera = |name: &str| recipe.ram.iter().find(|r| r.name == name).unwrap().addr;
    let (cam_x, cam_y) = (camera("camera_x"), camera("camera_y"));
    let offsets = [
        table.x_lo,
        table.x_hi,
        table.y,
        table.y_hi,
        table.kind,
        table.state,
    ]
    .map(|o| table.base + o.expect("every column is named"));

    let mut core = SnesCore::load(&raw).expect("loads");
    core.reset(ResetKind::Hard);
    let frame = |core: &mut SnesCore, pad: u16| {
        core.system_mut().bus.joypads.ports[0] = pad;
        core.run_frame(&InputFrame::empty(), &mut Null);
    };
    for pad in level_pad(&raw) {
        frame(&mut core, pad);
    }
    use rf_input::SnesButton::{Right, B};
    let (run, jump) = (mask(&[Right]), mask(&[Right, B]));

    // (checked, a sprite is there, a sprite is 64 dots beside it), per lag.
    let mut score = [[0u32; 3]; LAGS];
    let mut kinds: BTreeMap<u8, u32> = BTreeMap::new();
    let mut past: VecDeque<Vec<Live>> = VecDeque::new();
    for f in 0..FRAMES {
        frame(&mut core, if f % 36 < 14 { jump } else { run });
        if core.peek(MODE) != IN_LEVEL {
            past.clear();
            continue;
        }
        let word = |a: u32| i32::from(core.peek(a)) | i32::from(core.peek(a + 1)) << 8;
        let (cx, cy) = (word(cam_x), word(cam_y));
        let live = (0..table.slots)
            .filter_map(|k| {
                let [x_lo, x_hi, y, y_hi, kind, state] =
                    offsets.map(|a| core.peek(a + k * table.stride));
                let at = |lo: u8, hi: u8| i32::from(lo) | i32::from(hi) << 8;
                (state != 0).then(|| (kind, at(x_lo, x_hi) - cx, at(y, y_hi) - cy))
            })
            // A little inside the edges: the game stops drawing an object there.
            .filter(|(_, x, y)| (8..232).contains(x) && (8..200).contains(y))
            .collect();
        past.push_front(live);
        past.truncate(LAGS);
        let sprites: Vec<(i32, i32)> = rf_snes::debug::decode_oam(&core.system().bus.ppu.oam)
            .into_iter()
            .filter(|s| s.y < 224 && (-16..256).contains(&s.x))
            .map(|s| (i32::from(s.x), i32::from(s.y)))
            .collect();
        let near = |x: i32, y: i32| {
            sprites
                .iter()
                .any(|(sx, sy)| (sx - x).abs() <= 8 && (-16..=8).contains(&(sy - y)))
        };
        for (lag, then) in past.iter().enumerate() {
            for (kind, x, y) in then {
                score[lag][0] += 1;
                score[lag][1] += u32::from(near(*x, *y));
                score[lag][2] += u32::from(near((x + 64) % 240, *y));
                if lag == 0 {
                    *kinds.entry(*kind).or_default() += 1;
                }
            }
        }
    }
    for (lag, [checked, there, beside]) in score.iter().enumerate() {
        println!("lag {lag}: {there} of {checked} on a sprite, {beside} beside it");
    }
    println!("kinds seen: {kinds:02x?}");
    let [checked, there, beside] = score[0];
    assert!(checked >= 500, "{checked} active slots on the picture");
    assert!(there * 100 >= checked * 95, "{there} of {checked}");
    assert!(beside * 3 < checked, "the control: {beside} of {checked}");
    assert!(kinds.len() >= 3, "{kinds:02x?}");
}
