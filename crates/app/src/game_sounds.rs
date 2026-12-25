//! The game's sounds besides the animations' and the buttons' (`notes/sound.md`), derived each
//! frame from the running world and the view, as `effects.rs` derives the effects: a unit's
//! made, acknowledgement, selection and death sounds; the ambient beds and calls from what is
//! on screen; and the music's song for the person's epoch. The world is only read: sound never
//! reaches the simulation or its checksum.

use sound::ambient::{Ambience, Census, Forest, Output, Record};
use sound::cue::{ClassSounds, Throttle, Turns};
use sound::placement::{Viewed, pan_value, place, volume_of};

/// The `dbworld` row whose integer is how long a repeated order to the same leading unit stays
/// unacknowledged: `EEPlayer` slot 35 (00558f45) reads `DAT_00917bb8 + 0x924`, the rows' array
/// at 28 bytes a row, so row 83's integer (`+0x10`), 2000 ms in the user's data.
const ACKNOWLEDGE_ROW: u32 = 83;
/// The delay without the user's `dbworld`: the value its row 83 holds.
const ACKNOWLEDGE_DELAY_MILLISECONDS: u32 = 2000;
/// The draw asks the music for an intensity once this many milliseconds have passed (`0xf9 <`
/// the time since the last ask).
const INTENSITY_PERIOD_MILLISECONDS: u32 = 250;
/// "Max Number Of Sounds (percent)" with no registry value: the reader (0052959b) takes the
/// default options object's (`DAT_009138f4`, the function-local static at 009133e8 that the
/// options' constructor 0052779d builds, `+0x50c` = 1.0), so all.
pub const SOUNDS_PERCENT: u32 = 100;
/// `dbobjects` values the ambient census counts (`FUN_0051a4c5`, `FUN_0051a5d5`) **[sure]**:
/// the land citizen kind, the bomber family, the trees resource, and the goat and eagle.
const CITIZEN_KIND: i32 = 6;
const BOMBER_FAMILY: i32 = 20;
const TREES: i32 = 3;
const GOAT: u16 = 326;
const EAGLE: u16 = 327;

/// The interface's two click sounds (`dbsounds` positions): 0x207 when a unit or group is
/// chosen, 0x208 when one is picked with Shift or a group button is right-clicked
/// (`EEUICUnitIconBar` and `EEUIBSavedGroup` load both at construction).
pub const CHOSEN: u16 = 0x207;
pub const PICKED: u16 = 0x208;
/// The sound of an airplane key with no airplane of its kind (`dbsounds` 0x3c2,
/// `EEUIESelectClosestAircraft::ProcessEvent` 005d9090; `crate::aircraft_keys`).
pub const NO_AIRPLANE: u16 = 0x3c2;

/// A `dbsounds` record: its file's base name, its volume (a share of full), how many may play
/// at once, its type, the manager's category (`EESoundObject` +0x20), and whether it loops
/// (+0x2c, which the ambient beds take).
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub name: String,
    pub share: f32,
    pub instances: u8,
    pub category: u8,
    pub looping: bool,
}

impl Entry {
    /// The record at `position` played at `volume` and `pan`, one-shot, with its limit and
    /// category, at the priority every category but the urgent one has.
    pub fn cue(&self, position: u16, (volume, pan): (u32, i32)) -> sound::Cue {
        let cue = sound::Cue {
            sound: position,
            instances_max: self.instances,
            pan,
            category: self.category,
            ..sound::Cue::plain(volume)
        };
        assert!(cue.category < sound::CATEGORIES, "a category the manager made");
        assert_eq!(cue.priority, sound::PRIORITY_NORMAL, "of normal priority");
        cue
    }
}

/// What a class contributes to sound: its six sounds by role and what the census counts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Kind {
    sounds: ClassSounds,
    unit_class: i32,
    family: i32,
    resource_type: i32,
}

/// The sound tables, read once from the user's databases; missing files leave them empty.
#[derive(Debug, Default)]
pub struct Library {
    /// By `dbsounds` position.
    pub sounds: Vec<Option<Entry>>,
    /// By class position; `None` for the classes the scenario does not have.
    kinds: Vec<Option<Kind>>,
    /// `dbambientsounds`, as `(id, record)`.
    pub ambient: Vec<(i32, Record)>,
    /// `dbmusic`, as `(file name, epoch bits)` by record position.
    pub songs: Vec<(String, u16)>,
    /// The sounds tech effects install on the loaded classes (`game::media::installed_sounds`),
    /// loaded beside the classes' own.
    installed: Vec<u16>,
    /// `dbcalamity`'s sounds (`crate::calamity_view`).
    calamities: crate::calamity_view::Records,
    /// How long a repeated order to the same leader stays unacknowledged ([`ACKNOWLEDGE_ROW`]).
    acknowledge_milliseconds: u32,
}

fn read(root: &std::path::Path, name: &str) -> Vec<u8> {
    assert!(name.ends_with(".dat"), "a database");
    assert!(!name.contains(['/', '\\']), "a file of the database folder");
    let bytes = std::fs::read(root.join("game/data/db").join(name)).unwrap_or_default();
    assert!(bytes.len() < 1 << 28, "a database fits memory");
    bytes
}

/// Every `dbsounds` record by position: base name, volume share, instance limit and category.
pub fn load_sounds(root: &std::path::Path) -> Vec<Option<Entry>> {
    let bytes = read(root, "dbsounds.dat");
    let (mut paths, mut rows) = (Vec::new(), Vec::new());
    let framed = db::variable::frame("dbsounds.dat", &bytes, &mut |piece| match piece.kind {
        "sound_path" => paths.push(world_builder::files::base(piece.record.bytes)),
        "sound" => rows.push(db::generated::dbsounds_sound::Row::new(piece.record).map(|r| {
            let share = f32::from(u8::try_from(r.volume_percent().clamp(0, 100)).unwrap_or(0));
            let instances = u8::try_from(r.instance_count_max().min(255)).unwrap_or(0);
            // The manager refuses a type at or above its category count (`Load`).
            let category = u8::try_from(r.sound_type()).ok().filter(|c| *c < sound::CATEGORIES);
            (share / 100.0, instances, category.unwrap_or(0), r.looping())
        })),
        _ => {}
    });
    if framed.is_err() {
        return Vec::new();
    }
    let pieces = paths.len().min(rows.len());
    let sounds: Vec<Option<Entry>> = paths
        .into_iter()
        .zip(rows)
        .map(|(name, row)| {
            let (share, instances, category, looping) = row?;
            (!name.is_empty()).then_some(Entry { name, share, instances, category, looping })
        })
        .collect();
    assert!(sounds.len() < 1 << 16, "a bounded table");
    assert!(sounds.iter().flatten().all(|e| (0.0..=1.0).contains(&e.share)), "shares");
    assert_eq!(sounds.len(), pieces, "a record per path and block");
    assert!(sounds.iter().flatten().all(|e| !e.name.contains(['/', '\\'])), "base names");
    sounds
}

/// The sounds and census values of `classes` (positions in `dbobjects`).
fn load_kinds(root: &std::path::Path, classes: impl Iterator<Item = u16>) -> Vec<Option<Kind>> {
    let bytes = read(root, "dbobjects.dat");
    let mut kinds = Vec::new();
    let Ok(table) = db::Table::parse(&bytes, db::generated::dbobjects::RECORD_BYTES) else {
        return kinds;
    };
    for class in classes {
        let Some(row) = table.record(u32::from(class)).and_then(db::generated::dbobjects::Row::new)
        else {
            continue;
        };
        let fields = [
            row.sound_0(),
            row.sound_1(),
            row.sound_2(),
            row.sound_3(),
            row.sound_4(),
            row.sound_5(),
        ];
        let kind = Kind {
            sounds: ClassSounds::from_fields(fields),
            unit_class: row.unit_class(),
            family: row.family(),
            resource_type: row.resource_type(),
        };
        if kinds.len() <= usize::from(class) {
            kinds.resize(usize::from(class) + 1, None);
        }
        kinds[usize::from(class)] = Some(kind);
    }
    assert!(kinds.len() <= 1 << 16, "a class each at most");
    let known = kinds.iter().flatten();
    assert!(known.clone().all(|k| k.sounds.made != Some(sound::NO_SOUND)), "real positions");
    assert!(kinds.len() <= table.count() as usize, "classes of the table");
    assert!(known.clone().all(|k| k.sounds.died != Some(sound::NO_SOUND)), "real positions");
    kinds
}

/// The sounds tech effects install on the classes in `kinds` (`game::media::installed_sounds`).
fn load_installed(root: &std::path::Path, kinds: &[Option<Kind>]) -> Vec<u16> {
    let file = read(root, "dbeffects.dat");
    let mut effects = vec![game::effects::Effect::default(); game::effects::EFFECT_COUNT_MAX];
    let count = game::effects::load_effects(&file, &mut effects).unwrap_or(0) as usize;
    effects.truncate(count);
    let known =
        |o: i32| usize::try_from(o).ok().and_then(|c| kinds.get(c)).is_some_and(Option::is_some);
    effects.retain(|e| known(e.object));
    let mut installed: Vec<u16> =
        game::media::installed_sounds(&effects).filter_map(|s| u16::try_from(s).ok()).collect();
    installed.sort_unstable();
    installed.dedup();
    assert!(installed.len() <= effects.len(), "a sound per effect at most");
    assert!(installed.windows(2).all(|w| w[0] < w[1]), "each once");
    installed
}

/// `dbambientsounds`: every record with a non-negative id (as `FUN_0051a74e` keeps them).
fn load_ambient(root: &std::path::Path) -> Vec<(i32, Record)> {
    use db::generated::dbambientsounds::{RECORD_BYTES, Row};
    let bytes = read(root, "dbambientsounds.dat");
    let Ok(table) = db::Table::parse(&bytes, RECORD_BYTES) else { return Vec::new() };
    let records: Vec<(i32, Record)> = (0..table.count())
        .filter_map(|n| table.record(n).and_then(Row::new))
        .filter(|r| r.id() >= 0)
        .filter_map(|r| {
            let record = Record {
                sound: u16::try_from(r.sound()).ok()?,
                volume_maximum: r.volume_maximum(),
                volume_start: r.volume_start(),
                fade_in: r.fade_in_factor(),
                fade_out: r.fade_out_factor().min(1.0),
                chance: r.play_chance(),
                interval_milliseconds: u32::try_from(r.interval_minimum_seconds()).ok()? * 1000,
                // The sound's own byte, filled in once the sounds are read (`Library::load`).
                looping: true,
            };
            Some((r.id(), record))
        })
        .collect();
    assert!(records.iter().all(|(id, _)| *id >= 0), "kept ids are not negative");
    assert!(records.len() <= 1 << 12, "a bounded table");
    assert!(records.iter().all(|(_, r)| r.fade_out <= 1.0), "fading out never grows");
    assert!(records.iter().all(|(_, r)| r.interval_milliseconds % 1000 == 0), "whole seconds");
    records
}

/// `dbmusic`: each song's file name and the epochs it plays in; or the player's own song alone,
/// in every epoch, when there is one (`LoadMusicObjects_004d4150`,
/// `crate::game_music::added_song`).
fn load_songs(root: &std::path::Path) -> Vec<(String, u16)> {
    use db::generated::dbmusic::{RECORD_BYTES, Row};
    if let Some((name, _)) = crate::game_music::added_song(root) {
        return vec![(name, (1 << sound::music::EPOCHS) - 1)];
    }
    let bytes = read(root, "dbmusic.dat");
    let Ok(table) = db::Table::parse(&bytes, RECORD_BYTES) else { return Vec::new() };
    let songs: Vec<(String, u16)> = (0..table.count())
        .filter_map(|n| table.record(n).and_then(Row::new))
        .map(|r| {
            let flags = [
                r.plays_in_epoch_0(),
                r.plays_in_epoch_1(),
                r.plays_in_epoch_2(),
                r.plays_in_epoch_3(),
                r.plays_in_epoch_4(),
                r.plays_in_epoch_5(),
                r.plays_in_epoch_6(),
                r.plays_in_epoch_7(),
                r.plays_in_epoch_8(),
                r.plays_in_epoch_9(),
                r.plays_in_epoch_10(),
                r.plays_in_epoch_11(),
                r.plays_in_epoch_12(),
                r.plays_in_epoch_13(),
            ];
            let bits = flags.iter().enumerate().fold(0u16, |b, (e, f)| b | u16::from(*f) << e);
            (String::from_utf8_lossy(r.file_name()).into_owned(), bits)
        })
        .collect();
    assert!(songs.len() <= 1 << 12, "a bounded table");
    assert!(songs.iter().all(|(_, bits)| bits >> sound::music::EPOCHS == 0), "14 epochs");
    assert!(songs.len() <= table.count() as usize, "a song per record at most");
    songs
}

impl Library {
    /// The tables from the user's databases under `root`, for the scenario's `classes`.
    pub fn load(root: &std::path::Path, classes: impl Iterator<Item = u16>) -> Library {
        let library = Library {
            sounds: load_sounds(root),
            kinds: load_kinds(root, classes),
            ambient: load_ambient(root),
            songs: load_songs(root),
            installed: Vec::new(),
            calamities: crate::calamity_view::Records::load(root),
            acknowledge_milliseconds: crate::hud::world_integer(root, ACKNOWLEDGE_ROW)
                .unwrap_or(ACKNOWLEDGE_DELAY_MILLISECONDS),
        };
        let mut library = Library { installed: load_installed(root, &library.kinds), ..library };
        // `AcquireVoice` copies each bed's looping byte from its sound object.
        for (_, record) in &mut library.ambient {
            let entry = library.sounds.get(usize::from(record.sound)).and_then(Option::as_ref);
            record.looping = entry.is_none_or(|e| e.looping);
        }
        assert!(library.sounds.is_empty() || library.sounds.len() > 1, "a table or none");
        assert!(library.ambient.len() <= sound::ambient::IDS_MAX * 4, "a few ambient records");
        assert!(library.songs.len() < 1 << 8, "songs are numbered in a byte");
        assert!(library.kinds.len() <= 1 << 16, "a class each at most");
        library
    }

    /// The record at `position`, if it names a file.
    pub fn entry(&self, position: u16) -> Option<&Entry> {
        let entry = self.sounds.get(usize::from(position)).and_then(Option::as_ref);
        assert!(entry.is_none_or(|e| !e.name.is_empty()), "entries name files");
        assert!(entry.is_none() || usize::from(position) < self.sounds.len(), "in the table");
        assert!(entry.is_none_or(|e| (0.0..=1.0).contains(&e.share)), "a share of full");
        entry
    }

    /// Class `class`'s sounds and census values, if the scenario has it.
    fn kind(&self, class: u16) -> Option<&Kind> {
        let found = self.kinds.get(usize::from(class)).and_then(Option::as_ref);
        assert!(found.is_none_or(|k| k.sounds.made != Some(sound::NO_SOUND)), "real positions");
        assert!(found.is_none() || usize::from(class) < self.kinds.len(), "a loaded class");
        assert!(self.kinds.len() <= 1 << 16, "classes are named by u16");
        found
    }

    /// The sounds of `owner`'s units of `class`, if the scenario has the class: its player's
    /// current ones (`game::media`; stats `+0x6c`, `+0x74`, `+0x7c`, `+0x70`), which tech
    /// effects may have replaced.
    fn current(
        &self,
        world: &game::world::World<'_>,
        owner: u8,
        class: u16,
    ) -> Option<ClassSounds> {
        self.kind(class)?;
        let fields = world.class(class).map(|_| world.kind(owner, class).sounds)?;
        let sounds = ClassSounds::from_fields(fields);
        assert!(sounds.made != Some(sound::NO_SOUND), "real positions");
        assert!(usize::from(owner) < PLAYERS, "a player slot");
        Some(sounds)
    }

    /// Every file the classes' sounds and the ambient records play, by base name.
    pub fn names(&self) -> Vec<String> {
        let roles = |s: &ClassSounds| {
            [s.made, s.acknowledge[0], s.acknowledge[1], s.select[0], s.select[1], s.died]
        };
        let positions = self.kinds.iter().flatten().flat_map(|k| roles(&k.sounds)).flatten();
        let ambient =
            self.ambient.iter().map(|(_, r)| r.sound).chain(self.installed.iter().copied());
        let interface = [CHOSEN, PICKED, NO_AIRPLANE, crate::interface_sounds::CHAT_ARRIVAL]
            .into_iter()
            .chain(crate::interface_sounds::NOISE_RECORDS)
            .chain(crate::interface_sounds::VOLUME_TEST)
            .filter(|_| !self.kinds.is_empty());
        let mut names: Vec<String> = positions
            .chain(ambient)
            .chain(interface)
            .filter_map(|p| self.entry(p).map(|e| e.name.clone()))
            .collect();
        names.sort();
        names.dedup();
        assert!(names.windows(2).all(|w| w[0] < w[1]), "each once");
        assert!(names.iter().all(|n| !n.is_empty()), "names are words");
        assert!(names.len() <= self.sounds.len(), "names of the table's records");
        names
    }
}

/// How the person hears the world: their slot, the camera and the frame's size.
#[derive(Clone, Copy, Debug)]
pub struct Ear<'a> {
    pub player: u8,
    pub camera: &'a view::scene::Camera,
    pub size: (u32, u32),
    /// The camera's projection at that size, made once a frame for every sound placed.
    projector: view::scene::Projector,
}

impl<'a> Ear<'a> {
    pub fn new(player: u8, camera: &'a view::scene::Camera, size: (u32, u32)) -> Ear<'a> {
        assert!(size.0 > 0 && size.1 > 0, "a frame with pixels");
        let ear = Ear { player, camera, size, projector: camera.projector(size.0, size.1) };
        assert_eq!(ear.projector.size(), size, "projected onto the frame");
        assert!(usize::from(player) < game::world::PLAYER_COUNT_MAX, "a player slot");
        ear
    }

    /// Where world point `(x, y)`, on the ground, lands for the placement rule: across and up
    /// the screen and how deep, normalized by the view in use (`ProjectPointToCamera_0053c193`),
    /// with its squared distance from the camera itself (`DAT_0091831c`, the transformation
    /// `GEViewport::SetCamera` takes) and whether the person sees it. A point behind the camera
    /// is placed too, at a depth below 0: the rule fades it.
    pub fn viewed(&self, world: &game::world::World<'_>, (x, y): (f32, f32)) -> Viewed {
        let z = world.map().height_at(x, y).unwrap_or(0.0);
        let viewed = self.viewed_at(world, [x, y, z]);
        assert!(z.is_finite(), "a ground's height");
        assert!(viewed.half_height > 0.0, "a frame with height");
        viewed
    }

    /// [`Ear::viewed`] for a point at its own height, as a flying unit is.
    fn viewed_at(&self, world: &game::world::World<'_>, [x, y, z]: [f32; 3]) -> Viewed {
        assert!(x.is_finite() && y.is_finite(), "a point");
        let (across, up, depth) = self.projector.normalized([x, y, z]);
        let eye = self.camera.eye();
        let off = [x - eye[0], y - eye[1], z - eye[2]];
        let distance_squared = off.iter().map(|v| v * v).sum::<f32>();
        let half_height = self.half_height();
        let visible = self.sees(world, (x, y));
        let viewed = Viewed { x: across, y: up, half_height, depth, distance_squared, visible };
        assert!(viewed.half_height > 0.0, "a frame with height");
        assert!(viewed.distance_squared >= 0.0, "a squared distance");
        assert!(across.is_finite() && up.is_finite(), "a place on the screen");
        viewed
    }

    /// The frame's height over its width: how far up the screen reaches as the placement rule
    /// measures it.
    fn half_height(&self) -> f32 {
        #[allow(clippy::cast_precision_loss, reason = "small frames")]
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        assert!(w > 0.0 && h > 0.0, "a frame with pixels");
        let ratio = h / w;
        assert!(ratio.is_finite() && ratio > 0.0, "a frame's shape");
        assert!(ratio <= 8.0, "a frame, not a sliver");
        ratio
    }

    /// Where world point `(x, y)`, on the ground of `map`, lands across and up the screen as
    /// [`Ear::viewed`] places it; `None` behind the camera.
    fn screen_on(&self, map: &rts_engine::map::Map<'_>, (x, y): (f32, f32)) -> Option<(f32, f32)> {
        let z = map.height_at(x, y).unwrap_or(0.0);
        #[allow(clippy::cast_precision_loss, reason = "small frames")]
        let (w, h) = (self.size.0 as f32, self.size.1 as f32);
        let (px, py) = self.projector.project([x, y, z])?;
        let placed = (px / w * 2.0 - 1.0, (1.0 - py / h * 2.0) * (h / w));
        assert!(placed.0.is_finite() && placed.1.is_finite(), "a place on the screen");
        assert!(w > 0.0, "a frame with pixels");
        assert_eq!(self.projector.size(), self.size, "projected onto the ear's frame");
        Some(placed)
    }

    /// Whether the person sees the tile under `(x, y)`, or sees everything.
    fn sees(&self, world: &game::world::World<'_>, (x, y): (f32, f32)) -> bool {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "map tiles")]
        let tile = (x.max(0.0) as u32, y.max(0.0) as u32);
        let side = world.map().side();
        let seen = tile.0 < side
            && tile.1 < side
            && world.map().visibility(u32::from(self.player), tile.0, tile.1) >= 2;
        assert!(side > 0, "a map with tiles");
        assert!(!seen || tile.0 < side, "a tile of the map");
        assert!(usize::from(self.player) < game::world::PLAYER_COUNT_MAX, "a player slot");
        seen || world.sees_all(self.player)
    }

    /// Whether `(x, y)` is on screen and seen: [`Ear::viewed`]'s `visible`, inside the frame,
    /// with the visibility looked up only for points on screen.
    /// `half_height` is [`Ear::half_height`], made once for many points.
    fn on_screen(
        &self,
        world: &game::world::World<'_>,
        (map, half_height): (&rts_engine::map::Map<'_>, f32),
        (x, y): (f32, f32),
    ) -> bool {
        assert!(x.is_finite() && y.is_finite(), "a point");
        let placed = self.screen_on(map, (x, y));
        let inside =
            placed.is_some_and(|(across, up)| across.abs() <= 1.0 && up.abs() <= half_height);
        let shown = inside && self.sees(world, (x, y));
        assert!(!shown || placed.is_some(), "only a projected point is on screen");
        assert!(!shown || inside, "and only inside the frame");
        shown
    }

    /// The mixer's volume and pan for a sound of `share` at `(x, y)`.
    pub fn placed(&self, world: &game::world::World<'_>, at: (f32, f32), share: f32) -> (u32, i32) {
        let placed = Ear::heard(&self.viewed(world, at), share);
        assert!(placed.0 <= sound::FULL, "a volume");
        assert!(placed.1.unsigned_abs() <= sound::FULL, "a pan");
        placed
    }

    /// The same for a unit's sound, placed where its graphic stands, at its own height
    /// (`EEUnitClass::GetSoundParameters` 0061e737 takes the graphic's whole translation).
    pub fn placed_at(
        &self,
        world: &game::world::World<'_>,
        at: [f32; 3],
        share: f32,
    ) -> (u32, i32) {
        let placed = Ear::heard(&self.viewed_at(world, at), share);
        assert!(placed.0 <= sound::FULL, "a volume");
        assert!(placed.1.unsigned_abs() <= sound::FULL, "a pan");
        placed
    }

    /// A sound of `share` at a place viewed so, as the mixer takes it.
    fn heard(viewed: &Viewed, share: f32) -> (u32, i32) {
        let heard = place(viewed, share.clamp(0.0, 1.0));
        let placed = (volume_of(heard.volume), pan_value(heard.pan));
        assert!(placed.0 <= sound::FULL, "a volume");
        assert!(placed.1.unsigned_abs() <= sound::FULL, "a pan");
        assert!(share > 0.0 || placed.0 == 0, "a silent sound stays silent");
        placed
    }
}

/// The speaker as the ambient manager's output, finding records' files in the library.
struct Out<'s, 'b> {
    speaker: &'s mut crate::speaker::Speaker<'b>,
    library: &'s Library,
}

impl Output for Out<'_, '_> {
    fn start(&mut self, sound: u16, cue: sound::Cue) -> Option<sound::Handle> {
        let entry = self.library.entry(sound)?;
        let cue = sound::Cue { instances_max: entry.instances, category: entry.category, ..cue };
        let started = self.speaker.start(&entry.name, cue);
        assert!(cue.sound == sound, "the cue names its record");
        assert_eq!(cue.instances_max, entry.instances, "the record's own limit");
        assert!(started.is_none() || cue.volume > 0 || cue.looping, "silent one-shots refused");
        started
    }

    fn set(&mut self, handle: sound::Handle, volume: u32) -> bool {
        assert!(volume <= sound::FULL, "a volume within full");
        let set = self.speaker.set(handle, volume);
        assert!(set || volume <= sound::FULL, "a lost voice changes nothing");
        set
    }

    fn stop(&mut self, handle: sound::Handle) {
        assert!(!self.library.sounds.is_empty(), "only a table's sounds were started");
        self.speaker.stop(handle);
        assert!(!self.speaker.set(handle, 0), "the stopped voice is gone");
    }
}

/// The mixer's volume and pan of the sound of a calamity of record `class` at `at`
/// (`EECalamityClass::UpdateSoundParameters` 004a8874): its sound record's share placed there,
/// but an earthquake's volume is its strength before or after its cracks
/// (`crate::calamity_view::quake_volume`) wherever the person looks, only its pan the place's.
/// `None` when it has no sound.
fn calamity_placed(
    (library, world): (&Library, &game::world::World<'_>),
    ear: &Ear<'_>,
    (class, cracked): (u8, bool),
    at: (f32, f32),
) -> Option<(u32, i32)> {
    let record = library.calamities.get(class)?;
    let entry = record.sound.and_then(|s| library.entry(s))?;
    let (volume, pan) = ear.placed(world, at, entry.share);
    let strength = crate::calamity_view::quake_volume(record, cracked);
    let volume = strength.map_or(volume, volume_of);
    assert!(volume <= sound::FULL, "a volume");
    assert!(pan.unsigned_abs() <= sound::FULL, "a pan");
    Some((volume, pan))
}

/// Player slots, for the owners' assertions.
const PLAYERS: usize = game::world::PLAYER_COUNT_MAX;

/// A unit as last seen: its class, owner, place, and whether it was a foundation.
#[derive(Clone, Copy, Debug)]
struct Seen {
    class: u16,
    owner: u8,
    at: [f32; 3],
    foundation: bool,
}

/// The game's sounds as they run: the ambient manager, the music manager, the units seen
/// last frame, the person's selection and orders last frame, the role turns and the order
/// guard.
#[derive(Debug)]
pub struct Live {
    ambience: Ambience,
    music: sound::music::Manager,
    random: sound::random::Random,
    /// The units seen last frame, slot by slot, kept so that no frame allocates.
    seen: crate::effects::Roster<Seen>,
    /// The projectiles in flight last frame.
    shots: crate::projectiles::Watch,
    started: bool,
    selected: Vec<u32>,
    /// The unit last looked at, for the look's sound.
    inspected: Option<u32>,
    orders: u32,
    turns: Turns,
    throttle: Throttle,
    /// The presentation clock at the last update, for the music's countdown, and at the last
    /// intensity asked for.
    last: Option<u32>,
    asked: u32,
    /// The song the original would play now (`dbmusic` file name), which `game_music` plays.
    pub song: Option<String>,
    /// What the last frame saw of the calamities, and this frame's events.
    calamities: crate::calamity_view::Watch,
    calamity_events: Vec<crate::calamity_view::Event>,
    /// The calamities' second graphics the frame made (`crate::effects::Live::dues`).
    dues: Vec<crate::calamity_timing::Due>,
    /// The calamities' looping sounds, by calamity.
    loops: Vec<(crate::calamity_view::Key, sound::Handle)>,
    /// The storms' loops and thunder.
    storms: crate::storm_sounds::Voices,
    /// How many of the rules' noises (`game::noises`) the frames have seen.
    noises_seen: u32,
    /// The Ambient Sounds option asked for (`DAT_0091945d`), and the one the manager was last
    /// given (`EEAmbientSoundManager::SetEnabled` 0051ae6a, at the game's set-up and on the
    /// settings screen's OK).
    pub ambient_on: bool,
    ambient_given: Option<bool>,
    /// The music option (`Music Enabled`, `DAT_0091945f`): off, no intensity is asked for, so
    /// the last one stands until it is on again (00503b83).
    pub music_on: bool,
}

/// Plays `dbsounds` record `position` at `placed` (volume, pan), or unplaced at its own volume.
fn play(
    library: &Library,
    speaker: &mut crate::speaker::Speaker<'_>,
    position: Option<u16>,
    placed: Option<(u32, i32)>,
) -> u32 {
    let Some(entry) = position.and_then(|p| library.entry(p)) else { return 0 };
    let (volume, pan) = placed.unwrap_or((volume_of(entry.share), 0));
    let sound = position.unwrap_or(sound::NO_SOUND);
    let cue = entry.cue(sound, (volume, pan));
    let started = speaker.start(&entry.name, cue).is_some();
    assert!(volume <= sound::FULL, "a volume");
    assert_ne!(sound, sound::NO_SOUND, "a record's position");
    assert!(!started || volume > 0, "silence is never started");
    u32::from(started)
}

/// [`play`] placed, at `pitch` (1 the recording's own).
fn play_pitched(
    library: &Library,
    speaker: &mut crate::speaker::Speaker<'_>,
    position: Option<u16>,
    (placed, pitch): ((u32, i32), f32),
) -> u32 {
    let Some(entry) = position.and_then(|p| library.entry(p)) else { return 0 };
    let sound = position.unwrap_or(sound::NO_SOUND);
    let cue =
        sound::Cue { pitch: sound::placement::pitch_value(pitch), ..entry.cue(sound, placed) };
    let started = speaker.start(&entry.name, cue).is_some();
    assert!(placed.0 <= sound::FULL, "a volume");
    assert!(!started || placed.0 > 0, "silence is never started");
    u32::from(started)
}

impl Live {
    /// The running sounds over `library`, drawing presentation randomness from `seed`.
    pub fn new(library: &Library, seed: u32) -> Live {
        let mut ambience = Ambience::new(seed);
        let held = library.ambient.iter().filter(|(id, r)| ambience.set_record(*id, *r)).count();
        let mut playlists = sound::music::Playlists::new();
        for (position, (_, epochs)) in library.songs.iter().enumerate() {
            let Ok(position) = u8::try_from(position) else { break };
            playlists.add(position, *epochs);
        }
        let live = Live {
            ambience,
            music: sound::music::Manager::new(playlists),
            random: sound::random::Random::new(seed ^ 0x5eed),
            seen: crate::effects::Roster::default(),
            shots: crate::projectiles::Watch::default(),
            started: false,
            selected: Vec::new(),
            inspected: None,
            orders: 0,
            turns: Turns::default(),
            throttle: Throttle::default(),
            last: None,
            asked: 0,
            song: None,
            calamities: crate::calamity_view::Watch::default(),
            calamity_events: Vec::new(),
            loops: Vec::new(),
            dues: Vec::new(),
            storms: crate::storm_sounds::Voices::default(),
            noises_seen: 0,
            ambient_on: true,
            ambient_given: None,
            music_on: true,
        };
        assert!(held <= library.ambient.len(), "held records are the library's");
        assert!(!live.started, "nothing heard yet");
        assert!(live.song.is_none() && live.seen.living() == 0, "no song and no units yet");
        live
    }

    /// One frame: the units' made and death sounds, the person's selection and order sounds,
    /// the ambience from what is on screen, and the song for the person's epoch. `now` is the
    /// presentation clock in milliseconds. Returns the sounds started.
    pub fn update(
        &mut self,
        (library, world): (&Library, &game::world::World<'_>),
        (ear, selection): (&Ear<'_>, &crate::select::Selection),
        speaker: &mut crate::speaker::Speaker<'_>,
        now: u32,
    ) -> u32 {
        assert_eq!(ear.player, selection.player, "the person hears their own slot");
        let mut played = self.unit_events((library, world), ear, speaker);
        played += self.landings((library, world), ear, speaker);
        played += self.person((library, world), selection, speaker, now);
        played += self.calamity_sounds((library, world), ear, speaker);
        played += self.noise_sounds((library, world), ear, speaker);
        let mut out = Out { speaker, library };
        // The game's set-up gives the manager the option (`FUN_0052e7c8`, part-049's loads),
        // and so does the settings screen's OK when it changes it (`FUN_005c76a2`).
        if self.ambient_given != Some(self.ambient_on) {
            self.ambience.set_enabled(self.ambient_on, &mut out);
            self.ambient_given = Some(self.ambient_on);
        }
        if !self.started {
            // Resumed, so the first drawn frame runs the manager.
            self.ambience.resume();
        }
        let (mut census, share) = census(library, world, ear);
        if !self.ambience.waits() {
            (census.tiles, census.water_eighths) = terrain_in_view(world, ear);
        }
        played += self.ambience.frame(&census, world.sun(), now, &mut out);
        self.music(library, world, (ear.player, share), now);
        self.started = true;
        assert!(self.seen.living() as usize <= world.units().len(), "seen units are units");
        assert_eq!(self.orders, selection.orders, "the orders are counted");
        played
    }

    /// What the frame's `effects` sound, before [`Live::update`]: the storms raining
    /// (`crate::storm_sounds`), and the calamities' second graphics, which the calamities'
    /// sounds take. Returns the storms' sounds started.
    pub fn follow(
        &mut self,
        heard: (&Library, &game::world::World<'_>),
        (ear, effects): (&Ear<'_>, &mut crate::effects::Live),
        speaker: &mut crate::speaker::Speaker<'_>,
    ) -> u32 {
        self.dues = std::mem::take(&mut effects.dues);
        self.storms.update(heard, (ear, &effects.storms()), speaker, &mut self.random)
    }

    /// The placed noises the rules made since the last frame (`game::noises`): a gate's door,
    /// a holder that will not load, a transport that has unloaded. Each plays its record through
    /// the placement of the unit it came from, as `EEUnitClass::GetSoundParameters` 0061e737
    /// and `PlayWithParameters` 004d4a69 do; the first frame only takes the count, so a game
    /// that began long ago does not replay its past. Reads the world and changes nothing in it.
    fn noise_sounds(
        &mut self,
        (library, world): (&Library, &game::world::World<'_>),
        ear: &Ear<'_>,
        speaker: &mut crate::speaker::Speaker<'_>,
    ) -> u32 {
        let noises = world.noises();
        let seen = std::mem::replace(&mut self.noises_seen, noises.made());
        let mut played = 0;
        for noise in noises.since(seen).filter(|n| n.hearing == game::noises::Hearing::Placed) {
            if !self.started {
                continue;
            }
            let share = library.entry(noise.record).map_or(0.0, |e| e.share);
            let placed = ear.placed(world, noise.at(), share);
            played += play(library, speaker, Some(noise.record), Some(placed));
        }
        assert_eq!(self.noises_seen, noises.made(), "every noise seen");
        assert!(
            played <= u32::try_from(game::noises::NOISES_MAX).unwrap_or(u32::MAX),
            "a sound a noise at most"
        );
        played
    }

    /// Each calamity begun since the last frame sounds its record's sound at its point, placed
    /// as the original places a calamity's (`EECalamityClass::UpdateSoundParameters` 004a8874:
    /// the volume and pan for the calamity's position), looping when the sound's record says
    /// so (the earthquake's, the hurricane's and the volcano's `StartSound`, 004aa201,
    /// 004aaf7c, 004add37, pass the record's looping byte) until the calamity ends; an
    /// earthquake's at its strength (`crate::calamity_view`). A hurricane's starts only as its
    /// storm rises (`EECCHurricane::Update` 004ab020 calls `StartSound` when it makes the
    /// storm), where the storm stands. **[likely: the other kinds' start sounds are taken as
    /// the same record field]**
    fn calamity_sounds(
        &mut self,
        (library, world): (&Library, &game::world::World<'_>),
        ear: &Ear<'_>,
        speaker: &mut crate::speaker::Speaker<'_>,
    ) -> u32 {
        use crate::calamity_view::{Event, key};
        self.calamities.step(world.calamities(), &mut self.calamity_events);
        let mut played = 0;
        let is = |class: u8, kind| library.calamities.get(class).is_some_and(|r| r.kind == kind);
        let warp = |class: u8| is(class, game::calamity::KIND_TIME_WARP);
        let hurricane = |class: u8| is(class, game::calamity::KIND_HURRICANE);
        let events = self.calamity_events.iter().filter_map(|event| match *event {
            Event::Started { class, serial, at, .. } if !hurricane(class) => {
                Some((class, serial, at, false))
            }
            Event::Rose { class, serial, at } if hurricane(class) => {
                Some((class, serial, at, false))
            }
            // Time Warp's `PlayEffect` (004acb8a) sounds its class's `+0x3c`, the record's second
            // sound (0xd8), with its "out", made as its first graphic ends and not at the lift
            // that follows, and with its "in" as its unit comes back (`Update` 004ad00d).
            Event::Staged { class, serial, at, back: true, .. } if warp(class) => {
                Some((class, serial, at, true))
            }
            _ => None,
        });
        let dues = std::mem::take(&mut self.dues);
        let dues = dues.iter().filter(|d| warp(d.class));
        let dues = dues.map(|d| (d.class, d.serial, (d.at[0], d.at[1]), true));
        let starts: Vec<_> = events.chain(dues).collect();
        for &(class, serial, at, staged) in &starts {
            let record = library.calamities.get(class);
            let sound = record.and_then(|r| if staged { r.second_sound } else { r.sound });
            let entry = sound.and_then(|p| library.entry(p));
            let (Some(sound), Some(entry)) = (sound, entry) else { continue };
            let placed = if staged {
                ear.placed(world, at, entry.share)
            } else {
                let placed = calamity_placed((library, world), ear, (class, false), at);
                let Some(placed) = placed else { continue };
                placed
            };
            let cue = sound::Cue { looping: entry.looping, ..entry.cue(sound, placed) };
            let Some(handle) = speaker.start(&entry.name, cue) else { continue };
            played += 1;
            // The Resonator keeps its sound (`SetSound` in `EECCAreaEffect::Begin` 004a98ed)
            // until its `End` (004a9a35) stops it (`StopSoundInstance_004a8759`), placed each
            // tick (004a8874) as the loops are.
            let kept = record.is_some_and(|r| r.kind == game::calamity::KIND_AREA_EFFECT);
            if entry.looping || (kept && !staged) {
                self.loops.push((serial, handle));
            }
        }
        // The loops follow their calamities, placed afresh (an earthquake's strength after
        // its cracks), and stop once the calamity has ended.
        self.loops.retain(|&(held, handle)| {
            let calamity = world.calamities().iter().find(|c| key(c) == held);
            let placed = calamity.and_then(|c| {
                calamity_placed((library, world), ear, (c.class, c.cracked), (c.x, c.y))
            });
            let Some(placed) = placed else {
                speaker.stop(handle);
                return false;
            };
            speaker.place(handle, placed, 1.0)
        });
        assert!(played as usize <= starts.len(), "a sound a start at most");
        assert!(self.loops.len() <= game::calamity::CALAMITIES_MAX * 4, "a few loops");
        played
    }

    /// Made and death sounds: a unit of the person's that appears, or whose building is
    /// finished, plays its made sound unplaced; a unit gone since last frame plays its death
    /// sound where it was.
    fn unit_events(
        &mut self,
        (library, world): (&Library, &game::world::World<'_>),
        ear: &Ear<'_>,
        speaker: &mut crate::speaker::Speaker<'_>,
    ) -> u32 {
        let units = world.units();
        self.seen.begin(units);
        let mut played = 0;
        for (slot, unit) in (0u32..).zip(units) {
            let seen = Seen {
                class: unit.class,
                owner: unit.owner,
                at: [unit.x, unit.y, unit.z],
                foundation: unit.foundation,
            };
            if unit.alive {
                let before = self.seen.before(slot, unit.id);
                let finished = before.is_some_and(|b| b.foundation) && !unit.foundation;
                let appeared = before.is_none() && !unit.foundation;
                if self.started && (finished || appeared) && unit.owner == ear.player {
                    let sounds = library.current(world, unit.owner, unit.class);
                    let made = sounds.and_then(|s| s.made);
                    played += play(library, speaker, made, None);
                }
            }
            self.seen.push(unit.id, unit.alive, seen);
        }
        // By id, as the deaths were always mourned.
        self.seen.finish();
        let listener = crate::priest_sounds::listener(ear.camera);
        for (id, gone) in &self.seen.gone {
            // Only a death that plays sounds it (`PlayDeathEffects_00620122`), not a unit
            // replaced, removed or felled.
            if !world.died_playing(*id) {
                continue;
            }
            let Some(sounds) = library.current(world, gone.owner, gone.class) else { continue };
            let share = sounds.died.and_then(|p| library.entry(p)).map_or(0.0, |e| e.share);
            let (volume, pan) = ear.placed_at(world, gone.at, share);
            // The class's own parameters (slot 11, `EEUnit::Kill` 00616c31): the priests'
            // (`crate::priest_sounds`).
            let (volume, pitch) = world.unit(*id).map_or((volume, 1.0), |unit| {
                crate::priest_sounds::adjusted(world, unit, (ear.player, listener), volume)
            });
            played += play_pitched(library, speaker, sounds.died, ((volume, pan), pitch));
        }
        assert!(self.seen.gone.iter().all(|(_, s)| usize::from(s.owner) < PLAYERS), "owners");
        assert!(self.seen.living() as usize <= units.len(), "seen units are units");
        played
    }

    /// The sounds of the projectiles that have landed since the last frame: each its class's
    /// death sound, where it struck (`EEUCProjectile::EnterAction` 00607b11, on Dying).
    fn landings(
        &mut self,
        (library, world): (&Library, &game::world::World<'_>),
        ear: &Ear<'_>,
        speaker: &mut crate::speaker::Speaker<'_>,
    ) -> u32 {
        let landed = self.shots.landed(world);
        let mut played = 0;
        for shot in &landed {
            let sounds = library.current(world, shot.owner, shot.class);
            let Some(died) = sounds.and_then(|s| s.died) else { continue };
            let share = library.entry(died).map_or(0.0, |e| e.share);
            let placed = ear.placed(world, (shot.at[0], shot.at[1]), share);
            played += play(library, speaker, Some(died), Some(placed));
        }
        assert!(played as usize <= landed.len(), "a sound a landing at most");
        assert!(landed.iter().all(|s| usize::from(s.owner) < PLAYERS), "owners");
        played
    }

    /// The person's selection sound (a new selection led by their own unit) and order
    /// acknowledgement (orders given since last frame, guarded against repeats), unplaced.
    fn person(
        &mut self,
        (library, world): (&Library, &game::world::World<'_>),
        selection: &crate::select::Selection,
        speaker: &mut crate::speaker::Speaker<'_>,
        now: u32,
    ) -> u32 {
        let leader = selection
            .selected
            .first()
            .and_then(|id| world.unit(*id))
            .filter(|u| u.alive && u.owner == selection.player);
        let sounds = leader.and_then(|u| library.current(world, u.owner, u.class));
        let mut played = 0;
        if self.started
            && selection.selected != self.selected
            && let Some(sounds) = sounds
        {
            let chosen = self.turns.select(&sounds);
            played += play(library, speaker, chosen, None);
        }
        // A look at the world's unit with hit points (an animal) speaks as a selection does
        // (`EEPlayer::SelectUnit` 0055b2e2: `AddUnitToSelection` took it, and its owner is the
        // player or the world); a look at another player's, or at a resource, is silent.
        let looked = selection.inspected.filter(|id| self.inspected != Some(*id));
        let nature = looked.and_then(|id| world.unit(id)).filter(|u| u.owner == 0);
        let spoken = nature.filter(|u| u.alive && u.hit_points > 0);
        if let (true, Some(unit)) = (self.started, spoken)
            && let Some(sounds) = library.current(world, unit.owner, unit.class)
        {
            let chosen = self.turns.select(&sounds);
            played += play(library, speaker, chosen, None);
        }
        self.inspected = selection.inspected;
        let ordered = self.started && selection.orders != self.orders;
        if let (true, Some(unit), Some(sounds)) = (ordered, leader, sounds)
            && self.throttle.allow(unit.id, now, library.acknowledge_milliseconds)
        {
            let chosen = self.turns.acknowledge(&sounds);
            played += play(library, speaker, chosen, None);
        }
        self.selected.clone_from(&selection.selected);
        self.orders = selection.orders;
        assert_eq!(self.selected, selection.selected, "the selection is remembered");
        assert!(leader.is_none_or(|u| u.owner == selection.player), "only one's own unit speaks");
        assert!(played <= 3, "a selection, a look and an acknowledgement at most");
        played
    }

    /// The conductor's intensity, which the in-game music plays at.
    pub fn intensity(&self) -> u8 {
        let intensity = self.music.intensity().max(1);
        assert!(intensity <= sound::music::INTENSITY_MAX, "an intensity of the draw's");
        assert!(intensity >= 1, "the conductor's lowest groove");
        intensity
    }

    /// The music manager's song for `player`'s epoch at `now`: the first update starts one,
    /// and each song gives way to the epoch's next when its five to seven minutes are up. Every
    /// 250 ms with the music on the intensity is asked for from `share`, the units on screen that
    /// are fighting.
    fn music(
        &mut self,
        library: &Library,
        world: &game::world::World<'_>,
        (player, share): (u8, f32),
        now: u32,
    ) {
        let Some(epoch) = world.player(player).map(|p| p.epoch) else { return };
        let elapsed = self.last.map_or(0, |last| now.saturating_sub(last));
        self.last = Some(now);
        let changed = self.music.update(elapsed, epoch, &mut self.random);
        if self.music_on && now.wrapping_sub(self.asked) >= INTENSITY_PERIOD_MILLISECONDS {
            self.asked = now;
            self.music.set_intensity(sound::music::intensity_of(share, self.music.intensity()));
            // The run was counted down above: the wake applies the request alone. A change of
            // intensity reaches the performance through `Live::intensity`.
            self.music.apply_intensity(0, epoch, &mut self.random);
        }
        if changed || self.song.is_none() {
            let position = self.music.song();
            let named = position.and_then(|p| library.songs.get(usize::from(p)));
            self.song = named.map(|s| s.0.clone());
        }
        assert!(self.song.is_none() || self.music.song().is_some(), "a song from the manager");
        assert_eq!(self.last, Some(now), "the clock is remembered");
        assert!(elapsed <= now, "no more time passed than the clock shows");
    }
}

/// The unit sets a fighter counted as a mob is of (class `+0x61d` and `+0x61c`, filled from sets
/// 0x6e and 0x71 as the classes load).
const FIGHTING_SETS: [i32; 2] = [0x6e, 0x71];
/// The class epochs a fighter counted as a mob is of (class `+0x508`, 1 to 8).
const FIGHTING_EPOCHS: core::ops::RangeInclusive<i32> = 1..=8;
/// The person's epoch past which an enemy bomber over their town sounds the air raid.
const BOMBER_EPOCH: u8 = 8;

/// A class's epoch (`class+0x508`, `EEUnitClass::EEUnitClass` 0061c35b): its tech's when the tree
/// holds the tech (an epoch's id is the epoch, another's `id / 1000 − 1`), else its record's.
fn class_epoch(world: &game::world::World<'_>, class: u16) -> i32 {
    let Some(kind) = world.class(class) else { return -1 };
    let id = kind.tech_id;
    let epoch = if (0..=13).contains(&id) { id } else { id / 1000 - 1 };
    let found = (0..14).contains(&epoch) && game::techs::find(world.techs(), id).is_some();
    assert!(!found || epoch < 14, "one of the fourteen");
    if found { epoch } else { kind.record_epoch }
}

/// Whether tile `(x, y)` lies inside one of `player`'s towns (the list at `player+0x7d0`, each
/// town's `FUN_0040dda4`: its box, then its hull).
fn over_town(world: &game::world::World<'_>, player: u8, (x, y): (u32, u32)) -> bool {
    let (Ok(x), Ok(y)) = (i32::try_from(x), i32::try_from(y)) else { return false };
    let list = world.town_list(player);
    let mut vertices = vec![(0i32, 0i32); game::town_list::TILES_MAX];
    let over = list.towns().iter().any(|town| {
        let count = list.vertices_into(town.id, &mut vertices);
        rts_engine::points::Hull::kept(&vertices[..count], town.bounds).contains((x, y))
    });
    assert!(!over || !list.towns().is_empty(), "inside a town there is");
    assert!(usize::from(player) < game::world::PLAYER_COUNT_MAX, "a player slot");
    over
}

/// Counts one unit on screen into the census (`AmbientCensusCountUnit_0051a4c5`, `FUN_0051a5d5`).
/// A fighter counts with a goal to attack a unit, of sets 0x6e or 0x71 and epochs 1 to 8; an
/// enemy's bomber once the person is past epoch 8 and it flies over one of their towns.
fn tally(
    census: &mut Census,
    kind: &Kind,
    unit: &game::units::Unit,
    (world, player): (&game::world::World<'_>, u8),
) {
    let before = *census;
    assert!(unit.alive, "only the living are counted");
    assert!(usize::from(player) < game::world::PLAYER_COUNT_MAX, "a player slot");
    census.citizens += u32::from(kind.unit_class == CITIZEN_KIND);
    let attacking = matches!(unit.order, game::units::Order::Attack { .. });
    let ranked = FIGHTING_SETS.iter().any(|s| world.in_unit_set(*s, unit.class));
    let epoch = class_epoch(world, unit.class);
    census.fighting += u32::from(attacking && ranked && FIGHTING_EPOCHS.contains(&epoch));
    census.farms += u32::from(unit.class == game::units::FARM);
    census.goats += u32::from(unit.class == GOAT);
    census.eagles += u32::from(unit.class == EAGLE);
    census.trees += u32::from(kind.resource_type == TREES);
    if kind.resource_type == TREES && census.forest.is_none() {
        // The kind of the first tree counted that stands in a forest (`FUN_0051a5d5`).
        let forest = world.forest_at(unit.tile()).and_then(|id| world.forests().get(id));
        census.forest = forest.map(|f| match f.kind() {
            2 => Forest::Jungle,
            3 => Forest::Desert,
            _ => Forest::NewEngland,
        });
    }
    if kind.family == BOMBER_FAMILY {
        let enemy = unit.owner != player && world.at_war(player, unit.owner);
        let late = world.player(player).is_some_and(|p| p.epoch > BOMBER_EPOCH);
        let raiding = enemy && late && over_town(world, player, unit.tile());
        census.enemy_bombers += u32::from(raiding);
    }
    assert!(census.citizens >= before.citizens, "counts only grow");
    assert!(census.trees >= before.trees, "counts only grow");
}

/// Whether an order goal is one the music counts as fighting (`FillRenderRecord_00502622`: goal
/// types 2, 3 and 11).
fn fighting(target: game::behavior::Target) -> bool {
    use game::behavior::Target;
    let fighting =
        matches!(target, Target::Unit { .. } | Target::Ground { .. } | Target::Cast { .. });
    assert!(!fighting || target != Target::None, "a goal");
    fighting
}

/// What the terrain mesh says of the view, for [`Census`]: the tiles in view (a tile whose
/// middle is on screen **[port]**, where `GETerrainMesh::GetTileRowsInVolume` takes the rows the
/// view's volume crosses) and the light on their water's corners in eighths
/// (`GETerrainMesh::UpdateFogOfWar` lle:1003c9f2, all eight for a person who sees the whole map,
/// 00507007).
fn terrain_in_view(world: &game::world::World<'_>, ear: &Ear<'_>) -> (u32, u32) {
    let (map, half_height) = (world.map(), ear.half_height());
    let side = map.side();
    let (tx, ty, _) = ear.camera.target;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "map tiles")]
    let (reach, cx, cy) =
        ((ear.camera.half_width * 1.5) as u32 + 1, tx.max(0.0) as u32, ty.max(0.0) as u32);
    let (left, top) = (cx.saturating_sub(reach).min(side), cy.saturating_sub(reach).min(side));
    let (right, bottom) = ((cx + reach).min(side), (cy + reach).min(side));
    // A row of corners more than of tiles, each way.
    let wide = right - left + 1;
    let mut wet = vec![false; (wide * (bottom - top + 1)) as usize];
    let mut tiles = 0;
    for (y, x) in (top..bottom).flat_map(|y| (left..right).map(move |x| (y, x))) {
        #[allow(clippy::cast_precision_loss, reason = "map tiles")]
        let placed = ear.screen_on(map, (x as f32 + 0.5, y as f32 + 0.5));
        if placed.is_none_or(|(across, up)| across.abs() > 1.0 || up.abs() > half_height) {
            continue;
        }
        tiles += 1;
        let water = map.tile(x, y).is_some_and(|t| {
            t.class == rts_engine::map::TILE_CLASS_DEEP_WATER
                || t.class == rts_engine::map::TILE_CLASS_SHALLOW_WATER
        });
        if water {
            let at = ((y - top) * wide + x - left) as usize;
            for corner in [at, at + 1, at + wide as usize, at + wide as usize + 1] {
                wet[corner] = true;
            }
        }
    }
    let all = world.sees_all(ear.player);
    let light = |x: Option<u32>, y: Option<u32>| match (x, y) {
        (Some(x), Some(y)) if x < side && y < side => {
            u32::from(map.visibility(u32::from(ear.player), x, y)).min(2)
        }
        _ => 0,
    };
    let corners = (0u32..).zip(&wet).filter(|(_, wet)| **wet);
    let water = corners.map(|(at, _)| {
        let (x, y) = (left + at % wide, top + at / wide);
        let around = [(x.checked_sub(1), y.checked_sub(1)), (Some(x), y.checked_sub(1))];
        let below = [(x.checked_sub(1), Some(y)), (Some(x), Some(y))];
        if all { 8 } else { around.iter().chain(&below).map(|(x, y)| light(*x, *y)).sum::<u32>() }
    });
    let water = water.sum();
    assert!(tiles <= (right - left) * (bottom - top), "tiles of the window");
    assert!(water == 0 || tiles > 0, "water in view is on tiles in view");
    (tiles, water)
}

/// What the person sees on screen: the units by kind. With it, the share of the complex units
/// drawn that are fighting, which the music's intensity is asked from
/// (`BuildObjectRenderQueues_00503b83`): the units filed among the units' records (not the
/// trees, class `+0x619`) that have a complex part (`+0x30`) count over, and among those filed
/// (`FillRenderRecord_00502622`, the count `+8` of the frame's state it is passed) the living
/// whose order goal (`+0x1ec`) is of type 2, attack a unit, 3, attack a place, or 11, cast a
/// power, count above (the decompiled caller never shows that count rising, its address taken
/// only as `&local_40 + 8`). A unit held off the map (carried, garrisoned or in an Airport) is
/// drawn in no frame, so it counts in neither.
fn census(library: &Library, world: &game::world::World<'_>, ear: &Ear<'_>) -> (Census, f32) {
    let mut census = Census::default();
    let (map, half_height) = (world.map(), ear.half_height());
    let (mut drawn, mut assaulting) = (0u32, 0u32);
    for unit in world.living().filter(|u| !u.held) {
        let Some(kind) = library.kind(unit.class) else { continue };
        if ear.on_screen(world, (map, half_height), (unit.x, unit.y)) {
            tally(&mut census, kind, unit, (world, ear.player));
            let class = world.class(unit.class);
            let tree = class.is_some_and(|c| c.resource_type == crate::shadows::TREE);
            if tree || !class.is_some_and(|c| game::units::is_complex(c, unit.class)) {
                continue;
            }
            drawn += 1;
            assaulting += u32::from(unit.hit_points != 0 && fighting(unit.order_goal().target));
        }
    }
    #[allow(clippy::cast_precision_loss, reason = "counts of a screen")]
    let share = if drawn == 0 { 0.0 } else { assaulting as f32 / drawn as f32 };
    assert!(assaulting <= drawn, "the fighting are among the drawn");
    assert!((0.0..=1.0).contains(&share), "a share");
    assert!(census.citizens as usize <= world.units().len(), "citizens are units");
    assert!(census.trees as usize <= world.units().len(), "trees are units");
    (census, share)
}

#[cfg(test)]
mod tests {
    use super::{Ear, Library, Live};

    /// The music counts as fighting the order goals of types 2, 3 and 11 (attack a unit, attack
    /// a place, cast a power; `FillRenderRecord_00502622`), and nothing else: not a walk, a
    /// gather or a heal.
    #[test]
    fn the_music_counts_attacks_and_casts_as_fighting() {
        use game::behavior::Target;
        let point = game::behavior::Point::Centre;
        assert!(super::fighting(Target::Unit { id: 7, tile: (1, 2) }));
        assert!(super::fighting(Target::Ground { x: 3, y: 4, point }));
        assert!(super::fighting(Target::Cast { target: 7, x: 0, y: 0, power: 1 }));
        assert!(!super::fighting(Target::None));
        assert!(!super::fighting(Target::Heal { id: 7, elapsed: 0, place: [0; 3] }));
        assert!(!super::fighting(Target::Unload {
            x: 1,
            y: 1,
            ends: game::unload_approach::UnloadEnds::default()
        }));
    }

    /// The user's sound tables read: `dbsounds` names hundreds of files, and the ambient
    /// records and Waterloo's classes' event sounds name files in the install; every epoch has
    /// songs. Then Waterloo runs 200 ticks twice, once with the game's sounds following every
    /// tick into a speaker: the checksums agree, so sound never reaches the simulation.
    #[test]
    fn the_users_tables_and_an_unchanged_checksum() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/sounds").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let units = crate::scene::Units::from_path(&root, path).unwrap();
        let library = Library::load(&root, units.by_class.keys().copied());
        assert!(library.sounds.iter().flatten().count() > 500, "the sounds table");
        assert!(library.ambient.len() >= 20, "the ambient records");
        let names = library.names();
        let missing = names.iter().filter(|n| !root.join("game/data/sounds").join(n).exists());
        assert!(missing.count() * 10 <= names.len(), "nearly every sound exists");
        for epoch in 0..14 {
            assert!(library.songs.iter().any(|(_, bits)| bits >> epoch & 1 == 1), "{epoch}");
        }
        // `DAT_00917bb8 + 0x924` is `dbworld` row 83's integer: 2000 ms between acknowledgements.
        assert_eq!(library.acknowledge_milliseconds, 2000, "the acknowledgement's delay");
        let (mut quiet_sim, mut heard_sim) = (
            crate::sim::Sim::from_path(&root, path).unwrap(),
            crate::sim::Sim::from_path(&root, path).unwrap(),
        );
        let (mut quiet, mut heard) = (quiet_sim.world().unwrap(), heard_sim.world().unwrap());
        let bank = crate::speaker::bank(&root, names.iter().map(String::as_str));
        let mut speaker = crate::speaker::Speaker::new(&bank, true);
        #[allow(clippy::cast_precision_loss, reason = "a map side")]
        let side = heard.map().side() as f32;
        let camera = crate::sim::camera_over(Some(&heard), 1, side);
        let ear = Ear::new(1, &camera, (640, 480));
        let selection = crate::select::Selection::new(1);
        let mut live = Live::new(&library, 7);
        for tick in 0..200 {
            quiet.step();
            heard.step();
            live.update((&library, &heard), (&ear, &selection), &mut speaker, tick * 50);
        }
        assert_eq!(heard.checksum(), quiet.checksum(), "sound left the simulation alone");
        assert!(live.song.is_some(), "Waterloo's epoch has a song");
    }
}

#[cfg(test)]
mod robust_tests;
