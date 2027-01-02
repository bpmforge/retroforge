//! Plays a local SNES library here and in a reference emulator and compares
//! the pictures (ticket W43-05).
//!
//! ```text
//! RF_ROM_LIBRARY=~/Games/Roms/snes \
//!   cargo test --release -p rf-harness --test snes_library_check -- --ignored --nocapture
//! ```
//!
//! Each game runs for 3,000 frames with the same pad script in both, and is
//! compared at five of them. The score is how far the worst part of the worst
//! picture is from anything the other emulator showed half a second around
//! those frames: 0 is equal, and above [`LIMIT`] a person should look. It says
//! where to look, not that a game is wrong: games with a random start differ
//! from themselves.
//!
//! The reference is Mesen, run as a black box with a script (D-018). It fills
//! RAM with random values at every start, and a game may take Start only on
//! every second or third frame, so a game above the limit is compared with up
//! to [`TRIES`] reference runs that press Start a frame later each.
//!
//! Everything it writes goes to `roms/library-check/`, which git ignores (law
//! 5): `reference/` (kept, so only the first run is slow), `ours/`, `look/`
//! (reference above, ours below, for each game above the limit) and
//! `results.tsv`. The test fails if a game got worse since the last run.
//!
//! Other settings: `RF_REFERENCE_EMULATOR` (default `~/.local/bin/mesen`),
//! `RF_CHECK_ONLY` (part of a name: checks those games and leaves
//! `results.tsv` alone), `RF_CHECK_JOBS` (default 4). It skips when the
//! library or the reference emulator is missing.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use rf_core_api::{EmulatorCore as _, Step};
use rf_renderer::FrameBuffer;

/// The frames that are compared.
const MARKS: [u32; 5] = [600, 1200, 1800, 2400, 3000];
/// Pictures taken around each mark, every [`STEP`] frames, and which of them
/// is the mark's own. A fade or a flashing colour is a few frames early or
/// late in one of the emulators, and that is no difference worth a look.
const NEAR: usize = 20;
const STEP: u32 = 3;
const MIDDLE: usize = NEAR / 2;
/// Above this score a person should look at the pictures.
const LIMIT: f32 = 20.0;
/// A game got worse if its score rose by more than this, to above [`LIMIT`].
const NOISE: f32 = 5.0;
/// Reference runs a game gets before it counts as different.
const TRIES: usize = 3;
/// Wall-clock cap for one run of one game, in either emulator. Wide, so that a busy machine does
/// not turn a slow run into a missing game.
const TIMEOUT: Duration = Duration::from_mins(10);

const WIDTH: usize = 256;
const HEIGHT: usize = 224;
/// Pictures are compared as cells of 4x4 dots, in blocks of 8x8 cells.
const CELLS: (usize, usize) = (WIDTH / 4, HEIGHT / 4);
const BLOCK: usize = 8;
/// The worst blocks of a picture that make up its score.
const WORST: usize = 6;

/// Presses Start for 6 frames in every 400 after frame 600.
const SCRIPT: &str = r"
local shots, n, idx = {SHOTS}, 0, 1
emu.addEventCallback(function()
  local g = n - DELAY
  emu.setInput({start = g > 600 and g % 400 < 6}, 0)
end, emu.eventType.inputPolled)
emu.addEventCallback(function()
  n = n + 1
  if n == shots[idx] then
    print('SHOT ' .. emu.takeScreenshot():gsub('.', function(c) return string.format('%02x', c:byte()) end))
    idx = idx + 1
    if idx > #shots then emu.stop(0) end
  end
end, emu.eventType.startFrame)
";

// --- Pictures ---------------------------------------------------------------

/// Every frame a picture is taken at, in order.
fn shots() -> Vec<u32> {
    MARKS
        .iter()
        .flat_map(|mark| (0..NEAR as u32).map(move |k| mark - MIDDLE as u32 * STEP + k * STEP))
        .collect()
}

/// A run's pictures in one image: the marks side by side in full size, and
/// under them a row of small ones for each mark, one dot per cell.
struct Strip(image::RgbImage);

/// A small picture: the mean colour of every cell.
type Cells = Vec<[f32; 3]>;

impl Strip {
    fn new() -> Self {
        Self(image::RgbImage::new(
            (WIDTH * MARKS.len()) as u32,
            (HEIGHT + CELLS.1 * MARKS.len()) as u32,
        ))
    }

    /// Add picture `shot` of [`shots`], of any size.
    fn set(&mut self, shot: usize, picture: &image::RgbImage) {
        let (mark, near) = (shot / NEAR, shot % NEAR);
        let mut put = |(w, h): (usize, usize), x: usize, y: usize| {
            let small = image::imageops::thumbnail(picture, w as u32, h as u32);
            image::imageops::replace(&mut self.0, &small, x as i64, y as i64);
        };
        put(CELLS, near * CELLS.0, HEIGHT + mark * CELLS.1);
        if near == MIDDLE {
            put((WIDTH, HEIGHT), mark * WIDTH, 0);
        }
    }

    fn open(path: &Path) -> Option<Self> {
        let picture = image::open(path).ok()?.into_rgb8();
        (picture.dimensions() == Self::new().0.dimensions()).then_some(Self(picture))
    }

    /// The full-size pictures.
    fn marks(&self) -> image::RgbImage {
        image::imageops::crop_imm(&self.0, 0, 0, self.0.width(), HEIGHT as u32).to_image()
    }

    fn cells(&self, shot: usize) -> Cells {
        let (left, top) = (shot % NEAR * CELLS.0, HEIGHT + shot / NEAR * CELLS.1);
        (0..CELLS.0 * CELLS.1)
            .map(|i| {
                let (x, y) = (left + i % CELLS.0, top + i / CELLS.0);
                self.0.get_pixel(x as u32, y as u32).0.map(f32::from)
            })
            .collect()
    }
}

/// How far apart two pictures are in the blocks where they differ most, so
/// that a missing sprite counts as much as a wrong background.
fn distance(a: &Cells, b: &Cells) -> f32 {
    let mut blocks = vec![0.0; (CELLS.0 / BLOCK) * (CELLS.1 / BLOCK)];
    for (i, (a, b)) in a.iter().zip(b).enumerate() {
        let (x, y) = (i % CELLS.0, i / CELLS.0);
        let apart: f32 = a.iter().zip(b).map(|(a, b)| (a - b).abs()).sum();
        blocks[y / BLOCK * (CELLS.0 / BLOCK) + x / BLOCK] += apart;
    }
    blocks.sort_by(|a, b| b.total_cmp(a));
    blocks[..WORST].iter().sum::<f32>() / (WORST * BLOCK * BLOCK * 3) as f32
}

/// The picture at each mark against its best match on the other side, from
/// any mark: a demo may start earlier or later.
fn score(ours: &Strip, reference: &Strip) -> f32 {
    let cells = |s: &Strip| -> Vec<Cells> { (0..NEAR * MARKS.len()).map(|i| s.cells(i)).collect() };
    let (a, b) = (cells(ours), cells(reference));
    let worst = |from: &[Cells], to: &[Cells]| {
        from.iter()
            .skip(MIDDLE)
            .step_by(NEAR)
            .map(|x| to.iter().map(|y| distance(x, y)).fold(f32::MAX, f32::min))
            .fold(0.0, f32::max)
    };
    worst(&a, &b).max(worst(&b, &a))
}

// --- Results ----------------------------------------------------------------

/// A game's score, or `None` if it did not run to the end here.
type Results = BTreeMap<String, Option<f32>>;

fn to_text(results: &Results) -> String {
    results
        .iter()
        .map(|(name, score)| match score {
            Some(score) => format!("{score:.1}\t{name}\n"),
            None => format!("failed\t{name}\n"),
        })
        .collect()
}

fn from_text(text: &str) -> Results {
    text.lines()
        .filter_map(|line| line.split_once('\t'))
        .map(|(score, name)| (name.to_owned(), score.parse().ok()))
        .collect()
}

/// The games that got worse, with a line for each.
fn got_worse(before: &Results, now: &Results) -> Vec<String> {
    now.iter()
        .filter_map(|(name, &now)| {
            let before = *before.get(name)?;
            let worse = match (before, now) {
                (Some(before), Some(now)) => now > LIMIT && now > before + NOISE,
                (before, None) => before.is_some(),
                (None, Some(_)) => false,
            };
            worse.then(|| format!("{name}: {before:?} -> {now:?}"))
        })
        .collect()
}

// --- Playing ----------------------------------------------------------------

/// The cartridge in a `.zip` or a bare file.
fn rom_bytes(path: &Path) -> Option<Vec<u8>> {
    let raw = std::fs::read(path).ok()?;
    if !raw.starts_with(b"PK\x03\x04") {
        return Some(raw);
    }
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(raw)).ok()?;
    (0..archive.len()).find_map(|index| {
        let file = archive.by_index(index).ok()?;
        let mut rom = Vec::new();
        file.take(64 << 20).read_to_end(&mut rom).ok()?;
        rf_cart::Cartridge::load(&rom).is_ok().then_some(rom)
    })
}

/// Wait for `child` until [`TIMEOUT`]; did it end well?
fn finish(child: std::io::Result<std::process::Child>) -> bool {
    let Ok(mut child) = child else {
        return false;
    };
    let deadline = Instant::now() + TIMEOUT;
    // Ends at the deadline whatever the child does (law 8).
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return status.success(),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// Plays the one game it is given. A process of its own, so that a hang or a
/// crash costs one game and not the check.
#[test]
#[ignore = "child half of the library check, which starts it"]
fn play_one() {
    let (Ok(rom), Ok(out)) = (std::env::var("RF_CHECK_ROM"), std::env::var("RF_CHECK_OUT")) else {
        eprintln!("SKIP: started by snes_library_check");
        return;
    };
    let rom = rom_bytes(Path::new(&rom)).expect("a cartridge");
    let mut core = rf_snes::core::SnesCore::load(&rom).expect("a cartridge this build runs");
    let mut frame = FrameBuffer::with_size(WIDTH, HEIGHT);
    let mut strip = Strip::new();
    let shots = shots();
    for n in 0..shots[shots.len() - 1] {
        core.system_mut().bus.joypads.ports[0] = if n > 600 && n % 400 < 6 { 0x1000 } else { 0 };
        core.step(Step::Frame, &mut frame);
        if let Ok(shot) = shots.binary_search(&(n + 1)) {
            let rgba = frame.rgba();
            let picture = image::RgbImage::from_fn(WIDTH as u32, HEIGHT as u32, |x, y| {
                let i = (y as usize * WIDTH + x as usize) * 4;
                image::Rgb([rgba[i], rgba[i + 1], rgba[i + 2]])
            });
            strip.set(shot, &picture);
        }
    }
    strip.0.save(out).expect("the pictures are written");
}

struct Check {
    emulator: PathBuf,
    dir: PathBuf,
}

impl Check {
    fn ours(&self, game: &Path, name: &str) -> Option<Strip> {
        let out = self.dir.join("ours").join(format!("{name}.png"));
        let _ = std::fs::remove_file(&out);
        let exe = std::env::current_exe().ok()?;
        let child = Command::new(exe)
            .args(["--exact", "play_one", "--ignored"])
            .env("RF_CHECK_ROM", game)
            .env("RF_CHECK_OUT", &out)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        finish(child).then(|| Strip::open(&out)).flatten()
    }

    /// The reference's pictures with Start pressed `delay` frames later.
    fn reference(&self, game: &Path, name: &str, delay: usize) -> Option<Strip> {
        let out = self
            .dir
            .join("reference")
            .join(format!("{name}.{delay}.png"));
        if let Some(strip) = Strip::open(&out) {
            return Some(strip);
        }
        // Mesen keeps battery files by the cartridge's file name. A name it
        // has never seen gives the game's first start.
        static RUN: AtomicUsize = AtomicUsize::new(0);
        let run = RUN.fetch_add(1, Ordering::Relaxed);
        let stem = format!("rf-check-{}-{run}", std::process::id());
        let work = self.dir.join(&stem);
        let strip = self.play_reference(game, &work, &stem, delay);
        let _ = std::fs::remove_dir_all(&work);
        if let Some(home) = std::env::var_os("HOME") {
            let saves = Path::new(&home).join("Library/Application Support/Mesen2/Saves");
            let _ = std::fs::remove_file(saves.join(format!("{stem}.srm")));
        }
        let strip = strip?;
        strip.0.save(out).ok()?;
        Some(strip)
    }

    fn play_reference(&self, game: &Path, work: &Path, stem: &str, delay: usize) -> Option<Strip> {
        std::fs::create_dir_all(work).ok()?;
        let (rom, script, log) = (
            work.join(format!("{stem}.sfc")),
            work.join("check.lua"),
            work.join("log.txt"),
        );
        std::fs::write(&rom, rom_bytes(game)?).ok()?;
        let shots = shots();
        let list: Vec<String> = shots.iter().map(u32::to_string).collect();
        let lua = SCRIPT
            .replace("DELAY", &delay.to_string())
            .replace("SHOTS", &list.join(","));
        std::fs::write(&script, lua).ok()?;
        let child = Command::new(&self.emulator)
            .arg("--testrunner")
            .arg("--snes.port1.type=SnesController")
            .args([&rom, &script])
            .stdout(std::fs::File::create(&log).ok()?)
            .stderr(Stdio::null())
            .spawn();
        if !finish(child) {
            return None;
        }
        let mut strip = Strip::new();
        let log = std::fs::read(&log).ok()?;
        let taken: Vec<_> = log
            .split(|&b| b == b'\n')
            .filter_map(|line| line.strip_prefix(b"SHOT "))
            .collect();
        if taken.len() != shots.len() {
            return None;
        }
        for (index, shot) in taken.into_iter().enumerate() {
            let hex = std::str::from_utf8(shot).ok()?.split_whitespace().next()?;
            let png: Option<Vec<u8>> = (0..hex.len() / 2)
                .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok())
                .collect();
            strip.set(index, &image::load_from_memory(&png?).ok()?.into_rgb8());
        }
        Some(strip)
    }

    /// The game's score, `None` if it fails here, or why it has none.
    fn check(&self, game: &Path, name: &str) -> Result<Option<f32>, &'static str> {
        let look = self.dir.join("look").join(format!("{name}.png"));
        let _ = std::fs::remove_file(&look);
        let Some(ours) = self.ours(game, name) else {
            return Ok(None);
        };
        let mut best: Option<(f32, Strip)> = None;
        for delay in 0..TRIES {
            let Some(reference) = self.reference(game, name, delay) else {
                continue;
            };
            let score = score(&ours, &reference);
            if best.as_ref().is_none_or(|(least, _)| score < *least) {
                best = Some((score, reference));
            }
            if score <= LIMIT {
                break;
            }
        }
        let (score, reference) = best.ok_or("the reference emulator did not play it")?;
        if score > LIMIT {
            let (above, below) = (reference.marks(), ours.marks());
            let (w, h) = above.dimensions();
            let mut both = image::RgbImage::new(w, h * 2);
            image::imageops::replace(&mut both, &above, 0, 0);
            image::imageops::replace(&mut both, &below, 0, i64::from(h));
            let _ = both.save(look);
        }
        Ok(Some(score))
    }
}

#[test]
#[ignore = "local: plays a real SNES library here and in the reference emulator"]
fn snes_library_check() {
    let Ok(library) = std::env::var("RF_ROM_LIBRARY") else {
        eprintln!("SKIP: set RF_ROM_LIBRARY to a directory of SNES cartridges");
        return;
    };
    let emulator = std::env::var_os("RF_REFERENCE_EMULATOR").map_or_else(
        || {
            let home = std::env::var_os("HOME").unwrap_or_default();
            Path::new(&home).join(".local/bin/mesen")
        },
        PathBuf::from,
    );
    if !emulator.exists() {
        eprintln!("SKIP: no reference emulator at RF_REFERENCE_EMULATOR");
        return;
    }
    let only = std::env::var("RF_CHECK_ONLY").ok();
    let mut games: Vec<(String, PathBuf)> = library
        .split(':')
        .filter_map(|dir| std::fs::read_dir(dir).ok())
        .flat_map(|entries| entries.flatten().map(|entry| entry.path()))
        .filter(|path| {
            matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("zip" | "sfc" | "smc" | "fig")
            )
        })
        .filter_map(|path| Some((path.file_stem()?.to_str()?.to_owned(), path)))
        .filter(|(name, _)| only.as_ref().is_none_or(|only| name.contains(only)))
        .collect();
    games.sort();
    assert!(!games.is_empty(), "no games: nothing was checked");

    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../roms/library-check");
    for part in ["reference", "ours", "look"] {
        std::fs::create_dir_all(dir.join(part)).expect("roms/library-check can be written");
    }
    let jobs = std::env::var("RF_CHECK_JOBS")
        .ok()
        .and_then(|jobs| jobs.parse().ok())
        .unwrap_or(4);
    let check = Check { emulator, dir };
    let results = Mutex::new(Results::new());
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..jobs {
            scope.spawn(|| {
                // Each turn takes the next game; there are finitely many.
                while let Some((name, game)) = games.get(next.fetch_add(1, Ordering::Relaxed)) {
                    match check.check(game, name) {
                        Ok(score) => {
                            if score.is_none_or(|score| score > LIMIT) {
                                println!("{}", to_text(&[(name.clone(), score)].into()).trim());
                            }
                            results.lock().unwrap().insert(name.clone(), score);
                        }
                        Err(why) => println!("left out\t{name}: {why}"),
                    }
                }
            });
        }
    });

    let results = results.into_inner().unwrap();
    let over = |r: &&Option<f32>| r.is_none_or(|score| score > LIMIT);
    println!(
        "{} of {} games compared, {} to look at, in {}",
        results.len(),
        games.len(),
        results.values().filter(over).count(),
        check.dir.join("look").display()
    );
    let file = check.dir.join("results.tsv");
    let before = from_text(&std::fs::read_to_string(&file).unwrap_or_default());
    if only.is_none() {
        std::fs::write(file, to_text(&results)).expect("the results are written");
    }
    let worse = got_worse(&before, &results);
    assert!(
        worse.is_empty(),
        "worse than last time:\n{}",
        worse.join("\n")
    );
}

// --- The comparison itself ---------------------------------------------------

/// Plain pictures of these shades around the five marks, each with a light
/// square at `at`.
fn strip(shades: [u8; 5], at: Option<(u32, u32)>) -> Strip {
    let mut strip = Strip::new();
    for shot in 0..NEAR * MARKS.len() {
        let shade = shades[shot / NEAR];
        let picture = image::RgbImage::from_fn(WIDTH as u32, HEIGHT as u32, |x, y| {
            let light = at.is_some_and(|(sx, sy)| x.abs_diff(sx) < 24 && y.abs_diff(sy) < 24);
            image::Rgb([if light { 255 } else { shade }; 3])
        });
        strip.set(shot, &picture);
    }
    strip
}

#[test]
fn equal_pictures_score_nothing_in_any_order() {
    let a = strip([0, 50, 100, 150, 200], None);
    assert_eq!(score(&a, &strip([0, 50, 100, 150, 200], None)), 0.0);
    assert_eq!(score(&a, &strip([200, 0, 50, 100, 150], None)), 0.0);
}

#[test]
fn a_picture_a_few_frames_later_is_the_same_one() {
    let (mut early, mut late) = (strip([40; 5], None), strip([40; 5], None));
    let flash = image::RgbImage::from_pixel(WIDTH as u32, HEIGHT as u32, image::Rgb([255; 3]));
    early.set(MIDDLE, &flash);
    late.set(MIDDLE + 5, &flash);
    assert_eq!(score(&early, &late), 0.0);
    assert!(score(&early, &strip([40; 5], None)) > LIMIT);
}

#[test]
fn one_missing_figure_or_one_wrong_picture_is_over_the_limit() {
    let plain = strip([40; 5], None);
    assert!(score(&plain, &strip([40; 5], Some((100, 100)))) > LIMIT);
    assert!(score(&plain, &strip([40, 40, 90, 40, 40], None)) > LIMIT);
    assert!(score(&strip([40, 40, 90, 40, 40], None), &plain) > LIMIT);
}

#[test]
fn a_game_got_worse_if_it_fails_or_rises_over_the_limit() {
    let before = from_text("3.0\ta\n19.0\tb\n30.0\tc\n8.0\td\nfailed\te\n1.0\tgone\n");
    let now = from_text("12.0\ta\n21.0\tb\n36.0\tc\nfailed\td\nfailed\te\n90.0\tnew\n");
    let worse = got_worse(&before, &now);
    assert_eq!(worse.len(), 2, "{worse:?}");
    assert!(worse[0].starts_with("c:") && worse[1].starts_with("d:"));
    assert_eq!(from_text(&to_text(&now)), now);
}
