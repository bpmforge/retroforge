//! The cheat search of the Cheats page (ticket W44-02): the player types a
//! number the game shows, plays, types it again, and the places in work RAM
//! that followed it remain. What is left becomes an ordinary raw code in the
//! game's cheat list.
//!
//! The search itself is [`rf_debugger::cheat_search`]. This module holds what
//! the page needs around it: the question that waits for the core thread's
//! copy of the RAM, and the words for what came out.

use std::sync::mpsc::{Receiver, TryRecvError};

use rf_cheats::Console;
use rf_debugger::cheat_search::{CheatSearch, Filter, Hit};

use crate::game_settings::CheatEntry;

/// Places are listed once this few are left.
pub const LIST_AT_MOST: usize = 12;

/// What the player asked while the RAM was on its way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// This number is on the screen now.
    Number(u32),
    /// Begin without a number.
    Begin,
    /// Compare with the time before.
    Since(Filter),
}

/// One search, from the first number to the cheat.
#[derive(Default)]
pub struct CheatFinder {
    /// What is in the number box.
    pub number: String,
    search: Option<CheatSearch>,
    asked: Option<(Receiver<Vec<u8>>, Ask)>,
    problem: Option<String>,
}

impl CheatFinder {
    /// The number in the box, or what is wrong with it.
    pub fn typed(&self) -> Result<u32, &'static str> {
        let text = self.number.trim();
        if text.is_empty() {
            return Err("Type the number you see in the game.");
        }
        text.parse()
            .map_err(|_| "Type a whole number, such as 5 or 120.")
    }

    /// Whether a search is under way.
    #[must_use]
    pub fn running(&self) -> bool {
        self.search.is_some()
    }

    /// Whether the core thread still owes the RAM for a question.
    #[must_use]
    pub fn waiting(&self) -> bool {
        self.asked.is_some()
    }

    /// `ram` will bring the work RAM for `ask`.
    pub fn ask(&mut self, ask: Ask, ram: Receiver<Vec<u8>>) {
        self.problem = None;
        self.asked = Some((ram, ask));
    }

    /// Takes the answer in, if it has come. `base` is the RAM's bus address.
    pub fn poll(&mut self, console: Console) {
        let Some((ram, ask)) = &self.asked else {
            return;
        };
        let (answer, ask) = (ram.try_recv(), *ask);
        match answer {
            Ok(ram) => {
                self.asked = None;
                self.problem = self.step(ask, base_of(console), &ram).err();
            }
            Err(TryRecvError::Empty) => {}
            // The game was closed with the question open.
            Err(TryRecvError::Disconnected) => self.asked = None,
        }
    }

    fn step(&mut self, ask: Ask, base: u32, ram: &[u8]) -> Result<(), String> {
        let search = match &mut self.search {
            Some(search) if ask != Ask::Begin => search,
            _ => {
                // A number over 255 needs two bytes; lives, coins and energy
                // are nearly always one.
                let width = match ask {
                    Ask::Number(n) if n > 0xFF => 2,
                    _ => 1,
                };
                let search = CheatSearch::new(base, width, ram).map_err(|e| e.to_string())?;
                self.search.insert(search)
            }
        };
        let filter = match ask {
            Ask::Begin => return Ok(()),
            Ask::Number(n) => Filter::Shown(n),
            Ask::Since(filter) => filter,
        };
        search
            .refine(ram, filter)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Forget the search.
    pub fn start_over(&mut self) {
        self.search = None;
        self.asked = None;
        self.problem = None;
    }

    /// How the search stands, in a sentence; `None` before the first step.
    #[must_use]
    pub fn summary(&self) -> Option<String> {
        if let Some(problem) = &self.problem {
            return Some(format!("The search stopped: {problem}."));
        }
        let search = self.search.as_ref()?;
        Some(match (search.rounds(), search.len()) {
            (0, _) => "Ready. Play until the value changes, then come back and say how.".into(),
            (_, 0) => "Nothing fits all of that. Start over, or use the buttons instead of the \
                       number."
                .into(),
            (_, 1) => "One place is left.".into(),
            (_, n) => format!("{n} places are left."),
        })
    }

    /// The places that are left, once they are few enough to list.
    #[must_use]
    pub fn places(&self) -> Vec<Hit> {
        match &self.search {
            Some(s) if s.rounds() > 0 && s.len() <= LIST_AT_MOST => s.hits(LIST_AT_MOST),
            _ => Vec::new(),
        }
    }
}

/// Bus address of the work RAM's first byte.
fn base_of(console: Console) -> u32 {
    match console {
        Console::Nes => 0,
        Console::Snes => 0x7E_0000,
    }
}

/// The cheats that hold `hit` at the number `shown` on screen (one code per
/// byte), switched on; `None` if the game cannot store that number there.
#[must_use]
pub fn hold(console: Console, hit: &Hit, shown: u32) -> Option<Vec<CheatEntry>> {
    let value = hit.form.stored(shown, hit.width)?;
    let digits = match console {
        Console::Nes => 4,
        Console::Snes => 6,
    };
    Some(
        (0..u32::from(hit.width))
            .map(|i| {
                let (addr, byte) = (hit.addr + i, (value >> (8 * i)) as u8);
                CheatEntry {
                    code: format!("{addr:0digits$X}:{byte:02X}"),
                    label: if hit.width == 1 {
                        format!("Stay at {shown}")
                    } else {
                        format!("Stay at {shown}, part {}", i + 1)
                    },
                    enabled: true,
                }
            })
            .collect(),
    )
}

/// The number on screen that the value stored at `hit` stands for.
#[must_use]
pub fn shown(hit: &Hit) -> u32 {
    use rf_debugger::cheat_search::Form;
    match hit.form {
        Form::Plain => hit.current,
        Form::OneLess => hit.current.saturating_add(1),
        Form::Decimal => (0..8)
            .rev()
            .map(|digit| (hit.current >> (4 * digit)) & 0xF)
            .fold(0, |acc, digit| acc * 10 + digit),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rf_debugger::cheat_search::Form;

    fn answer(finder: &mut CheatFinder, ask: Ask, ram: &[u8]) {
        let (tx, rx) = std::sync::mpsc::channel();
        finder.ask(ask, rx);
        finder.poll(Console::Snes);
        assert!(finder.waiting(), "nothing came yet");
        tx.send(ram.to_vec()).unwrap();
        finder.poll(Console::Snes);
        assert!(!finder.waiting());
    }

    /// Lives: 5 on screen and a 4 in RAM, then one less.
    #[test]
    fn two_numbers_find_the_lives_and_the_cheat_holds_them() {
        let mut ram = vec![0u8; 0x2000];
        let mut finder = CheatFinder::default();
        (ram[0xDBE], ram[0x100]) = (4, 5);
        answer(&mut finder, Ask::Number(5), &ram);
        assert_eq!(finder.summary().unwrap(), "2 places are left.");
        ram[0xDBE] = 3;
        answer(&mut finder, Ask::Number(4), &ram);
        assert_eq!(finder.summary().unwrap(), "One place is left.");
        let hit = finder.places()[0];
        assert_eq!((hit.addr, hit.form), (0x7E_0DBE, Form::OneLess));
        assert_eq!(shown(&hit), 4);
        let cheats = hold(Console::Snes, &hit, 99).unwrap();
        assert_eq!(cheats[0].code, "7E0DBE:62");
        assert!(cheats[0].enabled);
        assert!(rf_cheats::parse(Console::Snes, &cheats[0].code).is_ok());
    }

    #[test]
    fn a_search_without_a_number_goes_by_what_happened() {
        let mut ram = vec![7u8; 64];
        let mut finder = CheatFinder::default();
        answer(&mut finder, Ask::Begin, &ram);
        assert!(finder.running() && finder.places().is_empty());
        assert!(finder.summary().unwrap().starts_with("Ready."));
        ram[9] = 6;
        answer(&mut finder, Ask::Since(Filter::Decreased), &ram);
        assert_eq!(finder.places()[0].addr, 0x7E_0009);
        answer(&mut finder, Ask::Since(Filter::Changed), &ram);
        assert!(finder.summary().unwrap().starts_with("Nothing fits"));
        finder.start_over();
        assert_eq!((finder.running(), finder.summary()), (false, None));
    }

    #[test]
    fn a_number_over_255_is_two_codes() {
        let hit = Hit {
            addr: 0x075A,
            width: 2,
            previous: 0,
            current: 0x0150,
            form: Form::Decimal,
        };
        assert_eq!(shown(&hit), 150);
        let codes: Vec<_> = hold(Console::Nes, &hit, 300)
            .unwrap()
            .into_iter()
            .map(|c| c.code)
            .collect();
        assert_eq!(codes, ["075A:00", "075B:03"]);
        assert_eq!(hold(Console::Nes, &hit, 10_000), None);
    }

    #[test]
    fn a_closed_game_leaves_no_question_open() {
        let mut finder = CheatFinder::default();
        let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
        finder.ask(Ask::Begin, rx);
        drop(tx);
        finder.poll(Console::Nes);
        assert!(!finder.waiting() && !finder.running());
    }

    #[test]
    fn only_a_whole_number_is_a_number() {
        let mut finder = CheatFinder::default();
        assert!(finder.typed().is_err());
        for (text, number) in [
            (" 5 ", Some(5)),
            ("x5", None),
            ("-1", None),
            ("120", Some(120)),
        ] {
            finder.number = text.into();
            assert_eq!(finder.typed().ok(), number, "{text}");
        }
    }
}
