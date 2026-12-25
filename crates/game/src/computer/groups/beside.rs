//! A computer player's attack groups beside those the original saved at the same tick
//! (`computer::beside_save`): each saved sub-group, made as a load makes it
//! (`super::load::sub_group`), and the port's of the same id, field by field. A member's update
//! time and what a load starts afresh (the route's query, the lists of enemies, the cached
//! position) are in no record and not compared. Nothing in the simulation reads it.

use super::super::beside_lists::{Differ, place, tell};
use super::store::View;
use super::{GROUPS_MAX, Head, SubGroup};
use crate::world::World;
use scenario::computer_fields::{CombatManager, Request};
use scenario::persist::Field as _;

/// The fields of a sub-group's head a record gives.
const FIELDS: usize = 31;

/// Those fields' names and values, in the record's order.
fn fields(of: &Head) -> [(&'static str, i64); FIELDS] {
    let id = |id: Option<u32>| id.map_or(-1, i64::from);
    assert!(of.id != 0, "a sub-group made");
    let fields = [
        ("state", i64::from(of.state)),
        ("kind", i64::from(of.kind)),
        ("mode", i64::from(of.mode)),
        ("active", i64::from(of.active)),
        ("target", id(of.target)),
        ("location", place(of.location)),
        ("point", place(of.point)),
        ("leg", place(of.leg)),
        ("legs", i64::from(of.legs)),
        ("low", place(of.low)),
        ("high", place(of.high)),
        ("scan time", i64::from(of.scan_ms)),
        ("next time", i64::from(of.next_ms)),
        ("retarget time", i64::from(of.retarget_ms)),
        ("wait time", i64::from(of.wait_ms)),
        ("farther", i64::from(of.farther)),
        ("aggressiveness", i64::from(of.aggressiveness.0)),
        ("splits", i64::from(of.splits)),
        ("standby", i64::from(of.standby)),
        ("post", i64::from(of.post)),
        ("formation", i64::from(of.formation)),
        ("requested", i64::from(of.requested)),
        ("request's order", i64::from(of.sequence)),
        ("request's expiry", i64::from(of.expiry_ms)),
        ("landing", place(of.landing)),
        ("boarding", i64::from(of.boarding)),
        ("far point", place(of.far)),
        ("landings used", i64::from(of.used_count)),
        ("carrier", i64::from(of.carrier)),
        ("passage", i64::from(of.passage)),
        ("route's first leg", place(of.route[0])),
    ];
    assert!(fields.iter().all(|(name, _)| !name.is_empty()), "each named");
    fields
}

/// One sub-group's fields, members and slots; each difference at the sub-group's id.
fn sub_group(file: &SubGroup, port: &View<'_>, differ: &mut Differ<'_>) {
    let id = file.head.id;
    assert!(id == port.head.id, "the same sub-group");
    for ((name, file), (_, port)) in fields(&file.head).into_iter().zip(fields(port.head)) {
        tell(differ, (name, id), file, port);
    }
    // The first landing used and its time, zero with none, as the list's first slot reads.
    let first = |used: &[((u16, u16), u32)]| used.first().copied().unwrap_or(((0, 0), 0));
    let (file_used, port_used) = (first(file.used()), first(port.used));
    tell(differ, ("first landing used", id), place(file_used.0), place(port_used.0));
    tell(differ, ("its time", id), i64::from(file_used.1), i64::from(port_used.1));
    let count = |of: usize| i64::try_from(of).expect("a bounded list");
    tell(differ, ("members", id), count(file.members.len()), count(port.members.len()));
    for (file, port) in file.members.iter().zip(port.members) {
        let unit = |id: Option<u32>| id.map_or(-1, i64::from);
        for (name, file, port) in [
            ("member", i64::from(file.id), i64::from(port.id)),
            ("member's state", i64::from(file.state), i64::from(port.state)),
            ("member's outcome", i64::from(file.outcome), i64::from(port.outcome)),
            ("member's mark", i64::from(file.marked), i64::from(port.marked)),
            ("member's standby", i64::from(file.standby), i64::from(port.standby)),
            ("member's retarget", i64::from(file.retarget_ms), i64::from(port.retarget_ms)),
            ("member's target", unit(file.target), unit(port.target)),
        ] {
            tell(differ, (name, id), file, port);
        }
        let share = |of: super::Share| i64::from(of.value().to_bits());
        tell(differ, ("member's courage", id), share(file.courage), share(port.courage));
        tell(differ, ("member's boldness", id), share(file.boldness), share(port.boldness));
    }
    tell(differ, ("slots", id), count(file.slots.len()), count(port.slots.len()));
    for (file, port) in file.slots.iter().zip(port.slots) {
        tell(differ, ("slot's unit", id), i64::from(file.unit), i64::from(port.unit));
        let open = file.unit == 0 && port.unit == 0;
        if open {
            tell(differ, ("slot's class", id), i64::from(file.class), i64::from(port.class));
            tell(differ, ("slot's order", id), i64::from(file.ordered), i64::from(port.ordered));
        }
    }
}

impl World<'_> {
    /// Every sub-group of `player`'s saved combat manager beside the port's of its id; one only
    /// one side has is told, and one the load would refuse.
    #[allow(clippy::large_stack_arrays, reason = "bounded lists, no allocation")]
    pub(in crate::computer) fn beside_groups(
        &self,
        player: u8,
        combat: &CombatManager<'_>,
        differ: &mut Differ<'_>,
    ) {
        assert!(player != 0, "the world has no groups");
        let now = self.now_milliseconds();
        let mut requests = [(0i32, 0u16, Request::blank()); super::store::KEPT_MAX];
        let mut count = 0usize;
        for (sequence, request) in (0u16..).zip(combat.requests.iter()).take(requests.len()) {
            requests[count] = (request.key, sequence, request);
            count += 1;
        }
        let made = |slot: &usize| self.groups.group(player, *slot).mission.is_some();
        let groups = i64::try_from((0..GROUPS_MAX).filter(made).count()).expect("bounded");
        tell(differ, ("attack groups", 0), i64::from(combat.groups.count()), groups);
        let saved_subs = || combat.groups.iter().flat_map(|g| g.subgroups.iter());
        for saved in saved_subs() {
            let id = saved.common.words[0];
            let port = self.groups.views(player).find(|(_, sub)| sub.id == id);
            let file = super::load::sub_group(self, (player, now), &saved, &requests[..count]);
            match (file, port) {
                (Ok(file), Some((_, port))) if id != 0 => sub_group(&file, &port, differ),
                (Err(why), _) => {
                    let why = i64::try_from(why).expect("a reason's index");
                    differ("sub-group refused", id, why, -1);
                }
                _ => differ("sub-group only in the save", id, 1, 0),
            }
        }
        for (_, sub) in self.groups.views(player) {
            if !saved_subs().any(|saved| saved.common.words[0] == sub.id) {
                differ("sub-group only in the port", sub.id, 0, 1);
            }
        }
        assert!(count <= requests.len(), "a bounded list");
    }
}
