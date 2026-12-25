//! Which players hold a fog image of each building, as state of the simulation
//! (`notes/world.md` 4.4).
//!
//! `CreateDoppelgangersOnUnseenTile_0040e41e` makes a player's image of a building at the moment
//! the last tile of its footprint leaves the player's sight, and `EEPlayer::SeeTile` (00559153)
//! takes it away when any tile of it is seen again. So ground that is explored and dark does not
//! say whether there is an image: `MarkAllTilesExplored` (005190ae), a computer player's first
//! think, writes the counters themselves and makes none, a building laid on ground already dark
//! has none, and one rebuilt in the dark leaves the image to the unit it was. A rally click in
//! the fog asks for one (`EEMSetRallyGoal::Execute`, 004be161 to 004be1aa), so the answer decides
//! play.
//!
//! The port **[port]** brings the masks up to date once at a tick's end, from who saw the
//! footprint then and who sees it now, where the original does it with each tile seen and
//! unseen; commands run between ticks and read the same. A building killed in a tick has its masks
//! settled just before (`World::fog_before_kill`), as an image is made only of one that still has
//! hit points when it leaves the player's sight. The images of ambients and resources
//! are not kept here: no order of the simulation asks for one of them out of the sight of a
//! person who can see it ([`crate::remembered::fog_image`] answers for those from the world).

use crate::sight::waiting_to_begin;
use crate::units::Unit;
use crate::world::{PLAYER_COUNT_MAX, World};
use scenario::map_fields::Doppelganger;

const _: () = assert!(PLAYER_COUNT_MAX <= 32, "a player a bit of a mask");

/// What a building keeps of the fog, a bit a player.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Fog {
    /// The players that saw some tile of its footprint at the last tick's end.
    pub seen: u32,
    /// The players that hold an image of it.
    pub images: u32,
}

impl World<'_> {
    /// The masks of every building brought up to date with the players' sight, at a tick's end:
    /// a player that sees any of a footprint loses its image, and one that saw it and sees none
    /// of its chain any more gains one of each part (0040e41e, `IsUnitFootprintUnseenByPlayer`
    /// 0040e5f4). A site not yet begun is imaged by its owner alone, from the moment it is laid
    /// out of its sight (`CreateDoppelgangerForUnit_0040e70f`).
    pub(crate) fn update_fog_images(&mut self) {
        let players = crate::remembered::present(self);
        let mut at = 0;
        while let Some(index) = self.kept_from(at) {
            at = index + 1;
            self.refresh_fog(index, players);
        }
        assert!(at <= self.unit_count, "every unit once");
        assert!(players >> PLAYER_COUNT_MAX == 0, "players' bits");
    }

    /// Unit `index`'s masks brought up to date with the sight of `players` as it is now.
    fn refresh_fog(&mut self, index: u32, players: u32) {
        assert!(players >> PLAYER_COUNT_MAX == 0, "players' bits");
        let unit = self.units()[crate::map::index(index)];
        if !crate::remembered::tracked(self, &unit) {
            return;
        }
        let seen = crate::remembered::seen_by(self, &unit, players);
        let fell = unit.fog.seen & !seen & players;
        let kept = self.site_images(&unit, seen, unit.fog.images & !seen);
        let fog = Fog { seen, images: kept };
        if fog != unit.fog {
            self.unit_mut(index).fog = fog;
        }
        for player in crate::sharing::each_player(fell) {
            self.image_chain(index, player);
        }
        assert_eq!(self.units()[crate::map::index(index)].fog.seen, seen, "as it is seen now");
    }

    /// Unit `index` is about to be killed: the images of it made and taken away since the last
    /// tick's end are settled while it still counts as standing. The original makes each as the
    /// last tile leaves a player's sight, when the building had its hit points (0040e41e), and a
    /// kill (00616c31) takes none but a waiting site's owner's; asked at the tick's end alone, a
    /// building lost from sight and killed in one tick would leave no image.
    pub(crate) fn fog_before_kill(&mut self, index: u32) {
        let hit_points = self.units()[crate::map::index(index)].hit_points;
        assert!(self.units()[crate::map::index(index)].alive, "not killed yet");
        // The port may have emptied them already; the original has not when the sight was lost.
        // A building below 0 (`Unit::spent`) had none then either, and leaves no image.
        if self.units()[crate::map::index(index)].sunk == 0 {
            self.unit_mut(index).hit_points = hit_points.max(1);
        }
        self.refresh_fog(index, crate::remembered::present(self));
        self.unit_mut(index).hit_points = hit_points;
        assert!(self.units()[crate::map::index(index)].alive, "nor by this");
    }

    /// Whether any player holds an image of building `index` now, after what its tiles were seen
    /// this tick (`HasEntryWithId_0040e218` on its tile).
    pub(crate) fn imaged_now(&mut self, index: u32) -> bool {
        self.refresh_fog(index, crate::remembered::present(self));
        let fog = self.units()[crate::map::index(index)].fog;
        assert_eq!(fog.images >> PLAYER_COUNT_MAX, 0, "players' bits");
        assert_eq!(fog.images & fog.seen, 0, "no image of what is seen");
        fog.images != 0
    }

    /// `images` of `unit` with its owner's of a site that waits out of its sight, and without
    /// the owner's of such a site that died (`EEUnit::Kill` 00616c31 through 0040e257).
    fn site_images(&self, unit: &Unit, seen: u32, images: u32) -> u32 {
        assert!(usize::from(unit.owner) < PLAYER_COUNT_MAX, "a player's");
        assert_eq!(images & seen, 0, "no image of what is seen");
        let owner = 1u32 << unit.owner;
        if !unit.foundation || !waiting_to_begin(unit) || seen & owner != 0 {
            return images;
        }
        let shows = self.class_of(unit).model_scale != 0.0;
        let laid = unit.alive && unit.hit_points > 0 && shows;
        if laid { images | owner } else { images & !owner }
    }

    /// `player` lost the last of unit `index`'s footprint from sight: when it keeps such units
    /// and sees nothing of the chain, it holds an image of each part.
    fn image_chain(&mut self, index: u32, player: u8) {
        let unit = self.units()[crate::map::index(index)];
        assert!(usize::from(player) < PLAYER_COUNT_MAX, "a player");
        if !crate::remembered::keeps(self, &unit, player) {
            return;
        }
        let Some(chain) = crate::remembered::hidden_chain(self, &unit, player) else { return };
        for part in chain.into_iter().flatten() {
            let at = &self.units()[crate::map::index(part)];
            if !at.held && self.class_of(at).model_scale != 0.0 {
                self.unit_mut(part).fog.images |= 1 << player;
            }
        }
        assert!(chain[0].is_some(), "a chain has a head");
    }

    /// The masks as explored, dark ground suggests them: for the lobby's revealed map, whose
    /// tiles are each seen and unseen (0052edbd, 0052edc7) and so leave an image of every
    /// building out of sight, and for a save older than the masks, which cannot say.
    pub(crate) fn assume_fog_images(&mut self) {
        let players = crate::remembered::present(self);
        let mut at = 0;
        while let Some(index) = self.kept_from(at) {
            at = index + 1;
            let unit = self.units()[crate::map::index(index)];
            if !crate::remembered::tracked(self, &unit) {
                continue;
            }
            let seen = crate::remembered::seen_by(self, &unit, players);
            let images = crate::sharing::each_player(players & !seen)
                .filter(|player| crate::remembered::dark_image(self, &unit, *player))
                .fold(0u32, |images, player| images | 1 << player);
            self.unit_mut(index).fog = Fog { seen, images };
        }
        assert!(at <= self.unit_count, "every unit once");
        assert!(players >> PLAYER_COUNT_MAX == 0, "players' bits");
    }

    /// The masks of a game the original saved, from its tiles' images in the file
    /// (`EETile::Restore` 00516c5a). Returns the images taken, one a player and building.
    pub fn restore_fog_images(&mut self, records: &[Doppelganger]) -> u32 {
        self.assume_fog_images();
        for index in 0..self.unit_count {
            self.unit_mut(index).fog.images = 0;
        }
        let mut taken = 0u32;
        for record in records {
            let Ok(player) = u8::try_from(record.player) else { continue };
            let Some(index) = self.index_of(record.unit_id) else { continue };
            let unit = self.units()[crate::map::index(index)];
            let known = usize::from(player) < PLAYER_COUNT_MAX && self.player(player).is_some();
            if !known || !crate::remembered::tracked(self, &unit) {
                continue;
            }
            let bit = 1u32 << player;
            taken += u32::from(unit.fog.images & bit == 0);
            self.unit_mut(index).fog.images |= bit;
        }
        assert!(taken as usize <= records.len(), "an image a record at most");
        assert!(taken == 0 || self.unit_count > 0, "of a unit");
        taken
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use crate::command::{Action, Command};
    use crate::world::World;
    use crate::world::tests::Fixture;
    use std::vec;

    /// Class 4 a building with a model.
    fn fixture() -> Fixture {
        let mut fixture = Fixture::sized(64);
        fixture.players = 4;
        fixture.classes[4].unit_class = 2;
        for class in &mut fixture.classes[1..] {
            class.model_scale = 1.0;
        }
        fixture
    }

    /// Whether player 1's rally click on `target` makes an attack goal for its `hall`.
    fn attacks(world: &mut World<'_>, hall: u32, target: u32) -> bool {
        let action = Action::SetRally { building: hall, tile: (40, 40), target };
        world.apply(Command { tick: world.tick(), player: 1, sequence: 0, action });
        let rally = world.unit(hall).unwrap().rally.first().expect("a rally");
        matches!(rally, crate::rally::Rally::Attack { target: id, .. } if id == target)
    }

    /// Every tile of the map explored for `player` with its counters written, as
    /// `MarkAllTilesExplored` (005190ae) does: no tile is seen or unseen.
    fn mark_explored(world: &mut World<'_>, player: u8) {
        assert!(crate::computer::mark_all_explored(world, player) > 0, "tiles it had not explored");
    }

    /// Player 1 sees unit `id` for a tick and loses it.
    fn glimpse(world: &mut World<'_>, id: u32) {
        let stood = *world.unit(id).unwrap();
        world.footprint_sight(&stood, 1, true);
        world.update_fog_images();
        assert_eq!(world.unit(id).unwrap().fog.images & 1 << 1, 0, "seen, not remembered");
        world.footprint_sight(&stood, 1, false);
        world.update_fog_images();
    }

    /// Player 1 remembers building `old`, which is then rebuilt in a tick as a tech rebuilds
    /// it; the new unit's id.
    fn rebuilt_in_the_dark(world: &mut World<'_>, old: u32) -> u32 {
        glimpse(world, old);
        assert_eq!(world.unit(old).unwrap().fog.images, 1 << 1, "player 1 remembers it");
        let index = world.index_of(old).unwrap();
        world.added.ticking = true;
        world.rebuild_as_new(index, 2, 4);
        world.flush_additions();
        world.added.ticking = false;
        let new = world.units()[crate::map::index(index)].id;
        assert_ne!(new, old, "a new unit");
        new
    }

    /// The click that parted mixed game 5008 at 6,601. NeoEE holds no image of a building on
    /// ground a computer player only marked explored (probed at 004be161: the Capitol's tile
    /// has an empty list), so the click makes a walk. Once a player has seen the building and
    /// lost it, whoever that player is, the same click makes an attack (004be1aa asks no
    /// player); and once it is seen again and rebuilt nothing is kept of the old sight.
    #[test]
    fn only_a_building_seen_and_lost_leaves_an_image() {
        let mut fixture = fixture();
        let mut world = fixture.world(2);
        world.set_war(2, 1, true);
        let hall = world.spawn(1, 4, 24.5, 56.5, None).expect("a hall");
        let building = world.spawn(2, 4, 40.5, 40.5, None).expect("a building");
        world.selection_add(1, hall);
        mark_explored(&mut world, 3);
        world.update_fog_images();
        assert!(!attacks(&mut world, hall, building), "explored, never seen");
        let stood = *world.unit(building).unwrap();
        world.footprint_sight(&stood, 3, true);
        world.update_fog_images();
        assert_eq!(world.unit(building).unwrap().fog.images, 0, "seen, not remembered");
        world.footprint_sight(&stood, 3, false);
        world.update_fog_images();
        assert_eq!(world.unit(building).unwrap().fog.images, 1 << 3, "player 3's");
        assert!(attacks(&mut world, hall, building), "some player's image counts");
        world.footprint_sight(&stood, 3, true);
        world.update_fog_images();
        assert_eq!(world.unit(building).unwrap().fog.images, 0, "in sight again");
    }

    /// An enemy building player 1 remembers is rebuilt out of its sight (a tech, an epoch): the
    /// image is of the unit it was, whose id finds nothing (`FindUnitById_0055fafb`), and nobody
    /// holds one of the new unit (004be198 compares the unit itself). Seen and lost again, the
    /// new one is remembered as any other.
    #[test]
    fn a_building_rebuilt_in_the_dark_leaves_its_image_to_the_old_unit() {
        let mut fixture = fixture();
        let mut world = fixture.world(2);
        let old = world.spawn(2, 4, 40.5, 40.5, None).expect("a building");
        let new = rebuilt_in_the_dark(&mut world, old);
        assert!(world.unit(old).is_none(), "the old id finds nothing");
        assert_eq!(world.unit(new).unwrap().fog.images, 0, "none of the new one");
        world.update_fog_images();
        assert_eq!(world.unit(new).unwrap().fog.images, 0, "nor from the dark after");
        glimpse(&mut world, new);
        assert_eq!(world.unit(new).unwrap().fog.images, 1 << 1, "seen and lost, it is");
    }

    /// The rally clicks on such a building (`EEMSetRallyGoal::Execute` 004be00d). The image a
    /// player remembers names the old unit: the lookup finds none (004be0a8) and no goal is made
    /// (004be427), so the rally there was stays. A click that names the new unit makes a walk to
    /// the tile (004be215), until the new unit has been seen and lost itself.
    #[test]
    fn a_rally_click_on_a_building_rebuilt_in_the_dark() {
        let mut fixture = fixture();
        let mut world = fixture.world(2);
        world.set_war(2, 1, true);
        let hall = world.spawn(1, 4, 24.5, 56.5, None).expect("a hall");
        let old = world.spawn(2, 4, 40.5, 40.5, None).expect("a building");
        world.selection_add(1, hall);
        let new = rebuilt_in_the_dark(&mut world, old);
        let click = |world: &mut World<'_>, target| {
            let action = Action::SetRally { building: hall, tile: (40, 40), target };
            world.apply(Command { tick: world.tick(), player: 1, sequence: 0, action });
        };
        click(&mut world, old);
        assert!(world.unit(hall).unwrap().rally.first().is_none(), "no goal");
        assert!(!attacks(&mut world, hall, new), "a walk to the new one's tile");
        let walk = world.unit(hall).unwrap().rally.first();
        assert!(matches!(walk, Some(crate::rally::Rally::Place { tile: (40, 40), .. })));
        click(&mut world, old);
        assert_eq!(world.unit(hall).unwrap().rally.first(), walk, "the rally there was");
        glimpse(&mut world, new);
        assert!(attacks(&mut world, hall, new), "remembered itself");
    }

    /// The masks are saved: a world loaded from a save holds the same images, and a click on it
    /// goes the same way. A save of version 305 has none, and takes explored, dark ground for one.
    #[test]
    fn images_are_saved_from_version_306() {
        let mut fixture = fixture();
        let mut played = fixture.world(2);
        let building = played.spawn(2, 4, 40.5, 40.5, None).expect("a building");
        let other = played.spawn(2, 4, 24.5, 56.5, None).expect("another");
        mark_explored(&mut played, 3);
        let stood = *played.unit(building).unwrap();
        played.footprint_sight(&stood, 1, true);
        played.update_fog_images();
        played.footprint_sight(&stood, 1, false);
        played.update_fog_images();
        let fogs = [building, other].map(|id| played.unit(id).unwrap().fog);
        assert_eq!(fogs.map(|fog| fog.images), [1 << 1, 0], "the one seen and lost");
        let mut bytes = vec![0u8; 1 << 22];
        let length = crate::save::save(&played, &mut bytes).unwrap() as usize;
        let mut second = self::fixture();
        let mut loaded = second.world(1);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!([building, other].map(|id| loaded.unit(id).unwrap().fog), fogs, "as played");
        let older = crate::save::tests::without_fog_images(&played, &bytes[..length]);
        let mut third = self::fixture();
        let mut loaded = third.world(1);
        crate::save::load(&mut loaded, &older).unwrap();
        let images = [building, other].map(|id| loaded.unit(id).unwrap().fog.images);
        assert_eq!(images, [1 << 1 | 1 << 3, 1 << 3], "from the ground alone");
    }

    /// A NeoEE save's images are the file's and no others: one a player and building however
    /// many tiles it lies on, none for a unit or a player the world lacks.
    #[test]
    fn a_file_s_images_are_taken_as_they_are() {
        let mut fixture = fixture();
        let mut world = fixture.world(2);
        let building = world.spawn(2, 4, 40.5, 40.5, None).expect("a building");
        mark_explored(&mut world, 3);
        let of =
            |unit_id, player| scenario::map_fields::Doppelganger { unit_id, player, complex: None };
        let records = [of(building, 1), of(building, 1), of(0x0700_0001, 1), of(building, 9)];
        assert_eq!(world.restore_fog_images(&records), 1, "once");
        assert_eq!(world.unit(building).unwrap().fog.images, 1 << 1, "player 1's alone");
    }

    /// A wonder's site laid out of its owner's sight leaves its owner's image, as any site's does
    /// (0040e70f, which asks nothing of the class), though no sight lost leaves one of a wonder:
    /// an enemy's rally click that names the site then makes an attack (`cargo edges` seed 20).
    #[test]
    fn a_wonder_s_site_laid_in_the_dark_is_its_owner_s_image() {
        let mut fixture = fixture();
        let wonder = fixture.techs.iter_mut().find(|t| t.id == 9200).expect("the tech");
        wonder.kind = crate::epochs::WONDER_KIND;
        let mut world = fixture.world(1);
        world.set_war(2, 1, true);
        let hall = world.spawn(1, 4, 24.5, 56.5, None).expect("a hall");
        let site = world.spawn_foundation(2, 4, (40.5, 40.5)).expect("a site");
        world.selection_add(1, hall);
        assert!(crate::sight::waiting_to_begin(world.unit(site).unwrap()), "not begun");
        world.update_fog_images();
        assert!(world.is_wonder(world.unit(site).unwrap()), "a wonder");
        assert_eq!(world.unit(site).unwrap().fog.images, 1 << 2, "its owner's alone");
        assert!(attacks(&mut world, hall, site), "whosever image it is");
    }
}
