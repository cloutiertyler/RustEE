//! The person's selection and saved groups in the original's saved games.
//!
//! A player's record holds its selected group and its twenty saved ones (`EEPlayer::Load`
//! 005575f3 and its save, steps 13 and 16 of `notes/scenario-players-format.md`): each group's
//! formation (`EEGroup::Save` 005f6fea, `EEGroup::Load` 005f667d: 8 for none), a count and the
//! units' ids, and for the selection the saved group it came from last
//! (`EESelectedGroup::Save` 005f9583, -1 for none). The units are looked up as the game starts.
//! The formations are the simulation's (`game::formation_objects`), restored with the players;
//! the units are the interface's ([`crate::select::Selection`]), read and written here. The
//! port's digits reach the first ten groups: the others' units stay as the file had them, the
//! dead left out.

use game::world::World;
use scenario::persist::{self, List, Run};

/// The saved groups the digits reach (`crate::select`).
pub const GROUPS: usize = 10;

/// The person's slot, its selection and its saved groups, as unit ids.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Groups {
    pub player: u8,
    pub selected: Vec<u32>,
    pub groups: [Vec<u32>; GROUPS],
}

/// What the port's own save begins with when it keeps the person's saved groups.
const MAGIC: [u8; 4] = *b"EEGR";

impl Groups {
    /// `save`, the port's own, with the saved groups in front of it: [`MAGIC`], the player's
    /// slot (`u8`), then for each group a count (`u16`) and the units' ids (`u32`). The
    /// simulation's state holds the selection itself **[port: the original's record holds
    /// both]**.
    pub fn front(&self, save: &[u8]) -> Vec<u8> {
        assert!(!save.is_empty(), "something saved");
        let mut out = MAGIC.to_vec();
        out.push(self.player);
        for group in &self.groups {
            let count = group.len().min(crate::select::SELECTED_MAX);
            out.extend(u16::try_from(count).expect("a bounded group").to_le_bytes());
            out.extend(encoded(&group[..count]));
        }
        out.extend_from_slice(save);
        assert!(out.len() > save.len(), "the groups in front");
        out
    }
}

/// The saved groups in front of a save in the port's own format, and the rest of the file;
/// none and the file whole for a save from before they were kept, `Err` when they are cut short.
pub fn split(file: &[u8]) -> Result<(Option<Groups>, &[u8]), String> {
    let Some(rest) = file.strip_prefix(&MAGIC) else { return Ok((None, file)) };
    let cut = || "the saved groups are cut short".to_owned();
    let (player, mut rest) = rest.split_first().ok_or_else(cut)?;
    let mut groups = Groups { player: *player, ..Groups::default() };
    for group in &mut groups.groups {
        let (count, after) = rest.split_first_chunk::<2>().ok_or_else(cut)?;
        let count = usize::from(u16::from_le_bytes(*count));
        if count > crate::select::SELECTED_MAX {
            return Err("a saved group holds too many units".to_owned());
        }
        let (ids, after) = after.split_at_checked(count * 4).ok_or_else(cut)?;
        group
            .extend(ids.chunks_exact(4).map(|id| u32::from_le_bytes([id[0], id[1], id[2], id[3]])));
        rest = after;
    }
    assert!(rest.len() < file.len(), "the groups were taken off");
    assert!(groups.selected.is_empty(), "the simulation's to say");
    Ok((Some(groups), rest))
}

/// The groups of `player` in the players chunk `chunk`, none when it does not read or has no
/// such player.
pub fn read(chunk: &[u8], player: u8) -> Option<Groups> {
    let fields = scenario::players_fields::read(chunk).ok()?;
    let record = fields.players.iter().nth(usize::from(player))?.player;
    let mut groups =
        Groups { player, selected: record.selected_units.iter().collect(), ..Groups::default() };
    for (group, saved) in groups.groups.iter_mut().zip(&record.saved_groups) {
        group.extend(saved.units.iter());
    }
    assert!(record.saved_groups.len() >= GROUPS, "twenty in the file");
    assert_eq!(groups.player, player, "the person's");
    Some(groups)
}

/// `ids` as a list's bytes.
fn encoded(ids: &[u32]) -> Vec<u8> {
    let bytes: Vec<u8> = ids.iter().flat_map(|id| id.to_le_bytes()).collect();
    assert_eq!(bytes.len(), ids.len() * 4, "a word each");
    bytes
}

/// One player's selection and its twenty saved groups after it, as the peers of a game over the
/// network hold them.
pub struct Held {
    pub player: u8,
    pub lists: Vec<Vec<u32>>,
}

/// Every player's selection and saved groups as `selections`, a network game's, and `world` hold
/// them now: each peer writes the same, as the original's `EEGroup::Save` (005f6fea) writes every
/// member's id whatever became of it, since the peers may each load their own copy of a save.
pub fn everyone(
    selections: &lockstep::original_orders::Selections,
    world: &World<'_>,
) -> Vec<Held> {
    let mut now = Box::new(selections.clone());
    now.follow(world); // What the ticks since the last message changed.
    let players = 0..world.player_count();
    let held: Vec<Held> = players
        .map(|player| {
            let groups = 0..u8::try_from(game::formation_objects::SAVED_GROUPS).expect("twenty");
            let mut lists = vec![world.selection(player).to_vec()];
            lists.extend(groups.map(|group| now.saved(player, group).to_vec()));
            Held { player, lists }
        })
        .collect();
    assert_eq!(held.len(), usize::from(world.player_count()), "every player");
    assert!(held.iter().all(|h| h.lists.len() == record_lists()), "the selection and the twenty");
    held
}

/// The lists of `groups.player` for a game played alone, whose saved groups past the digits are
/// `record`'s: the person's living units.
fn alone(
    world: &World<'_>,
    groups: &Groups,
    record: &scenario::players_fields::PlayerBody<'_>,
) -> Held {
    let player = groups.player;
    let kept = |id: &u32| {
        world.look_up(*id).is_some_and(|u| u.alive && u.hit_points > 0 && u.owner == player)
    };
    let mut lists: Vec<Vec<u32>> = vec![groups.selected.iter().copied().filter(kept).collect()];
    for (at, saved) in record.saved_groups.iter().enumerate() {
        lists.push(match groups.groups.get(at) {
            Some(group) => group.iter().copied().filter(kept).collect(),
            None => saved.units.iter().filter(kept).collect(),
        });
    }
    assert_eq!(lists.len(), record_lists(), "the selection and the twenty");
    assert!(lists.iter().flatten().all(kept), "the person's living units");
    Held { player, lists }
}

/// The players chunk `chunk`, written from `world`, with every list of `everyone` in it, or in a
/// game played alone, which has none, the groups of `groups.player`; and their formations from
/// the world. A player the file does not have is left out.
pub fn write(
    chunk: Vec<u8>,
    world: &World<'_>,
    groups: &Groups,
    everyone: &[Held],
) -> Result<Vec<u8>, String> {
    let told = |e: scenario::Error| format!("groups: {e:?}");
    let mut fields = scenario::players_fields::read(&chunk).map_err(told)?;
    let mut players: Vec<_> = fields.players.iter().collect();
    let own = players.get(usize::from(groups.player)).filter(|_| everyone.is_empty());
    let own = own.map(|p| alone(world, groups, &p.player));
    let held: Vec<&Held> = everyone.iter().chain(&own).collect();
    let mut buffers: Vec<Vec<Vec<u8>>> =
        held.iter().map(|h| h.lists.iter().map(|ids| encoded(ids)).collect()).collect();
    for (held, buffers) in held.iter().zip(&mut buffers) {
        let Some(record) = players.get_mut(usize::from(held.player)).map(|p| &mut p.player) else {
            continue;
        };
        assert_eq!(held.lists.len(), record_lists(), "the selection and the twenty");
        let mut filled = held.lists.iter().zip(buffers).map(|(ids, b)| List::encode(ids, b));
        let (formations, last) = world.group_formations(held.player);
        record.selected_units = filled.next().expect("the selection").map_err(told)?;
        (record.selected_word, record.selected_tail) = (formations[0], last);
        let shown = record.saved_groups.iter_mut().zip(&formations[1..]);
        for ((saved, formation), units) in shown.zip(&mut filled) {
            (saved.units, saved.word) = (units.map_err(told)?, *formation);
        }
    }
    let sizes: Result<Vec<u32>, _> = players.iter().map(persist::measure).collect();
    let size: usize = sizes.map_err(told)?.iter().map(|bytes| *bytes as usize).sum();
    let mut bytes = vec![0u8; size];
    fields.players = Run::encode(&players, &mut bytes).map_err(told)?;
    let length = scenario::players_fields::bytes(&fields).map_err(told)?;
    let mut out = vec![0u8; length as usize];
    scenario::players_fields::write(&fields, &mut out).map_err(told)?;
    assert!(!out.is_empty(), "a players chunk has its header at least");
    Ok(out)
}

/// The lists a record holds: the selection and its saved groups.
fn record_lists() -> usize {
    let lists = 1 + game::formation_objects::SAVED_GROUPS;
    assert!(lists > GROUPS, "more than the digits reach");
    assert_eq!(lists, 21, "as the file has them");
    lists
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Saved groups in front of a save come back as they were with the save whole behind them,
    /// a save without them passes through, and one cut anywhere within them, or counting more
    /// than a group holds, is an error and never a panic.
    #[test]
    fn groups_ride_in_front_of_a_save() {
        let mut groups = Groups { player: 3, ..Groups::default() };
        groups.groups[0] = vec![0x0100_0001, 7];
        groups.groups[9] = vec![u32::MAX];
        let file = groups.front(b"EELBsave");
        assert_eq!(split(&file), Ok((Some(groups), &b"EELBsave"[..])));
        assert_eq!(split(b"EELBsave"), Ok((None, &b"EELBsave"[..])));
        for cut in MAGIC.len()..file.len() - b"EELBsave".len() {
            assert!(split(&file[..cut]).is_err(), "cut at {cut}");
        }
        let mut many = file;
        (many[5], many[6]) = (0xff, 0xff);
        assert!(split(&many).unwrap_err().contains("too many"));
    }
}
