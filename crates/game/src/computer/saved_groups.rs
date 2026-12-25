//! A computer player's personnel requests, attack groups, aid packages and explorers' requests
//! as its record saves them (`EECPPersonnel::Save` 00483ae4, `SaveAttackGroups`, the aid's
//! `Save` 00477656 and `EECPExplorationManager::Save`), from the world alone: the inverse of
//! `computer::groups::load`, `World::load_aid` and `World::load_explore_requests`
//! (`notes/saved-games-format.md` 11).
//!
//! **The requests' keys.** The personnel keeps its requests in a map by id (`+0x14`), each id
//! the counter `+0x2c` as the request was made, so the map's order is the order they were made.
//! The port keeps that order as each request's place in a 16-bit sequence and the counter
//! (`Pool::request_counter`); the load gives each file request its rank. So a request's key is
//! written as the counter less its age, which keeps the order and puts the counter past every
//! key, and what a load reads back is the same ranks. A sub-group with
//! no request names -1 (0045ddb0). The port's keys start at 1, though the original's start at 0,
//! so that a build that read 0 as none loads them all.
//!
//! **What is not the port's.** Where a record holds a word the port has no field for (a
//! member's `+0x50`, `+0x54`, `+0x68` and `+0x6c`, a sub-group's `+0x1ac`, `+0x1b0`, `+0x1b8`,
//! `+0x1d4`, `+0x1dc..+0x1de`), the writer gives the value the original's constructor gives;
//! `notes/saved-games-format.md` 11 lists which of them play reads.

use super::groups::Emptied;
use super::groups::{Group, Head, Member, Mission, SUBS, View};
use super::personnel::ExploreRequest;
use crate::save_player::Pieces;
use crate::world::World;
use scenario::computer_fields::{
    AttackGroup, CombatManager, GroupBase, GroupOrder, GroupTask, LandPart, Member as Saved,
    Package as SavedPackage, Request, RequestItem, Spot, SubGroup as SavedSub, SubGroupCommon,
};
use scenario::persist::{Field as _, List};

/// The word a slot, a target or a unit holds for none.
const NONE: u32 = u32::MAX;
/// How long a request stands after it is made (`+0x34 = +0x30 + 600000`, `FUN_00481caa`).
const REQUEST_STANDS_MS: u32 = 600_000;
/// The scan's reach the port counts past (`+0x198` less this, `SubGroup::farther`).
const SCAN_BASE: i32 = 13;
/// The word a route's leg holds as the user's saves mostly have it (`+0x60`'s second word).
const LEG_WORD: u32 = 1;
/// The location kinds a task's base saves (`EECPILocation +0xc`, `LocationObject`).
const LOCATION_TOWN: i32 = 5;
const LOCATION_AREA: i32 = 1;
const LOCATION_CHOKE: i32 = 2;
const LOCATION_FOREST: i32 = 3;
const LOCATION_HILL: i32 = 7;
const LOCATION_RECTANGLE: i32 = 8;
const LOCATION_CLIFF: i32 = 10;
/// The order kinds a group's queue saves (`+0x2c`): a removal, a split, and the `SetState(0)`
/// that follows a switch's split.
const ORDER_REMOVE: i32 = 1;
const ORDER_SPLIT: i32 = 2;
const ORDER_RESET: i32 = 7;
/// Requests one player keeps at most: one a sub-group and the explorers'.
const REQUESTS_MAX: usize = super::groups::store::KEPT_MAX + super::personnel::EXPLORE_REQUESTS_MAX;

/// A request as the writer orders it: its key, and either a sub-group's place or an explorer's
/// request.
#[derive(Clone, Copy)]
enum Asked {
    Sub(i32, (usize, usize)),
    Explorer(i32, ExploreRequest),
}

impl Asked {
    fn key(&self) -> i32 {
        let (Asked::Sub(key, _) | Asked::Explorer(key, _)) = *self;
        assert!(key > 0, "a key the counter gave");
        key
    }
}

/// The keys of `player`'s requests: each one's sequence as a key below the counter, which is
/// returned too. A counter that wrapped past a request's sequence lifts every key by 65536. Every
/// key is above 0.
struct Keys {
    counter: u32,
}

impl Keys {
    fn of(world: &World<'_>, player: u8) -> Keys {
        let pool = &world.personnel[usize::from(player)];
        let counter = pool.request_counter();
        let wrapped =
            world.groups.views(player).any(|(_, s)| s.requested && pool.age(s.sequence) > counter)
                || pool.explore_requests().iter().any(|r| pool.age(r.sequence) > counter);
        // One more than the port's, whose first request has the sequence 0: the builds before
        // 2026-12-23 read a sub-group's 0 as no request, and still load what this one writes.
        let counter = 1 + u32::from(counter) + if wrapped { 0x1_0000 } else { 0 };
        assert!(counter <= 0x2_0000, "a 16-bit counter, lifted once at most");
        assert!(wrapped || counter <= 0x1_0000, "lifted only when wrapped");
        Keys { counter }
    }

    fn key(&self, world: &World<'_>, player: u8, sequence: u16) -> i32 {
        let pool = &world.personnel[usize::from(player)];
        let age = u32::from(pool.age(sequence));
        assert!(age < self.counter, "a request made before the counter");
        let key = i32::try_from(self.counter - age).expect("below 0x20000");
        assert!(age == 0 || u32::try_from(key).expect("whole") < self.counter, "below it");
        key
    }
}

/// A task's location base (`FUN_0047c5f9`): the point, then the object it names (its id, its
/// kind and its owner).
fn location(
    world: &World<'_>,
    point: (u16, u16),
    object: super::location_object::LocationObject,
) -> GroupBase {
    use super::location_object::LocationObject;
    let (word, signed, tail) = match object {
        LocationObject::None => (0, 0, 0),
        LocationObject::Town { owner, id } => (id, LOCATION_TOWN, u32::from(owner)),
        LocationObject::Area { id } => (u32::from(id), LOCATION_AREA, 0),
        LocationObject::Forest { id } => (u32::from(id), LOCATION_FOREST, 0),
        LocationObject::Choke { id } => (u32::from(id), LOCATION_CHOKE, 0),
        LocationObject::Hill { id } => (u32::from(id), LOCATION_HILL, 0),
        LocationObject::Cliff { id } => (u32::from(id), LOCATION_CLIFF, 0),
        LocationObject::Rectangle { id } => (world.rectangle_serial(id), LOCATION_RECTANGLE, 0),
    };
    let base = GroupBase { tile: [i32::from(point.0), i32::from(point.1)], word, signed, tail };
    assert!(signed != 0 || word == 0, "none names no id");
    assert!(base.tile[0] >= 0 && base.tile[1] >= 0, "a tile");
    base
}

/// A bare point's base.
fn base(point: (u16, u16)) -> GroupBase {
    let place = GroupBase { tile: [i32::from(point.0), i32::from(point.1)], ..GroupBase::blank() };
    assert!(place.word == 0 && place.signed == 0, "none names no id");
    assert!(place.tile[0] >= 0, "a tile");
    place
}

/// A saved point: (0, 0), which the load reads as none, for the original's -10000 too.
fn spot(tile: (u16, u16), word: u32) -> Spot {
    let spot = Spot { tile: [i32::from(tile.0), i32::from(tile.1)], word };
    assert!(spot.tile[0] >= 0, "a tile");
    assert!(spot.tile[1] >= 0, "a tile");
    spot
}

/// One member's record (`EECPAttackSubGroupUnit::Save`, read back by `groups::load::member`):
/// the word `+0x54`, which the record also leads with, and the floats `+0x6c` and `+0x68` as the
/// constructor (00461551) leaves them. That word is the kind of record its class gets
/// ([`super::prophets::record_kind`]), and the load makes a record of it: written 0, a priest
/// came back in NeoEE as a fighter and went for a building it could not convert.
fn member(world: &World<'_>, member: &Member) -> Saved {
    let kind = world.unit(member.id).map_or(0, |u| super::prophets::record_kind(world, u));
    let saved = Saved {
        kind,
        base: GroupBase::blank(),
        words: [member.id, member.target.unwrap_or(NONE), member.retarget_ms, member.priority],
        flags: [u8::from(member.marked), 0, u8::from(member.standby)],
        word_54: kind,
        floats: [0.5, member.boldness.value(), member.courage.value(), 0.5],
        word_50: NONE,
        words_58: [i32::from(member.state), i32::from(member.outcome)],
    };
    assert!(saved.words[0] != 0, "a unit");
    assert!(saved.words[1] != member.id, "nobody attacks itself");
    saved
}

/// The last kind of sub-group the original makes, the Anti Matter Storms'
/// (`GetSubGroupKindForClass_00455986`), and the same as saved. It is a helicopters' sub-group,
/// so its record has a land sub-group's part.
const KIND_STORM: u8 = 8;
const KIND_STORM_SAVED: i32 = 8;
const _: () = assert!(KIND_STORM as i32 == KIND_STORM_SAVED, "one kind");

/// The kind a sub-group at `place` saves as: its type's, a transport's its carrier's. A
/// hurricane's is 7 and an Anti Matter Storm's 8 (`GetSubGroupKindForClass_00455986`), which
/// `Save` (00456d76) writes as any other and `Load` (00455a2f) makes a ships' and a helicopters'
/// sub-group of.
fn kind_at(place: usize, head: &Head) -> i32 {
    let type_ = (0u8..=8).find(|t| super::groups::places_of(*t).any(|p| p == place));
    let kind = match type_ {
        Some(3 | 4) => head.carrier,
        Some(type_) => type_,
        None => 0,
    };
    assert!(place < SUBS, "a place in the group");
    assert!(kind <= KIND_STORM, "a kind the original makes");
    let ferry = matches!(type_, Some(3 | 4));
    assert!(ferry == matches!(kind, 3 | 4), "a transport's place holds a ship's or an airplane's");
    i32::from(kind)
}

/// The group's task kind and mode (`+0x28`, `+0x2c` of its task), from its mission and its
/// sub-groups' kinds, which is all the port keeps of it: a defence as kind 1 (the user's saves
/// hold 1 for most and 10, the answer to an attack, for the rest; every test that reads the kind
/// takes 1, 10 and 11 alike, `groups::holds`), an attack on a wonder (a sub-group of kind 12) as
/// kind 12 in mode 3, and any other as no task (kind 0, mode 0, its first flag clear), as the saves
/// hold them; a defence's mode is 2.
fn group_kind(group: &Group, subs: &[SavedSub<'_>]) -> (i32, i32) {
    use super::groups::{KIND_DEFEND, KIND_WONDER};
    let wonder = subs.iter().any(|s| s.common.task.signed[0] == i32::from(KIND_WONDER));
    let kind = match group.mission {
        Some(Mission::Defend) => (i32::from(KIND_DEFEND), 2),
        Some(Mission::Attack) if wonder => (i32::from(KIND_WONDER), 3),
        Some(Mission::Attack | Mission::Personnel) | None => (0, 0),
    };
    assert!(group.mission.is_some(), "a group in use");
    assert!(kind.0 >= 0, "a kind");
    kind
}

/// The order kinds `posted` saves as (`FUN_00441d0b`).
fn order(id: u32, kind: i32) -> GroupOrder {
    let mut order = GroupOrder::blank();
    (order.words, order.signed) = ([id, 0, NONE], [0, kind]);
    assert!(id != 0, "a sub-group's id");
    assert!(kind > 0, "a kind");
    order
}

impl World<'_> {
    /// The personnel's requests, its counter, the attack groups, the aid and the explorers'
    /// requests of computer player `player`, into `combat` and `exploration`.
    #[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
    pub(super) fn write_personnel<'a>(
        &self,
        player: u8,
        (combat, exploration): (&mut CombatManager<'a>, &mut List<'a, u32>),
        pieces: &mut Pieces<'a>,
    ) -> Result<(), scenario::Error> {
        let keys = Keys::of(self, player);
        let mut asked = [Asked::Sub(0, (0, 0)); REQUESTS_MAX];
        let mut count = 0usize;
        for ((slot, place), sub) in self.groups.views(player).filter(|(_, s)| s.requested) {
            asked[count] = Asked::Sub(keys.key(self, player, sub.sequence), (slot, place));
            count += 1;
        }
        let pool = &self.personnel[usize::from(player)];
        for request in pool.explore_requests() {
            asked[count] = Asked::Explorer(keys.key(self, player, request.sequence), *request);
            count += 1;
        }
        let asked = &mut asked[..count];
        asked.sort_unstable_by_key(Asked::key);
        let mut requests = [Request::blank(); REQUESTS_MAX];
        for (made, request) in requests.iter_mut().zip(asked.iter()) {
            *made = self.written_request(player, request, pieces)?;
        }
        combat.requests = pieces.gather(requests[..count].iter().copied())?;
        combat.personnel_word = keys.counter;
        combat.personnel = self.written_pending(player, pieces)?;
        combat.groups = self.written_groups(player, &keys, pieces)?;
        combat.words[0] = combat.groups.count() + 1;
        self.write_aid(player, combat, pieces)?;
        let explorers = pool.explore_requests().iter().map(|r| keys.key(self, player, r.sequence));
        *exploration = pieces.gather(explorers.map(|k| u32::try_from(k).expect("a key")))?;
        assert!(count <= REQUESTS_MAX, "a bounded list");
        assert!(asked.windows(2).all(|w| w[0].key() < w[1].key()), "each key once");
        Ok(())
    }

    /// One request's record (`EECPPersonnelRequest::Save`, read back by `take_request` and
    /// `load_explore_requests`): its slots (the unit, else none, then the class), the share of
    /// them filled (`ComputePerSlotAverage_00484d5a`), its key, and when it was made and lapses.
    #[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
    fn written_request<'a>(
        &self,
        player: u8,
        asked: &Asked,
        pieces: &mut Pieces<'a>,
    ) -> Result<Request<'a>, scenario::Error> {
        let class_of = |unit: u32| self.unit(unit).map_or(0, |u| u32::from(u.class));
        let item = |unit: u32, class: u32, ordered: bool| RequestItem {
            words: [if unit == 0 { NONE } else { unit }, class, NONE],
            flag: u8::from(ordered || unit != 0),
        };
        let mut items = [RequestItem::blank(); super::groups::SLOTS_MAX];
        let mut request = Request::blank();
        let (mut emptied, mut surplus) = (Emptied::Unfilled, 0u16);
        let (count, expiry_ms) = match asked {
            Asked::Sub(_, (slot, place)) => {
                let view = self.groups.view((player, *slot, *place));
                (emptied, surplus) = (view.head.emptied, view.head.surplus);
                for (made, s) in items.iter_mut().zip(view.slots) {
                    let class = if s.unit == 0 { u32::from(s.class) } else { class_of(s.unit) };
                    *made = item(s.unit, class, s.ordered);
                }
                // Its place: the area (`+0x28`), the town (`+0x2c`) and the tile (`+0x18`).
                let (x, y) = view.head.asked_at;
                (request.half, request.tile) = (view.head.asked_area, [x.into(), y.into()]);
                request.word = i32::from_ne_bytes(view.head.home.to_ne_bytes());
                (view.slots.len(), view.expiry_ms)
            }
            Asked::Explorer(_, explorer) => {
                items[0] = item(explorer.unit, u32::from(explorer.class), true);
                // Asked in an area alone (`FUN_00482f68`): the largest water for a ship.
                request.half = super::explore::request_area(self, explorer.class);
                (usize::from(explorer.class != 0), explorer.until_ms)
            }
        };
        let items = &items[..count];
        let filled = items.iter().filter(|i| i.words[0] != NONE).count();
        #[allow(clippy::cast_precision_loss, reason = "a few slots")]
        let share = match emptied {
            Emptied::Filled | Emptied::Struck | Emptied::Closed => 1.0,
            Emptied::Unfilled if items.is_empty() => 0.0,
            Emptied::Unfilled => (filled + usize::from(surplus)) as f32 / items.len() as f32,
        };
        request.key = asked.key();
        request.items = pieces.gather(items.iter().copied())?;
        (request.float, request.signed) = (share, request.key);
        request.tail = [expiry_ms.wrapping_sub(REQUEST_STANDS_MS), expiry_ms];
        assert!(filled <= items.len(), "a share of the slots");
        assert!(player != 0, "the world asks for nobody");
        Ok(request)
    }

    /// The attack groups (`SaveAttackGroups`, read back by `load_groups`), each group's
    /// sub-groups in the order they were pushed.
    #[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
    fn written_groups<'a>(
        &self,
        player: u8,
        keys: &Keys,
        pieces: &mut Pieces<'a>,
    ) -> Result<List<'a, AttackGroup<'a>>, scenario::Error> {
        let mut groups = [AttackGroup::blank(); super::groups::GROUPS_MAX];
        let mut count = 0usize;
        for (slot, group) in self.groups.of(player).iter().enumerate() {
            if group.mission.is_none() {
                continue;
            }
            groups[count] = self.written_group(player, (slot, group), keys, pieces)?;
            // The group's id (`+0x64`) from the combat manager's counter `+0x58`, which the port
            // does not keep: the groups are numbered from 1 in their order, the counter past them.
            groups[count].word = u32::try_from(count + 1).expect("a few groups");
            count += 1;
        }
        assert!(count <= super::groups::GROUPS_MAX, "a bounded list");
        assert!(player != 0, "the world has no groups");
        pieces.gather(groups[..count].iter().copied())
    }

    /// One group's record (`EECPAttackGroup::Save`): its task (its mission's kind, its enemy and
    /// point), its sub-groups in its vector's order (`Groups::vector`, `FUN_00454c70`), its
    /// posted orders and its area.
    #[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
    fn written_group<'a>(
        &self,
        player: u8,
        (slot, group): (usize, &Group),
        keys: &Keys,
        pieces: &mut Pieces<'a>,
    ) -> Result<AttackGroup<'a>, scenario::Error> {
        // Those made with the group stand in the order of their types and not of the port's
        // places, where the sea's come before the land's.
        let (places, count) = self.groups.vector(player, slot);
        let mut subs = [SavedSub::blank(); super::groups::store::KEPT_MAX];
        for (made, place) in subs.iter_mut().zip(&places[..count]) {
            let view = self.groups.view((player, slot, *place));
            *made = self.written_sub(player, (slot, *place, &view, group), keys, pieces)?;
        }
        let orders = self.groups.posted(player, slot).flat_map(|(place, posted)| {
            let id = self.groups.view((player, slot, usize::from(place))).id;
            let kinds: &[i32] = match posted {
                super::groups::Posted::Remove => &[ORDER_REMOVE],
                super::groups::Posted::Split => &[ORDER_SPLIT],
                super::groups::Posted::Switch => &[ORDER_SPLIT, ORDER_RESET],
            };
            kinds.iter().map(move |kind| order(id, *kind))
        });
        let (kind, mode) = group_kind(group, &subs[..count]);
        let task = GroupTask {
            base: base(group.point),
            words: [NONE, u32::from(group.enemy)],
            float: 0.0,
            signed: [kind, mode],
            flags: [u8::from(kind != 0), 0],
        };
        let saved = AttackGroup {
            task,
            subgroups: pieces.gather(subs[..count].iter().copied())?,
            orders: pieces.gather(orders)?,
            word: 0,
            half: group.area,
            flag: u8::from(group.finished),
        };
        assert!(count <= subs.len(), "a place each");
        let posted = self.groups.posted(player, slot).count();
        assert!(saved.orders.count() as usize <= 2 * posted, "two a posting at most");
        Ok(saved)
    }

    /// One sub-group's record (`EECPAttackSubGroup::Save` and its kind's, read back by
    /// `groups::load::sub_group`).
    fn written_sub<'a>(
        &self,
        player: u8,
        (slot, place, view, group): (usize, usize, &View<'_>, &Group),
        keys: &Keys,
        pieces: &mut Pieces<'a>,
    ) -> Result<SavedSub<'a>, scenario::Error> {
        let head: &Head = view;
        let members = pieces.gather(view.members.iter().map(|m| member(self, m)))?;
        let legs = head.route[..usize::from(head.legs)].iter().map(|t| spot(*t, LEG_WORD));
        let spots = pieces.gather(legs)?;
        let task = GroupTask {
            base: location(self, head.location, head.object),
            words: [head.target.unwrap_or(NONE), u32::from(head.enemy.unwrap_or(group.enemy))],
            float: 0.0,
            signed: [i32::from(head.kind), i32::from(head.mode)],
            flags: [u8::from(head.active), 0],
        };
        let request = if head.requested { keys.key(self, player, head.sequence) } else { -1 };
        let [low, high] = [head.low, head.high].map(|(x, y)| [i32::from(x), i32::from(y)]);
        let kind = kind_at(place, head);
        let common = SubGroupCommon {
            members,
            spots,
            rectangle: [low[0], low[1], high[0], high[1]],
            bases: [
                base(if head.taken { head.leg } else { (0, 0) }),
                location(self, head.point, head.point_object),
            ],
            task,
            signed: [request, SCAN_BASE + i32::from(head.farther)],
            float: head.aggressiveness.value(),
            words: [head.id, head.scan_ms, head.next_ms, 0, 0, head.retarget_ms, 0, head.wait_ms],
            word_a: i32::from(head.splits),
            word_b: u32::from(head.state),
            // The kind again: a load makes the sub-group by the kind before the record and then
            // reads this over it (`+0x1d4`, 0045cfea), and the original's next save goes by it.
            word_c: kind,
            flags: [0, 0, 0, u8::from(head.standby)],
            tail: [i32::from(head.post), i32::from(head.formation)],
        };
        let partner = self.partner_id((player, slot, place), group, head);
        let land = match kind {
            0 | 5 | KIND_STORM_SAVED => Some(LandPart {
                bases: [GroupBase::blank(), base(head.landing)],
                word: partner,
                signed: i32::from(head.boarding),
                flag: u8::from(super::land_route::waiting(head)),
                tiles: [[0, 0], [i32::from(head.far.0), i32::from(head.far.1)]],
                spots: pieces.gather(view.used.iter().map(|(tile, word)| spot(*tile, *word)))?,
            }),
            _ => None,
        };
        let transport = matches!(kind, 3 | 4).then_some((partner, i32::from(head.passage)));
        assert!(head.requested || view.slots.is_empty(), "slots in a request");
        assert!(!super::land_route::waiting(head) || land.is_some(), "only land plans routes");
        assert!(head.id != 0 || !head.requested || request >= 0, "an id or a request");
        Ok(SavedSub { kind, common, land, transport })
    }

    /// The id of the sub-group linked with `head` at `(player, slot, own)` (`+0x23c`, a
    /// transport's `+0x1e8`): its partner's in the same group; 0 with none. The original clears
    /// both sides as either lets go (00447079, 00450c80), where the port may leave the other
    /// naming a place and passes over it in play (`transport_group::partner`): such a side is
    /// written as naming nobody. Written by its id, NeoEE would take the link up again.
    fn partner_id(
        &self,
        (player, slot, own): (u8, usize, usize),
        group: &Group,
        head: &Head,
    ) -> u32 {
        let place = usize::from(head.partner).checked_sub(1).filter(|p| group.places.has(*p));
        let other = place.map(|place| self.groups.view((player, slot, place)));
        let linked = other.filter(|other| {
            usize::from(other.partner) == own + 1
                && (other.carrier == 0) != (head.carrier == 0)
                && other.occupied()
        });
        let id = linked.map_or(0, |other| other.id);
        assert!(head.partner != 0 || id == 0, "no partner, no id");
        assert!(slot < super::groups::GROUPS_MAX, "one of the player's groups");
        id
    }

    /// The military aid (`Save` 00477656, read back by `load_aid`): each package in its map's
    /// order, present while its town (by id, `FindTownById` 0055706e) still holds tiles (`+0x1c`); the
    /// sub-groups of one whose town has none go to the list `+0x14` instead. A package's own
    /// point (`+0x14`) is taken anew as it is written ([`Self::package_town`]): the load finds
    /// the town again by it.
    fn write_aid<'a>(
        &self,
        player: u8,
        combat: &mut CombatManager<'a>,
        pieces: &mut Pieces<'a>,
    ) -> Result<(), scenario::Error> {
        let packages = &self.aid[usize::from(player)];
        #[allow(clippy::large_stack_arrays, reason = "a fixed-capacity list, no allocation")]
        let mut saved = [SavedPackage::blank(); super::aid::PACKAGES_MAX];
        #[allow(clippy::large_stack_arrays, reason = "as many as the packages list, once a save")]
        let mut left = [0u32; super::aid::PACKAGES_MAX * super::aid::PACKAGE_IDS_MAX];
        let (mut count, mut left_count) = (0usize, 0usize);
        for package in packages.iter().filter(|p| p.ally != 0) {
            let found = self.package_town(package);
            let town = found.map(|f| f.0);
            let (x, y) = found.map_or((0, 0), |f| f.1);
            let ids = pieces.gather(package.listed().iter().copied())?;
            let present = town.is_some_and(|t| t.tiles > 0);
            if !present {
                for id in package.listed() {
                    left[left_count] = *id;
                    left_count += 1;
                }
            }
            let words = [
                x,
                y,
                u32::from(package.ally),
                package.threat.to_bits(),
                town.map_or(package.town_id, |t| t.id),
                u32::from(package.threatened),
                package.next_ms,
                u32::from(package.enemy),
                package.expiry_ms,
            ];
            saved[count] = SavedPackage { present: u8::from(present), package: Some((ids, words)) };
            if !present {
                saved[count].package = None;
            }
            count += 1;
        }
        combat.packages = pieces.gather(saved[..count].iter().copied())?;
        combat.aid_units = pieces.gather(left[..left_count].iter().copied())?;
        assert!(count <= super::aid::PACKAGES_MAX, "a bounded map");
        assert!(left_count <= left.len(), "a bounded list");
        Ok(())
    }

    /// The personnel's set of units no group took (`+0x1c`, `FUN_00482425` inserts each unit its
    /// tests turn away, and only a load's restart empties it), as the pool keeps it (`Pool::pend`).
    fn written_pending<'a>(
        &self,
        player: u8,
        pieces: &mut Pieces<'a>,
    ) -> Result<List<'a, u32>, scenario::Error> {
        let pending = self.personnel[usize::from(player)].pending();
        assert!(pending.len() <= super::personnel::PENDING_MAX, "a bounded set");
        assert!(usize::from(player) < crate::world::PLAYER_COUNT_MAX, "a player slot");
        pieces.gather(pending.iter().copied())
    }

    /// The town a package covers, among its ally's (`aid::place_among`), and the first point of
    /// its set as `BuildPointList` (1005fc87) lists it: the greatest x, and of that column the
    /// least y. `EECPMilitaryAidPackage::Save` (004812a5) stores that point over the package's
    /// own (00480b56), which was the town's centre when the package was made.
    #[allow(clippy::large_stack_arrays, reason = "a player's town tiles, no allocation")]
    pub(super) fn package_town(
        &self,
        package: &super::aid::Package,
    ) -> Option<(super::towns::Town, (u32, u32))> {
        let mut points = [(0i32, 0i32); super::towns::POINTS_MAX];
        let town = super::aid::find_town(self, package, &mut points)?;
        assert!(package.ally != 0, "a package in use");
        assert!(town.points > 0 || town.tiles == 0, "its point set listed");
        let set = town.point_set(&points).points();
        let first = set.iter().max_by_key(|p| (p.0, core::cmp::Reverse(p.1)));
        let (x, y) = first.copied().unwrap_or((0, 0));
        let tile = |v: i32| u32::try_from(v).expect("a tile of the map");
        Some((town, (tile(x), tile(y))))
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::{Keys, Mission, World};
    use crate::computer::intelligence::{LAND, SEA};
    use crate::computer::{ATTRIBUTE_COUNT, Attribute, Computers, Difficulty, Roster};
    use crate::save_player::Pieces;
    use crate::world::tests::Fixture;
    use scenario::persist::Field;
    use std::vec;
    use std::vec::Vec;

    /// The sub-groups made with an attack group stand in its record as in the group's vector,
    /// which every update walks: the land's (kind 0) and then the sea's (kind 1), the order of
    /// their types (`FUN_00454c70`), though the port keeps the sea's in the place before the
    /// land's. One pushed later follows them. The land's record says whether its route query still
    /// waits for its search (0044c324): one done, or none, does not.
    #[test]
    fn sub_groups_are_saved_in_the_vectors_order() {
        const { assert!(SEA < LAND, "the places' order is not the vector's") };
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(7);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        let soldier = world.spawn(1, 1, 30.5, 25.5, None).unwrap();
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Hard);
        let mission = (Mission::Defend, 2, (5, 5), None);
        let slot = computers.form_group(&mut world, 1, mission, &[soldier]).unwrap();
        let mut sea = world.groups.sub((1, slot, LAND));
        sea.id += 1;
        world.groups.put((1, slot, SEA), &sea);
        let saved = |world: &World<'_>| {
            let mut room = vec![0u8; 1 << 16];
            let mut pieces = Pieces { rest: &mut room };
            let group = world.groups.group(1, slot);
            let keys = Keys::of(world, 1);
            let record = world.written_group(1, (slot, group), &keys, &mut pieces).unwrap();
            assert!(record.subgroups.iter().all(|s| s.common.word_c == s.kind), "said twice");
            let kinds: Vec<(i32, u32)> =
                record.subgroups.iter().map(|sub| (sub.kind, sub.common.words[0])).collect();
            kinds
        };
        assert_eq!(saved(&world), [(0, sea.id - 1), (1, sea.id)], "the land's first");
        for (at, ordinal) in [(SEA, 1), (LAND, 2)] {
            world.groups.head_mut((1, slot, at)).expect("kept").ordinal = ordinal;
        }
        assert_eq!(saved(&world), [(1, sea.id), (0, sea.id - 1)], "then by when each was pushed");
        for (query, done, flag) in [(0, false, 0), (5, false, 1), (5, true, 0)] {
            let head = world.groups.head_mut((1, slot, LAND)).expect("kept");
            (head.query, head.done) = (query, done);
            let mut room = vec![0u8; 1 << 16];
            let mut pieces = Pieces { rest: &mut room };
            let (group, keys) = (world.groups.group(1, slot), Keys::of(&world, 1));
            let record = world.written_group(1, (slot, group), &keys, &mut pieces).unwrap();
            let land = record.subgroups.iter().find_map(|sub| sub.land).expect("the land's");
            assert_eq!(land.flag, flag, "waiting only while its search is");
        }
    }

    /// A hurricane and an Anti Matter Storm in an army are saved as sub-groups of kinds 7 and 8
    /// (00455986, 00456d76), the storm's with a land sub-group's part as `Load` (00455a2f) reads
    /// it. The writer allowed no kind past 6 and stopped the game at the save.
    #[test]
    fn storms_in_an_army_are_saved_as_their_own_kinds() {
        use crate::computer::groups::{HURRICANE, STORM};
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(7);
        world.set_war(1, 2, true);
        world.set_war(2, 1, true);
        let soldier = world.spawn(1, 1, 30.5, 25.5, None).unwrap();
        let attributes = [Attribute::default(); ATTRIBUTE_COUNT];
        let roster = Roster { citizen: 2, town_center: 4, ..Roster::default() };
        let computers = Computers::new(&world, 1 << 1, &attributes, roster, Difficulty::Hard);
        let mission = (Mission::Defend, 2, (5, 5), None);
        let slot = computers.form_group(&mut world, 1, mission, &[soldier]).unwrap();
        for (more, at) in [(1, HURRICANE), (2, STORM)] {
            let mut sub = world.groups.sub((1, slot, LAND));
            (sub.id, sub.landing) = (sub.id + more, (9, 11));
            world.groups.put((1, slot, at), &sub);
        }
        let mut room = vec![0u8; 1 << 16];
        let mut pieces = Pieces { rest: &mut room };
        let (group, keys) = (world.groups.group(1, slot), Keys::of(&world, 1));
        let record = world.written_group(1, (slot, group), &keys, &mut pieces).unwrap();
        for (kind, has_land) in [(0, true), (7, false), (8, true)] {
            let sub = record.subgroups.iter().find(|sub| sub.kind == kind).expect("saved");
            assert_eq!(sub.common.word_c, kind, "said twice");
            assert_eq!(sub.land.is_some(), has_land, "kind {kind}");
            assert!(sub.transport.is_none(), "no transport");
        }
        let storm = record.subgroups.iter().find_map(|s| s.land.filter(|_| s.kind == 8));
        assert_eq!(storm.expect("the storm's").bases[1], super::base((9, 11)), "its landing");
    }

    /// A transport and its party are written naming each other, and a transport whose party has
    /// let it go naming nobody (00447079 clears both sides, where the port leaves the transport's).
    /// RustEE wrote such a one as still carrying its old party: loaded, NeoEE's took the party up
    /// again and sailed off, and the port's disbanded (922002 hosted from tick 5,300, tick 29).
    #[test]
    fn a_transport_let_go_is_written_with_no_party() {
        use crate::computer::groups::{FERRIES, Group, Head, SubGroup};
        use crate::computer::transport_group::BY_SEA;
        let mut fixture = Fixture::sized(32);
        fixture.players = 3;
        let mut world = fixture.world(1);
        let named = |place: usize| u16::try_from(place + 1).unwrap();
        let ids = [20.5, 24.5].map(|x| world.spawn(1, 1, x, 20.5, None).unwrap());
        let made = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
        world.groups.begin(1, 0, made);
        let ferry = Head { id: 17, carrier: BY_SEA, partner: named(LAND), ..Head::EMPTY };
        world.groups.put((1, 0, FERRIES), &SubGroup::manned(ferry, &ids[1..]));
        let mut written = |party: u16| {
            let land = Head { id: 12, partner: party, ..Head::EMPTY };
            world.groups.put((1, 0, LAND), &SubGroup::manned(land, &ids[..1]));
            let mut room = vec![0u8; 1 << 16];
            let mut pieces = Pieces { rest: &mut room };
            let group = world.groups.group(1, 0);
            let keys = Keys::of(&world, 1);
            let record = world.written_group(1, (0, group), &keys, &mut pieces).unwrap();
            let words = |s: scenario::computer_fields::SubGroup<'_>| {
                (s.common.words[0], s.land.map(|l| l.word), s.transport.map(|t| t.0))
            };
            record.subgroups.iter().map(words).collect::<Vec<_>>()
        };
        let both = [(12, Some(17), None), (17, None, Some(12))];
        assert_eq!(written(named(FERRIES)), both, "each names the other");
        let neither = [(12, Some(0), None), (17, None, Some(0))];
        assert_eq!(written(0), neither, "let go, neither names anybody");
    }

    /// A package is written with the first point of its town's set, not with the centre it was
    /// made with: `Save` (004812a5) takes it anew (00480b56). In NeoEE's save of generated game
    /// 853 a computer player's package for its own town, made over the Capitol alone, names the
    /// tile of the building furthest along x.
    #[test]
    fn a_package_is_written_with_its_town_s_first_point() {
        use crate::computer::aid::Package;
        let mut fixture = Fixture::sized(64);
        fixture.players = 3;
        fixture.classes[4].unit_class = 2;
        let mut world = fixture.world(1);
        world.spawn(1, 4, 60.5, 60.5, None).unwrap();
        world.load_towns();
        let town_id = crate::computer::towns::nearest_own_town_id(&world, 1, (60, 60));
        world.aid[1][0] =
            Package { ally: 1, town_id, town: (60, 60), enemy: 2, ..Package::default() };
        let written = |world: &World<'_>| {
            let mut room = vec![0u8; 1 << 12];
            let mut combat = scenario::computer_fields::Computer::blank().combat;
            world.write_aid(1, &mut combat, &mut Pieces { rest: &mut room }).unwrap();
            let (_, words) =
                combat.packages.iter().next().unwrap().package.expect("its town stands");
            (words[0], words[1], words[4])
        };
        // A town holds the lowest tile of each building's footprint of two.
        assert_eq!(written(&world), (59, 59, town_id), "the only building");
        for (x, y) in [(64.5, 64.5), (64.5, 58.5), (57.5, 57.5)] {
            world.spawn(1, 4, x, y, None).unwrap();
        }
        world.load_towns();
        let town_id = crate::computer::towns::nearest_own_town_id(&world, 1, (60, 60));
        world.aid[1][0].town_id = town_id;
        assert_eq!(world.town_list(1).towns().len(), 1, "one town");
        let tiles = world.town_list(1).towns()[0].tiles;
        assert_eq!(tiles, 4, "of four buildings");
        let expected = (63, 57, town_id);
        assert_eq!(written(&world), expected, "the greatest x, then the least y");
        assert_eq!(world.aid[1][0].town, (60, 60), "the game's own keeps its centre");
    }

    /// As a saved game loads, each air sub-group with a member left makes slot 102's draws once
    /// (`RepairPointers` 0045da13, slot 96 at 0045dbd9, 00443952), as a change of its members
    /// does in play; a land one, and an air one whose airplanes are gone, make none. NeoEE's load
    /// of an oracle game drew 13 past the towns' points for two such sub-groups, and the birds
    /// hatched next flew elsewhere without them (sea 865, tick 33,000).
    #[test]
    fn a_loaded_air_sub_group_draws_once() {
        use crate::behavior::aircraft::tests::{spawn_circling, with_airfield};
        use crate::computer::groups::{Group, Head, Member, SubGroup};
        use crate::computer::intelligence::AIR;
        with_airfield(|world| {
            let planes = [(3.5, 3.5), (5.5, 3.5)].map(|at| spawn_circling(world, at));
            let flying = |ids: &[u32]| {
                let head = Head { id: 7, mode: 2, active: true, ..Head::EMPTY };
                let mut sub = SubGroup::from(head);
                for id in ids {
                    sub.members.push(Member { id: *id, ..Member::default() });
                }
                sub
            };
            let made = Group { mission: Some(Mission::Attack), enemy: 2, ..Group::default() };
            world.groups.begin(1, 0, made);
            let owed = |world: &mut World<'_>, place: usize, ids: &[u32]| {
                for at in [AIR, LAND] {
                    let sub = if at == place { flying(ids) } else { SubGroup::EMPTY };
                    world.groups.put((1, 0, at), &sub);
                }
                let mut room = vec![0u8; 1 << 16];
                let mut pieces = Pieces { rest: &mut room };
                let group = world.groups.group(1, 0);
                let keys = Keys::of(world, 1);
                let record = world.written_group(1, (0, group), &keys, &mut pieces).unwrap();
                assert_eq!(record.subgroups.count(), 1, "the one at its place");
                world.group_repair_draws(1, &record)
            };
            let draws = owed(world, AIR, &planes);
            assert!(draws >= 2, "the two ranges");
            assert_eq!(owed(world, LAND, &planes), 0, "a land one's slot 102 draws nothing");
            assert_eq!(owed(world, AIR, &[999]), 0, "nobody left");
            let start = world.random;
            crate::computer::air_orders::refresh(world, &flying(&planes));
            let expected = world.random_state();
            world.random = start;
            world.repair_draws[1] = draws;
            world.recording.loading = true;
            world.draw_repair(1);
            assert_eq!(world.random_state(), expected, "as a change of members draws");
            world.draw_repair(1);
            world.recording.loading = false;
            assert_eq!(world.random_state(), expected, "once a load");
        });
    }
}
