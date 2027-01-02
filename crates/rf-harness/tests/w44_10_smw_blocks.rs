//! **W44-10: what each block of Super Mario World is, found by standing on it**
//! (ROM-gated, law 5; D-021: the game is played, its code is never read).
//!
//! The level's block map is work RAM the game itself looks at, so a block can
//! be tried out: put it in the air, let Mario fall on it at several places
//! across its width, then let him jump into it from below. Where he comes to
//! rest is the block's top at that place; whether the jump goes through says
//! if it is solid or a ledge. That he lands on a block at all proves the
//! layout of the map the recipe names. What it finds must be what the recipe's
//! `[[tile]]` rows say, block for block.
//!
//! ```text
//! cargo test --release -p rf-harness --test w44_10_smw_blocks -- --ignored --nocapture
//! ```

use std::io::Read as _;
use std::path::Path;

use rf_core_api::{
    CoreEvent, CoreSink, EmulatorCore, InputFrame, PpuPixel, StateError, StateReader, StateWriter,
};
use rf_snes::core::SnesCore;
use rf_snes::state::StateRegion;

mod smw_drive;

const FILE: &str = "Super Mario World (USA).zip";
const PLAYER_X: u32 = 0x94;
const PLAYER_Y: u32 = 0x96;
/// The block map: one byte per block here, the high byte a bank further on.
const MAP: u32 = 0xC800;
const COLS: u32 = 16;
const ROWS: u32 = 27;
/// Block ids that are tried.
const IDS: u32 = 0x200;
/// Where in the block he falls on it, dots from its left edge.
const AT: [u32; 4] = [1, 5, 10, 14];
/// Frames of a fall: enough to reach the bottom of the block.
const FALL: usize = 30;
/// Machines that try blocks side by side.
const PARTS: u32 = 8;
/// How far, in dots, a measured top may be from the recipe's straight line
/// (two blocks are a slope and a flat part).
const SLACK: f32 = 2.0;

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

#[derive(Default)]
struct Out(Vec<u8>);
impl StateWriter for Out {
    fn write_all(&mut self, buf: &[u8]) -> Result<(), StateError> {
        self.0.extend_from_slice(buf);
        Ok(())
    }
}
struct In<'a>(&'a [u8]);
impl StateReader for In<'_> {
    fn read_exact(&mut self, buf: &mut [u8]) -> Result<(), StateError> {
        let (now, rest) = self.0.split_at(buf.len());
        buf.copy_from_slice(now);
        self.0 = rest;
        Ok(())
    }
}

const REGIONS: [StateRegion; 9] = [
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

type Saved = Vec<Vec<u8>>;

fn save(core: &SnesCore) -> Saved {
    REGIONS
        .iter()
        .map(|r| {
            let mut out = Out::default();
            core.system().save_region(*r, &mut out).expect("saves");
            out.0
        })
        .collect()
}

/// A level with Mario standing in it, and a place in the air to put blocks.
struct Bench {
    core: SnesCore,
    saved: Saved,
    /// The cell under test.
    cell: (u32, u32),
    /// The block id of open air, and one the ground is made of.
    air: u16,
    ground: u16,
}

impl Bench {
    fn word(&self, a: u32) -> u32 {
        let w = &self.core.system().bus.wram;
        u32::from(w[a as usize]) | u32::from(w[a as usize + 1]) << 8
    }

    fn poke(&mut self, a: u32, v: u32) {
        let w = &mut self.core.system_mut().bus.wram;
        w[a as usize] = v as u8;
        w[a as usize + 1] = (v >> 8) as u8;
    }

    fn at((col, row): (u32, u32)) -> usize {
        (MAP + (col / COLS) * COLS * ROWS + row * COLS + col % COLS) as usize
    }

    fn block(&self, cell: (u32, u32)) -> u16 {
        let w = &self.core.system().bus.wram;
        u16::from(w[Self::at(cell)]) | u16::from(w[Self::at(cell) + 0x1_0000]) << 8
    }

    fn put(&mut self, cell: (u32, u32), id: u16) {
        let w = &mut self.core.system_mut().bus.wram;
        w[Self::at(cell)] = id as u8;
        w[Self::at(cell) + 0x1_0000] = (id >> 8) as u8;
    }

    fn frame(&mut self, pad: u16) {
        self.core.system_mut().bus.joypads.ports[0] = pad;
        self.core.run_frame(&InputFrame::empty(), &mut Null);
    }

    /// Back to Mario standing in the level, with open air round the cell.
    fn again(&mut self) {
        for (r, bytes) in REGIONS.iter().zip(&self.saved) {
            self.core
                .system_mut()
                .load_region(*r, &mut In(bytes))
                .expect("loads");
        }
        let (c, r) = self.cell;
        for col in c - 2..=c + 2 {
            for row in r - 4..=r + 5 {
                self.put((col, row), self.air);
            }
        }
    }

    /// Mario falls on the cell `dx` dots from its left edge: his feet, each
    /// frame, in dots from the cell's corner.
    fn fall(&mut self, id: u16, dx: u32) -> Vec<(i32, i32)> {
        self.again();
        let (c, r) = self.cell;
        self.put((c, r), id);
        self.poke(PLAYER_X, c * 16 + dx - 8);
        self.poke(PLAYER_Y, r * 16 - 32 - 3);
        (0..FALL)
            .map(|_| {
                self.frame(0);
                let feet = (self.word(PLAYER_X) + 8, self.word(PLAYER_Y) + 32);
                (
                    feet.0 as i32 - (c * 16) as i32,
                    feet.1 as i32 - (r * 16) as i32,
                )
            })
            .collect()
    }

    /// Where he first stands on it: dots from the cell's left and top edge.
    /// `None`: nothing holds him. `free` is the same fall through air. On a
    /// steep slope he does not come to rest but slides down along it.
    fn stands(&mut self, id: u16, dx: u32, free: &[(i32, i32)]) -> Option<(i32, i32)> {
        let path = self.fall(id, dx);
        let met = path.iter().zip(free).position(|(a, b)| a != b)?;
        let last = path[FALL - 1];
        let rests = path[FALL - 4..].iter().all(|p| *p == last);
        let slides = path[met..met + 4.min(FALL - met)]
            .iter()
            .all(|p| (p.0 - path[met].0).abs() == p.1 - path[met].1);
        let on_it = (0..16).contains(&path[met].1);
        ((rests || (slides && last.0 != path[met].0)) && on_it).then(|| path[met])
    }

    /// Whether a jump from below is stopped by the block.
    fn stops_a_jump(&mut self, id: u16) -> bool {
        self.again();
        let (c, r) = self.cell;
        self.put((c, r), id);
        for col in c - 1..=c + 1 {
            self.put((col, r + 3), self.ground);
        }
        self.poke(PLAYER_X, c * 16);
        self.poke(PLAYER_Y, (r + 3) * 16 - 32);
        self.frame(0);
        self.frame(0);
        let jump = smw_drive::mask(&[rf_input::SnesButton::B]);
        let top = (0..22)
            .map(|_| {
                self.frame(jump);
                self.word(PLAYER_Y)
            })
            .min()
            .expect("frames");
        // Small Mario's head is half way down his 32 dots.
        top + 16 + 4 >= (r + 1) * 16
    }
}

/// What one block is: the top at each of [`AT`], and whether it is solid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Found {
    top: [Option<(i32, i32)>; 4],
    solid: bool,
}

#[test]
#[ignore = "needs Super Mario World (USA) (RF_SCREENS_ROMS_DIR)"]
fn every_block_is_what_standing_on_it_says() {
    let Some(raw) = load_rom() else {
        println!("SKIP: {FILE} not found");
        return;
    };
    let mut core = SnesCore::load(&raw).expect("loads");
    core.reset(rf_core_api::ResetKind::Hard);
    for pad in smw_drive::level_pad(&raw) {
        core.system_mut().bus.joypads.ports[0] = pad;
        core.run_frame(&InputFrame::empty(), &mut Null);
    }
    let mut bench = Bench {
        core,
        saved: Vec::new(),
        cell: (0, 0),
        air: 0,
        ground: 0,
    };
    for _ in 0..90 {
        bench.frame(0);
    }
    let (x, y) = (bench.word(PLAYER_X), bench.word(PLAYER_Y));
    let (col, row) = ((x + 8) / 16, (y + 32) / 16);
    bench.saved = save(&bench.core);
    bench.air = bench.block((col, row - 1));
    bench.ground = bench.block((col, row));
    bench.cell = (col + 3, row - 6);
    println!(
        "Mario at ({x}, {y}): feet {} dots into cell ({col}, {row}); air {:#05x}, ground {:#05x}",
        (y + 32) % 16,
        bench.air,
        bench.ground
    );
    let (saved, cell, air, ground) = (bench.saved.clone(), bench.cell, bench.air, bench.ground);
    let found: Vec<Found> = std::thread::scope(|s| {
        let parts: Vec<_> = (0..PARTS)
            .map(|part| {
                let (raw, saved) = (&raw, saved.clone());
                s.spawn(move || {
                    let mut b = Bench {
                        core: SnesCore::load(raw).expect("loads"),
                        saved,
                        cell,
                        air,
                        ground,
                    };
                    let free = AT.map(|dx| b.fall(b.air, dx));
                    (0..IDS)
                        .filter(|id| id % PARTS == part)
                        .map(|id| {
                            let id = id as u16;
                            let mut top = [None; 4];
                            for (k, t) in top.iter_mut().enumerate() {
                                *t = b.stands(id, AT[k], &free[k]);
                            }
                            let solid = top.iter().any(Option::is_some) && b.stops_a_jump(id);
                            Found { top, solid }
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut parts: Vec<_> = parts
            .into_iter()
            .map(|p| p.join().expect("a part").into_iter())
            .collect();
        (0..IDS as usize)
            .map(|id| parts[id % PARTS as usize].next().expect("one each"))
            .collect()
    });
    let recipe = rf_profiles::load_recipe_file(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../profiles/snes/super-mario-world/recipe.toml"),
    )
    .expect("the recipe");
    let map = &recipe.tile_maps[0];
    assert_eq!(
        (map.address(17, 2), map.high),
        (
            Some(0x7E_0000 + Bench::at((17, 2)) as u32),
            Some(map.base + 0x1_0000)
        ),
        "the blocks were put where the recipe says the map is"
    );
    let mut held = 0;
    let mut wrong = Vec::new();
    for (id, f) in found.iter().enumerate() {
        let id = id as u32;
        let row = recipe
            .tiles
            .iter()
            .find(|t| (t.first..=t.last).contains(&id));
        let tops: Vec<(i32, i32)> = f.top.iter().flatten().copied().collect();
        let fits = match row {
            None => tops.is_empty(),
            Some(t) => {
                let [l, r] = t.surface.unwrap_or_default().map(f32::from);
                held += 1;
                tops.len() >= 2
                    && f.solid == (t.class == rf_rebuild::TileClass::Solid)
                    && tops.iter().all(|&(x, y)| {
                        let at = l + (r - l) * (x as f32 + 0.5) / 16.0;
                        (at - y as f32).abs() <= SLACK
                    })
            }
        };
        if !fits {
            wrong.push(format!(
                "{id:#05x}: {f:?}, recipe {:?}",
                row.map(|t| (t.class, t.surface))
            ));
        }
    }
    println!("{held} blocks hold him, {} do not", IDS - held);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
