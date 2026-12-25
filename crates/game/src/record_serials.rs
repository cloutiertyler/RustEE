//! The serials of the continent manager's records (`+0x60`, counted at the manager's `+0x104`,
//! 00917ccc): one number for every record of the map, by which a location names what it stands on
//! and `FUN_004111f6` finds it again. A computer player's listed tasks are saved with them
//! (`crate::computer::tasks`), and a load numbers the records anew, so a saved serial names
//! whatever has that number now.
//!
//! **The order** of a game's set-up (`EEWorld::SetUpGame` 0052e7c8), from 1: the areas and the
//! hills as the map is analysed (`FUN_00426a47`, called at 00530664), then each player's in turn
//! as the players are made (`CreatePlayers_0052f327`, whose repair is 0055a091): its towns as they
//! are founded (00555014) and then every herd of its list in the file, from the last, one with no
//! member left too (`EEPlayer::RegisterHerds` 00556d0d). A person who takes a computer player's
//! seat is a copy made and repaired after it (0052da13), so that seat's towns and herds count
//! twice. Then, once the units stand (`FUN_00427d42`), the path areas, the forests, the choke
//! points, those the pruning takes out among them, and the rectangle areas
//! (`crate::rectangle_areas`). Afterwards each town and each herd founded (00554d14) and each path
//! area made (00427304) takes the next.
//!
//! The port gives each kind of record ids of its own and keeps no serials: what is counted here
//! is only the numbering of a file's set-up, once, to name what a saved game's tasks hold
//! ([`World::settle_serials`]). Of it only the serial before the first rectangle area is kept,
//! to write a saved game's.

use crate::computer::tasks::Place;
use crate::world::{PLAYER_COUNT_MAX, World};

/// What one player's repair numbers as a file is loaded: the towns it founds, once more for a
/// person's copy of a computer player, and the herds the file lists for it after each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Turn {
    pub towns: [u32; 2],
    pub copied: bool,
    pub herds: u32,
}

impl Turn {
    fn passes(&self) -> impl Iterator<Item = (bool, u32)> + '_ {
        assert!(self.copied || self.towns[1] == 0, "one repair founds once");
        let count = if self.copied { 2 } else { 1 };
        assert!(count <= self.towns.len(), "at most two");
        self.towns[..count].iter().enumerate().map(move |(at, towns)| (at + 1 == count, *towns))
    }

    /// The towns founded in it, those of a player since replaced too.
    fn founded(&self) -> u32 {
        let founded = self.towns[0] + self.towns[1];
        assert!(self.copied || founded == self.towns[0], "one repair founds once");
        assert!(founded >= self.towns[1], "bounded by the units");
        founded
    }

    /// The serials given in it.
    fn serials(&self) -> u32 {
        let serials = self.founded() + self.herds * if self.copied { 2 } else { 1 };
        assert!(serials >= self.founded(), "the towns are among them");
        assert!(serials >= self.herds, "and the herds");
        serials
    }
}

/// What every player's repair numbered.
pub type Turns = [Turn; PLAYER_COUNT_MAX];

/// How many records of each kind the set-up numbered, in the order it numbers them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Numbering {
    areas: u32,
    hills: u32,
    /// What each player's repair numbered, and the town id before the first town.
    players: [Turn; PLAYER_COUNT_MAX],
    town_before: u32,
    path_areas: u32,
    forests: u32,
    chokes: u32,
}

/// What a serial names that is neither an area nor a rectangle area, for a task that only has to
/// know whether it still stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Named {
    /// Read from a file whose records are not numbered yet.
    Unread,
    /// A hill or a choke point, which stand for the whole game.
    Lasting,
    PathArea(u16),
    Forest(u16),
    Town(u32),
    Herd(u16),
    /// Nothing yet: the record made this many records from now.
    Ahead(u32),
    /// A record that is gone, or one the pruning took out.
    Gone,
}

impl Named {
    /// Two words: which it is, and its number.
    pub(crate) fn words(self) -> [u32; 2] {
        let words = match self {
            Named::Unread => [0, 0],
            Named::Lasting => [1, 0],
            Named::PathArea(id) => [2, u32::from(id)],
            Named::Forest(id) => [3, u32::from(id)],
            Named::Town(id) => [4, id],
            Named::Herd(id) => [5, u32::from(id)],
            Named::Ahead(count) => [6, count],
            Named::Gone => [7, 0],
        };
        assert!(words[0] <= 7, "one of the eight");
        assert!(matches!(words[0], 2..=6) || words[1] == 0, "the others have no number");
        words
    }

    /// From [`Named::words`]; `None` for words none writes.
    pub(crate) fn from_words(words: [u32; 2]) -> Option<Named> {
        let id = u16::try_from(words[1]);
        let named = match words[0] {
            0 => Named::Unread,
            1 => Named::Lasting,
            2 => Named::PathArea(id.ok()?),
            3 => Named::Forest(id.ok()?),
            4 => Named::Town(words[1]),
            5 => Named::Herd(id.ok()?),
            6 if words[1] != 0 => Named::Ahead(words[1]),
            7 => Named::Gone,
            _ => return None,
        };
        let sound = named.words() == words;
        assert!(sound || words[1] != 0, "only a number where there is none");
        assert!(!sound || words[0] <= 7, "one of the eight");
        sound.then_some(named)
    }
}

impl Numbering {
    /// The serial before the first rectangle area's.
    fn before_rectangles(&self) -> u32 {
        let players = self.players.iter().map(Turn::serials).sum::<u32>();
        let counts = [self.areas, self.hills, players, self.path_areas, self.forests];
        let before = counts.iter().sum::<u32>() + self.chokes;
        assert!(before >= self.areas, "the areas come first");
        assert!(self.areas > 0, "a map has an area");
        before
    }
}

impl World<'_> {
    /// Counts the records as the set-up numbers them, the map's analysis just whole and
    /// the players repaired before it.
    fn numbering(&self, players: &Turns) -> Numbering {
        assert!(self.graph.built, "the records are made");
        let counter = self.options.town_counter;
        let towns = players.iter().map(Turn::founded).sum::<u32>();
        let numbering = Numbering {
            areas: u32::from(self.continents.count()),
            hills: u32::from(self.continents.hill_count()),
            players: *players,
            town_before: counter.checked_sub(towns).expect("the towns took their ids"),
            path_areas: u32::from(self.path_areas.next().saturating_sub(1)),
            forests: u32::from(self.forests.count()),
            chokes: u32::from(self.choke_points.count()),
        };
        assert!(numbering.before_rectangles() > 0, "serials given");
        numbering
    }

    /// Once a file's set-up has made every record, `players` counting those their repairs
    /// numbered and `herd` giving the id of a player's herd by its place in the file: names what
    /// the loaded tasks' serials name now, and keeps the serial the rectangle areas follow.
    /// (`RestartLoadedGame` 0065f4c6, the scenario editor's way into play, has the records made
    /// again and the herds and towns after them; a scenario's file lists no task for it to name.)
    pub(crate) fn settle_serials(&mut self, players: &Turns, herd: &dyn Fn(u8, u32) -> u16) {
        let numbering = self.numbering(players);
        self.rectangle_base = numbering.before_rectangles();
        for player in 1..PLAYER_COUNT_MAX {
            let player = u8::try_from(player).expect("a player slot");
            for at in 0..self.tasks.of(player).len() {
                let place = self.tasks.of(player)[at].place;
                if let Some(Place::Other { serial, named: Named::Unread }) = place {
                    let place = self.place_of_serial(&numbering, herd, serial);
                    self.tasks.name_place((player, at), place);
                }
            }
        }
        assert!(self.rectangle_base >= numbering.areas, "after the areas");
        assert!(self.tasks.of(0).is_empty(), "the world has no combat manager");
    }

    /// The serial the last choke point took as the file was set up, which the rectangle areas
    /// follow; 0 before a set-up and in a game started before the port kept it.
    pub fn serial_before_rectangles(&self) -> u32 {
        let base = self.rectangle_base;
        assert!(base == 0 || self.graph.built, "the records are made");
        assert!(base == 0 || base >= u32::from(self.choke_points.count()), "after the chokes");
        base
    }

    /// The serial of rectangle area `id`. A game started before the port kept its numbering
    /// counts the records it has now **[port]**.
    pub(crate) fn rectangle_serial(&self, id: u16) -> u32 {
        assert!(id != 0 && id <= self.rectangles.count(), "a rectangle area");
        let kept = self.rectangle_base;
        let base =
            if kept == 0 { self.numbering(&Default::default()).before_rectangles() } else { kept };
        let serial = base + u32::from(id);
        assert!(serial > u32::from(id), "after the areas");
        serial
    }

    /// `FUN_004111f6` as the set-up leaves the records: what `serial` names.
    fn place_of_serial(
        &self,
        numbering: &Numbering,
        herd: &dyn Fn(u8, u32) -> u16,
        serial: u32,
    ) -> Option<Place> {
        let Numbering { areas, hills, players, mut town_before, path_areas, forests, chokes } =
            *numbering;
        assert!(areas > 0, "the records are numbered");
        let other = |named: Named| Some(Place::Other { serial, named });
        let id = |at: u32| u16::try_from(at).expect("a port id");
        if serial == 0 {
            return None;
        }
        if serial <= areas {
            return Some(Place::Area(id(serial)));
        }
        let mut at = serial - areas;
        if at <= hills {
            return other(Named::Lasting);
        }
        at -= hills;
        for (player, turn) in (0u8..).zip(&players) {
            for (stays, towns) in turn.passes() {
                if at <= towns {
                    return other(Named::Town(town_before.wrapping_add(at)));
                }
                at -= towns;
                town_before = town_before.wrapping_add(towns);
                if at <= turn.herds {
                    // From the last herd to the first; those of a player since replaced are gone.
                    let id = stays.then(|| herd(player, turn.herds - at));
                    return other(id.map_or(Named::Gone, Named::Herd));
                }
                at -= turn.herds;
            }
        }
        if at <= path_areas {
            return other(Named::PathArea(id(at)));
        }
        at -= path_areas;
        if at <= forests {
            return other(Named::Forest(id(at)));
        }
        at -= forests;
        if at <= chokes {
            let stands = self.choke_points.get(id(at)).is_some();
            return other(if stands { Named::Lasting } else { Named::Gone });
        }
        at -= chokes;
        let rectangles = u32::from(self.rectangles.count());
        if at <= rectangles {
            return Some(Place::Rectangle(id(at)));
        }
        other(Named::Ahead(at - rectangles))
    }

    /// Whether what `named` names still stands (`FUN_004111f6` finds it).
    pub(crate) fn named_stands(&self, named: Named) -> bool {
        assert!(named != Named::Unread, "named once the records were numbered");
        assert!(self.graph.built, "the records are made");
        match named {
            Named::Lasting => true,
            Named::PathArea(id) => self.path_areas.get(id).is_some(),
            Named::Forest(id) => self.forests.get(id).is_some(),
            Named::Town(id) => {
                (0..self.player_count()).any(|player| self.town_list(player).at(id).is_some())
            }
            Named::Herd(id) => {
                self.herds.herds[..usize::from(self.herds.count)].iter().any(|h| h.id == id)
            }
            Named::Unread | Named::Ahead(_) | Named::Gone => false,
        }
    }

    /// In play, the next serial goes to `made` (the set-up's are counted, not given one by one): a
    /// listed task that waited for it names it from now on, and one that named a freed path area of
    /// the same id does not.
    pub(crate) fn serial_given(&mut self, made: Named) {
        let mut reached = 0u32;
        if !self.graph.built {
            return;
        }
        for player in 1..PLAYER_COUNT_MAX {
            let player = u8::try_from(player).expect("a player slot");
            for named in self.tasks.named_mut(player) {
                match *named {
                    Named::Ahead(1) => {
                        *named = made;
                        reached += 1;
                    }
                    Named::Ahead(count) => *named = Named::Ahead(count - 1),
                    held if held == made => *named = Named::Gone,
                    _ => {}
                }
            }
        }
        assert!(reached as usize <= crate::computer::tasks::TASKS_MAX, "listed tasks");
        assert!(!matches!(made, Named::Unread | Named::Ahead(_)), "a record");
    }
}

#[cfg(test)]
mod tests {
    use super::{Named, Turn, Turns};
    use crate::computer::tasks::Place;
    use crate::rectangle_areas::ScenarioArea;
    use crate::world::tests::Fixture;

    /// A serial names the record the set-up gave it to: the areas first, then each player's
    /// towns and its herds from the last of the file, both twice in a seat a person took, the path
    /// areas, the forests, the chokes and the rectangle areas, and one past them the records made
    /// next, in their order.
    #[test]
    fn a_serial_names_the_record_with_its_number() {
        let mut fixture = Fixture::sized(32);
        let mut world = fixture.world(5);
        world.analyze_map();
        world.options.town_counter = 12;
        let area = |id| ScenarioArea { id, anchor: (0.0, 0.0), x: (30.0, 34.0), y: (30.0, 34.0) };
        world.list_rectangles_of(&[area(2), area(3)]);
        world.build_sub_sectors();
        let mut players = Turns::default();
        players[0].herds = 3;
        players[1] = Turn { towns: [1, 1], copied: true, herds: 1 };
        let herd = |player: u8, at: u32| u16::from(player) * 10 + u16::try_from(at).unwrap();
        world.settle_serials(&players, &herd);
        let numbering = world.numbering(&players);
        let (areas, paths) = (numbering.areas, numbering.path_areas);
        assert!(areas > 0 && paths > 0, "land and its path areas");
        let named = |serial| match world.place_of_serial(&numbering, &herd, serial) {
            Some(Place::Other { serial: kept, named }) => {
                assert_eq!(kept, serial, "the serial itself is kept");
                named
            }
            other => panic!("{other:?}"),
        };
        assert_eq!(world.place_of_serial(&numbering, &herd, 0), None);
        assert_eq!(world.place_of_serial(&numbering, &herd, 1), Some(Place::Area(1)));
        let first = areas + numbering.hills;
        let given = [1, 2, 3, 4, 5, 6, 7, 8].map(|at| named(first + at));
        let gaias = [Named::Herd(2), Named::Herd(1), Named::Herd(0)];
        assert_eq!(given[..3], gaias, "from the last");
        let seated = [Named::Town(11), Named::Gone, Named::Town(12), Named::Herd(10)];
        assert_eq!(given[3..7], seated, "the computer player's, then the person's");
        assert_eq!(given[7], Named::PathArea(1));
        let before = world.rectangle_base;
        assert_eq!(before, first + 7 + paths + numbering.forests + numbering.chokes);
        assert_eq!(world.place_of_serial(&numbering, &herd, before + 2), Some(Place::Rectangle(2)));
        assert_eq!(world.rectangle_serial(2), before + 2, "and back");
        assert_eq!(named(before + 3), Named::Ahead(1));
        assert_eq!(named(before + 5), Named::Ahead(3));
        assert!(world.named_stands(Named::PathArea(1)) && !world.named_stands(Named::Ahead(1)));
    }

    /// The words of each named record come back, and words none writes are refused.
    #[test]
    fn named_words_round_trip() {
        let all = [
            Named::Unread,
            Named::Lasting,
            Named::PathArea(4),
            Named::Forest(5),
            Named::Town(70_000),
            Named::Herd(6),
            Named::Ahead(2),
            Named::Gone,
        ];
        for named in all {
            assert_eq!(Named::from_words(named.words()), Some(named));
        }
        assert_eq!(Named::from_words([2, 1 << 16]), None, "an id past 16 bits");
        assert_eq!(Named::from_words([6, 0]), None, "one to come is not here");
        assert_eq!(Named::from_words([1, 3]), None, "a lasting record has no number");
        assert_eq!(Named::from_words([8, 0]), None);
    }
}
