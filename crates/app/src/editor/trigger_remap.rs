//! What follows a trigger record that moves: the references to it, renumbered as the scenario
//! manager renumbers them, and the trigger screen's alphabetical sort.
//!
//! **One record moves or goes [sure].** `MoveEffectDown_005a0ad5`, `DeleteEffect_005a0da1` and
//! their kin hand the manager's remap of the pool (slots 9, 11, 13, 15 and 17 of
//! `EEScenarioManager`: 005a2e70, 005a2ac8, 005a2b4e, 005a2c9e, 005a2964) the old index and the
//! new one, -1 for a record deleted, and it hands them to every record that can name one:
//!
//! - an **area** to each effect (slot 2, 005aeb75: `+0x164`, `+0x120`, `+0x12c`, `+0x178`) and
//!   each object (005b7d69: `+0x3c`);
//! - a **condition** to each trigger's condition references (005b98c8, 005b9838);
//! - an **effect** to each trigger's effect references (005b9904, 005b9880) and the pending
//!   queue;
//! - an **object** to each condition (005ab054: `+0x60`), each effect (slot 4, 005aec46:
//!   `+0x158`, `+0x17c`, `+0x168`, `+0x130`, `+0x124` and every word of the list at `+0x8`) and
//!   each object (slot 5, 005b7d9f: `+0x48`, `+0x44`);
//! - a **trigger** to each condition (005ab08a: `+0x78`) and each effect (005aed8b: `+0x180`).
//!
//! A field is renumbered whatever the record's kind, and every one by the same rule
//! ([`renumbered`]). The pending queue alone is left otherwise: `RemapEffectIndex` 005a2b4e
//! changes only the entries holding the old index, so after a swap those that held the other
//! index keep it, and after a deletion the later ones are not moved down.
//!
//! **A whole pool moves [sure].** The other form (slots 8, 10, 12, 14 and 16: 005a2f27,
//! 005a2b0d, 005a2c1f, 005a2d8d, 005a2a1b) takes a map from each old index to its new one, which
//! a new or copied condition (005a05c9, 005a1144) and the five sorts make, and runs the same
//! fields through `EERemapID` 005a9d1b: an index the map lacks becomes 0.
//!
//! **The sort [sure].** `EESETriggerScreen::AlphaSort` 0056c6fe, with a line selected, commits
//! the page, calls the page's slot 1 and selects the first line. The pages' slots jump to
//! `SortTriggers` 005a046b, `SortConditions` 0059ff9d (from the second condition to the first of
//! kind 1), `SortEffects` 005a00ed, `SortObjects` 005a0213 (which then sorts the conditions from
//! the first of kind 1 on) and `SortAreas` 0059feb8 (from the third). Each is the library's
//! `std::stable_sort`: 005a6047 and its kin take a temporary buffer (005a62e8), sort runs by
//! insertion (005a6473, 005a868f) and merge them (005a8741, 005a89d6), so records whose names tie
//! keep their order at any length, unlike `std::sort` (`game::stl_sort`). The comparison is
//! `operator<` of the names (`UWideString`, 1008084b), `_mbscmp` of their bytes, capitals before
//! small letters.

use super::triggers::{Lists, Pool};
use scenario::triggers as file;

/// What an index becomes when `old` becomes `new`, or is deleted (005ab054 and its kin, one rule
/// in each): `old` becomes `new`, or 0 when deleted; the other of the two swapped becomes `old`,
/// and since a deletion's new index is -1, a stored -1 becomes `old` too; after a deletion every
/// later index moves down one.
fn renumbered(index: u32, old: u32, new: Option<u32>) -> u32 {
    let found = match new {
        _ if index == old => new.unwrap_or(0),
        _ if index == new.unwrap_or(u32::MAX) => old,
        None if index > old => index - 1,
        _ => index,
    };
    assert!(new.is_some() || index == u32::MAX || found <= index, "a deletion moves none up");
    assert!(new.is_none_or(|n| index == old || index == n || found == index), "only the two");
    found
}

impl Lists<'_> {
    /// Renumbers every reference to `pool`'s index `old`, which moves to `new` or is deleted.
    pub(super) fn renumber(&mut self, pool: Pool, old: u32, new: Option<u32>) {
        if pool == Pool::Effect {
            self.pending.retain(|p| new.is_some() || p.effect != old);
            for pending in self.pending.iter_mut().filter(|p| p.effect == old) {
                pending.effect = new.unwrap_or(0);
            }
        }
        self.each_reference(pool, &|index| renumbered(index, old, new));
        assert!(new != Some(old), "a record that moves");
        assert!(
            new.is_some() || self.pending.iter().all(|p| p.effect != old || pool != Pool::Effect)
        );
    }

    /// Renumbers every reference to `pool` by `places`, each old index's new one; an index past
    /// it becomes 0 (`EERemapID` 005a9d1b).
    pub(super) fn reorder(&mut self, pool: Pool, places: &[u32]) {
        let map = |index: u32| places.get(index as usize).copied().unwrap_or(0);
        if pool == Pool::Effect {
            self.pending.iter_mut().for_each(|p| p.effect = map(p.effect));
        }
        self.each_reference(pool, &map);
        assert!(places.iter().take(1).all(|p| *p == 0 || pool == Pool::Trigger), "built-ins stay");
        assert!(places.len() <= file::RECORD_COUNT_MAX as usize + 2, "a pool's indices");
    }

    /// Applies `map` to every reference to an index of `pool`, the fields each record's remap
    /// slots name.
    fn each_reference(&mut self, pool: Pool, map: &dyn Fn(u32) -> u32) {
        let before = self.count(pool);
        match pool {
            Pool::Trigger => {
                self.conditions.iter_mut().for_each(|c| c.trigger = map(c.trigger));
                self.effects.iter_mut().for_each(|e| e.words.trigger = map(e.words.trigger));
            }
            Pool::Condition => {
                for (at, references) in self.ifs.iter_mut().enumerate() {
                    for reference in references.iter_mut() {
                        self.touched[at] |= map(reference.condition) != reference.condition;
                        reference.condition = map(reference.condition);
                    }
                }
            }
            Pool::Effect => {
                for (at, references) in self.thens.iter_mut().enumerate() {
                    for reference in references.iter_mut() {
                        self.touched[at] |= map(reference.effect) != reference.effect;
                        reference.effect = map(reference.effect);
                    }
                }
            }
            Pool::Object => self.each_object_reference(map),
            Pool::Area => {
                for effect in &mut self.effects {
                    let words = &mut effect.words;
                    for area in [&mut words.to_area, &mut words.game_area, &mut words.area] {
                        *area = map(*area);
                    }
                    effect.ai_area = map(effect.ai_area);
                }
                self.objects.iter_mut().for_each(|o| o.area = map(o.area));
            }
        }
        assert_eq!(self.count(pool), before, "a remap moves no record");
        assert_eq!(self.touched.len(), self.triggers.len(), "a flag a trigger");
    }

    /// [`Lists::each_reference`] for an object.
    fn each_object_reference(&mut self, map: &dyn Fn(u32) -> u32) {
        self.conditions.iter_mut().for_each(|c| c.object = map(c.object));
        for effect in &mut self.effects {
            let w = &mut effect.words;
            for object in
                [&mut w.object, &mut w.place_object, &mut w.toward_object, &mut w.game_object]
            {
                *object = map(*object);
            }
            effect.ai_object = map(effect.ai_object);
        }
        self.groups.iter_mut().flatten().for_each(|o| *o = map(*o));
        for object in &mut self.objects {
            (object.parent, object.proximity_object) =
                (map(object.parent), map(object.proximity_object));
        }
        assert!(self.conditions.len() <= file::RECORD_COUNT_MAX as usize, "bounded");
        assert!(self.objects.len() <= file::RECORD_COUNT_MAX as usize, "bounded");
    }

    /// Sorts `pool` by name (`AlphaSort`), every reference following; whether a record moved.
    pub(super) fn sort(&mut self, pool: Pool) -> bool {
        let names = |count: usize, name: &dyn Fn(usize) -> Vec<u8>| -> Vec<Vec<u8>> {
            (0..count).map(name).collect()
        };
        let exists = self.conditions.iter().position(|c| c.kind == 1);
        let exists = exists.unwrap_or(self.conditions.len());
        let moved = match pool {
            Pool::Trigger => {
                let order = sorted(&names(self.triggers.len(), &|i| self.triggers[i].name.into()));
                self.reorder(pool, &places(&order, pool));
                taken(&mut self.ifs, &order);
                taken(&mut self.thens, &order);
                taken(&mut self.touched, &order);
                taken(&mut self.triggers, &order)
            }
            Pool::Condition => self.sort_conditions((0, exists)),
            Pool::Effect => {
                let order = sorted(&names(self.effects.len(), &|i| self.effects[i].name.into()));
                self.reorder(pool, &places(&order, pool));
                taken(&mut self.groups, &order);
                taken(&mut self.effects, &order)
            }
            Pool::Object => {
                let order = sorted(&names(self.objects.len(), &|i| self.objects[i].name.into()));
                self.reorder(pool, &places(&order, pool));
                let objects = taken(&mut self.objects, &order);
                self.sort_conditions((exists, self.conditions.len())) || objects
            }
            Pool::Area => {
                let order = sorted(&names(self.areas.len(), &|i| self.areas[i].name.into()));
                self.reorder(pool, &places(&order, pool));
                taken(&mut self.areas, &order)
            }
        };
        assert_eq!(self.ifs.len(), self.triggers.len(), "references for every trigger");
        assert_eq!(self.touched.len(), self.triggers.len(), "a flag a trigger");
        moved
    }

    /// Sorts the conditions from `first` to `last` by name, the others staying.
    fn sort_conditions(&mut self, (first, last): (usize, usize)) -> bool {
        assert!(first <= last && last <= self.conditions.len(), "a range of the conditions");
        let names: Vec<Vec<u8>> =
            self.conditions[first..last].iter().map(|c| c.name.into()).collect();
        let mut order: Vec<usize> = (0..self.conditions.len()).collect();
        order.splice(first..last, sorted(&names).into_iter().map(|i| i + first));
        self.reorder(Pool::Condition, &places(&order, Pool::Condition));
        let moved = taken(&mut self.conditions, &order);
        assert!(!moved || last - first > 1, "one record has nowhere to go");
        moved
    }

    /// How many lines the page of `pool` lists: every record, but of the conditions only those
    /// the author made, not an object's own (kind 1; `GetUserConditionNames` 005a3406).
    pub(super) fn listed(&self, pool: Pool) -> u32 {
        let hidden = self.conditions.iter().filter(|c| c.kind == 1 && pool == Pool::Condition);
        let listed = self.count(pool) - u32::try_from(hidden.count()).unwrap_or(0);
        assert!(listed <= self.count(pool), "no more lines than records");
        assert!(pool == Pool::Condition || listed == self.count(pool), "every other record");
        listed
    }

    /// The names the trigger page gives the Exists conditions, joined by NULs: each condition of
    /// kind 1 is renamed `<%s Exists>` from its object (`ListConditionNames_005a3246`, which
    /// `EESETSTrigger::PopulateControls` 00586097 calls whenever the page shows, writes the
    /// condition's own name, `+0x4`). None when every one has its name.
    pub(super) fn exists_names(&self) -> Option<Vec<u8>> {
        let mut names = Vec::new();
        let mut differ = false;
        for condition in self.conditions.iter().filter(|c| c.kind == 1) {
            let name = match condition.object.checked_sub(Pool::Object.built_in()) {
                None => [&b"<<NONE>"[..], b" Exists>"].concat(),
                Some(at) => match self.objects.get(at as usize) {
                    Some(object) => [&b"<"[..], object.name, b" Exists>"].concat(),
                    None => condition.name.to_vec(),
                },
            };
            differ |= name != condition.name;
            names.extend_from_slice(&name);
            names.push(0);
        }
        assert!(!differ || !names.is_empty(), "a name that differs is in the list");
        assert!(names.last().is_none_or(|b| *b == 0), "each name closed");
        differ.then_some(names)
    }
}

impl<'a> Lists<'a> {
    /// Gives the Exists conditions the names [`Lists::exists_names`] joined; whether any.
    pub(super) fn name_exists(&mut self, names: &'a [u8]) -> bool {
        let mut given = names.split(|b| *b == 0);
        let mut any = false;
        for condition in self.conditions.iter_mut().filter(|c| c.kind == 1) {
            let Some(name) = given.next() else { break };
            any |= condition.name != name;
            condition.name = name;
        }
        assert!(!any || !names.is_empty(), "names to give");
        assert!(given.next().is_none_or(<[u8]>::is_empty), "a name a condition");
        any
    }
}

/// The records' places in the order the sort leaves: `[i]` is which record comes `i`th.
fn sorted(names: &[Vec<u8>]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..names.len()).collect();
    order.sort_by(|a, b| names[*a].cmp(&names[*b]));
    assert_eq!(order.len(), names.len(), "every record");
    assert!(order.windows(2).all(|w| names[w[0]] <= names[w[1]]), "in order");
    order
}

/// The map `order` makes: for each old index of `pool`, built-ins first, its new one.
fn places(order: &[usize], pool: Pool) -> Vec<u32> {
    let built_in = pool.built_in() as usize;
    let mut places: Vec<u32> = (0..pool.built_in()).collect();
    places.resize(built_in + order.len(), 0);
    for (new, old) in order.iter().enumerate() {
        places[built_in + old] = u32::try_from(built_in + new).expect("a bounded pool");
    }
    assert_eq!(places.len(), built_in + order.len(), "a place an index");
    assert!(places.iter().all(|p| (*p as usize) < places.len()), "within the pool");
    places
}

/// Puts `records` in `order`; whether any moved.
fn taken<T: Clone>(records: &mut Vec<T>, order: &[usize]) -> bool {
    assert_eq!(records.len(), order.len(), "a place a record");
    let moved = order.iter().enumerate().any(|(new, old)| new != *old);
    if moved {
        *records = order.iter().map(|old| records[*old].clone()).collect();
    }
    assert_eq!(records.len(), order.len(), "as many as before");
    moved
}

#[cfg(test)]
mod tests {
    use super::super::triggers::{Lists, Pool, empty_chunk};
    use super::renumbered;
    use scenario::triggers as file;

    /// The rule of 005ab054 and its kin: old to new, the other of a swap to old; a deletion
    /// makes the index 0, the later ones one less, and a stored -1 the deleted index.
    #[test]
    fn an_index_is_renumbered_as_the_original() {
        assert_eq!([3, 4, 5].map(|i| renumbered(i, 3, Some(4))), [4, 3, 5], "a swap");
        assert_eq!([2, 3, 4, u32::MAX].map(|i| renumbered(i, 3, None)), [2, 0, 3, 3], "a deletion");
    }

    /// A chunk with three objects `c`, `a`, `b`, three areas of the names and one effect.
    fn lists(body: &[u8]) -> Lists<'_> {
        let mut lists = Lists::read(body).unwrap();
        for name in [&b"c\0c Exists"[..], b"a\0a Exists", b"b\0b Exists"] {
            assert!(lists.add(Pool::Object, name));
        }
        for name in [&b"c"[..], b"a", b"b"] {
            assert!(lists.add(Pool::Area, name));
        }
        assert!(lists.add(Pool::Effect, b"e"));
        lists
    }

    /// Deleting an object renumbers every object field of an effect (005aec46: `+0x158`,
    /// `+0x17c`, `+0x168`, `+0x130`, `+0x124` and the list at `+0x8`) but not its area `+0x164`,
    /// and takes the object's Exists condition (005a0e1f); the list is written to the file.
    #[test]
    fn deleting_an_object_renumbers_every_object_field() {
        let body = empty_chunk();
        let mut lists = lists(&body);
        let effect = &mut lists.effects[0];
        (effect.words.object, effect.words.place_object) = (1, 2);
        (effect.words.toward_object, effect.words.game_object) = (3, 2);
        (effect.ai_object, effect.words.to_area) = (3, 3);
        lists.groups[0] = vec![3, 1, 2];
        assert!(lists.remove(Pool::Object, 0));
        let body = lists.write().unwrap();
        let lists = Lists::read(&body).unwrap();
        let (w, e) = (&lists.effects[0].words, &lists.effects[0]);
        assert_eq!([w.object, w.place_object, w.toward_object, w.game_object], [0, 1, 2, 1]);
        assert_eq!((e.ai_object, w.to_area), (2, 3), "an area is none of them");
        assert_eq!(lists.groups[0], [2, 0, 1], "the list");
        let exists: Vec<(&[u8], u32)> =
            lists.conditions.iter().map(|c| (c.name, c.object)).collect();
        assert_eq!(exists, [(&b"a Exists"[..], 1), (b"b Exists", 2)], "its condition went too");
    }

    /// Deleting an area renumbers an effect's four areas (005aeb75) and an object's, and
    /// deleting an effect takes its entries out of the queue and leaves the later ones' indices
    /// (005a0f46, 005a2b4e).
    #[test]
    fn deleting_an_area_or_an_effect() {
        let body = empty_chunk();
        let mut lists = lists(&body);
        let effect = &mut lists.effects[0];
        (effect.words.to_area, effect.words.game_area, effect.words.area) = (2, 3, 4);
        effect.ai_area = 4;
        lists.objects[0].area = 3;
        assert!(lists.remove(Pool::Area, 1), "index 3");
        let (w, e) = (&lists.effects[0].words, &lists.effects[0]);
        assert_eq!([w.to_area, w.game_area, w.area, e.ai_area], [2, 0, 3, 3]);
        assert_eq!(lists.objects[0].area, 0);
        assert!(lists.add(Pool::Effect, b"f"));
        let due = |effect| file::Pending { effect, due_ms: 5, cinematic: 0 };
        lists.pending = vec![due(1), due(2), due(1)];
        assert!(lists.remove(Pool::Effect, 0));
        assert_eq!(lists.pending, [due(2)], "the deleted one's gone, the other's index kept");
    }

    /// Sorting the objects puts them and their Exists conditions in order, every reference
    /// following (005a0213), and the areas after the two built-in ones (0059feb8); ties keep
    /// their order and capitals come first.
    #[test]
    fn a_sort_moves_the_records_and_their_references() {
        let body = empty_chunk();
        let mut lists = lists(&body);
        assert!(lists.add(Pool::Condition, b"mine"));
        assert!(lists.add(Pool::Trigger, b"t"));
        lists.effects[0].words.object = 1;
        lists.groups[0] = vec![2, 9];
        lists.ifs[0][0].condition = 2;
        assert!(lists.sort(Pool::Object), "moved");
        assert_eq!(lists.objects.iter().map(|o| o.name).collect::<Vec<_>>(), [b"a", b"b", b"c"]);
        let conditions: Vec<(&[u8], u32)> =
            lists.conditions.iter().map(|c| (c.name, c.object)).collect();
        assert_eq!(conditions[0].0, b"mine", "the author's own stay first");
        assert_eq!(conditions[1..], [(&b"a Exists"[..], 1), (b"b Exists", 2), (b"c Exists", 3)]);
        assert_eq!(lists.ifs[0][0].condition, 4, "the trigger still asks for c");
        assert_eq!(lists.effects[0].words.object, 3);
        assert_eq!(lists.groups[0], [1, 0], "an index past the pool becomes 0");
        assert!(!lists.sort(Pool::Object), "in order already");

        lists.effects[0].words.area = 1;
        lists.effects[0].words.to_area = 2;
        lists.areas[1].name = b"B";
        lists.areas[0].flag_68 = 1;
        lists.areas[0].name = b"b";
        assert!(lists.sort(Pool::Area), "moved");
        let areas: Vec<(&[u8], u8)> = lists.areas.iter().map(|a| (a.name, a.flag_68)).collect();
        assert_eq!(areas, [(&b"B"[..], 0), (b"b", 1), (b"b", 0)], "a tie keeps its order");
        assert_eq!((lists.effects[0].words.area, lists.effects[0].words.to_area), (1, 3));
    }

    /// The condition page lists the author's own conditions (005a3406), and the trigger page
    /// names the others `<object Exists>` (005a3246), once.
    #[test]
    fn exists_conditions_are_named_from_their_objects() {
        let body = empty_chunk();
        let mut lists = lists(&body);
        assert!(lists.add(Pool::Condition, b"mine"));
        assert_eq!((lists.count(Pool::Condition), lists.listed(Pool::Condition)), (4, 1));
        let names = lists.exists_names().expect("new names");
        assert!(lists.name_exists(&names));
        assert_eq!(lists.conditions[1].name, b"<c Exists>");
        assert_eq!(lists.conditions[0].name, b"mine");
        assert_eq!(lists.exists_names(), None, "named already");
    }
}
