//! A scenario's triggers in the running game (`game::triggers`): loaded from the scenario's
//! chunk 6 into storage this module owns, run inside each tick after the computer players as
//! the original orders them (`lockstep::Scenario`, `notes/parity.md` 5.3), and what they do shown
//! to the person: messages in the message label, timed text on the chat line, replaced scenario
//! texts on the briefing's pages, camera moves, fades, minimap flares, the cinematic mode and the
//! game's end (`crate::presentation`, drawn by `crate::stage`). What has no place yet (sounds,
//! units renamed or turned, the hour, the weather, graphic effects) is written to the terminal,
//! once an effect. Messages' voices and played sounds come from `crate::voices`.

use game::triggers::{self as rules, Event, EventKind, Triggers};
use std::collections::{BTreeMap, BTreeSet};

/// Room for frozen memberships beyond the file's, and for queued effects: what the campaigns
/// need with plenty to spare (`crates/game/tests/users_campaigns.rs` sizes them alike).
const MEMBERS_ROOM: usize = 1 << 16;
const PENDING_MAX: usize = 1 << 16;
const _: () = assert!(MEMBERS_ROOM > 0 && PENDING_MAX > 0);

/// What the person is shown of a media effect (category 4, `notes/triggers.md` 4.4).
#[derive(Clone, Debug, Default)]
struct Media {
    /// 0 sound, 1 a scenario text changed, 2 a message, 3 timed text.
    kind: u32,
    /// Kind 1: which text (+0x144) and whether it is cleared instead (+0x18e).
    slot: u32,
    clear: bool,
    message: String,
    replacement: String,
    /// Kinds 2 and 3: how long the text shows (+0x140).
    seconds: u32,
    /// Kinds 0 and 2: the sound file under `Sounds\` (+0xa0), empty for none.
    sound: String,
    /// Kind 2: the object whose first unit speaks (+0x158), 0 for none; its class's icon is
    /// the message's portrait (`EESMEffect::Execute` puts the class's object type at the
    /// message's `+0x30`).
    speaker: u32,
}

/// Where a camera move or a flare goes (`FUN_005b007c`; the flare case of
/// `EESMEffect::Execute` 005ad29b): the first unit of object `+0x17c`, or, when byte `+0x18f`
/// is set, the centre of area `+0x178` **[sure: both branch on `+0x18f` alike]**.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    object: u32,
    area: u32,
    at_area: bool,
}

/// A camera effect's fields (`FUN_005b007c`): where the camera goes, what it looks at, the
/// seconds (`+0x114`, 0 a cut) and the zoom (`+0x118`, 0 none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shot {
    place: Place,
    /// The look-at object (`+0x124`), or with `look_at_area` (`+0x189`) area `+0x120`'s
    /// centre **[likely: which of the two areas the effect reads is not certain]**.
    look_object: u32,
    look_area: u32,
    look_at_area: bool,
    seconds: u32,
    zoom: u32,
    /// `+0x18a` and `+0x18b`: keep following the place's unit and the look-at unit.
    follow: bool,
    attach: bool,
}

/// What the person is shown of an effect the simulation leaves to the view.
#[derive(Clone, Debug)]
enum Shown {
    Media(Media),
    /// Player kind 1: a camera effect (`FUN_005b007c`).
    Camera(Shot),
    /// Player kinds 7 and 8: a fade toward lit (7) or black (8, only in a cinematic).
    Fade {
        lit: bool,
    },
    /// Player kinds 9 and 10: whole-map sight; the fog reads it from the world.
    Sight,
    /// Player kind 11: a minimap flare.
    Flare(Place),
    /// Game kinds 0, 1, 3 and 6: the hour, the day's cycle and the graphic effects, which the view
    /// draws from the world (`game::day`, `game::shown_graphics`), and the weather's switch, which
    /// shows nothing (no storm is ever made, `notes/weather.md` 3).
    World,
    /// Object kind 10: the name a player's classes take (`game::triggers`' `class_names`).
    Name(String),
}

/// An area as its file holds it: the rectangle's corners in tiles, its anchor, and whether it is
/// a rectangle (else a region at the anchor).
type Region = ([f32; 4], (f32, f32), bool);

/// The scenario's objects and areas as its file holds them, for finding where a place is.
#[derive(Debug, Default)]
struct Places {
    /// By object: its frozen units, its area test's area (0 none) and its unit type.
    objects: BTreeMap<u32, (Vec<u32>, u32, u32)>,
    areas: BTreeMap<u32, Region>,
    /// The camera objects' placements (`crate::shots::CAMERA_CLASS`), by unit id, from their
    /// saved transformations.
    placed: BTreeMap<u32, view::cinematic::Placement>,
}

impl Places {
    /// The map point at the centre of area `area` (its rectangle's centre, or its anchor for a
    /// region), as `EESMArea` gives a point: tile plus half.
    fn area_centre(&self, area: u32) -> Option<(f32, f32)> {
        let (corners, anchor, rectangle) = self.areas.get(&area)?;
        let (x, y) = if *rectangle {
            ((corners[0] + corners[2]) * 0.5, (corners[1] + corners[3]) * 0.5)
        } else {
            *anchor
        };
        let point = (x.floor() + 0.5, y.floor() + 0.5);
        assert!(point.0.is_finite() && point.1.is_finite(), "a point on numbers");
        assert!(area >= 2, "the built-in areas are not in the file");
        (x >= 0.0 && y >= 0.0).then_some(point)
    }

    /// The first living unit of `object` (`EESMObject::Resolve`'s first): its first living
    /// frozen unit, else the first living unit of its type **[the port's, as `locate`]**.
    fn first_unit(&self, object: u32, world: &game::world::World<'_>) -> Option<u32> {
        let (units, _, class) = self.objects.get(&object)?;
        let frozen = units.iter().copied().find(|id| world.unit(*id).is_some_and(|u| u.alive));
        let found = frozen.or_else(|| {
            let typed = world.units().iter().filter(|u| u.alive && *class != 0);
            typed.filter(|u| u32::from(u.class) == *class).map(|u| u.id).next()
        });
        assert!(found.is_none_or(|id| world.unit(id).is_some()), "a unit of the world");
        assert!(object > 0 || found.is_none(), "object 0 is none");
        found
    }

    /// A camera effect as the cinematic camera takes it (`FUN_005b007c`): the place's first
    /// unit or area, the look-at object's first unit or area, and the object's units as a
    /// camera path when the place's object is also the look-at object.
    fn request(&self, shot: &Shot, world: &game::world::World<'_>) -> crate::shots::Request {
        use crate::shots::Mark;
        let target = if shot.place.at_area {
            self.area_centre(shot.place.area).map(Mark::Point)
        } else {
            self.first_unit(shot.place.object, world).map(Mark::Unit)
        };
        let look = if shot.look_at_area {
            self.area_centre(shot.look_area).map(Mark::Point)
        } else {
            self.first_unit(shot.look_object, world).map(Mark::Unit)
        };
        let object = shot.place.object;
        let laid = !shot.look_at_area && !shot.place.at_area && object != 0;
        let path = match self.objects.get(&object) {
            Some((units, ..)) if laid && object == shot.look_object => units.clone(),
            _ => Vec::new(),
        };
        let named = [target, look].into_iter().flatten().filter_map(|m| match m {
            Mark::Unit(id) => Some(id),
            Mark::Point(_) => None,
        });
        let placed = path
            .iter()
            .copied()
            .chain(named)
            .filter_map(|id| self.placed.get(&id).map(|p| (id, *p)))
            .collect();
        let request = crate::shots::Request {
            target,
            look,
            path,
            seconds: shot.seconds.min(600),
            zoom: view::cinematic::effect_zoom(shot.zoom),
            follow: shot.follow,
            attach: shot.attach,
            placed,
        };
        assert!(request.path.is_empty() || object == shot.look_object, "a path looks along");
        assert!(request.seconds <= 600, "at most ten minutes a key");
        assert!(request.placed.len() <= request.path.len() + 2, "the path's units and two more");
        assert!(request.placed.iter().all(|(id, _)| self.placed.contains_key(id)), "the file's");
        request
    }

    /// Where `place` is in `world` now: the area's centre, or the object's first living frozen
    /// unit, else its area's centre, else the first living unit of its type **[the port's: the
    /// object's query runs in `game::triggers`, which does not lend its membership]**.
    fn locate(&self, place: Place, world: &game::world::World<'_>) -> Option<(f32, f32)> {
        if place.at_area {
            return self.area_centre(place.area);
        }
        let (units, area, class) = self.objects.get(&place.object)?;
        let frozen = units.iter().filter_map(|id| world.unit(*id)).find(|u| u.alive);
        let found = frozen
            .map(|u| (u.x, u.y))
            .or_else(|| (*area != 0).then(|| self.area_centre(*area)).flatten())
            .or_else(|| {
                let typed = world.units().iter().filter(|u| u.alive && *class != 0);
                typed.filter(|u| u32::from(u.class) == *class).map(|u| (u.x, u.y)).next()
            });
        assert!(found.is_none_or(|(x, y)| x.is_finite() && y.is_finite()), "a point");
        assert!(place.object > 0 || found.is_none() || place.at_area, "object 0 is none");
        assert!(found.is_none_or(|(x, y)| x >= -1.0e4 && y >= -1.0e4), "not a held unit's point");
        found
    }
}

/// A scenario's triggers as its file holds them, with every array they borrow.
pub struct Script {
    /// Each voice's length in milliseconds, by the name the effects give
    /// (`crate::voices`); a message with its voice shows for that plus 300 ms.
    pub voice_ms: BTreeMap<String, u64>,
    chunk: Vec<u8>,
    version: (u32, u32),
    shown: BTreeMap<u32, Shown>,
    places: Places,
    triggers: Vec<rules::Trigger>,
    condition_references: Vec<rules::ConditionReference>,
    effect_references: Vec<rules::EffectReference>,
    conditions: Vec<rules::Condition>,
    effects: Vec<rules::Effect>,
    objects: Vec<rules::Object>,
    areas: Vec<rules::Area>,
    members: Vec<u32>,
    pending: Vec<rules::Pending>,
    scratch: Vec<u32>,
    nearby: Vec<u32>,
    deeper: Vec<u32>,
    tiles: Vec<u32>,
    town_tiles: Vec<u32>,
    names: Vec<rules::ClassName>,
    extras: Vec<rules::extra::Extra>,
    dialogs: Vec<rules::Dialog>,
    /// Whether the file is a saved game, whose recorded effects run again as it starts
    /// (`EEIsScenarioFile` 0053db0c, by its name).
    saved: bool,
}

/// Where a camera object of a players chunk stands and looks; none for any other unit.
pub(crate) fn camera_placement(
    unit: &scenario::players::Unit,
) -> Option<view::cinematic::Placement> {
    let camera = unit.class_id == u32::from(crate::shots::CAMERA_CLASS);
    let transform = unit.transform.filter(|_| camera);
    let placement = transform.as_ref().and_then(view::cinematic::Placement::of_transform);
    assert!(placement.is_none() || camera, "a camera object's");
    assert!(placement.is_none_or(|p| p.point[2].is_finite()), "a point on numbers");
    placement
}

/// The camera objects of the file's players chunk, by unit id, where each stands and looks as
/// its saved transformation holds it (`view::cinematic::Placement`); none without the chunk.
fn camera_placements(
    parsed: &scenario::Scenario<'_>,
) -> Result<BTreeMap<u32, view::cinematic::Placement>, String> {
    let mut placed = BTreeMap::new();
    let found = parsed.chunks().flatten().find(|c| c.kind == scenario::ChunkKind::Players);
    let Some(chunk) = found else { return Ok(placed) };
    let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
    chunk.read_into(&mut body).map_err(|e| format!("players: {e:?}"))?;
    let mut take = |unit: scenario::players::Unit| {
        if let Some(placement) = camera_placement(&unit) {
            placed.insert(unit.unit_id, placement);
        }
    };
    scenario::players::read(&body, &mut |_| {}, &mut take)
        .map_err(|e| format!("players: {e:?}"))?;
    assert!(placed.values().all(|p| p.point.iter().all(|v| v.is_finite())), "points");
    assert!(placed.values().all(|p| p.pitch.abs() < 1.571), "tilted no further than straight");
    assert!(placed.len() <= game::units::UNIT_COUNT_MAX as usize, "units of a world");
    Ok(placed)
}

/// The messages a saved game had waiting, each as the effect that queued it, its unit and its
/// cinematic flag: the first message effect of the same words and sound (the original's sound
/// carries the language's folder before the effect's name). One no effect matches is dropped
/// **[port: the original keeps the words themselves]**.
fn waiting_messages(
    chunk: &[u8],
    (major, minor): (u32, u32),
    shown: &BTreeMap<u32, Shown>,
) -> Result<Vec<(u32, u32, bool)>, String> {
    let summary = scenario::triggers::read(chunk, major, minor, &mut |_| {})
        .map_err(|e| format!("triggers: {e:?}"))?;
    let of = |message: &scenario::triggers::DialogMessage<'_>| {
        let (words, sound) = (text(message.text), text(message.text_18));
        let found = shown.iter().find(|(_, s)| match s {
            Shown::Media(m) => {
                m.kind == 2 && m.message == words && sound.trim().ends_with(&m.sound)
            }
            _ => false,
        });
        found.map(|(effect, _)| (*effect, message.word_38, message.flag_3c != 0))
    };
    let waiting: Vec<(u32, u32, bool)> =
        summary.dialog.iter().filter_map(|message| of(&message)).collect();
    assert!(waiting.len() <= summary.dialog_messages as usize, "a message each at most");
    assert!(waiting.iter().all(|(effect, ..)| shown.contains_key(effect)), "effects that show");
    Ok(waiting)
}

/// A file's text field, without its padding.
pub(crate) fn text(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes).trim_end_matches('\0').to_string();
    assert!(!text.ends_with('\0'), "no padding");
    assert!(text.len() <= bytes.len() * 3, "at most the replacement character a byte");
    text
}

impl Script {
    /// The triggers of the scenario or saved game at `path`, if it has any this reader takes.
    pub fn from_path(path: &str) -> Result<Option<Script>, String> {
        let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
        assert!(!path.is_empty(), "a path was given");
        let mut script = Script::from_bytes(&bytes)?;
        if let Some(script) = &mut script {
            script.saved = !game::original::is_scenario_file(path);
        }
        assert!(script.as_ref().is_none_or(|s| s.chunk.len() >= 4), "a chunk was read");
        assert!(script.is_none() || !bytes.is_empty(), "triggers come from a file");
        Ok(script)
    }

    /// The triggers of the file `bytes`: `None` when it has no scenario chunk, or one this
    /// reader does not take (said on the terminal, and the game plays on without triggers).
    pub fn from_bytes(bytes: &[u8]) -> Result<Option<Script>, String> {
        let parsed = scenario::Scenario::parse(bytes).map_err(|e| format!("scenario: {e:?}"))?;
        let found = parsed.chunks().flatten().find(|c| c.kind == scenario::ChunkKind::Scenario);
        let Some(chunk) = found else { return Ok(None) };
        let mut body = vec![0u8; chunk.unpacked_bytes() as usize];
        chunk.read_into(&mut body).map_err(|e| format!("triggers: {e:?}"))?;
        let version = (chunk.major, chunk.minor);
        let capacity = match rules::capacity(&body, version.0, version.1) {
            Ok(capacity) => capacity,
            Err(error) => {
                eprintln!("triggers: {error:?}; the game runs without them");
                return Ok(None);
            }
        };
        let (shown, mut places) = shown_of(&body, version)?;
        places.placed = camera_placements(&parsed)?;
        let n = |count: u32| count as usize;
        let script = Script {
            triggers: vec![Default::default(); n(capacity.triggers)],
            condition_references: vec![Default::default(); n(capacity.condition_references)],
            effect_references: vec![Default::default(); n(capacity.effect_references)],
            conditions: vec![Default::default(); n(capacity.conditions)],
            effects: vec![Default::default(); n(capacity.effects)],
            objects: vec![Default::default(); n(capacity.objects)],
            areas: vec![Default::default(); n(capacity.areas)],
            members: vec![0; n(capacity.members) + MEMBERS_ROOM],
            pending: vec![Default::default(); PENDING_MAX],
            scratch: vec![0; game::units::UNIT_COUNT_MAX as usize],
            nearby: vec![0; game::units::UNIT_COUNT_MAX as usize],
            deeper: vec![0; game::units::UNIT_COUNT_MAX as usize],
            tiles: vec![0; game::triggers::TILES_MAX],
            town_tiles: vec![0; game::triggers::TOWN_TILES_MAX],
            names: vec![Default::default(); game::triggers::CLASS_NAMES_MAX],
            extras: vec![Default::default(); game::triggers::extra::EXTRAS_MAX],
            dialogs: vec![Default::default(); game::triggers::DIALOG_COUNT_MAX],
            saved: false,
            voice_ms: BTreeMap::new(),
            chunk: body,
            version,
            shown,
            places,
        };
        assert!(script.shown.len() <= script.effects.len(), "shown effects are effects");
        assert!(script.places.objects.len() <= script.objects.len(), "objects are objects");
        assert_eq!(script.scratch.len(), script.nearby.len(), "a proximity test's room");
        assert!(script.members.len() >= MEMBERS_ROOM, "room for memberships to freeze");
        assert_eq!(script.triggers.len(), n(capacity.triggers), "a slot a trigger");
        assert!(script.areas.len() >= 2 && !script.effects.is_empty(), "the built-in entries");
        Ok(Some(script))
    }

    /// The sound files the media effects name (messages' voices and played sounds).
    pub fn sound_names(&self) -> BTreeSet<String> {
        let names: BTreeSet<String> = self
            .shown
            .values()
            .filter_map(|s| match s {
                Shown::Media(media) if !media.sound.is_empty() => Some(media.sound.clone()),
                _ => None,
            })
            .collect();
        assert!(names.iter().all(|n| !n.is_empty()), "named sounds");
        assert!(names.len() <= self.shown.len(), "a sound an effect at most");
        names
    }

    /// Starts the triggers for a game whose people play `humans` (a bit each: the person
    /// alone, or every person's in a game over the network, each of whose players holds an
    /// `EEHumanPlayer` on every peer, `notes/triggers.md` 3) at `difficulty` (0 easy,
    /// 1 medium, 2 hard, as game conditions compare it). Every peer must name the same people:
    /// the human and computer player lists draw by their count (specs 1 and 2).
    pub fn start(&mut self, humans: u32, difficulty: u32) -> Result<Running<'_>, String> {
        assert!(humans != 0 && humans & 1 == 0, "people, never the world's slot");
        assert!(difficulty <= 2, "a level of the setup");
        let setup = rules::Setup { humans, difficulty };
        let storage = rules::Storage {
            triggers: &mut self.triggers,
            condition_references: &mut self.condition_references,
            effect_references: &mut self.effect_references,
            conditions: &mut self.conditions,
            effects: &mut self.effects,
            objects: &mut self.objects,
            areas: &mut self.areas,
            members: &mut self.members,
            pending: &mut self.pending,
            scratch: &mut self.scratch,
            nearby: &mut self.nearby,
            deeper: &mut self.deeper,
            tiles: &mut self.tiles,
            town_tiles: &mut self.town_tiles,
            names: &mut self.names,
            extras: &mut self.extras,
            dialogs: &mut self.dialogs,
        };
        let (major, minor) = self.version;
        let slots = u32::try_from(storage.triggers.len()).map_err(|e| e.to_string())?;
        let mut triggers = Triggers::load(&self.chunk, major, minor, setup, storage)
            .map_err(|e| format!("triggers: {e:?}"))?;
        // The simulation times its message queue by the voices, which only the app can read
        // (`game::triggers::Triggers::set_voice_milliseconds`).
        for (effect, shown) in &self.shown {
            let Shown::Media(media) = shown else { continue };
            if let Some(ms) = self.voice_ms.get(&media.sound).filter(|_| media.kind == 2) {
                triggers.set_voice_milliseconds(*effect, u32::try_from(*ms).unwrap_or(u32::MAX));
            }
        }
        for (effect, unit, cinematic) in waiting_messages(&self.chunk, self.version, &self.shown)? {
            triggers.requeue(effect, (unit, cinematic));
        }
        let report = triggers.report();
        if report.triggers_dormant > 0 {
            eprintln!("triggers: {} wait on what is not simulated yet", report.triggers_dormant);
        }
        assert!(report.triggers_dormant <= slots, "dormant triggers are triggers");
        assert!(triggers.trigger(slots).is_none(), "every trigger in its slot");
        assert!(triggers.clock_ms() >= 0.0, "a clock that ran forward");
        let cinematic = triggers.cinematic();
        let engaged = cinematic;
        let (shown, places, voice_ms) = (&self.shown, &self.places, &self.voice_ms);
        let named = None;
        let saved = self.saved.then_some((&self.chunk[..], self.version));
        Ok(Running { triggers, shown, places, voice_ms, cinematic, engaged, named, saved })
    }
}

/// What an effect record shows, if the simulation leaves anything of it to the view
/// (`game::triggers` reports these as [`EventKind::Shown`]).
fn shown_of_effect(effect: &scenario::triggers::Effect<'_>) -> Option<Shown> {
    let words = effect.words;
    let place = Place {
        object: words.place_object,
        area: words.area,
        at_area: effect.flags.flare_at_object != 0,
    };
    assert!(effect.duration_seconds < 1 << 24, "a duration in seconds");
    let shown = match (words.category, words.player_kind, words.object_kind, words.game_kind) {
        (4, ..) => Shown::Media(Media {
            kind: words.media_kind,
            slot: words.text_slot,
            clear: effect.flags.clear_text != 0,
            message: text(effect.texts.message),
            replacement: text(effect.texts.replacement),
            seconds: effect.duration_seconds,
            sound: text(effect.texts.sound).trim().to_string(),
            speaker: words.object,
        }),
        (2, 1, ..) => Shown::Camera(Shot {
            place,
            look_object: effect.ai_object,
            look_area: effect.ai_area,
            look_at_area: effect.flags.flag_189 != 0,
            seconds: effect.field_114,
            zoom: effect.field_118,
            follow: effect.flags.flag_18a != 0,
            attach: effect.flags.flag_18b != 0,
        }),
        (2, 7 | 8, ..) => Shown::Fade { lit: words.player_kind == 7 },
        (2, 9 | 10, ..) => Shown::Sight,
        (2, 11, ..) => Shown::Flare(place),
        (1, _, 10, _) => Shown::Name(text(effect.texts.object_name)),
        (1, _, 11, _) => Shown::Sight,
        (5, _, _, 0 | 1 | 3 | 6) => Shown::World,
        _ => return None,
    };
    assert!(effect.index > 0, "file records follow the built-in effect");
    assert!(matches!(words.category, 1 | 2 | 4 | 5), "the categories that show");
    Some(shown)
}

/// Each shown effect by its pool index, and the objects and areas places name.
fn shown_of(
    chunk: &[u8],
    (major, minor): (u32, u32),
) -> Result<(BTreeMap<u32, Shown>, Places), String> {
    let (mut shown, mut places) = (BTreeMap::new(), Places::default());
    let mut found = |record: scenario::triggers::Record<'_>| match record {
        scenario::triggers::Record::Effect(effect) => {
            if let Some(kept) = shown_of_effect(&effect) {
                shown.insert(effect.index, kept);
            }
        }
        scenario::triggers::Record::Object(object) => {
            let area = if object.area_test == 1 { object.area } else { 0 };
            let units: Vec<u32> = object.unit_ids.collect();
            places.objects.insert(object.index, (units, area, object.unit_type));
        }
        scenario::triggers::Record::Area(area) => {
            let corners = [area.x_min, area.y_min, area.x_max, area.y_max];
            let kept = (corners, (area.anchor_x, area.anchor_y), area.kind == 0);
            places.areas.insert(area.index, kept);
        }
        _ => {}
    };
    scenario::triggers::read(chunk, major, minor, &mut found)
        .map_err(|e| format!("triggers: {e:?}"))?;
    assert!(shown.keys().all(|index| *index > 0), "file records follow the built-in effect");
    assert!(places.areas.keys().all(|index| *index >= 2), "and the two built-in areas");
    assert!(shown.len() + places.objects.len() <= chunk.len(), "every record takes bytes");
    Ok((shown, places))
}

/// A scenario's triggers running, with what its effects show.
pub struct Running<'s> {
    pub triggers: Triggers<'s>,
    shown: &'s BTreeMap<u32, Shown>,
    places: &'s Places,
    voice_ms: &'s BTreeMap<String, u64>,
    /// Whether a cinematic was playing when last shown.
    cinematic: bool,
    /// Whether the triggers' cinematic flag was on when last looked at (an ending one's stays
    /// on until the band is open), to stop the one-shot sounds as it starts and finishes.
    engaged: bool,
    /// The named classes the presentation was last given; none before the first frame.
    named: Option<Vec<game::triggers::ClassName>>,
    /// A saved game's chunk and version, until its recorded effects have run again.
    saved: Option<(&'s [u8], (u32, u32))>,
}

/// The briefing page (`sim::Story::pages`: briefing, history, hints) a media effect's text slot
/// changes (`EESMEffect::Execute` 005ad29b at 005ae040): 0 the manager's `+0x188`, the hints, 1
/// its `+0x1d8`, the briefing, 2 its `+0x19c`, the history.
fn page_of(slot: u32) -> Option<usize> {
    let page = match slot {
        0 => Some(2),
        1 => Some(0),
        2 => Some(1),
        _ => None,
    };
    assert!(page.is_none_or(|p| p < 3), "one of the three pages");
    assert_eq!(page.is_some(), slot < 3, "three slots");
    page
}

impl Running<'_> {
    /// Runs a saved game's recorded effects again as the game starts, before its first tick
    /// (`EEScenarioManager::ApplyPendingEffects` 005a2659, from the world's start); nothing for
    /// a scenario, or a second time.
    pub fn reapply(&mut self, world: &mut game::world::World<'_>) -> Result<u32, String> {
        let Some((chunk, version)) = self.saved.take() else { return Ok(0) };
        let count = self.triggers.reapply(chunk, version, world);
        assert!(self.saved.is_none(), "once a game");
        assert!(chunk.len() >= 4, "a chunk was read");
        count.map_err(|e| format!("triggers: {e:?}"))
    }

    /// Shows the person (`person`'s slot) what `events` say, in the order the ticks made them,
    /// and when a cinematic begins or ends; returns how many lines reached the chat line.
    pub fn show(
        &mut self,
        events: &[Event],
        (person, world): (u8, &game::world::World<'_>),
        session: &mut crate::session::Session,
    ) -> u32 {
        assert!(person > 0 && usize::from(person) < game::world::PLAYER_COUNT_MAX, "a slot");
        assert!(events.iter().all(|e| e.players >> game::world::PLAYER_COUNT_MAX == 0));
        let (mut said, kept) = (0u32, session.said.len());
        for event in events {
            let mine = event.players == 0 || event.players >> person & 1 == 1;
            let line = match event.kind {
                EventKind::Shown => self.shown(event, (mine, world), session),
                EventKind::Won | EventKind::Lost => {
                    outcome(event, mine, session);
                    None
                }
                EventKind::Unsupported => {
                    eprintln!("trigger effect {} is not simulated yet", event.effect);
                    None
                }
            };
            if let Some((line, seconds)) = line.filter(|l| !l.0.trim().is_empty()) {
                session.tell_trigger(&line, seconds);
                said += 1;
            }
        }
        self.name_classes(&mut session.presentation);
        // A cinematic starting and finishing each stop the one-shot sounds.
        if self.triggers.cinematic() != self.engaged {
            self.engaged = self.triggers.cinematic();
            session.presentation.stop_one_shots();
        }
        // An ending cinematic shows as ended: its band opens while the flag stays on.
        let cinematic = self.triggers.cinematic() && !self.triggers.cinematic_ending();
        if cinematic != self.cinematic {
            session.presentation.set_cinematic(cinematic);
            self.cinematic = cinematic;
        }
        assert!(said as usize <= events.len(), "a line an event at most");
        assert!(session.said.len() <= kept + said as usize, "only the lines said were added");
        assert_eq!(session.presentation.cinematic(), cinematic, "followed");
        said
    }

    /// Gives the presentation the names effects gave players' classes, when they changed or a
    /// game was loaded.
    fn name_classes(&mut self, presentation: &mut crate::presentation::Presentation) {
        let names = self.triggers.class_names();
        if self.named.as_deref() == Some(names) && presentation.effects_named() == names.len() {
            return;
        }
        self.named = Some(names.to_vec());
        let given = names
            .iter()
            .filter_map(|n| match self.shown.get(&n.effect) {
                Some(Shown::Name(name)) => Some(((n.owner, n.class), name.clone())),
                _ => None,
            })
            .collect();
        presentation.name_by_effects(names.len(), given);
        assert_eq!(presentation.effects_named(), names.len(), "every effect's");
        assert!(self.named.is_some(), "given");
    }

    /// A shown effect: a message for the message label or the chat line, a scenario
    /// text added to the briefing's pages, a camera move, a fade or a flare for the person;
    /// what has no place yet on the terminal, once an effect.
    fn shown(
        &mut self,
        event: &Event,
        (mine, world): (bool, &game::world::World<'_>),
        session: &mut crate::session::Session,
    ) -> Option<(String, u32)> {
        assert_eq!(event.kind, EventKind::Shown, "only shown effects come here");
        let table = self.shown;
        let Some(shown) = table.get(&event.effect) else {
            eprintln!("trigger effect {} shows something not read yet", event.effect);
            return None;
        };
        assert!(event.effect > 0, "the built-in effect shows nothing");
        let shown_now = &mut session.presentation;
        match shown {
            Shown::Media(media) => {
                let voice = self.voice_ms.get(&media.sound).map(|ms| (media.sound.as_str(), *ms));
                assert!(voice.is_none() || !media.sound.is_empty(), "a voice has a name");
                assert!(voice.is_none_or(|v| v.1 < 3_600_000), "a voice under an hour");
                let speaker = self.places.first_unit(media.speaker, world);
                let class = speaker.and_then(|id| world.unit(id)).map(|u| u.class);
                return media_shown(media, (event.effect, mine, voice, class), session);
            }
            Shown::Camera(shot) if mine => {
                if let Some(at) = self.places.locate(shot.place, world) {
                    shown_now.move_camera(at, shot.seconds);
                }
                shown_now.shoot(self.places.request(shot, world));
            }
            // Kind 8 fades out only in a cinematic (`DAT_00918ea0`), as the original tests.
            Shown::Fade { lit } if mine && (*lit || self.triggers.cinematic()) => {
                shown_now.fade(*lit);
            }
            Shown::Flare(place) if mine => {
                if let Some(at) = self.places.locate(*place, world) {
                    shown_now.flare(at);
                }
            }
            Shown::World => {}
            Shown::Camera(..) | Shown::Fade { .. } | Shown::Flare(_) | Shown::Sight => {}
            // `name_classes` gives the names.
            Shown::Name(_) => {}
        }
        None
    }
}

/// A media effect: a message queued for the message label, timed text on the chat line, or a
/// scenario text added to the briefing's pages; a sound on the terminal.
fn media_shown(
    media: &Media,
    (effect, mine, voice, speaker): (u32, bool, Option<(&str, u64)>, Option<u16>),
    session: &mut crate::session::Session,
) -> Option<(String, u32)> {
    assert!(effect > 0, "the built-in effect shows nothing");
    assert!(media.kind <= 3 || media.message.len() < 1 << 20, "a kind the notes read");
    assert!(media.seconds < 1 << 20, "a duration in seconds");
    match media.kind {
        // A message goes to the message label, one at a time (`FUN_0059fdf2`, `FUN_005a45ca`),
        // not to the chat line.
        2 if mine => {
            if !media.message.trim().is_empty() {
                let shown = &mut session.presentation;
                shown.queue_spoken(&media.message, media.seconds, voice, speaker);
            }
            None
        }
        // A text goes on the chat line for its seconds, or with none in a message box.
        3 if mine => Some((media.message.clone(), media.seconds)),
        1 => {
            // The page is cleared, or the text goes on a new line under what it says; the sound
            // and the blinking come whatever the slot.
            if let Some(page) = page_of(media.slot) {
                let text = &mut session.story.pages[page];
                if media.clear {
                    text.clear();
                } else {
                    text.push('\n');
                    text.push_str(&media.replacement);
                }
            }
            session.briefing.changed(session.now_ms());
            None
        }
        // A sound for everyone, at once (`Sounds\<+0xa0>`); one the port cannot find is said.
        0 => {
            match voice {
                Some((name, _)) => session.presentation.play(name),
                None => eprintln!("trigger effect {effect} plays {:?} (not found)", media.sound),
            }
            None
        }
        _ => None,
    }
}

/// Victory or defeat: when it is the person's, the game's end. Only another player's result has
/// a chat line (`SetGameResult_0055bcea` tests for it), which `main::diplomacy_lines` says.
fn outcome(event: &Event, mine: bool, session: &mut crate::session::Session) {
    let won = event.kind == EventKind::Won;
    assert!(won || event.kind == EventKind::Lost, "an outcome");
    assert!(event.effect > 0, "the built-in effect decides nothing");
    if mine {
        session.presentation.end(won);
    }
    assert!(event.players >> game::world::PLAYER_COUNT_MAX == 0, "players of the game");
    assert!(!mine || session.presentation.over.is_some(), "the person's game ended");
}

/// The game's end for `person` as the world has it (conquest, resignation, or a trigger),
/// given to the presentation, which shows the game-over screen.
fn judge(world: &game::world::World<'_>, person: u8, session: &mut crate::session::Session) {
    let Some(player) = world.player(person) else { return };
    if player.won || player.defeated || player.resigned {
        session.presentation.end(player.won && !player.defeated);
    }
    assert!(!player.won || session.presentation.over.is_some(), "a win ends the game");
    assert!(!player.defeated || session.presentation.over.is_some(), "and so does a defeat");
    assert!(!player.resigned || session.presentation.over.is_some(), "and a resignation");
}

/// One frame's simulation in a scenario: the ticks real time has reached (`sim::advance`), the
/// computer players and then the triggers inside each, recording or playing back through the
/// session's tape; then what the triggers did, shown to the person (`person`'s slot).
pub fn advance(
    world: &mut game::world::World<'_>,
    (computers, mut running): (
        Option<&mut game::computer::Computers<'_>>,
        Option<&mut Running<'_>>,
    ),
    elapsed: std::time::Duration,
    (person, session): (u8, &mut crate::session::Session),
) -> Result<(), String> {
    let before = world.tick();
    // Nothing runs once the person has left for the summary, whose record ended the game
    // (`World::summarize`): the original's world is shut down by then (`LeaveMap` 0065fa2f).
    let left = session.summary.is_some();
    let mut events = Vec::new();
    let stepped = {
        let mut heard = |event: Event| events.push(event);
        let triggers = running.as_deref_mut().map(|r| &mut r.triggers);
        let mut scenario = lockstep::Scenario { computers, triggers, events: Some(&mut heard) };
        let limit = session.played_before().map_or(crate::sim::TICKS_PER_FRAME_MAX, |before| {
            crate::sim::ticks_within(world.time_step().rate, before, elapsed)
        });
        // A recording is shown at the pace the person asks for, which counts its own ticks due.
        let watched = session.tape.plays();
        let limit = match (watched, left) {
            (_, true) => 0,
            (true, false) => session.tape.frame_ticks_max(),
            (false, false) => limit,
        };
        crate::sim::advance_within(world, &mut scenario, (elapsed, limit), &mut session.tape)
    };
    // The presentation's clock stands with the world: a game over the network moved it 50 ms a
    // tick, whatever its speed ([`advance_networked`]), so the time played may be behind it.
    if !left {
        session.presentation.set_time(elapsed);
    }
    assert!(!left || session.network.is_none(), "whoever reads the statistics has left");
    assert!(!left || world.tick() == before, "nothing runs behind them");
    assert!(!left || events.is_empty(), "and so nothing happens there");
    if let Some(running) = running {
        running.show(&events, (person, world), session);
    }
    if let crate::tape::Tape::Play(playback) = &mut session.tape {
        (0..playback.take_messages_skipped()).for_each(|_| session.presentation.skip_message());
    }
    judge(world, person, session);
    assert!(world.tick() >= before, "game time never runs backward");
    assert!(world.tick() - before <= crate::tape::SEEK_TICKS_PER_FRAME, "a frame's ticks");
    assert!(events.len() <= 1 << 20, "a frame's events are bounded by its ticks");
    stepped
}

/// What a network note does before its line: the network's sounds for a removal
/// (`OnPlayerDropped`, everyone's, the person's own too) and a host out of sync.
fn heard(note: &crate::won::peer::Note, session: &mut crate::session::Session) {
    match note {
        crate::won::peer::Note::Removed { reason, .. }
        | crate::won::peer::Note::Dropped(reason) => {
            if let Some(file) = crate::interface_sounds::removal_sound(*reason) {
                session.play_file(file);
            }
        }
        crate::won::peer::Note::HostRemoved { out_of_sync: true, .. } => {
            session.play_file(crate::interface_sounds::OUT_OF_SYNC);
        }
        _ => {}
    }
}

/// The host's word of who lags: `EEMLagStatus::Execute` (004b805e) keeps the mask for the form's
/// icons, and `ShowLagStatus` (0066218b) has a line for the chat when the host resent a tick, but
/// only while the game form (0xb) is the current one: under another form or a box it says nothing.
fn lagging(session: &mut crate::session::Session, mask: u16, resent: bool) -> Option<String> {
    session.lag.slots = mask;
    let line = (resent && session.game_form_current()).then(|| session.dropped.host.of_lag());
    assert!(line.is_none() || resent, "a line only for a tick sent again");
    assert_eq!(session.lag.slots, mask, "the icons' slots whatever is said");
    line
}

/// One frame of a game over the network (`crate::won::peer`): the ticks the host's turns grant,
/// the computer players and the triggers inside each as [`advance`] runs them, the person's
/// `actions` and chat lines sent; then what the triggers did and what the network said (chat,
/// removals, the game's end), shown to the person.
pub fn advance_networked(
    world: &mut game::world::World<'_>,
    (computers, mut running): (
        Option<&mut game::computer::Computers<'_>>,
        Option<&mut Running<'_>>,
    ),
    (person, session): (u8, &mut crate::session::Session),
    actions: &[game::command::Action],
) -> Result<(), String> {
    let before = world.tick();
    let Some(mut peer) = session.network.take() else {
        return Err("no game over the network".to_owned());
    };
    let lines = std::mem::take(&mut session.outgoing);
    if core::mem::take(&mut session.audience_asked) {
        peer.choose_audience(session.chat_kind, session.chat_custom);
    }
    if matches!(session.tape, crate::tape::Tape::Record(_)) && peer.log().is_none() {
        peer.record();
    }
    let mut events = Vec::new();
    let notes = {
        let mut heard = |event: Event| events.push(event);
        let triggers = running.as_deref_mut().map(|r| &mut r.triggers);
        let mut scenario = lockstep::Scenario { computers, triggers, events: Some(&mut heard) };
        peer.step(session.now_ms(), (world, &mut scenario), (actions, &lines))
    };
    let mut recorded = Ok(());
    if let (crate::tape::Tape::Record(recorder), Some(log)) = (&mut session.tape, peer.log()) {
        recorded = recorder.network(log, world.tick());
    }
    // The game goes on without a recording that cannot be written.
    if let Err(error) = recorded {
        eprintln!("recording: {error}");
        session.tape = crate::tape::Tape::Off;
    }
    session.network = Some(peer);
    session.presentation.set_time(std::time::Duration::from_millis(u64::from(world.tick()) * 50));
    if let Some(running) = running.as_deref_mut() {
        running.show(&events, (person, world), session);
    }
    for note in notes {
        heard(&note, session);
        let name = |player: u8| {
            session.labels.get(&player).map_or_else(|| format!("Player {player}"), |l| l.0.clone())
        };
        let line = match note {
            crate::won::peer::Note::Said { player, text, prefix, out } => {
                let prefix = session.chat_prefix(prefix, out).to_owned();
                session.hear(player, &prefix, &text);
                // A line from another player rings (`EEMInGameChat::Execute` 004b78c7).
                if player != person {
                    session.play_record(crate::interface_sounds::CHAT_ARRIVAL);
                }
                continue;
            }
            crate::won::peer::Note::Audience { .. } => continue,
            crate::won::peer::Note::Removed { player, .. } if player == person => continue,
            // Another's removal and the host's for being out of sync are the network's lines
            // under "--GAME--"; the person's own is a message box (`crate::dropped`).
            crate::won::peer::Note::Removed { player, reason } => {
                let line = session.dropped.of_player(&name(player), reason);
                session.tell_dropped(line);
                continue;
            }
            crate::won::peer::Note::HostRemoved { player, out_of_sync } => {
                if out_of_sync {
                    let line = session.dropped.of_host(&name(player));
                    session.tell_dropped(line);
                }
                continue;
            }
            crate::won::peer::Note::Dropped(reason) => {
                if let Some(text) = session.dropped.of_person(reason) {
                    session.message = Some(session.dropped.message_box(text));
                }
                continue;
            }
            crate::won::peer::Note::Ended(why) => why,
            // The menus come back under the message (004b0b74 pops to them first); here its OK
            // ends the game, as a removal's does.
            crate::won::peer::Note::Dismissed { string } => {
                match session.dropped.host.of_dismissal(string) {
                    Some(text) => session.message = Some(session.dropped.message_box(text)),
                    None => session.quit = true,
                }
                continue;
            }
            // The lobby's own box, over the game's last screen as the lobby is not open here.
            crate::won::peer::Note::Dissolved(text) => {
                session.message = Some(session.dropped.message_box(text));
                continue;
            }
            crate::won::peer::Note::Lag { mask, resent } => match lagging(session, mask, resent) {
                Some(line) => line,
                None => continue,
            },
            crate::won::peer::Note::Migrated { host, lost } => {
                // The election clears the mask (`EEAServerMigration::Execute` 0040529a).
                session.lag.slots = 0;
                // And the person's selection, as everyone's (`Feed::migrated`).
                session.unselect = true;
                let lost = (lost != 0).then(|| name(lost));
                let own = host == person;
                let said = session.dropped.host.of_election(lost.as_deref(), &name(host), own);
                said.into_iter().for_each(|line| session.announce(line));
                continue;
            }
            crate::won::peer::Note::HostSilent { left_ms } => {
                session.dropped.host.of_silence(left_ms)
            }
            // The original logs no line for a pause: "GAME PAUSED" shows on the main game
            // form while the game stands paused (`crate::network_pause::shown`).
            crate::won::peer::Note::Paused(_) => continue,
            // Every peer writes its copy between ticks and logs 0x77c5 with the name
            // (`EEMLoadOrSaveGame::Execute` 004b876d).
            crate::won::peer::Note::Save { name: saved, autosave, closes_form, clock, .. } => {
                let triggers = running.as_deref().map(|r| &r.triggers);
                let written = crate::save_shared((&*world, triggers), session, (&saved, clock));
                // An automatic save trims the folder after it, whether it was made or not
                // (`SaveGameFromMessage_004b890f` calls `TrimAutoSaves` before it looks at the
                // save's result). A save that failed leaves no file, so the newest kept are whole
                // ones and no more are deleted than the options' count allows.
                if autosave {
                    crate::trim_after_saves(session);
                }
                match written {
                    Ok(()) => {
                        // The save screen's request, its copy written, closes the server's
                        // form (0x419 with 0, `PostThreadMessage419_00661db4`).
                        if closes_form {
                            crate::saved_shared(session);
                        }
                    }
                    // A failed copy shows its reason in a message box (`ShowLobbyRefusal
                    // Message_0065c6a9` with `DAT_00919ae8`, `SaveGameFromMessage_004b890f`);
                    // the line was logged as the request was queued, before the save.
                    Err(e) => {
                        let text = format!("The game could not be saved as {saved}: {e}");
                        session.message = Some(session.dropped.message_box(text));
                    }
                }
                session.dropped.host.of_save(&saved)
            }
        };
        if !line.trim().is_empty() {
            session.announce(line);
        }
    }
    judge(world, person, session);
    assert!(world.tick() >= before, "game time never runs backward");
    assert!(session.network.is_some(), "the peer kept");
    Ok(())
}

/// The campaign scenario the tests play: Waterloo, the British campaign's, which opens on a
/// cinematic.
#[cfg(test)]
pub(crate) const WATERLOO: &str =
    "game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn";

#[cfg(test)]
mod tests {
    use super::Script;
    use crate::sim::{PERSON, Sim, computer_data, computers};

    /// The campaign scenario the test plays: the British campaign's opening, whose triggers
    /// open with messages for the person.
    const SCENARIO: &str = super::WATERLOO;

    /// A tick the host sent again is told of on the game form alone: not while a form or a message
    /// box is over it, whose icons' slots are kept all the same.
    #[test]
    fn lag_is_told_of_on_the_game_form_only() {
        let mut session = crate::session::Session::new();
        assert!(super::lagging(&mut session, 0b10, true).is_some());
        assert_eq!(super::lagging(&mut session, 0b110, false), None, "nothing sent again");
        session.open = Some(crate::hud::OPTIONS_FORM);
        assert_eq!(super::lagging(&mut session, 0b100, true), None, "under a form");
        assert_eq!(session.lag.slots, 0b100, "the icons know");
        session.open = None;
        let text = "A box.".to_owned();
        session.message = Some(crate::message_box::MessageBox::message(None, text, true));
        assert_eq!(super::lagging(&mut session, 0, true), None, "under a box");
        session.message = None;
        assert!(super::lagging(&mut session, 0, true).is_some(), "the game form again");
    }

    /// A media effect's text goes under its page's words on a new line, or clears the page: text
    /// slot 0 the hints, 1 the briefing and 2 the history, as the editor's list names them; and
    /// the briefing button blinks each time.
    #[test]
    fn a_text_effect_adds_to_its_page() {
        let mut session = crate::session::Session::new();
        session.story.pages = ["Hold.", "1815.", "Dig in."].map(str::to_owned);
        let mut media = super::Media {
            kind: 1,
            slot: 0,
            clear: false,
            message: String::new(),
            replacement: "More.".to_owned(),
            seconds: 0,
            sound: String::new(),
            speaker: 0,
        };
        for slot in 0..3 {
            media.slot = slot;
            session.briefing = crate::briefing::Briefing::default();
            assert_eq!(super::media_shown(&media, (7, true, None, None), &mut session), None);
            assert!(session.briefing.blinking.is_some() && session.briefing.sounding);
        }
        assert_eq!(session.story.pages, ["Hold.\nMore.", "1815.\nMore.", "Dig in.\nMore."]);
        (media.slot, media.clear) = (0, true);
        super::media_shown(&media, (7, true, None, None), &mut session);
        assert_eq!(session.story.pages[2], "", "the hints cleared");
        assert!(!session.story.pages[0].is_empty(), "the others stay");
    }

    /// A campaign scenario played as the app plays it (`Sim`'s world, the computer players, the
    /// scenario's triggers, `advance` frame by frame) for three hundred ticks: triggers fire and
    /// what they show reaches the session. Then a save of the world and the triggers, loaded
    /// back into the same running game after it played on (as Restart does), plays the next
    /// two hundred ticks to the same checksum. That caught path stamps a reload kept.
    #[test]
    fn a_campaign_runs_its_triggers_in_the_game() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario = root.join(SCENARIO);
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = Sim::from_path(&root, path).unwrap();
        let difficulty = simulation.difficulty();
        let mut script = Script::from_path(path).unwrap().expect("a campaign has triggers");
        let mut running = script.start(1 << PERSON, 0).unwrap();
        let data = computer_data(&root).unwrap();
        let mut world = simulation.world().unwrap();
        let mut players = computers((&world, &data), PERSON, difficulty);
        let mut session = crate::session::Session::new();
        let play =
            |world: &mut game::world::World<'_>,
             (players, running): (&mut game::computer::Computers<'_>, &mut super::Running<'_>),
             session: &mut crate::session::Session,
             ticks: u32| {
                for _ in 0..ticks {
                    let due = std::time::Duration::from_millis(u64::from(world.tick() + 1) * 50);
                    let scenario = (Some(&mut *players), Some(&mut *running));
                    super::advance(world, scenario, due, (PERSON, session)).unwrap();
                }
            };
        play(&mut world, (&mut players, &mut running), &mut session, 300);
        let fired = (0..).map_while(|t| running.triggers.trigger(t)).filter(|t| t.fired).count();
        eprintln!("{fired} triggers fired; showing {:?}", session.presentation.message());
        assert!(fired > 0, "the scenario's triggers fired");
        assert!(session.presentation.message().is_some(), "their messages reached the label");
        assert!(session.said.is_empty(), "and not the chat line");
        assert_eq!(world.tick(), 300, "three hundred ticks");
        // The computer players keep no save yet, so the replay after the save runs triggers
        // alone: twice from the same save, it must end in the same state.
        let saved = crate::snapshot(&world, Some(&running.triggers));
        let replay = |world: &mut game::world::World<'_>, triggers: &mut _| {
            let mut tape = crate::tape::Tape::Off;
            for _ in 0..200 {
                let due = std::time::Duration::from_millis(u64::from(world.tick() + 1) * 50);
                let triggers = Some(&mut *triggers);
                let mut scenario = lockstep::Scenario { computers: None, triggers, events: None };
                crate::sim::advance(world, &mut scenario, due, &mut tape).unwrap();
            }
            let triggers: &game::triggers::Triggers<'_> = triggers;
            triggers.hash(world.checksum())
        };
        // A load is not the game played on: every unit with a path search waiting asks
        // again (`ReissuePendingPaths_004a3136`, `game::paths`), so the world's checksum may
        // change at the load. The triggers come back as saved, and two loads agree.
        let triggers_at_save = running.triggers.hash(0);
        let load = |world: &mut game::world::World<'_>, triggers: &mut _| {
            game::save::load_game(world, Some(&mut *triggers), &saved).unwrap();
            assert_eq!(world.tick(), 300, "back where it was saved");
            let loaded: &game::triggers::Triggers<'_> = triggers;
            assert_eq!(loaded.hash(0), triggers_at_save, "the saved triggers");
            world.checksum()
        };
        let at_load = load(&mut world, &mut running.triggers);
        let first = replay(&mut world, &mut running.triggers);
        assert_eq!(load(&mut world, &mut running.triggers), at_load, "the saved state");
        assert!(game::save::load_game(&mut world, None, &saved).is_err(), "triggers needed");
        assert_eq!(replay(&mut world, &mut running.triggers), first, "the save holds the triggers");
    }

    /// A camera effect with a zoom outside a cinematic (`FUN_005b007c`): the view is the
    /// effect's, with the person's hands free, until the person zooms or scrolls, which puts
    /// the play camera back at zoom 1.0 over the point looked at (005d9417, 0051e2e6). One
    /// without a zoom leaves the person's camera theirs.
    fn a_shot_in_play_is_taken_back_by_steering(
        session: &mut crate::session::Session,
        world: &game::world::World<'_>,
    ) {
        let shown = &mut session.presentation;
        let shot = |zoom| crate::shots::Request {
            target: Some(crate::shots::Mark::Point((40.5, 50.5))),
            look: None,
            path: Vec::new(),
            seconds: 0,
            zoom,
            follow: false,
            attach: false,
            placed: Vec::new(),
        };
        let mut camera = view::scene::Camera::perspective((20.0, 20.0), 0.0, 0.5);
        shown.shoot(shot(None));
        shown.direct(&mut camera, Some(world));
        assert!(!shown.directed(), "no zoom, no mode 3");
        shown.shoot(shot(Some(0.25)));
        shown.direct(&mut camera, Some(world));
        assert!(shown.directed() && !shown.holds_camera() && !shown.holds_input());
        shown.direct(&mut camera, Some(world));
        assert_eq!((camera.target.0, camera.target.1), (40.5, 50.5), "standing on its point");
        let turns = crate::hand::Turns { notches: 1, ..Default::default() };
        let limits = crate::scroll::Limits { side: 128.0, map: Some(world.map()) };
        let none = (&[][..], (-1, -1), (800, 600));
        crate::scene::steer(&mut camera, none, Default::default(), (&limits, (0.5, 0.5)));
        shown.direct(&mut camera, Some(world));
        assert!(shown.directed(), "a frame with no input keeps it");
        crate::scene::steer(&mut camera, none, turns, (&limits, (0.5, 0.5)));
        shown.direct(&mut camera, Some(world));
        assert!(!shown.directed(), "the wheel takes it back");
        assert_eq!(crate::scene::zoom_of(&camera), 1.0, "at zoom 1.0");
        assert_eq!((camera.target.0, camera.target.1), (40.5, 50.5), "over the same point");
    }

    /// Waterloo opens on a cinematic: played as the app plays it, its triggers start one, which
    /// hides the interface, holds the person's input (a click selects nothing) and the camera,
    /// and its camera effects (41, "CAM TO brussels", among them) move the camera. A camera
    /// steered by the person in the meantime is put back.
    #[test]
    fn waterloo_opens_on_a_cinematic() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario = root.join(SCENARIO);
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = Sim::from_path(&root, path).unwrap();
        let mut script = Script::from_path(path).unwrap().expect("a campaign has triggers");
        assert!(
            matches!(script.shown.get(&41), Some(super::Shown::Camera(s)) if s.place.object == 34),
            "effect 41 moves the camera to object 34"
        );
        assert!(matches!(script.shown.get(&236), Some(super::Shown::Sight)), "236 is sight");
        let mut running = script.start(1 << PERSON, 0).unwrap();
        let mut world = simulation.world().unwrap();
        let mut session = crate::session::Session::new();
        let mut camera = view::scene::Camera::top_down((1.0, 1.0, 0.0), 1.0);
        let mut moved = false;
        for _ in 0..400 {
            let due = std::time::Duration::from_millis(u64::from(world.tick() + 1) * 50);
            let scenario = (None, Some(&mut running));
            super::advance(&mut world, scenario, due, (PERSON, &mut session)).unwrap();
            session.presentation.direct(&mut camera, Some(&world));
            moved |= camera.target.0 != 1.0 || camera.target.1 != 1.0;
            if session.presentation.cinematic() && moved {
                break;
            }
        }
        assert!(session.presentation.cinematic(), "a cinematic began");
        assert!(moved, "and moved the camera");
        assert!(!session.presentation.interface_shown(), "the interface is hidden");
        // Its Start Cinematic set the world's speed, and keeps the one to put back.
        let restore = running.triggers.restore_speed().expect("a cinematic's speed to restore");
        assert!(world.speed() > 0.0 && restore > 0.0, "speeds");
        let mut selection = crate::select::Selection::new(PERSON);
        let mine = world.units().iter().find(|u| u.owner == PERSON && u.alive).unwrap();
        selection.selected.push(mine.id);
        session.statistics = true;
        let playing = (&camera, &mut selection, &mut session);
        assert!(crate::presentation::hold_input(&mut world, playing, (800, 600)));
        assert!(selection.selected.is_empty(), "the cinematic unselects");
        assert!(!session.statistics, "and closes the statistics");
        assert!(!session.quit, "a cinematic does not leave");
        let held = camera;
        camera.target = (held.target.0 + 9.0, held.target.1, held.target.2);
        session.presentation.direct(&mut camera, Some(&world));
        assert_eq!(camera.target, held.target, "the person's steering is undone");
        // Escape skips it: the band opens at once and the input comes back three seconds on;
        // the opening's remaining camera moves are dropped, so the camera stays put after.
        let escape = [platform::Event::KeyDown(platform::KEY_ESCAPE)];
        let shown = &session.presentation;
        // Not while the game stands paused (`FUN_00659a3b` reads the communications object's
        // `+0x2d` before it sends the end).
        let paused = (&escape[..], true);
        let skipped =
            crate::presentation::skip(paused, (Some(&mut running.triggers), &mut world), shown);
        assert!(!skipped, "a pause holds the cinematic");
        assert!(!running.triggers.cinematic_ending(), "still playing");
        assert!(crate::presentation::skip(
            (&escape, false),
            (Some(&mut running.triggers), &mut world),
            shown
        ));
        assert!(running.triggers.cinematic_ending(), "the cinematic is ending");
        assert!(
            !crate::presentation::skip(
                (&[], false),
                (Some(&mut running.triggers), &mut world),
                shown
            ),
            "no key"
        );
        for _ in 0..80 {
            let due = std::time::Duration::from_millis(u64::from(world.tick() + 1) * 50);
            let scenario = (None, Some(&mut running));
            super::advance(&mut world, scenario, due, (PERSON, &mut session)).unwrap();
            session.presentation.direct(&mut camera, Some(&world));
        }
        assert!(!running.triggers.cinematic(), "over once the band is open");
        assert_eq!(world.speed(), restore, "the game's speed is back");
        a_shot_in_play_is_taken_back_by_steering(&mut session, &world);
        assert!(!session.presentation.cinematic() && !session.presentation.holds_input());
        assert!(!session.quit, "Escape in a cinematic does not leave");
    }

    /// The game's end, by a trigger's victory for the person, ends the game: the win/lose
    /// label's words are set, and the interface stays (`EndGame_00545d2a`).
    #[test]
    fn a_victory_ends_the_game() {
        let mut session = crate::session::Session::new();
        let won = game::triggers::Event {
            effect: 3,
            players: 1 << PERSON,
            kind: game::triggers::EventKind::Won,
        };
        super::outcome(&won, true, &mut session);
        assert!(session.said.is_empty(), "the person's own result has no chat line (0055bcea)");
        assert_eq!(session.presentation.over, Some(true), "the game is over, won");
        assert!(!session.presentation.holds_input() && session.presentation.interface_shown());
        let other = game::triggers::Event { kind: game::triggers::EventKind::Lost, ..won };
        let mut fresh = crate::session::Session::new();
        super::outcome(&other, false, &mut fresh);
        assert!(fresh.presentation.over.is_none(), "another player's defeat ends nothing");
    }
}
