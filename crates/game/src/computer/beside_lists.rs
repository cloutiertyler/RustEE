//! What a computer player keeps in lists beside the record the original saved at the same tick
//! (`computer::beside_save`): its requests, resource centers, research, walls, pool, aid
//! packages and combat marks, each made from the file as a load makes it (`computer::loaded`)
//! and set beside the port's own. Nothing in the simulation reads it.

use super::Computer;
use crate::world::World;

/// Told of a difference: the field's name, its place in its list, the file's value, the port's.
pub(super) type Differ<'a> = dyn FnMut(&str, u32, i64, i64) + 'a;

/// The place a difference in a list's count is told at.
pub const COUNT_AT: u32 = u32::MAX - 1;

/// More than any list compared holds.
const LISTED_MAX: u32 = 1 << 16;

/// Tells `differ` of `name` at `at` when the two values differ.
pub(super) fn tell(differ: &mut Differ<'_>, (name, at): (&str, u32), file: i64, port: i64) {
    assert!(!name.is_empty(), "a field the line can name");
    if file != port {
        differ(name, at, file, port);
    }
    assert!(at < u32::MAX, "a place");
}

/// A tile as one number, `x` times 10,000 and `y`, as a person can read it.
pub(super) fn place((x, y): (u16, u16)) -> i64 {
    let number = i64::from(x) * 10_000 + i64::from(y);
    assert!(number >= 0, "a tile");
    assert!(number % 10_000 == i64::from(y) % 10_000, "its y last");
    number
}

/// Tells of two lists: each place both have, then the two counts.
fn lists(
    differ: &mut Differ<'_>,
    name: &str,
    mut file: impl Iterator<Item = i64>,
    mut port: impl Iterator<Item = i64>,
) {
    let mut counts = (0i64, 0i64);
    for at in 0..LISTED_MAX {
        let (file, port) = (file.next(), port.next());
        counts.0 += i64::from(file.is_some());
        counts.1 += i64::from(port.is_some());
        match (file, port) {
            (Some(file), Some(port)) => tell(differ, (name, at), file, port),
            (None, None) => break,
            _ => {}
        }
    }
    tell(differ, (name, COUNT_AT), counts.0, counts.1);
    assert!(counts.0 < i64::from(LISTED_MAX), "a whole list");
    assert!(counts.1 < i64::from(LISTED_MAX), "a whole list");
}

impl World<'_> {
    /// The buildings and units asked for, in order, as `file` (the record over the port's
    /// player) and `port` hold them, and the explorers kept.
    pub(super) fn beside_requests(
        &self,
        (file, port): (&Computer, &Computer),
        differ: &mut Differ<'_>,
    ) {
        assert!(file.player == port.player, "one player twice");
        assert!(port.player < self.player_count() || port.player > 0, "a computer player");
        let count = usize::from(file.request_count.min(port.request_count));
        let pairs = file.requests.iter().zip(&port.requests).take(count);
        for (at, (file, port)) in (0u32..).zip(pairs) {
            let class = (i64::from(file.class), i64::from(port.class));
            tell(differ, ("request's class", at), class.0, class.1);
            let asked = (i64::from(file.count), i64::from(port.count));
            tell(differ, ("request's count", at), asked.0, asked.1);
            tell(differ, ("request's place", at), place(file.spot), place(port.spot));
        }
        let kept = |of: &Computer| of.explorers.words().map(i64::from);
        for (at, (file, port)) in (0u32..).zip(kept(file).into_iter().zip(kept(port))) {
            tell(differ, ("explorers", at), file, port);
        }
    }

    /// The resource centers, the research and the walls.
    pub(super) fn beside_lists(
        &self,
        player: u8,
        saved: &scenario::computer_fields::Computer<'_>,
        differ: &mut Differ<'_>,
    ) {
        let slot = usize::from(player);
        assert!(player != 0, "the world is no computer player");
        let now = self.now_milliseconds();
        let (file, port) = (self.loaded_centers(saved), &self.centers[slot]);
        tell(differ, ("centers", 0), i64::from(file.count), i64::from(port.count));
        let expansion = saved.tuning.tail[super::loaded::EXPANSION_WORD].wrapping_add(now);
        let due = i64::from(port.expansion_ms);
        tell(differ, ("expansion time", 0), i64::from(expansion), due);
        let count = usize::from(file.count.min(port.count));
        for (at, (file, port)) in (0u32..).zip(file.centers.iter().zip(&port.centers).take(count)) {
            tell(differ, ("center's drop site", at), i64::from(file.drop), i64::from(port.drop));
            let enabled = (i64::from(file.enabled), i64::from(port.enabled));
            tell(differ, ("center's enabled mark", at), enabled.0, enabled.1);
            let sites = (i64::from(file.site_count), i64::from(port.site_count));
            tell(differ, ("center's count of sites", at), sites.0, sites.1);
            for (file, port) in file.sites.iter().zip(&port.sites) {
                tell(differ, ("center's site", at), i64::from(*file), i64::from(*port));
            }
        }
        let (file, port) = (self.loaded_research(saved), &self.research[slot]);
        tell(differ, ("research's epoch", 0), i64::from(file.epoch), i64::from(port.epoch));
        lists(
            differ,
            "research candidate",
            file.candidates[..usize::from(file.count)].iter().map(|t| i64::from(*t)),
            port.candidates[..usize::from(port.count)].iter().map(|t| i64::from(*t)),
        );
        lists(
            differ,
            "research queued",
            file.queue[..usize::from(file.queued)].iter().map(|t| i64::from(*t)),
            port.queue[..usize::from(port.queued)].iter().map(|t| i64::from(*t)),
        );
        let (file, port) = (self.loaded_walls(saved, now), &self.walls[slot]);
        tell(differ, ("walls' time", 0), i64::from(file.next_ms), i64::from(port.next_ms));
        tell(differ, ("walls' gate", 0), place(file.gate), place(port.gate));
        for (at, (file, port)) in (0u32..).zip(file.line.iter().zip(&port.line)) {
            tell(differ, ("walls' line", at), place(*file), place(*port));
        }
        let pairs = |of: &super::walls::Walls| {
            let pairs = of.pairs;
            (0..usize::from(of.count))
                .map(move |at| i64::from(pairs[at].building) * 16 + i64::from(pairs[at].enemy))
        };
        lists(differ, "walls' pair", pairs(&file), pairs(port));
        let pieces = |of: &super::walls::Walls| {
            let pieces = of.pieces;
            (0..usize::from(of.piece_count)).map(move |at| i64::from(pieces[at]))
        };
        lists(differ, "walls' piece", pieces(&file), pieces(port));
    }

    /// The combat manager's own: the pool, the packages, the wonder marks and the cells hit.
    pub(super) fn beside_combat(
        &self,
        player: u8,
        combat: &scenario::computer_fields::CombatManager<'_>,
        differ: &mut Differ<'_>,
    ) {
        let slot = usize::from(player);
        assert!(player != 0, "the world is no computer player");
        let port = &self.personnel[slot];
        lists(
            differ,
            "pool's unit",
            combat.pairs.iter().map(|[_, id]| i64::from(id)),
            port.entries().iter().map(|(_, id)| i64::from(*id)),
        );
        let made = (i64::from(combat.words[1]), i64::from(port.sub_group_counter()));
        tell(differ, ("sub-groups made", 0), made.0, made.1);
        let (file, port) = (self.loaded_packages(player, combat).0, &self.aid[slot]);
        for (at, (file, port)) in (0u32..).zip(file.iter().zip(port)) {
            // A save names its first point, not the centre the port keeps.
            let town = |of: &super::aid::Package| {
                let found = if of.ally == 0 { None } else { self.package_town(of) };
                found.map_or(0, |(_, (x, y))| i64::from(x) * 10_000 + i64::from(y))
            };
            let threat = |of: &super::aid::Package| i64::from(of.threat.to_bits());
            for (name, file, port) in [
                ("package's ally", i64::from(file.ally), i64::from(port.ally)),
                ("package's town", place(file.town), town(port)),
                ("package's threat", threat(file), threat(port)),
                ("package's mode", i64::from(file.threatened), i64::from(port.threatened)),
                ("package's time", i64::from(file.next_ms), i64::from(port.next_ms)),
                ("package's expiry", i64::from(file.expiry_ms), i64::from(port.expiry_ms)),
                ("package's enemy", i64::from(file.enemy), i64::from(port.enemy)),
            ] {
                tell(differ, (name, at), file, port);
            }
            for (file, port) in file.ids.iter().zip(&port.ids) {
                tell(differ, ("package's sub-group", at), i64::from(*file), i64::from(*port));
            }
        }
        let port = &self.combat.wonders.flags[slot];
        let check = |of: Option<u32>| of.map_or(-1, i64::from);
        let marks = [
            ("wonder pending", i64::from(combat.flags[0] != 0), i64::from(port.pending)),
            ("wonder winning", i64::from(combat.flag != 0), i64::from(port.winning)),
            ("wonder check", check(combat.list_a.iter().next()), check(port.check_ms)),
        ];
        for (name, file, port) in marks {
            tell(differ, (name, 0), file, port);
        }
        let cell = |x: i64, y: i64, hits: i64| (x * 10_000 + y) * 100_000 + hits;
        let file = combat.list_b.iter();
        let file = file.map(|[x, y, hits]| cell(i64::from(x), i64::from(y), i64::from(hits)));
        let port = self.combat.hits.cells(player).iter();
        let port = port.map(|c| cell(i64::from(c.x), i64::from(c.y), i64::from(c.count)));
        lists(differ, "cell hit", file, port);
    }
}
