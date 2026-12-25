//! The in-game form's art by epoch. The form's records name one texture pair
//! (`ingamebackground_01a` and `_01b`, the Stone Age's wooden poles), but the game swaps the
//! pair for the local player's interface graphic (`FUN_0064df36`, run as the form opens and on
//! message 0x403): backgrounds 100 and 103 to 106 take the graphic's second texture (graphic
//! `+0x21c`), and 107 to 124 its first (`+0x20c`), each keeping its record's region. The
//! graphic is the player tech tree's `+0x4f4`, which tech effect kinds 12 to 14 set
//! (`TechEffectSetTreeGraphic_005ba383`, effect `+0x24`); five epochs' research events carry
//! one, naming "Epoch Paleo/Bronze/Ren/Atomic/Info UI Background" (dbgraphics 365, 366, 490,
//! 634, 637), whose textures are `ingamebackground_01` to `_05`. So a player shows the pair of
//! the latest epoch at or below their own whose event sets one.

/// The backgrounds that take the graphic's second texture, and the range that take its first.
pub const SECOND_TEXTURE: [i32; 5] = [100, 103, 104, 105, 106];
pub const FIRST_TEXTURE: std::ops::RangeInclusive<i32> = 107..=124;
const _: () = assert!(SECOND_TEXTURE[4] < 107, "the two sets are apart");

/// Which of the pair background `id` takes, when the epoch's art replaces its texture.
pub fn texture_of(id: i32) -> Option<u8> {
    let which = if SECOND_TEXTURE.contains(&id) {
        Some(1)
    } else if FIRST_TEXTURE.contains(&id) {
        Some(0)
    } else {
        None
    };
    assert!(which.is_none() || (100..=124).contains(&id), "the in-game form's own");
    assert!(which != Some(1) || id <= 106, "the second texture's few");
    which
}

/// The pairs of texture names (base names under `textures\`) the graphics name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Skins {
    /// Every graphic that names a pair, by graphic id: the player's own graphic (`+0x4f4`) picks
    /// one.
    pub graphics: std::collections::BTreeMap<i32, [String; 2]>,
}

impl Skins {
    /// Reads the graphics' pairs from the user's databases; empty without them.
    pub fn load(root: &std::path::Path) -> Skins {
        let graphics = std::fs::read(root.join("game/data/db/dbgraphics.dat"));
        let skins = Skins { graphics: graphics.map(|g| graphic_pairs(&g)).unwrap_or_default() };
        assert!(skins.graphics.values().flatten().all(|n| !n.is_empty()), "named pairs");
        assert!(skins.graphics.keys().all(|g| *g >= 0), "graphics by id");
        skins
    }
}

/// Each graphic's pair of interface textures (`ingamebackground_..a`, then `..b`), by graphic
/// id, for the graphics that name two.
fn graphic_pairs(graphics: &[u8]) -> std::collections::BTreeMap<i32, [String; 2]> {
    let mut pairs = std::collections::BTreeMap::new();
    let mut names: Vec<String> = Vec::new();
    let _ = db::variable::frame("dbgraphics.dat", graphics, &mut |piece| {
        if piece.kind != "graphic" {
            let name = world_builder::files::base(piece.record.bytes);
            if name.starts_with("ingamebackground") {
                names.push(name);
            }
            return;
        }
        let taken = std::mem::take(&mut names);
        let Some(row) = db::generated::dbgraphics_graphic::Row::new(piece.record) else { return };
        if let [first, second] = taken.as_slice() {
            pairs.insert(row.graphic_id(), [first.clone(), second.clone()]);
        }
    });
    assert!(names.is_empty() || pairs.len() < 1 << 12, "names belong to the next graphic");
    assert!(pairs.values().all(|p| p[0] != p[1]), "two textures");
    pairs
}

#[cfg(test)]
pub(crate) mod tests {
    /// The effect kinds that set the interface graphic.
    const SETS_GRAPHIC: std::ops::RangeInclusive<i32> = 12..=14;

    /// Each effect's interface graphic, by effect position, for the kinds that set one.
    fn effect_graphics(effects: &[u8]) -> std::collections::BTreeMap<u32, i32> {
        let mut found = std::collections::BTreeMap::new();
        let mut position = 0u32;
        let _ = db::variable::frame("dbeffects.dat", effects, &mut |piece| {
            if let Some(row) = db::generated::dbeffects_effect::Row::new(piece.record) {
                if SETS_GRAPHIC.contains(&row.kind()) && row.graphic() >= 0 {
                    found.insert(position, row.graphic());
                }
                position += 1;
            }
        });
        assert!(found.len() <= position as usize, "an effect at most each");
        assert!(found.values().all(|g| *g >= 0), "graphics named");
        found
    }

    /// Each event's list of effect positions, by event position.
    fn event_lists(events: &[u8]) -> Vec<Vec<u32>> {
        let mut lists: Vec<Vec<u32>> = Vec::new();
        let _ = db::variable::frame("dbevents.dat", events, &mut |piece| {
            if piece.kind == "event" {
                lists.push(Vec::new());
                return;
            }
            let Some(list) = lists.last_mut() else { return };
            let words = piece.record.bytes.chunks_exact(4);
            list.extend(words.map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]])));
        });
        assert!(lists.len() < 1 << 16, "a table's events");
        assert!(lists.iter().all(|l| l.len() < 1 << 16), "short lists");
        lists
    }

    /// Each epoch whose research event sets the interface graphic, in epoch order, with its pair,
    /// from the user's databases.
    pub(crate) fn epoch_pairs(root: &std::path::Path) -> Vec<(i32, [String; 2])> {
        let read = |name: &str| std::fs::read(root.join("game/data/db").join(name)).unwrap();
        let graphic_of_effect = effect_graphics(&read("dbeffects.dat"));
        let pairs = super::Skins::load(root).graphics;
        let lists = event_lists(&read("dbevents.dat"));
        let mut epochs = Vec::new();
        db::variable::frame("dbtechtree.dat", &read("dbtechtree.dat"), &mut |piece| {
            if piece.kind != "epoch" {
                return;
            }
            let Some(row) = db::generated::dbtechtree_epoch::Row::new(piece.record) else { return };
            let list = usize::try_from(row.research_event()).ok().and_then(|e| lists.get(e));
            let graphic = list.into_iter().flatten().filter_map(|p| graphic_of_effect.get(p));
            if let Some(pair) = graphic.filter_map(|g| pairs.get(g)).next_back() {
                epochs.push((row.epoch(), pair.clone()));
            }
        })
        .unwrap();
        epochs.sort_by_key(|(epoch, _)| *epoch);
        epochs
    }

    /// The pair of the latest of `epochs` at or below `epoch`: what a player who starts there has.
    pub(crate) fn pair_at(epochs: &[(i32, [String; 2])], epoch: i32) -> Option<&[String; 2]> {
        epochs.iter().rev().find(|(e, _)| *e <= epoch).map(|(_, pair)| pair)
    }

    /// The backgrounds `FUN_0064df36` retextures: 100 and 103 to 106 the second texture, 107 to
    /// 124 the first, the rest (the minimap's regions, the stance and formation panels) none.
    #[test]
    fn the_retextured_backgrounds_are_the_originals() {
        assert_eq!(super::texture_of(100), Some(1));
        assert_eq!(super::texture_of(103), Some(1));
        assert_eq!(super::texture_of(106), Some(1));
        assert_eq!(super::texture_of(107), Some(0));
        assert_eq!(super::texture_of(124), Some(0));
        assert_eq!(super::texture_of(101), None);
        assert_eq!(super::texture_of(125), None);
    }

    /// With the user's databases, five epochs set the art, in order, the Renaissance's pair
    /// being `ingamebackground_03a` and `_03b`; an epoch takes the latest pair at or below it.
    #[test]
    fn epochs_name_their_art() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db/dbgraphics.dat").exists() {
            return;
        }
        let epochs = epoch_pairs(&root);
        assert_eq!(epochs.len(), 5, "{epochs:?}");
        let names: Vec<&str> = epochs.iter().map(|(_, p)| p[0].as_str()).collect();
        assert_eq!(names[0], "ingamebackground_01a");
        assert_eq!(names[2], "ingamebackground_03a");
        let renaissance = epochs[2].0;
        assert_eq!(
            pair_at(&epochs, renaissance + 1).map(|p| p[1].as_str()),
            Some("ingamebackground_03b")
        );
    }
}
