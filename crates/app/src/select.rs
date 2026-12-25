//! Selecting units and ordering them with the mouse, for the one player the person plays.
//!
//! Picking projects forward rather than inverting the camera: a unit is picked by projecting
//! every living unit's position to the screen, and the ground under the cursor by projecting the
//! tile centres around the camera. With the orthographic camera, the nearest projected tile
//! centre is the tile under the cursor. Orders are the same commands lockstep carries, so the
//! simulation sees a person exactly as it sees a peer.

use game::command::{Action, Command};
use game::world::World;
use platform::{Button, Event};
use view::interface::{Canvas, Primitive};
use view::layout::Rectangle;
use view::scene::Camera;

/// How near the cursor a unit's projected position must be to pick it, in pixels.
const PICK_PIXELS: f32 = 12.0;
/// The action of a gatherer waiting for a place at its resource (`notes/citizens.md`).
const WAIT_FOR_OPEN_POSITION: u16 = 4026;
/// Units one selection holds at most, as the world's and the messages' do.
pub const SELECTED_MAX: usize = game::group_move::MEMBERS_MAX;

/// What the person has selected and is doing with the mouse.
pub struct Selection {
    pub player: u8,
    pub selected: Vec<u32>,
    /// The selection the simulation was last told of: selecting is a command, as in the
    /// original, because trigger objects test what a player has selected.
    told: Vec<u32>,
    /// Whether a replay is playing: the person watches, and issues no commands.
    pub watching: bool,
    /// In a game over the network, the person's commands wait here for the host
    /// (`crate::won::peer`) instead of going into the world, which takes them only from turns.
    pub outbox: Option<Vec<Action>>,
    /// Where the left button went down, while it is held.
    pressed: Option<(i32, i32)>,
    /// Whether the held left button has become a drag: the cursor went 10 pixels from the press
    /// (`crate::presses`, `EEUICSelectUnits` `+0xd0`); it stays one until the release.
    dragging: bool,
    sequence: u32,
    /// Orders the person has given units (right-click moves, attacks, gathers), for the
    /// acknowledgement sounds; it counts, and never reaches the simulation.
    pub orders: u32,
    /// Whether Shift and Control are held: Shift adds to the selection, Control with a digit
    /// stores a group.
    shift: bool,
    control: bool,
    /// Whether Alt is held: with a digit it selects the group and centres the camera.
    alt: bool,
    /// How the selection changed since the simulation was last told, for the original's
    /// protocol (`Action::Gesture`): each message the original's interface would send.
    gestures: Vec<(u8, u32)>,
    /// The saved groups, for the digits 1 to 9 and 0 (the original keeps 20 a player,
    /// `player+0x964`; `notes/interface.md` 7.2).
    groups: [Vec<u32>; GROUPS],
    /// When each digit's key last went down, until a double press forgets it
    /// (`ISKey::CheckForDoublePress` 1004aa8f: each key its own time, whatever modifiers).
    digits: [Option<std::time::Instant>; GROUPS],
    /// Where the camera should go, when the person asked for it (a saved group recalled twice);
    /// the caller takes it.
    pub jump: Option<(f32, f32)>,
    /// The formation group moves take (`game::formation` ids 0 to 7), as the panel's formation
    /// buttons set it (`EEMChangeFormation` keeps it per player in the original).
    pub formation: u8,
    /// When the left button last went down, until a double press forgets it
    /// (`ISMouseButton::CheckForDoublePress` 1004c97f): a second press soon after, on any unit of
    /// the person's, selects every one of its kind on screen.
    last_press: Option<std::time::Instant>,
    /// Whether this frame's last left press was the second of a double press, once
    /// [`Selection::count_presses`] has counted it.
    counted: Option<bool>,
    /// How high above its feet each class's health bar stands, in tiles: its model's status-bar
    /// point (`view::model::status_bar_point`) times the class's model scale. A class missing
    /// here stands its bar at [`BAR_HEIGHT_TILES`].
    pub bar_heights: std::collections::BTreeMap<u16, f32>,
    /// Each class's selection size (`dbobjects` `selection_size`), the scale of the ring drawn
    /// under it (`view::rings`); a class missing here draws no ring.
    pub ring_sizes: std::collections::BTreeMap<u16, f32>,
    /// Each class's model bounding box (frame 0's, times the class's model scale), least and
    /// greatest corners in tiles about the unit's feet: what a click hits when it misses every
    /// unit's feet ([`body_under`]). A class missing here is picked by its feet alone.
    pub pick_boxes: std::collections::BTreeMap<u16, [[f32; 3]; 2]>,
    /// Another player's unit or building the person clicked to look at, while nothing of the
    /// person's is selected: its panel shows and its ring is drawn, but it takes no orders
    /// (`select::Selection::selected` holds only the person's own). The simulation keeps it as
    /// the person's viewed unit (`game::viewed`), told as the selection is.
    pub inspected: Option<u32>,
    /// The viewed unit the simulation was last told of.
    told_view: Option<u32>,
    /// The selected units on the map at the last frame: one taken off it since leaves the
    /// selection, as the simulation already took it out ([`Selection::sweep`]).
    placed: Vec<u32>,
    /// Where the pointer was last seen, for the box a drag draws.
    pointer: (i32, i32),
    /// The units the person holds a fog image of (`game::remembered`, the doppelgangers on
    /// their tiles), which a click does not view ([`viewable`]); [`Selection::remember`]
    /// refreshes it after each update of the memory.
    remembered: std::collections::BTreeSet<u32>,
    /// The memory's version and the player [`Selection::remembered`] was taken for
    /// (`crate::scene::Remembered::version`), so that a frame between the memory's changes keeps it.
    remembered_from: Option<(u64, u8)>,
    /// What [`Selection::under`] last found, and what it was asked: the world changes only in
    /// its ticks, so the same question between ticks has the same answer, and a frame that asks
    /// it several times (the pointer, the help string, the hover) walks the units once.
    under_kept: std::cell::Cell<Option<(Under, UnderFound)>>,
    /// The units the person picked on the icon bar with Shift held, selected together when
    /// Shift is let go (`EEUICUnitIconBar` `+0x141`, `MouseMove` 006447d9), and their icons'
    /// places on the bar, outlined in red meanwhile.
    pub collected: Vec<(u32, u32)>,
    /// The person's clicks and selections, statistics 20 and 21, until a report carries them.
    pub statistics: crate::interface_statistics::Reporter,
    /// The right clicks that ordered the selection since the effects last took them, for their
    /// rings (`crate::confirmations`).
    pub clicks: Vec<crate::confirmations::Click>,
    /// The world's right button: its press, its drag and the facing it keeps
    /// (`crate::command_drag`, `EEUICCommandUnits`).
    command: crate::command_drag::Control,
    /// The facing the right click's moves go with, while its order is being given.
    facing: Option<Facing>,
    /// How many of the world's logged unit swaps the selection and groups have followed
    /// ([`Selection::follow_swaps`]).
    swaps_seen: u32,
    /// F5's see-through mode (`DAT_00919448`, `crate::see_through`), which the picker reads.
    pub see_through: u8,
}

/// How a right click's move faces and keeps its formation (`EEMPathTo`'s `+0x10`, `+0x1d` and
/// `+0x1f`, from `EEAMouseClick::IssueRightClickOrder` 00403cf1's last three arguments).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Facing {
    yaw: f32,
    required: bool,
    keep_formation: bool,
}

/// The buildings whose rally a right click may set on a resource (00403cf1 raises the picker's
/// flag when every selected unit is one): the Town Center, the Capitol and the Settlement.
const RALLY_RESOURCE_OBJECTS: [u16; 3] = [0x23, 0x29, 0x2b];

/// The Dock (object 0x24), whose selection lets a rally's click find the water.
const DOCK: u16 = 0x24;

/// What [`Selection::under`] finds: the tile and the unit under the pixel.
type UnderFound = (Option<(u16, u16)>, Option<u32>);

/// A question [`Selection::under`] answers: the world as of its tick (the tick, its map's latest
/// sight stamp and its unit slots), the camera, the frame's size, the pixel and who picks.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Under {
    world: (u32, u64, usize),
    camera: Camera,
    size: (u32, u32),
    at: (i32, i32),
    person: crate::picker::Person,
}

/// Two presses of the left button closer together than this are a double press, and two of a
/// group's digit closer than [`DOUBLE_KEY`] (`crate::presses`: the engine's 250 ms, and 200 ms
/// more for a key).
pub(crate) const DOUBLE_CLICK: std::time::Duration =
    std::time::Duration::from_millis(crate::presses::BUTTON_DOUBLE_MILLISECONDS as u64);
const DOUBLE_KEY: std::time::Duration =
    std::time::Duration::from_millis(crate::presses::KEY_DOUBLE_MILLISECONDS as u64);
/// The saved groups the digit keys reach.
const GROUPS: usize = 10;
const _: () = assert!(GROUPS == platform::KEY_DIGITS.len() + 1, "1 to 9, and 0");

impl Selection {
    pub fn new(player: u8) -> Selection {
        assert!(player > 0, "slot 0 is the world, not a person");
        assert!(usize::from(player) < game::world::PLAYER_COUNT_MAX, "a slot the game has");
        Selection {
            player,
            selected: Vec::new(),
            told: Vec::new(),
            pressed: None,
            dragging: false,
            sequence: 0,
            orders: 0,
            watching: false,
            outbox: None,
            shift: false,
            control: false,
            alt: false,
            gestures: Vec::new(),
            groups: Default::default(),
            last_press: None,
            counted: None,
            digits: [None; GROUPS],
            jump: None,
            formation: 0,
            bar_heights: std::collections::BTreeMap::new(),
            ring_sizes: std::collections::BTreeMap::new(),
            pick_boxes: std::collections::BTreeMap::new(),
            inspected: None,
            told_view: None,
            placed: Vec::new(),
            pointer: (0, 0),
            remembered: std::collections::BTreeSet::new(),
            remembered_from: None,
            under_kept: std::cell::Cell::new(None),
            collected: Vec::new(),
            statistics: crate::interface_statistics::Reporter::default(),
            clicks: Vec::new(),
            command: crate::command_drag::Control::default(),
            facing: None,
            swaps_seen: 0,
            see_through: 0,
        }
    }

    /// The person's side of `EEPlayer::ReplaceUnitsInGroups` (00558fa5) for each swap the
    /// world applied since the last call (`game::unit_swaps`), in order: each saved group
    /// holding the old unit lets it go and, when the new unit is the person's, takes it at its
    /// end; and when the simulation's selection held the old unit, the interface's selection
    /// (`player+0x9c0`) becomes a copy of the simulation's (`EESelectedGroup::CopySelection`
    /// 005f92ff), which already holds the new unit in the old one's place, so nothing is told.
    /// Returns how many swaps were walked.
    pub fn follow_swaps(&mut self, world: &World<'_>) -> u32 {
        let logged = world.unit_swaps_logged();
        let kept = u32::try_from(game::unit_swaps::SWAPS_MAX).expect("a bounded log");
        let first = self.swaps_seen.min(logged).max(logged.saturating_sub(kept));
        let mut copied = false;
        for n in first..logged {
            let Some(swap) = world.unit_swap_logged(n) else { continue };
            // What the simulation was told is what its selection holds.
            copied |= self.told.contains(&swap.old);
            for group in &mut self.groups {
                let Some(at) = group.iter().position(|id| *id == swap.old) else { continue };
                group.remove(at);
                if swap.owner == self.player {
                    group.push(swap.new);
                }
            }
        }
        if copied {
            self.selected = world.selection(self.player).to_vec();
            self.told.clone_from(&self.selected);
        }
        self.swaps_seen = logged;
        assert!(logged - first <= kept, "at most the log's length");
        assert!(!copied || self.told == self.selected, "the copy is what the simulation holds");
        logged - first
    }

    /// Takes a saved game's selection and groups (`crate::control_groups`), as a load does;
    /// nothing from another player's, as a fresh game's empty ones are.
    pub fn take_groups(&mut self, groups: &crate::control_groups::Groups) {
        if groups.player != self.player {
            return;
        }
        let bounded = |ids: &Vec<u32>| ids.iter().copied().take(SELECTED_MAX).collect();
        self.selected = bounded(&groups.selected);
        // The load gave the simulation the same (`game::saved_selections`).
        self.told.clone_from(&self.selected);
        self.groups = core::array::from_fn(|at| bounded(&groups.groups[at]));
        assert!(self.selected.len() <= SELECTED_MAX, "a bounded selection");
        assert!(self.groups.iter().all(|g| g.len() <= SELECTED_MAX), "bounded groups");
    }

    /// Takes the formation of the person's selected group as `world` holds it (the group's
    /// `+0x34`, which `EEGroup::Load` 005f667d reads from a saved game): the pressed button, and
    /// the formation the first move goes in. With another, that move would change the formation
    /// with a message (0x78) the person never asked for.
    pub fn take_formation(&mut self, world: &World<'_>) {
        let (formations, _) = world.group_formations(self.player);
        self.formation = u8::try_from(formations[0]).expect("a formation's type");
        assert!(self.formation < 8, "one of the eight formations");
    }

    /// The selection over a world that just became another: Restart Game's start, or a saved
    /// game loaded into the running one. What is selected and looked at is what that world's
    /// simulation holds for the person, so there is nothing to tell it, and the saved groups are
    /// those of `groups`: the ids of the game before name other units here, or none. What was
    /// being pressed, dragged or sent is forgotten; the keys held, the classes' sizes and the
    /// person's own modes stay (`EEUserInterface::RestartGame` 006619c9 makes the players
    /// anew, and `EEPlayer::Load` 005575f3 reads their groups).
    pub fn take_up(&mut self, world: &World<'_>, groups: &crate::control_groups::Groups) {
        let fresh = Selection::new(self.player);
        let before = std::mem::replace(self, fresh);
        self.watching = before.watching;
        self.outbox = before.outbox;
        (self.sequence, self.orders) = (before.sequence, before.orders);
        (self.shift, self.control, self.alt) = (before.shift, before.control, before.alt);
        self.formation = before.formation;
        self.bar_heights = before.bar_heights;
        self.ring_sizes = before.ring_sizes;
        self.pick_boxes = before.pick_boxes;
        self.pointer = before.pointer;
        self.statistics = before.statistics;
        self.see_through = before.see_through;
        self.take_groups(groups);
        self.selected = world.selection(self.player).to_vec();
        self.told.clone_from(&self.selected);
        self.inspected = world.viewed_unit(self.player).filter(|_| self.selected.is_empty());
        self.told_view = world.viewed_unit(self.player);
        self.swaps_seen = world.unit_swaps_logged();
        assert!(self.selected.len() <= SELECTED_MAX, "a bounded selection");
        assert!(self.gestures.is_empty(), "nothing of the game before to send");
    }

    /// Copies the selection and the groups into `kept`, for a save to write.
    pub fn give_groups(&self, kept: &mut crate::control_groups::Groups) {
        kept.player = self.player;
        kept.selected.clone_from(&self.selected);
        for (kept, group) in kept.groups.iter_mut().zip(&self.groups) {
            kept.clone_from(group);
        }
        assert_eq!(kept.selected, self.selected, "the selection kept");
        assert_eq!(kept.groups.len(), self.groups.len(), "every group");
    }

    /// Submits `action` for the person as an ordered command for the current tick, with the
    /// next sequence number; a command the world rejects is dropped.
    pub fn command(&mut self, world: &mut World<'_>, action: Action) {
        let (tick, player, sequence) = (world.tick(), self.player, self.sequence);
        if self.watching {
            return;
        }
        if let Some(outbox) = self.outbox.as_mut() {
            outbox.push(action);
        } else {
            let _ = world.submit(Command { tick, player, sequence, action });
        }
        self.sequence = self.sequence.wrapping_add(1);
        assert_ne!(self.sequence, sequence, "each command its own number");
        assert!(usize::from(player) < game::world::PLAYER_COUNT_MAX, "a sender in a slot");
        assert_eq!(world.tick(), tick, "submitting never steps the world");
    }

    /// Handles a frame's input events in order.
    pub fn handle_all(
        &mut self,
        events: &[Event],
        world: &mut World<'_>,
        camera: &Camera,
        size: (u32, u32),
    ) {
        let before = world.tick();
        // The units replaced in the ticks run since the last frame (`follow_swaps`).
        self.follow_swaps(world);
        // A unit converted away (or otherwise given to another player) leaves the selection, as
        // the simulation already dropped it from the player's when its owner changed: forget it
        // on both lists, so no command is sent for a unit that is no longer ours.
        let player = self.player;
        let ours = |id: &u32| world.unit(*id).is_none_or(|u| u.owner == player);
        self.selected.retain(ours);
        self.told.retain(ours);
        assert!(self.selected.iter().all(ours), "only our own after the sweep");
        self.sweep(|id| world.unit(id).copied());
        for event in events {
            self.handle(event, world, camera, size);
        }
        // A selection of the person's own replaces the look at another's, and a unit that died
        // or became the person's stops being inspected, but for one that still holds a resource.
        let stands = |u: &game::units::Unit| u.alive || crate::picker::remains(world, u);
        let inspectable =
            |id: &u32| world.unit(*id).is_some_and(|u| stands(u) && u.owner != player);
        self.inspected = self.inspected.filter(|id| self.selected.is_empty() && inspectable(id));
        self.tell(world);
        let on_map = |id: &u32| world.unit(*id).is_some_and(|u| !u.held);
        self.placed = self.selected.iter().copied().filter(on_map).collect();
        assert!(self.inspected.is_none() || self.selected.is_empty(), "one or the other");
        assert_eq!(world.tick(), before, "input never steps the world");
        assert!(self.selected.len() <= SELECTED_MAX);
    }

    /// The units that leave the selection between frames, `unit` finding each. One taken off the
    /// map since the last frame, boarding, garrisoning or landing, leaves at once
    /// (`LoadOccupant_005e8715` → `TakeUnitOffMap_005ef8a8`, which takes it out of the
    /// interface's selection `+0x9c0` with the simulation's), so the simulation is not told. One
    /// selected while it is held already, as a saved group's add does (004bc2bd), stays, a
    /// passenger as much as a parked airplane: the original's sweep
    /// (`EESelectedGroup::RemoveInvalidUnits` 005f960d) keeps every member in the world
    /// (`+0x2b`), wherever it is. The dead leave **[port: the original keeps a body]**, and the
    /// simulation is told as for any other change.
    fn sweep(&mut self, unit: impl Fn(u32) -> Option<game::units::Unit>) {
        let before = self.selected.len();
        let placed = std::mem::take(&mut self.placed);
        let boarded = |id: &u32| placed.contains(id) && unit(*id).is_some_and(|u| u.held);
        self.selected.retain(|id| !boarded(id));
        self.told.retain(|id| !boarded(id));
        self.selected.retain(|id| unit(*id).is_some_and(|u| u.alive));
        assert!(self.selected.len() <= before, "only takes away");
        assert!(!self.selected.iter().any(boarded), "none that boarded");
    }

    /// Tells the simulation how the selection and the look changed since it was last told: a
    /// look ended, a command for each unit taken out of the selection, then for each unit
    /// added, and the unit looked at.
    fn tell(&mut self, world: &mut World<'_>) {
        // The gestures go first, so the original's protocol sends their own messages for the
        // changes after them (`lockstep::original_guest_orders`).
        for (message, value) in std::mem::take(&mut self.gestures) {
            self.command(world, Action::Gesture { message, value });
        }
        let look = self.inspected != self.told_view;
        if look && self.told_view.is_some() {
            self.command(world, Action::Unselect { unit: game::viewed::NONE });
        }
        self.tell_selection(world);
        if let Some(unit) = self.inspected.filter(|_| look) {
            self.command(world, Action::Select { unit });
            // Select unit (0x48) goes out for a look as for a selection (`FUN_00403aa1`).
            self.statistics.selected();
        }
        self.told_view = self.inspected;
        assert_eq!(self.told_view, self.inspected, "the simulation is told");
        assert_eq!(self.told, self.selected, "of both");
    }

    /// [`Selection::tell`]'s selection: the units taken out of it, then those added.
    fn tell_selection(&mut self, world: &mut World<'_>) {
        if self.told == self.selected {
            return;
        }
        let (told, selected) = (std::mem::take(&mut self.told), self.selected.clone());
        for id in told.iter().filter(|id| !selected.contains(id)) {
            self.command(world, Action::Unselect { unit: *id });
        }
        for id in selected.iter().filter(|id| !told.contains(id)) {
            self.command(world, Action::Select { unit: *id });
        }
        // One selection sent (`FUN_00403aa1`: row 21 as the message goes out).
        self.statistics.selected();
        let sent = told.iter().filter(|id| !selected.contains(id)).count()
            + selected.iter().filter(|id| !told.contains(id)).count();
        self.told = selected;
        // The same units in another order (a saved group recalled over its own units, a box round
        // them again) take none out and add none: there is nothing to tell the simulation.
        assert!(sent > 0 || told.len() == self.told.len(), "other units send a command");
        assert!(sent <= 2 * SELECTED_MAX, "a command per unit taken out or added");
        assert_eq!(self.told, self.selected, "the simulation is told");
        assert!(self.told.len() <= SELECTED_MAX, "a bounded selection");
    }

    /// Counts the frame's left presses toward a double press, wherever the pointer is: the time
    /// is the mouse button's own (`ISMouseButton::CheckForDoublePress` 1004c97f, run as the
    /// device is read), so one on the panel, in a form or placing a building counts too.
    pub fn count_presses(&mut self, events: &[Event], now: std::time::Instant) {
        self.counted = None;
        for event in events {
            if let Event::MouseDown { button: Button::Left, .. } = event {
                self.counted = Some(double_press(&mut self.last_press, now, DOUBLE_CLICK));
            }
        }
        assert!(self.counted.is_none() || !events.is_empty(), "only a press counts");
        assert!(self.counted != Some(true) || self.last_press.is_none(), "a third starts again");
    }

    /// Handles one input event: the left button selects (a click picks a unit, a drag boxes
    /// them), the right button orders the selection.
    pub fn handle(
        &mut self,
        event: &Event,
        world: &mut World<'_>,
        camera: &Camera,
        size: (u32, u32),
    ) {
        match *event {
            Event::MouseDown { button: Button::Left, x, y } => {
                self.pointer = (x, y);
                self.dragging = false;
                let double = self.counted.take().unwrap_or_else(|| {
                    double_press(&mut self.last_press, std::time::Instant::now(), DOUBLE_CLICK)
                });
                let taken = double && self.double_pressed(world, (camera, size), (x, y));
                self.pressed = (!taken).then_some((x, y));
            }
            Event::MouseDown { button: Button::Right, x, y } => {
                self.right_down(world, camera, size, (x, y));
            }
            Event::MouseMoved { x, y } => {
                self.pointer = (x, y);
                self.right_moved(world, camera, size, (x, y));
                let far = self.pressed.is_some_and(|from| crate::presses::dragged(from, (x, y)));
                self.dragging |= far;
            }
            Event::MouseUp { button: Button::Left, x, y } => {
                self.released(world, camera, size, (x, y));
            }
            Event::MouseUp { button: Button::Right, x, y } => {
                self.order(world, camera, size, (x, y))
            }
            Event::KeyDown(platform::KEY_ALT) => self.alt = true,
            Event::KeyUp(platform::KEY_ALT) => self.alt = false,
            Event::KeyDown(platform::KEY_SHIFT) => self.shift = true,
            Event::KeyUp(platform::KEY_SHIFT) => self.shift = false,
            Event::KeyDown(platform::KEY_CONTROL) => self.control = true,
            Event::KeyUp(platform::KEY_CONTROL) => self.control = false,
            Event::KeyDown(key) => {
                let digit = platform::KEY_DIGITS.iter().position(|k| *k == key);
                let group = digit.or((key == platform::KEY_ZERO).then_some(GROUPS - 1));
                if let Some(group) = group {
                    self.group(group, world, std::time::Instant::now());
                }
            }
            _ => {}
        }
        assert!(self.selected.len() <= SELECTED_MAX, "a bounded selection");
        let player = self.player;
        // A unit's id need not carry its owner: a scenario's units keep their file ids. So ask
        // the world (a unit gone from it has already left the selection or will next frame).
        let own = |id: &u32| world.unit(*id).is_none_or(|u| u.owner == player);
        assert!(self.selected.iter().all(own), "only our own");
    }

    /// Whether the left button went down on the world and is still held: the lasso has the
    /// mouse, so its release belongs to the world wherever it happens (`main::capture`).
    pub fn pressing(&self) -> bool {
        assert!(self.selected.len() <= SELECTED_MAX, "a bounded selection");
        assert!(self.player > 0, "the person's slot, never the world's");
        self.pressed.is_some()
    }

    /// The left button let go at `at`: a click picks, a drag boxes. As the original's lasso
    /// (`EEUICSelectUnits`) clips the cursor to the screen while it drags (`FUN_00643852`
    /// `RTSMouse::SetClipRect` to `DAT_00919480`) and clips its box to it, a release outside the
    /// frame is taken at the frame's edge.
    fn released(
        &mut self,
        world: &mut World<'_>,
        camera: &Camera,
        size: (u32, u32),
        at: (i32, i32),
    ) {
        let Some(start) = self.pressed.take() else { return };
        let (right, bottom) = (frame_edge(size.0), frame_edge(size.1));
        let (x, y) = (at.0.clamp(0, right), at.1.clamp(0, bottom));
        self.pointer = (x, y);
        self.inspected = None;
        let dragged = self.dragging || crate::presses::dragged(start, (x, y));
        self.dragging = false;
        if dragged {
            self.boxed(world, camera, size, start, (x, y));
            assert!(self.inspected.is_none(), "a box never inspects");
            return;
        }
        let (picked, other) = self.pick(world, (camera, size), (x, y));
        if other.is_some() {
            self.selected.clear();
            self.inspected = other;
        } else {
            self.click(picked);
        }
        assert!(self.inspected.is_none() || self.selected.is_empty(), "a look, not a selection");
    }

    /// The left button's second press soon after the first, at `at`
    /// (`EEUICSelectUnits::MouseLButtonDoublePressed` 00643583): on a unit of the person's with
    /// hit points, whichever the first press was on, it selects its kind on screen by the
    /// modifiers, and the release then does nothing (true); elsewhere it is an ordinary press.
    fn double_pressed(
        &mut self,
        world: &World<'_>,
        (camera, size): (&Camera, (u32, u32)),
        at: (i32, i32),
    ) -> bool {
        let (picked, other) = self.pick(world, (camera, size), at);
        let living = picked.and_then(|id| world.unit(id)).filter(|u| u.hit_points > 0);
        let Some(unit) = living.map(|u| u.id) else { return false };
        self.inspected = None;
        self.all_of_kind(world, camera, size, unit);
        assert!(other.is_none(), "the person's own");
        assert!(self.inspected.is_none(), "a selection, not a look");
        true
    }

    /// The unit under `(x, y)` a click picks: the person's own first, or another's to look at.
    fn pick(
        &self,
        world: &World<'_>,
        (camera, size): (&Camera, (u32, u32)),
        (x, y): (i32, i32),
    ) -> (Option<u32>, Option<u32>) {
        let player = self.player;
        // Another player's unit is viewed only with nothing of the person's selected after the
        // click (`AddUnitToSelection` 00554e85: none while the group has a leader).
        let looks = !(self.shift || self.control) || self.selected.is_empty();
        let remembered = &self.remembered;
        // The model nearest the eye under the cursor, whoever's it is (`FUN_0050ec37`).
        let person = self.person(world, false);
        // The person's own dead are never selected.
        let mine_or_viewed = |u: &game::units::Unit| match u.owner == player {
            true => u.alive,
            false => looks && viewable(world, player, u, remembered),
        };
        let modelled = model_under(world, (camera, size), (x, y), person, mine_or_viewed);
        let (mut picked, mut other) = match modelled.and_then(|id| world.unit(id)) {
            Some(unit) if unit.owner == player => (Some(unit.id), None),
            Some(unit) => (None, Some(unit.id)),
            None => {
                let own = |u: &game::units::Unit| u.owner == player && u.alive;
                let mine = nearest_feet(world, camera, size, (x, y), own);
                let theirs = |u: &game::units::Unit| {
                    u.owner != player && viewable(world, player, u, remembered)
                };
                let seen = (mine.is_none() && looks)
                    .then(|| nearest_feet(world, camera, size, (x, y), theirs))
                    .flatten();
                (mine, seen)
            }
        };
        // No unit's feet near the cursor: the unit whose body is under it, as the original's
        // pick casts the cursor's ray against each drawn model (`FUN_0050ec37`).
        if picked.is_none() && other.is_none() {
            let boxes = &self.pick_boxes;
            let body = body_under(world, (camera, size), (x, y), boxes, mine_or_viewed);
            match body.and_then(|id| world.unit(id)) {
                Some(unit) if unit.owner == player => picked = Some(unit.id),
                Some(unit) => other = Some(unit.id),
                None => {}
            }
        }
        assert!(picked.is_none() || other.is_none(), "one pick");
        assert!(picked.is_none_or(|id| world.unit(id).is_some_and(|u| u.owner == player)));
        (picked, other)
    }

    /// A click on `picked` (or on nothing), by the modifiers held (`crate::lasso::click`).
    fn click(&mut self, picked: Option<u32>) {
        // `EEAMouseClick::SelectAtMouse` (00403c1e): Shift, always add (0x76); Control, add
        // unit (0x49); else select unit (0x48), or on nothing with no key unselect all (0x4b).
        let gesture = match (picked, self.shift, self.control) {
            (Some(id), true, _) => Some((0x76, id)),
            (Some(id), false, true) => Some((0x49, id)),
            (Some(id), false, false) => Some((0x48, id)),
            (None, false, false) if !self.alt => Some((0x4b, 0)),
            (None, ..) => None,
        };
        self.gestures.extend(gesture);
        let before = self.selected.len();
        // On nothing any modifier held, Alt too, leaves the selection.
        if picked.is_none() && self.alt {
            return;
        }
        crate::lasso::click(&mut self.selected, picked, self.shift, self.control);
        assert!(self.shift || self.control || self.selected.len() <= 1, "a plain click: one");
        assert!(self.selected.len().abs_diff(before) <= 1 || !(self.shift || self.control));
    }

    /// Saved group `group` becomes the selection (`EEMSavedGroupCreate`, 0x83), its units in the
    /// selection's sorted order (`SaveSelectionAsGroup_005f9097`).
    /// Nothing selected leaves the group as it was (`EEMSavedGroupCreate::Execute` 004bc51a), and
    /// a unit off the map, inside a building or a transport, is not taken
    /// (`SetFromPlacedUnits_005f652a`).
    fn save_group(&mut self, group: usize, world: &World<'_>) {
        assert!(group < self.groups.len(), "a group of the ten");
        if self.selected.is_empty() {
            return;
        }
        let player = self.player;
        let mut units = self.selected.clone();
        world.saved_group_order(player, &mut units);
        // The selection itself is sorted, and the group copied from it (`SortGroupUnitsIfDirty`
        // 005f95d3), as the peers sort theirs when the message runs.
        self.selected.clone_from(&units);
        units.retain(|id| {
            let placed = |u: &game::units::Unit| u.alive && u.hit_points > 0 && !u.held;
            world.unit(*id).is_some_and(|u| placed(u) && u.owner == player)
        });
        assert!(units.len() <= self.selected.len(), "made from the selection");
        self.groups[group] = units;
    }

    /// A digit (`notes/interface.md` 7.2): with Control the selection becomes saved group
    /// `group` (`EEMSavedGroupCreate`, 0x83); with Shift the group's units join the selection
    /// (`EEMSavedGroupAddSelection`, 0x82); alone the group becomes the selection
    /// (`EEMSavedGroupSelect`, 0x84), and the same digit again soon after, or the digit with Alt,
    /// centres the camera on the group's first unit; two modifiers together match no binding.
    /// Members dead, at no hit points or lost to another player drop out
    /// first (`EESavedGroup::RemoveInvalidUnits` 005f912f).
    fn group(&mut self, group: usize, world: &World<'_>, now: std::time::Instant) {
        assert!(group < self.groups.len(), "a digit from 0 to 9");
        let player = self.player;
        let valid = |id: &u32| {
            world.unit(*id).is_some_and(|u| u.alive && u.hit_points > 0 && u.owner == player)
        };
        let number = u32::try_from(group).expect("a digit's group");
        let double = double_press(&mut self.digits[group], now, DOUBLE_KEY);
        if u8::from(self.shift) + u8::from(self.control) + u8::from(self.alt) > 1 {
            return;
        }
        if self.control {
            self.gestures.push((0x83, number));
            self.save_group(group, world);
            return;
        }
        self.groups[group].retain(valid);
        if self.shift {
            self.gestures.push((0x82, number));
            add_group(&mut self.selected, &self.groups[group]);
            assert!(
                self.groups[group].iter().all(|id| self.selected.contains(id))
                    || self.selected.len() == SELECTED_MAX,
                "the group joined"
            );
            return;
        }
        // Select (0x84), the camera flag set on the second press and with Alt.
        let centres = double || self.alt;
        self.gestures.push((0x84, number | u32::from(centres) << 8));
        self.recall(group, world);
        let leader = self.selected.first().and_then(|id| world.unit(*id));
        if let (true, Some(leader)) = (centres, leader) {
            self.jump = Some((leader.x, leader.y));
        }
        assert!(self.selected.len() <= SELECTED_MAX, "a bounded group");
    }

    /// The selection becomes saved group `group`'s units on the map (`SelectSavedGroup_005f93b0`
    /// through `SetFromPlacedUnits_005f652a`): one inside a building stays in the group only. A
    /// group may hold a unit twice (`EEGroup::AddUnit` 005f62fd appends without looking), but the
    /// selection's own add passes over one it holds (005f9383), as the peers' does.
    fn recall(&mut self, group: usize, world: &World<'_>) {
        assert!(group < self.groups.len(), "a group of the ten");
        let placed = |id: &u32| world.unit(*id).is_some_and(|u| !u.held);
        let units: Vec<u32> = self.groups[group].iter().copied().filter(placed).collect();
        self.selected.clear();
        add_group(&mut self.selected, &units);
        assert!(self.selected.len() <= self.groups[group].len(), "the group's own");
    }

    /// The person's units the box being dragged holds (`BuildObjectRenderQueues_00503b83`: while
    /// the lasso's `+0xd1` is set, `EEUnitPicker::PickUnits` 0050f589 gathers them into the set
    /// `DAT_008d2a90` as its release would, buildings only when alone), which the frame draws as
    /// it draws the selected (`FillRenderRecord_00502622` finds a unit in the set and takes it
    /// down the selected's path): their rings and their bars. None without a drag.
    pub fn boxed_now(&self, world: &World<'_>, (camera, size): (&Camera, (u32, u32))) -> Vec<u32> {
        let Some((left, top, right, bottom)) = self.drag_box() else { return Vec::new() };
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let span = (left as f32, top as f32, right as f32, bottom as f32);
        let found = self.found_in(world, (camera, size), span, [None, None]);
        let boxed = crate::lasso::picks(&found, false);
        assert!(boxed.len() <= found.len(), "picked from what the box holds");
        assert!(boxed.iter().all(|id| world.unit(*id).is_some()), "units that exist");
        boxed
    }

    /// The person's units the picker finds on screen inside `(left, top, right, bottom)`, in
    /// the order it meets them, each with whether its class is a building
    /// (`CollectUnitsInFrustum_0050e5ba`): living with hit points, on the picker's list
    /// (`crate::kinds::pickable`), of `objects` when any is asked for. The original tests each
    /// drawn model against the box's frustum (`crate::frustum`); a unit without models is taken
    /// by its feet on screen **[port]**, and the walk is the frame's filing order from its end
    /// (`crate::picker::drawn_order`). A unit held off the map (a passenger, an airplane in its Airport)
    /// stands at -10000 in the original, so no frame draws it and it is never found.
    fn found_in(
        &self,
        world: &World<'_>,
        (camera, size): (&Camera, (u32, u32)),
        (left, top, right, bottom): (f32, f32, f32, f32),
        objects: [Option<u16>; 2],
    ) -> Vec<(u32, bool)> {
        let player = self.player;
        let projector = camera.projector(size.0, size.1);
        let frustum = crate::frustum::Frustum::new(camera, size, (left, top, right, bottom));
        let frustum = frustum.as_ref();
        let mut found = Vec::new();
        // A double click asks for one object, or 32 and 480 in two passes (0050f589).
        let passes: Vec<Option<u16>> = match objects {
            [None, _] => vec![None],
            [Some(a), None] => vec![Some(a)],
            [Some(a), Some(b)] => vec![Some(a), Some(b)],
        };
        for object in passes {
            // From the last to the first, as the original walks its pick list.
            let listed = crate::picker::drawn_order(world, |u| drawn_for(u, player));
            for unit in listed.iter().rev().filter_map(|slot| world.units().get(*slot as usize)) {
                let Some(class) = world.class(unit.class) else { continue };
                let wanted = object.is_none_or(|o| o == unit.class);
                if !wanted || unit.hit_points == 0 || !crate::kinds::pickable(class, unit.class) {
                    continue;
                }
                let inside = match frustum.and_then(|f| f.holds(world, unit.id)) {
                    Some(inside) => inside,
                    // Without models (or in the top-down view) the unit's feet stand for them.
                    None => on_screen(world, &projector, unit).is_some_and(|(px, py)| {
                        (left..=right).contains(&px) && (top..=bottom).contains(&py)
                    }),
                };
                if inside {
                    // The outermost of its chain is what is picked (a gate's head for its
                    // wings), and whose class says building or not.
                    let head = world.outermost(unit.id);
                    let kind = world.unit(head).and_then(|u| world.class(u.class));
                    let building = kind.is_some_and(|c| crate::lasso::building(c.unit_class));
                    found.push((head, building));
                }
            }
        }
        assert!(found.iter().all(|(id, _)| world.unit(*id).is_some()), "units of the world");
        assert!(left <= right && top <= bottom, "an upright box");
        assert!(found.len() <= world.units().len() * 2, "each unit once a pass at most");
        found
    }

    /// The units the picker found go to the selection as the original's selection message
    /// does (`crate::lasso`): the box's or the double click's picks, the 63 the message
    /// carries, then 0x4e, 0x4f or 0x50 by the modifiers.
    fn select_found(&mut self, world: &World<'_>, found: &[(u32, bool)], object_asked: bool) {
        let picks = crate::lasso::picks(found, object_asked);
        let carried = crate::lasso::carried(&picks);
        let rule = crate::lasso::Rule::of(self.shift, self.control);
        // The box's message (`QueueSelectUnitsMessage_0040337d`): Control first, add and
        // remove (0x50); Shift, add units (0x4f); else select units (0x4e); one gesture per
        // unit it carries, or one for none.
        let message = if self.control {
            0x50
        } else if self.shift {
            0x4f
        } else {
            0x4e
        };
        if carried.is_empty() {
            self.gestures.push((message, u32::MAX));
        }
        self.gestures.extend(carried.iter().map(|id| (message, *id)));
        crate::lasso::apply(world, &mut self.selected, rule, &carried);
        assert!(carried.len() <= picks.len(), "carried from the picks");
        assert!(self.selected.len() <= SELECTED_MAX, "a bounded selection");
    }

    /// A double click on `id`: the person's units on the whole screen of its object (32 and
    /// 480 together), buildings too (`MouseLButtonDoublePressed` 00643583 sends the screen's
    /// rectangle and the object, `QueueSelectUnitsMessage_0040337d`).
    fn all_of_kind(&mut self, world: &World<'_>, camera: &Camera, size: (u32, u32), id: u32) {
        let Some(object) = world.unit(id).map(|u| u.class) else { return };
        let player = self.player;
        assert!(world.unit(id).is_some_and(|u| u.owner == player), "one of the person's own");
        let objects = crate::lasso::objects_asked(object);
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let screen = (0.0, 0.0, size.0 as f32, size.1 as f32);
        let found = self.found_in(world, (camera, size), screen, objects);
        self.select_found(world, &found, true);
        assert!(self.selected.len() <= SELECTED_MAX, "a bounded selection");
        assert!(
            self.selected.iter().all(|s| world.unit(*s).is_some_and(|u| u.owner == player)),
            "the person's own"
        );
    }

    /// A box from `a` to `b` (`EEUICSelectUnits::MouseLButtonUp` 0064366c with the lasso
    /// dragged): the person's units in it, by the modifiers.
    /// The person as the picker asks (`crate::picker::Person`): with `flagged`, the picker's
    /// flag is the selection's citizen bit (`kinds::CITIZEN`), as the right click passes it.
    fn person(&self, world: &World<'_>, flagged: bool) -> crate::picker::Person {
        self.person_of(crate::kinds::of_selection(world, &self.selected), flagged)
    }

    /// [`Selection::person`] for a selection whose kind mask is `mask`.
    fn person_of(&self, mask: u32, flagged: bool) -> crate::picker::Person {
        let citizens = mask & crate::kinds::CITIZEN;
        let person = crate::picker::Person {
            player: self.player,
            resources: flagged && citizens != 0,
            selecting: !self.selected.is_empty(),
            see_through: self.see_through != 0,
        };
        assert!(!person.resources || flagged, "only when flagged");
        assert_eq!(person.player, self.player, "the person's player");
        person
    }

    fn boxed(
        &mut self,
        world: &World<'_>,
        camera: &Camera,
        size: (u32, u32),
        a: (i32, i32),
        b: (i32, i32),
    ) {
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let (left, right) = (a.0.min(b.0) as f32, a.0.max(b.0) as f32);
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let (top, bottom) = (a.1.min(b.1) as f32, a.1.max(b.1) as f32);
        let found = self.found_in(world, (camera, size), (left, top, right, bottom), [None, None]);
        self.select_found(world, &found, false);
        assert!(left <= right && top <= bottom);
        assert!(self.selected.len() <= SELECTED_MAX, "a bounded selection");
        let player = self.player;
        assert!(
            self.selected
                .iter()
                .all(|id| world.unit(*id).is_some_and(|u| u.alive && u.owner == player)),
            "the box takes the person's living units"
        );
    }

    /// Orders the selection by what is under the cursor (`crate::orders`,
    /// `EEAMouseClick::IssueRightClickOrder` 00403cf1): a unit out of the person's sight counts
    /// as the ground. The order decided goes to each selected unit that can carry it out, and
    /// the rest walk to the target's tile; a walk goes to the click's tile or the target's in the
    /// formation; a rally to the panel unit; a pick-up to the target alone. With Shift held each
    /// order that can be queued is (so walks to the ground queue waypoints).
    fn order(&mut self, world: &mut World<'_>, camera: &Camera, size: (u32, u32), at: (i32, i32)) {
        self.selected.retain(|id| world.unit(*id).is_some_and(|u| u.alive));
        // The press ends with the release, whatever the selection holds.
        let centre = self.selection_centre(world);
        let release = self.command.held().then(|| self.command.release(|| centre));
        if self.selected.is_empty() || self.watching {
            return;
        }
        match release {
            // A drag orders no unit under the cursor: the selection walks to the press's point,
            // facing the way it was dragged (`IssueRightClickOrder`'s branch for a seventh
            // argument, 004049b3).
            Some(release) if release.dragged => {
                if let Some(point) = release.ground {
                    self.keep_click(crate::confirmations::Click::new(point, None));
                    self.facing =
                        Some(Facing { yaw: release.angle, required: true, keep_formation: true });
                    let walkers = self.selected.clone();
                    self.walk_group(world, &walkers, point);
                    self.facing = None;
                }
            }
            other => {
                self.facing = other.map(|release| Facing {
                    yaw: release.angle,
                    required: release.facing_required,
                    keep_formation: false,
                });
                self.order_by_target(world, camera, size, at);
                self.facing = None;
            }
        }
        assert!(self.facing.is_none(), "a facing lasts for one click");
        assert!(!self.command.held(), "the press ended");
    }

    /// The centre of the selected units' bounds (`EEGroup::GetBounds`, `GERectangle::GetCenter`),
    /// where a facing is taken from; the origin for an empty selection.
    fn selection_centre(&self, world: &World<'_>) -> (f32, f32) {
        let mut at = self.selected.iter().filter_map(|id| world.unit(*id)).map(|u| (u.x, u.y));
        let Some(first) = at.next() else { return (0.0, 0.0) };
        let (mut low, mut high) = (first, first);
        for (x, y) in at {
            (low.0, low.1, high.0, high.1) =
                (low.0.min(x), low.1.min(y), high.0.max(x), high.1.max(y));
        }
        let centre = ((low.0 + high.0) / 2.0, (low.1 + high.1) / 2.0);
        assert!(low.0 <= high.0 && low.1 <= high.1, "a box");
        assert!(centre.0.is_finite() && centre.1.is_finite(), "a centre");
        centre
    }

    /// A right press at `at`: the ground under it is kept, and whether the selection holds a
    /// unit a drag faces (`EEUICCommandUnits::MouseLButtonDown_00641c7f`).
    fn right_down(&mut self, world: &World<'_>, camera: &Camera, size: (u32, u32), at: (i32, i32)) {
        let classes = self
            .selected
            .iter()
            .filter_map(|id| world.unit(*id))
            .filter_map(|u| world.class(u.class).map(|class| class.unit_class));
        let movers = crate::command_drag::holds_movers(classes);
        let ground = pick_point(world.map(), camera, size, at);
        self.command.press(at, ground, movers);
        assert_eq!(self.command.held(), ground.is_some(), "held on ground");
        assert!(!self.command.dragging(), "a press is no drag yet");
    }

    /// The facing arrow a right-button drag draws (`crate::command_drag::Control::arrow`).
    pub fn facing_arrow(&self) -> Option<view::facing_arrow::Arrow> {
        let arrow = self.command.arrow();
        assert_eq!(arrow.is_some(), self.command.dragging(), "drawn while the drag runs");
        arrow
    }

    /// The cursor moved to `at` while the right button is held: a drag may begin, and turns the
    /// facing to where the cursor's view meets the plane through the press.
    fn right_moved(
        &mut self,
        world: &World<'_>,
        camera: &Camera,
        size: (u32, u32),
        at: (i32, i32),
    ) {
        if !self.command.held() {
            return;
        }
        let projector = camera.projector(size.0.max(1), size.1.max(1));
        #[allow(clippy::cast_precision_loss, reason = "pixels")]
        let pixel = (at.0 as f32, at.1 as f32);
        let side = world.map().side();
        #[allow(clippy::cast_precision_loss, reason = "small maps")]
        let side = side as f32;
        self.command.moved(at, size.1, |height| {
            projector
                .ground_point(pixel, height, camera.rear())
                .filter(|(x, y)| (0.0..side).contains(x) && (0.0..side).contains(y))
        });
        assert!(self.command.held(), "a move keeps the press");
    }

    fn order_by_target(
        &mut self,
        world: &mut World<'_>,
        camera: &Camera,
        size: (u32, u32),
        at: (i32, i32),
    ) {
        use crate::orders::Order;
        let player = self.player;
        // A selection of buildings alone only sets a rally point (00403cf1's first branch): the
        // picker's flag is up when every member is a Town Center, Capitol or Settlement (objects
        // 35, 41, 43), so their rally may name a resource; the click must find ground, over
        // water only when a Dock (object 0x24) is selected; and no tree is looked for under it.
        // The selection's kind mask, once for the click (the original's `local_48`).
        let mask = crate::kinds::of_selection(world, &self.selected);
        let rally = self.rallying(world, mask);
        let rallying = rally.is_some();
        let mut person = self.person_of(mask, true);
        if let Some(flag) = rally {
            person.resources = flag;
        }
        let mut target =
            nearest_unit(world, (camera, size), at, person, |u| in_sight(world, player, u));
        // A citizen's click on the ground takes a tree standing on the tile (00403cf1).
        if target.is_none() && person.resources && !rallying {
            target = ground_under(world.map(), camera, (size, at), false).and_then(|(x, y)| {
                let tile = (u32::from(x), u32::from(y));
                crate::orders::tree_under_ground_click(world, player, tile, |u| {
                    in_sight(world, player, u)
                })
            });
        }
        // A tree picked by a selection with no citizen is the ground when every member may walk
        // through forest (`FUN_005f6454`, 00404155).
        if let Some(tree) = target.filter(|_| !rallying) {
            let is_tree = world
                .unit(tree)
                .and_then(|u| world.class(u.class))
                .is_some_and(|c| c.resource_type == 3);
            let forest = game::subsectors::kind::FOREST;
            let allowed = self.selected.iter().filter_map(|id| world.unit(*id)).map(|u| {
                game::routes::allowance(world.kind(u.owner, u.class), false)[usize::from(forest)]
            });
            if crate::orders::tree_dropped(is_tree, person.resources, allowed) {
                target = None;
            }
        }
        let party = crate::orders::party(world, (player, mask), &self.selected, target);
        let seen =
            target.and_then(|id| crate::orders::target(world, (player, mask), &self.selected, id));
        let order = crate::orders::decide(party, seen);
        let docks = self.selected.iter().any(|id| world.unit(*id).is_some_and(|u| u.class == DOCK));
        let ground = ground_under(world.map(), camera, (size, at), !rallying || docks);
        let point = click_point(world.map(), camera, size, at);
        if let Some(point) =
            point.or_else(|| target.and_then(|t| world.unit(t)).map(|u| (u.x, u.y)))
        {
            self.keep_click(crate::confirmations::Click::new(point, seen));
        }
        let at_target = target.and_then(|t| world.unit(t)).and_then(|unit| {
            let (x, y) = unit.tile();
            u16::try_from(x).ok().zip(u16::try_from(y).ok())
        });
        let shift = self.shift;
        let queue = |action| if shift { crate::orders::shifted(action) } else { action };
        match (order, target) {
            (Order::Nothing, _) => {}
            (Order::Rally { building }, _) => {
                // The unit under the cursor goes with the point (`+0x18`), which decides the
                // rally's goal (`game::rally`).
                if let Some(tile) = ground.or(at_target.filter(|_| !rallying)) {
                    let target = target.unwrap_or(game::command::NO_TARGET);
                    let target = crate::orders::rally_on(world, player, building, target);
                    // The message carries the exact point under the cursor (`param_1`,
                    // `param_2` into `EEMSetRallyGoal`), not its tile's centre: it goes first,
                    // as the panel's aimed rally sends it (`main::tell_click`).
                    let exact = point.map(|(x, y)| (x.to_bits(), y.to_bits()));
                    if let Some((x, y)) = exact.filter(|at| {
                        game::clicked_point::tile_of(*at) == Some(tile)
                            && game::clicked_point::off_centre(*at)
                    }) {
                        self.command(world, Action::ClickPoint { x, y });
                    }
                    self.issue(world, queue(Action::SetRally { building, tile, target }));
                }
            }
            (Order::PickUp { transport }, Some(unit)) => {
                self.issue(world, Action::Load { unit, transport });
            }
            (Order::WalkPoint, _) => {
                // The order maker sends the exact point the pick found (`param_1`, `param_2` of
                // 00403cf1 into the `EEMPathTo`), the tile's centre only when the pick fell back
                // to the tile (`PickMapPointAtScreen_0066326e`).
                if let Some((x, y)) = point.filter(|_| ground.is_some()) {
                    let walkers = self.selected.clone();
                    self.walk_group(world, &walkers, (x, y));
                } else if let Some(goal) = ground.or(at_target) {
                    self.walk_to(world, goal);
                }
            }
            (_, Some(unit)) => {
                if let Some(goal) = at_target {
                    self.order_each(world, (order, unit), goal);
                }
            }
            (_, None) => unreachable!("only a walk to the click needs no unit"),
        }
        // `Nothing` too: a building that sets no rally point, a wall for one, over the ground.
        let needs_no_unit =
            matches!(order, Order::WalkPoint | Order::Rally { .. } | Order::Nothing);
        assert!(target.is_some() || needs_no_unit, "an order on a unit has one");
        assert!(self.selected.len() <= SELECTED_MAX, "a bounded selection");
    }

    /// Whether a right click only sets a rally point, and if so the picker's flag: every
    /// selected unit is a building (unit class 2, `CountMembersOfUnitClass_005f65eb`) and the
    /// selection's kind mask is exactly the buildings' (00403cf1; `crate::orders::decide`'s
    /// first test), and the flag is up when every one is a Town Center, Capitol or Settlement.
    fn rallying(&self, world: &World<'_>, mask: u32) -> Option<bool> {
        let buildings = self.selected.iter().all(|id| {
            world.unit(*id).is_some_and(|u| u.alive && world.kind(u.owner, u.class).unit_class == 2)
        });
        if self.selected.is_empty() || !buildings || mask != crate::kinds::BUILDING {
            return None;
        }
        let flag = self
            .selected
            .iter()
            .all(|id| world.unit(*id).is_some_and(|u| RALLY_RESOURCE_OBJECTS.contains(&u.class)));
        assert_eq!(mask & crate::kinds::CITIZEN, 0, "no citizen among buildings");
        assert!(!self.selected.is_empty(), "a selection");
        Some(flag)
    }

    /// Gives the selection `order` on unit `target`: an order the original sends as one message
    /// on the selection as its members ([`crate::orders::on_list`]); a walk to the unit as one
    /// move on the selection to where it stands (`walk_group`; its exact point, as
    /// `IssueRightClickOrder` 00403cf1 sends a walk to a unit).
    fn order_each(
        &mut self,
        world: &mut World<'_>,
        (order, target): (crate::orders::Order, u32),
        goal: (u16, u16),
    ) {
        use crate::orders::Order;
        // An order the original's message runs on the selection's list goes to every member:
        // the simulation splits off those that cannot carry it out, as `Execute` does.
        if let Some(actions) = crate::orders::on_list(order, target, &self.selected, self.shift) {
            self.tell(world);
            for action in actions {
                self.issue(world, action);
            }
            return;
        }
        let point = world
            .unit(target)
            .map_or((f32::from(goal.0) + 0.5, f32::from(goal.1) + 0.5), |u| (u.x, u.y));
        let mut walkers = Vec::new();
        assert!(!matches!(order, Order::Board { .. } | Order::SmartFarmers { .. }), "listed");
        for id in self.selected.clone() {
            match crate::orders::action(world, order, id, target) {
                // Shift queues the order behind the unit's goal (`crate::orders::shifted`).
                Some(action) => {
                    let action = if self.shift { crate::orders::shifted(action) } else { action };
                    self.issue(world, action);
                }
                None => walkers.push(id),
            }
        }
        self.walk_group(world, &walkers, point);
        assert!(!self.watching, "a watcher gives no orders");
    }

    /// Keeps a right click's ring for the effects to make, unless a replay is watched; the
    /// effects take them each frame, so a bounded few wait.
    pub(crate) fn keep_click(&mut self, click: crate::confirmations::Click) {
        if self.watching || self.clicks.len() >= crate::confirmations::CLICKS_MAX {
            return;
        }
        self.clicks.push(click);
        assert!(self.clicks.len() <= crate::confirmations::CLICKS_MAX, "a bounded wait");
        assert!(!self.watching, "a watcher clicks no orders");
    }

    /// A right press on the minimap at map point `at` (`EEUIMiniMap::MouseRButtonDown` 0065e853,
    /// executed as the minimap action's flag 1 by 00403542; `notes/interface.md` 7.4): when every
    /// selected unit is a building (unit class 2, `EEGroup::CountMembersOfUnitClass_005f65eb`)
    /// and the kind mask is the buildings' alone, the first one's rally point goes there
    /// (`EEMSetRallyGoal`, 0x66), and otherwise the selection walks there in its formation
    /// (`EEMPathTo`, 0x4d, facing the point, "facing required" set, the formation byte clear),
    /// as a right click on the ground does. Shift appends either (the key state's bit 0), and
    /// Control lets the walkers fight on the way (bit 1).
    ///
    /// A point on no tile, past the map or in a corner of the grid outside its diamond, orders
    /// to the map's nearest tile (`RTSMap::TileAtPosition_005185ca`), but the walk still faces
    /// the point itself (00403542's `local_2c`).
    pub fn order_to(&mut self, world: &mut World<'_>, at: (f32, f32)) {
        self.selected.retain(|id| world.unit(*id).is_some_and(|u| u.alive));
        if self.selected.is_empty() || self.watching || !at.0.is_finite() || !at.1.is_finite() {
            return;
        }
        let last = world.map().side().saturating_sub(1);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "held to the map"
        )]
        let tile = |v: f32| u16::try_from((v.max(0.0) as u32).min(last)).ok();
        let held = crate::scroll::on_map(world.map(), at);
        let Some(goal) = tile(held.0).zip(tile(held.1)) else { return };
        // The minimap's order goes through `IssueRightClickOrder` with no unit, so its ring is
        // the ground's (00403542).
        self.keep_click(crate::confirmations::Click::new(held, None));
        // Every member of unit class 2 and the kind mask exactly the buildings', as a right
        // click's rally (00403542 makes the same two tests).
        let mask = crate::kinds::of_selection(world, &self.selected);
        if self.rallying(world, mask).is_some() {
            let building = self.selected[0];
            // The minimap names no unit (−1, 00403542).
            let target = game::command::NO_TARGET;
            let action = if self.shift {
                let order = game::command::Queued::Rally { tile: goal, target };
                Action::Queue { unit: building, order }
            } else {
                Action::SetRally { building, tile: goal, target }
            };
            self.issue(world, action);
            return;
        }
        // The minimap's move faces from the selection's bounds' centre to the point itself,
        // not its tile's centre, with "facing required" set and the formation byte clear
        // (00403542).
        let centre = self.selection_centre(world);
        let yaw = rts_engine::scalar::atan2(-(at.0 - centre.0), at.1 - centre.1);
        self.facing = Some(Facing { yaw, required: true, keep_formation: false });
        // The orders counted, not the selection's own commands that `tell` may send first.
        let first = self.orders;
        self.walk_to(world, goal);
        self.facing = None;
        let used = self.orders.wrapping_sub(first) as usize;
        assert!(used <= self.selected.len(), "a member each at most");
        assert!(u32::from(goal.0) <= last && u32::from(goal.1) <= last, "a tile on the map");
    }

    /// Walks every selected unit to `goal`'s centre as one move on the selection, queued with
    /// Shift (the minimap's 00403542 sends the tile's centre).
    fn walk_to(&mut self, world: &mut World<'_>, goal: (u16, u16)) {
        let point = (f32::from(goal.0) + 0.5, f32::from(goal.1) + 0.5);
        let walkers = self.selected.clone();
        self.walk_group(world, &walkers, point);
        assert!(!self.watching, "a watcher gives no orders");
    }

    /// The original's move on the selection (`EEMPathTo`, 0x4d) for `walkers`, in their order:
    /// one `Action::GroupMove` each, the first and the last marked, carrying `point`, the facing
    /// from the walkers' bounds to it (`UMArcTan2(−dx, dy)` from the box's centre, as the
    /// minimap's 00403542 computes it; a right click brings its own, `crate::command_drag`), the formation, Shift's queue bit, and the formation byte clear, as a
    /// right click sends it (`+0x1f` 0). The simulation runs it as the original does
    /// (`game::group_move`); over the original's protocol it goes as one selection and one move
    /// (`lockstep::original_guest_orders`). The original's selection holds at most
    /// `group_move::MEMBERS_MAX` units, so the rest are left out.
    fn walk_group(&mut self, world: &mut World<'_>, walkers: &[u32], point: (f32, f32)) {
        use game::group_move::{FIRST, FORMATION, LAST, MEMBERS_MAX, QUEUED};
        // The selection goes before the move, so the world's selection, whose order the move
        // takes (`game::selection_order`), holds it, as the original's messages do.
        self.tell(world);
        let walkers = &walkers[..walkers.len().min(MEMBERS_MAX)];
        let positions: Vec<(f32, f32)> =
            walkers.iter().filter_map(|id| world.unit(*id)).map(|u| (u.x, u.y)).collect();
        let Some(&(x0, y0)) = positions.first() else { return };
        let (mut low, mut high) = ((x0, y0), (x0, y0));
        for &(x, y) in &positions {
            (low.0, low.1, high.0, high.1) =
                (low.0.min(x), low.1.min(y), high.0.max(x), high.1.max(y));
        }
        let centre = ((low.0 + high.0) / 2.0, (low.1 + high.1) / 2.0);
        // A right click brings the world control's facing (`crate::command_drag`); the minimap's
        // order and the port's own moves work it out from the walkers' bounds.
        let facing = self.facing;
        let yaw = facing.map_or_else(
            || rts_engine::scalar::atan2(-(point.0 - centre.0), point.1 - centre.1),
            |facing| facing.yaw,
        );
        let mut settings = self.formation & FORMATION;
        if self.shift {
            settings |= QUEUED;
        }
        if facing.is_some_and(|facing| facing.keep_formation) {
            settings |= game::group_move::KEEP_FORMATION;
        }
        // Control (the key state's bit 1) clears the move's no-engage byte (`+0x1c`), in every
        // `EEMPathTo` the right click (00403cf1) and the minimap (00403542) build: the members
        // fight what they meet on the way (`AttackMoveEnabled`).
        let engage = if self.control { game::group_move::ENGAGE } else { 0 };
        let last = walkers.len() - 1;
        for (at, &unit) in walkers.iter().enumerate() {
            let mut member = settings;
            if at == 0 {
                member |= FIRST;
            }
            if at == last {
                member |= LAST;
            }
            let (x, y, yaw) = (point.0.to_bits(), point.1.to_bits(), yaw.to_bits());
            let mut settings = u16::from(member) | engage;
            if facing.is_some_and(|facing| facing.required) {
                settings |= game::group_move::FACING_REQUIRED;
            }
            self.issue(world, Action::GroupMove { unit, x, y, yaw, settings });
        }
        assert!(yaw.is_finite(), "a facing");
        assert!(self.formation < 8, "one of the eight formations");
        assert!(walkers.len() <= MEMBERS_MAX, "no more than the original's selection");
    }

    /// Sends the messages the world's ticks sent as the local player's input
    /// (`game::local_input`: a granary's replant, laid or finished) as the person's own orders,
    /// as the original hands them to `ProcessLocalUserInput`: to the host in a networked game,
    /// for the next tick otherwise. A watcher sends none; the recording it plays has them.
    /// Returns how many were sent.
    pub fn send_local_inputs(&mut self, world: &mut World<'_>) -> u32 {
        let inputs = world.take_local_inputs();
        if self.watching {
            return 0;
        }
        // Not the person's order: no acknowledgement counts it (`Selection::issue` would).
        let orders = self.orders;
        for action in inputs.actions() {
            self.issue(world, action);
        }
        self.orders = orders;
        assert!(world.take_local_inputs().is_empty(), "sending posts nothing");
        assert_eq!(self.orders, orders, "no acknowledgement");
        inputs.len()
    }

    /// Submits one order for the current tick and counts it for the acknowledgement sounds. A
    /// command the simulation rejects (a building told to walk, say) is ignored, as the original
    /// ignores orders a unit cannot follow.
    fn issue(&mut self, world: &mut World<'_>, action: Action) {
        let (tick, player, sequence) = (world.tick(), self.player, self.sequence);
        assert!(!self.watching, "a watcher gives no orders");
        if let Some(outbox) = self.outbox.as_mut() {
            outbox.push(action);
        } else {
            let _ = world.submit(Command { tick, player, sequence, action });
        }
        self.sequence = self.sequence.wrapping_add(1);
        self.orders = self.orders.wrapping_add(1);
        assert_ne!(self.sequence, sequence, "each order its own number");
        assert_eq!(world.tick(), tick, "submitting never steps the world");
    }

    /// The command panel's unit (`GetPanelUnit_006518bb`): the first selected unit with hit
    /// points other than 0, or the last when none has any (a building builders left at 0). With nothing selected the original answers the panel unit (`+0x9dc`), the one
    /// looked at, which has no commands: that is [`Selection::inspected`], drawn by the unit
    /// information alone. A selection all dead, which the original's answers with its last unit,
    /// answers none: the sweep empties it before the next frame.
    pub fn panel_unit(&self, world: &World<'_>) -> Option<u32> {
        let selected = || self.selected.iter().filter_map(|id| world.unit(*id));
        let own = || selected().filter(|u| u.alive && u.owner == self.player);
        let unit = own().find(|u| u.signed_hit_points() != 0).or_else(|| own().last())?;
        assert!(self.selected.contains(&unit.id), "a selected unit");
        assert!(unit.alive, "a living unit");
        Some(unit.id)
    }

    /// The box a left-button drag spans now, `(left, top, right, bottom)` in pixels: from where
    /// the button went down to the pointer, once it has moved further than a click.
    pub fn drag_box(&self) -> Option<(i32, i32, i32, i32)> {
        let (sx, sy) = self.pressed?;
        let (px, py) = self.pointer;
        if !self.dragging && !crate::presses::dragged((sx, sy), (px, py)) {
            return None;
        }
        let spanned = (sx.min(px), sy.min(py), sx.max(px), sy.max(py));
        assert!(spanned.0 <= spanned.2 && spanned.1 <= spanned.3, "an upright box");
        assert!(self.dragging || spanned != (sx, sy, sx, sy), "a drag has moved");
        Some(spanned)
    }

    /// Draws the drag's box (`drag_box`) as the original's eight lines ([`drag_lines`]), over the
    /// scene and under the panels (`EEUICSelectUnits::DrawPolygons` 00643274). Returns the
    /// pixels drawn.
    pub fn draw_drag_box(&self, size: (u32, u32), pixels: &mut Canvas<'_>) -> u32 {
        let Some(span) = self.drag_box() else { return 0 };
        assert_eq!(pixels.len(), (size.0 * size.1) as usize, "a whole frame");
        let mut drawn = 0u32;
        for (segment, colour) in drag_lines(span) {
            drawn += line(pixels, size, segment, colour);
        }
        assert!(drawn <= 8 * 4097, "eight bounded lines");
        drawn
    }

    /// Learns which units the person holds a fog image of, from the memory as it now stands
    /// (`crate::scene::Remembered::all`): a click no longer views them. Returns how many.
    pub fn remember(&mut self, memory: &[game::remembered::Remembered]) -> usize {
        self.remembered_from = None;
        self.remembered = remembered_ids(memory, self.player);
        if self.inspected.is_some_and(|id| self.remembered.contains(&id)) {
            // What the person was looking at fell into the fog: its image is what is drawn.
            self.inspected = None;
        }
        assert!(self.remembered.len() <= memory.len(), "an id per entry at most");
        assert!(self.inspected.is_none_or(|id| !self.remembered.contains(&id)));
        self.remembered.len()
    }

    /// [`Selection::remember`] when `memory` has changed since it was last taken or the person's
    /// player is another (`crate::scene::Remembered::version`); else nothing to redo. Returns
    /// how many units the person holds a fog image of.
    pub fn remember_changed(&mut self, memory: &crate::scene::Remembered) -> usize {
        let from = (memory.version(), self.player);
        if self.remembered_from != Some(from) {
            self.remember(memory.all());
            self.remembered_from = Some(from);
        } else if self.inspected.is_some_and(|id| self.remembered.contains(&id)) {
            // Inspected since (`select_asked`) though only its fog image is held: as `remember`.
            self.inspected = None;
        }
        assert_eq!(self.remembered_from, Some(from), "taken from this memory");
        assert!(self.remembered.len() <= memory.all().len(), "an id per entry at most");
        self.remembered.len()
    }

    /// The units the status box and the rings show: the selection, or with nothing of the
    /// person's selected, the other player's unit being inspected.
    pub fn shown(&self) -> &[u32] {
        let shown = match (&self.inspected, self.selected.is_empty()) {
            (Some(id), true) => core::slice::from_ref(id),
            _ => &self.selected,
        };
        assert!(shown.len() <= SELECTED_MAX, "a bounded selection");
        assert!(self.inspected.is_none() || shown.len() <= 1 || !self.selected.is_empty());
        shown
    }

    /// What a click at `at` points at: the tile under it and the nearest unit there.
    pub fn under(
        &self,
        world: &World<'_>,
        camera: &Camera,
        size: (u32, u32),
        at: (i32, i32),
    ) -> (Option<(u16, u16)>, Option<u32>) {
        let person = self.person(world, false);
        let asked = Under {
            world: (world.tick(), world.map().stamps(), world.units().len()),
            camera: *camera,
            size,
            at,
            person,
        };
        if let Some((kept, found)) = self.under_kept.get()
            && kept == asked
        {
            return found;
        }
        let tile = ground_under(world.map(), camera, (size, at), true);
        let unit = nearest_unit(world, (camera, size), at, person, |_| true);
        self.under_kept.set(Some((asked, (tile, unit))));
        assert!(tile.is_none_or(
            |(x, y)| u32::from(x) < world.map().side() && u32::from(y) < world.map().side()
        ));
        assert!(unit.is_none_or(|u| world.unit(u).is_some()), "a unit of the world");
        (tile, unit)
    }

    /// Where the mouse was last seen over the frame.
    pub fn pointer(&self) -> (i32, i32) {
        assert!(self.selected.len() <= SELECTED_MAX, "a bounded selection");
        assert!(self.pointer.0 > -(1 << 20) && self.pointer.1 > -(1 << 20), "near the frame");
        self.pointer
    }

    /// Whether Shift is held.
    pub fn shift(&self) -> bool {
        assert!(self.selected.len() <= SELECTED_MAX, "a bounded selection");
        assert!(self.player > 0, "the person's slot, never the world's");
        self.shift
    }

    /// Whether Control is held.
    pub fn control(&self) -> bool {
        assert!(self.selected.len() <= SELECTED_MAX, "a bounded selection");
        assert!(self.player > 0, "the person's slot, never the world's");
        self.control
    }

    /// A click on the icon bar (`crate::icon_bar::Click`) for the unit at icon `index`: one
    /// unit selected alone, the selection's units of one class kept, a unit collected for a
    /// Shift selection, or a unit taken out.
    pub fn icon_clicked(&mut self, click: crate::icon_bar::Click, index: u32, world: &World<'_>) {
        use crate::icon_bar::Click;
        let before = self.selected.len();
        match click {
            Click::Select(unit) => self.selected = vec![unit],
            Click::SelectClass(class) => {
                let same = |id: &u32| world.unit(*id).is_some_and(|u| u.class == class);
                self.selected.retain(same);
            }
            Click::Collect(unit) => {
                if !self.collected.iter().any(|(id, _)| *id == unit) {
                    self.collected.push((unit, index));
                }
            }
            Click::Remove(unit) => self.selected.retain(|id| *id != unit),
        }
        assert!(self.selected.len() <= before.max(1), "a click never adds units");
        assert!(self.collected.len() <= SELECTED_MAX, "collected from the selection");
    }

    /// Once Shift is let go, the units collected on the icon bar become the selection
    /// (`EEMSelectTheseUnits`, 0x96, from `EEUICUnitIconBar::MouseMove` 006447d9).
    pub fn release_collected(&mut self) {
        if self.shift || self.collected.is_empty() {
            return;
        }
        self.selected = self.collected.iter().map(|(id, _)| *id).collect();
        self.collected.clear();
        assert!(self.collected.is_empty(), "sent and cleared");
        assert!(!self.selected.is_empty(), "the units collected");
    }

    /// A left click on saved group `group`'s button (`EEUIBSavedGroup::MouseLButtonUp`
    /// 0063f85e): with Shift the group joins the selection (`EEMSavedGroupAddSelection`, 0x82);
    /// otherwise a button with no group makes one of the selection (`EEMSavedGroupCreate`,
    /// 0x83) and one with a group selects it (`EEMSavedGroupSelect`, 0x84, its camera byte
    /// clear, so the camera stays).
    pub fn group_button(&mut self, group: usize, world: &World<'_>) {
        assert!(group < self.groups.len(), "a button's group");
        let player = self.player;
        let valid = |id: &u32| {
            world.unit(*id).is_some_and(|u| u.alive && u.hit_points > 0 && u.owner == player)
        };
        self.groups[group].retain(valid);
        // `EEUIBSavedGroup::MouseLButtonUp` (0063f85e): Shift, add (0x82); a button with no
        // group, create (0x83); else select (0x84) with the camera flag clear.
        let number = u32::try_from(group).expect("a button's group");
        if self.shift {
            self.gestures.push((0x82, number));
            add_group(&mut self.selected, &self.groups[group]);
        } else if self.groups[group].is_empty() {
            self.gestures.push((0x83, number));
            self.save_group(group, world);
        } else {
            self.gestures.push((0x84, number));
            self.recall(group, world);
        }
        assert!(self.groups[group].len() <= SELECTED_MAX, "a bounded group");
        assert!(self.selected.len() <= SELECTED_MAX, "a bounded selection");
    }

    /// A right click on saved group `group`'s button: a set group is emptied
    /// (`EEUIBSavedGroup::MouseRButtonUp` 0063f945 sends `EEMSavedGroupClear`, 0x93, only when
    /// the button shows a group).
    pub fn clear_group(&mut self, group: usize) {
        assert!(group < self.groups.len(), "a button's group");
        if !self.groups[group].is_empty() {
            let number = u32::try_from(group).expect("a button's group");
            self.gestures.push((0x93, number));
        }
        self.groups[group].clear();
        assert!(self.groups[group].is_empty(), "cleared");
    }

    /// The class of saved group `group`'s leader, its first member still the person's and
    /// alive, whose picture its button shows (`FUN_0063f9c6`, `GetGroupLeader_004039d7`).
    pub fn group_leader(&self, group: usize, world: &World<'_>) -> Option<u16> {
        assert!(group < self.groups.len(), "a button's group");
        let player = self.player;
        let leader = self.groups[group]
            .iter()
            .filter_map(|id| world.unit(*id))
            .find(|u| u.alive && u.hit_points > 0 && u.owner == player);
        assert!(leader.is_none_or(|u| u.owner == player), "the person's own");
        leader.map(|u| u.class)
    }

    /// A unit-selection hot key (`EEUIEHKUnitSelection::ProcessEvent` 005d8bf0,
    /// `notes/interface.md` 9): among the person's living units on the map that `matches` takes
    /// (one inside a building or a transport is on no tile, `+0x14`, and is passed over), the one
    /// with the lowest id above every selected match's, else the lowest unselected match, else
    /// the lowest selected one. Without `add` it becomes the whole selection and the camera
    /// centres on it (returned); with `add` (Shift) it joins the selection and the camera stays.
    /// The key ends a look at another's unit first (`SetViewedUnit(0, 1)`), found or not.
    pub fn cycle(
        &mut self,
        world: &World<'_>,
        matches: impl Fn(&game::units::Unit) -> bool,
        add: bool,
    ) -> Option<(f32, f32)> {
        let player = self.player;
        self.inspected = None;
        let mine = |u: &&game::units::Unit| {
            u.alive && u.hit_points > 0 && !u.held && u.owner == player && matches(u)
        };
        let (chosen, unchosen): (Vec<&game::units::Unit>, Vec<&game::units::Unit>) =
            world.units().iter().filter(mine).partition(|u| self.selected.contains(&u.id));
        let after = chosen.iter().map(|u| u.id).max();
        let next = after.and_then(|a| unchosen.iter().filter(|u| u.id > a).min_by_key(|u| u.id));
        let lowest = || unchosen.iter().min_by_key(|u| u.id);
        let pick = next.or_else(lowest).or_else(|| chosen.iter().min_by_key(|u| u.id))?;
        let (id, at) = (pick.id, (pick.x, pick.y));
        // Row 20 rises once the hot key has found its units (005d8bf0, `FUN_0055dbcf(0x14, 1)`).
        self.statistics.cycled();
        assert_eq!(pick.owner, player, "the person's own unit");
        if add {
            if !self.selected.contains(&id) && self.selected.len() < SELECTED_MAX {
                self.selected.push(id);
            }
            assert!(self.selected.contains(&id) || self.selected.len() == SELECTED_MAX);
            return None;
        }
        self.selected.clear();
        self.selected.push(id);
        assert_eq!(self.selected.len(), 1, "one unit selected");
        Some(at)
    }

    /// The airplane `id` an airplane key found (`crate::aircraft_keys`): with `add` it joins
    /// the selection (0x76, never leaving it), else it becomes the selection (0x48). The camera
    /// stays.
    pub fn take_airplane(&mut self, world: &World<'_>, id: u32, add: bool) {
        let player = self.player;
        assert!(world.unit(id).is_some_and(|u| u.owner == player), "the person's own airplane");
        self.inspected = None;
        crate::lasso::click(&mut self.selected, Some(id), add, false);
        assert!(self.selected.contains(&id) || self.selected.len() == SELECTED_MAX, "taken");
    }

    /// An idle citizen for the Tab key and the idle citizen button: a unit of unit class 6 or 22
    /// (citizen, fishing boat) whose action is Idle (5000) or WaitForOpenPosition (4026), a
    /// gatherer with no place at its resource (005d8bf0). One at work has another action,
    /// though the port's `order` reads idle for it.
    pub fn idle_citizen(world: &World<'_>, unit: &game::units::Unit) -> bool {
        let class = world.kind(unit.owner, unit.class);
        let citizen = matches!(class.unit_class, 6 | 22);
        let waits = unit.action == WAIT_FOR_OPEN_POSITION;
        assert!(world.unit(unit.id).is_some(), "a unit of the world");
        assert!(usize::from(unit.owner) < game::world::PLAYER_COUNT_MAX, "a player's unit");
        citizen && (waits || stands_idle(unit))
    }

    /// An idle military unit for the comma key: no citizen or fishing boat, of a speed above 0
    /// (`_DAT_00824e64`), whose action is Idle (5000).
    pub fn idle_military(world: &World<'_>, unit: &game::units::Unit) -> bool {
        let class = world.kind(unit.owner, unit.class);
        let military = !matches!(class.unit_class, 6 | 22) && class.maximum_velocity > 0.0;
        assert!(world.unit(unit.id).is_some(), "a unit of the world");
        assert!(class.maximum_velocity.is_finite(), "a speed");
        military && stands_idle(unit)
    }

    /// The rings round the selected units, and the inspected one (`view::rings`, of the units
    /// listed in `008d2d14` and the trees in `008d2d24`), and while a box is dragged round the
    /// units it holds ([`Self::boxed_now`]): each living one of a class with a selection size,
    /// where it is drawn, turned as it is. A tree's stands where the tree is scattered to. None
    /// without a running world.
    pub fn rings(&self, world: Option<&World<'_>>, camera: &Camera) -> Vec<view::rings::Ring> {
        use view::rings::Ring;
        let Some(world) = world else { return Vec::new() };
        let boxed = self.boxed_now(world, (camera, crate::display::frame()));
        let ids = self.shown().iter().chain(boxed.iter().filter(|id| !self.shown().contains(id)));
        // A selected unit aboard stands at -10000 in the original, where no frame draws it.
        let standing =
            ids.filter_map(|id| world.unit(*id)).filter(|u| crate::picker::stands(world, u));
        let rings: Vec<Ring> = standing.filter_map(|unit| self.ring_of(world, unit)).collect();
        assert!(rings.len() <= SELECTED_MAX + boxed.len(), "a ring a unit at most");
        assert!(rings.iter().all(|r| r.place.iter().all(|p| p.is_finite())), "on the map");
        rings
    }

    /// The ring of one unit, if its class has a selection size.
    pub fn ring_of(
        &self,
        world: &World<'_>,
        unit: &game::units::Unit,
    ) -> Option<view::rings::Ring> {
        use view::rings::{Kind, Ring};
        let size = self.ring_sizes.get(&unit.class).copied().filter(|s| *s > 0.0)?;
        let class = world.class(unit.class)?;
        let (rotation, lift) = crate::focus_points::stance(world, unit);
        let (kind, rotation, (x, y)) = if class.resource_type == crate::shadows::TREE {
            let side = class.tile_size;
            let corner = crate::shadows::corner((unit.x, unit.y), side);
            (Kind::Tree, LEVEL, view::shadow::plain_place(corner, side, unit.id))
        } else if game::flight::flies(class.unit_class) {
            (Kind::Flying, rotation, (unit.x, unit.y))
        } else {
            (Kind::Ground, rotation, (unit.x, unit.y))
        };
        let z = world.map().height_at(x, y).unwrap_or(0.0) + lift;
        assert!(size > 0.0, "a ring with a size");
        assert!(z.is_finite(), "a height on the map");
        Some(Ring { place: [x, y, z], rotation, size, kind })
    }
}

/// The rotation of what is not turned.
const LEVEL: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

/// A line's two end points, in pixels.
pub type Segment = ((f32, f32), (f32, f32));

/// The drag box's lines as `EEUICSelectUnits::DrawPolygons` (00643274) lays them out, each a
/// segment and its colour, for a box `(left, top, right, bottom)`. The control holds eight
/// `GELine`s (`EEUICSelectUnits` 00642f2e): the first four are black (`00942590`, three zero
/// floats) and the last four white (`009425a0`, three ones). The black four are the box one
/// pixel down and to the right, as a shadow, but for the bottom side, which stays on the
/// bottom row; the white four are the box itself with the top side one pixel longer, and the
/// bottom side one row up. The rasterizer draws them as line primitives (the call's flag 8,
/// slot 20 of the display's vtable); `CopyData` 00643114 has ordered the corners (left before
/// right, the bottom `+0xa0` at least the top `+0xac`).
pub fn drag_lines((left, top, right, bottom): (i32, i32, i32, i32)) -> [(Segment, u32); 8] {
    assert!(left <= right && top <= bottom, "an upright box");
    #[allow(clippy::cast_precision_loss, reason = "pixels")]
    let [l, t, r, b] = [left, top, right, bottom].map(|v| v as f32);
    const BLACK: u32 = 0x0000_0000;
    const WHITE: u32 = 0x00ff_ffff;
    let lines = [
        (((l + 1.0, t + 1.0), (r + 1.0, t + 1.0)), BLACK),
        (((l + 1.0, t + 1.0), (l + 1.0, b + 1.0)), BLACK),
        (((l + 1.0, b), (r + 1.0, b)), BLACK),
        (((r + 1.0, t + 1.0), (r + 1.0, b + 1.0)), BLACK),
        (((l, t), (r + 1.0, t)), WHITE),
        (((l, t), (l, b)), WHITE),
        (((l, b - 1.0), (r, b - 1.0)), WHITE),
        (((r, t), (r, b)), WHITE),
    ];
    assert!(lines[..4].iter().all(|(_, c)| *c == BLACK), "the first four are the shadow");
    assert!(lines[4..].iter().all(|(_, c)| *c == WHITE), "the last four are white");
    lines
}

/// Draws a line from `from` to `to` on screen, one pixel wide, clipped to the frame; with a GPU,
/// each of its pixels a one-pixel quad.
pub fn line(
    pixels: &mut Canvas<'_>,
    size: (u32, u32),
    (from, to): ((f32, f32), (f32, f32)),
    colour: u32,
) -> u32 {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a short segment")]
    let steps = (dx.abs().max(dy.abs()).ceil() as u32).clamp(1, 4096);
    let mut drawn = 0u32;
    for k in 0..=steps {
        #[allow(clippy::cast_precision_loss, reason = "a few steps")]
        let t = k as f32 / steps as f32;
        #[allow(clippy::cast_possible_truncation, reason = "checked on screen")]
        let (x, y) = ((from.0 + dx * t) as i32, (from.1 + dy * t) as i32);
        if x >= 0 && y >= 0 && (x as u32) < size.0 && (y as u32) < size.1 {
            #[allow(clippy::cast_sign_loss, reason = "checked on screen")]
            let (x, y) = (x as u32, y as u32);
            match pixels.quads.as_deref_mut() {
                Some(quads) => {
                    let pixels = [x, y, x + 1, y + 1];
                    quads.record(Primitive::Rectangle { pixels, colour, alpha: 255 });
                }
                None => pixels[(y * size.0 + x) as usize] = colour,
            }
            drawn += 1;
        }
    }
    assert!(drawn <= steps + 1, "a pixel a step at most");
    assert_eq!(colour >> 24, 0, "a colour without alpha");
    assert!(steps >= 1, "a segment has a step");
    drawn
}

/// Whether a unit's action is Idle (5000); one no script drives (action 0) is idle by its order.
fn stands_idle(unit: &game::units::Unit) -> bool {
    let unscripted = unit.action == 0 && unit.order == game::units::Order::Idle;
    let idle = unit.action == game::behavior::action::IDLE || unscripted;
    assert!(!unscripted || idle, "by its order");
    assert!(!idle || unit.action == 0 || unit.action == 5000, "no other action");
    idle
}

/// Adds `group`'s units to `selected` that are not in it yet, up to [`SELECTED_MAX`]
/// (`EEMSavedGroupAddSelection::Execute` 004bc2bd adds each member the selection lacks).
fn add_group(selected: &mut Vec<u32>, group: &[u32]) {
    let before = selected.len();
    for id in group {
        if selected.len() == SELECTED_MAX {
            break;
        }
        if !selected.contains(id) {
            selected.push(*id);
        }
    }
    assert!(selected.len() >= before, "adding never takes away");
    assert!(selected.len() <= before + group.len(), "at most the group's units");
    assert!(selected.len() <= SELECTED_MAX, "a bounded selection");
}

/// Whether a press at `now` is the second of a double press, `last` being when the button or key
/// last went down: closer than `within`. A double press forgets the time, so a third starts
/// again (`ISMouseButton::CheckForDoublePress` 1004c97f, `ISKey::CheckForDoublePress` 1004aa8f).
fn double_press(
    last: &mut Option<std::time::Instant>,
    now: std::time::Instant,
    within: std::time::Duration,
) -> bool {
    let double = last.is_some_and(|at| now.saturating_duration_since(at) < within);
    *last = (!double).then_some(now);
    assert!(within > std::time::Duration::ZERO, "a time to press again in");
    assert_eq!(last.is_none(), double, "a double press forgets the first");
    double
}

/// Health bars' colours (`notes/rendering.md` 10.4): the health left pure green, the rhombus
/// `00912d58` coloured from `00912cb8` = (0, 1, 0), and the rest pure red, `00912d5c` from
/// `00912ca8` = (1, 0, 0), both set by static initializers (00509bb5, 00509be5).
const HEALTH_COLOUR: u32 = 0x0000_ff00;
const LOST_COLOUR: u32 = 0x00ff_0000;
/// The second bar's colours: dark blue (0, 0, 0.7) over white (`00912c78` from 00509c75,
/// `00912c68` = (1, 1, 1) from 00509ca7; `FUN_0050b41f` passes them to `FUN_00509fdd`), each
/// channel a byte as the rhombus's colour converts it **[likely: truncated]**.
const MANA_COLOUR: u32 = 0x0000_00b2;
const NO_MANA_COLOUR: u32 = 0x00ff_ffff;
/// The shading `FUN_00509fdd` puts in one corner of each part of a status bar: `00912c88` =
/// (0.9, 0.9, 0.9) (`_DAT_00825530`, static initializer 00509c45), truncated to bytes.
const SHADE_COLOUR: u32 = 0x00e5_e5e5;
/// The share of each part of a status bar its first rhombus takes (`_DAT_0082c420`, 0.75).
const SHADED_SHARE: f32 = 0.75;

/// Where the point `height` up the middle of a model stands when the model stands over
/// `ground` by `stance`: its turn, row by row, and its lift (`crate::focus_points::stance`).
fn bar_place(ground: [f32; 3], (turn, lift): &([f32; 9], f32), height: f32) -> [f32; 3] {
    assert!(height.is_finite() && lift.is_finite(), "a point on numbers");
    let place = [
        ground[0] + turn[2] * height,
        ground[1] + turn[5] * height,
        ground[2] + lift + turn[8] * height,
    ];
    assert!(place.iter().all(|v| v.is_finite()), "a place on numbers");
    place
}

const _: () = assert!(SHADE_COLOUR == 0xe5 * 0x01_0101 && MANA_COLOUR == 0xb2);
/// How high above the ground a bar's point stands, in tiles, for a class whose model is not
/// loaded **[guess]**.
const BAR_HEIGHT_TILES: f32 = 1.5;

/// A health bar's size on a `width × height` screen (`FUN_0050bc0b`, constants from the
/// user's `Empire Earth.exe`): wide `width × 24 / 1024` rounded down, at least 24; high
/// `height × 2 / 768`, at least 2; raised `height × 5 / 768`, at least 5, above its point.
fn bar_size((width, height): (u32, u32)) -> (u32, f32, f32) {
    #[allow(clippy::cast_precision_loss, reason = "screen sizes")]
    let (w, h) = (width as f32, height as f32);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a few pixels")]
    let wide = ((w * (1.0 / 1024.0) * 24.0) as u32).max(24);
    let high = (h * (1.0 / 768.0) * 2.0).max(2.0);
    let raised = (h * (1.0 / 768.0) * 5.0).max(5.0);
    assert!(wide >= 24 && high >= 2.0 && raised >= 5.0, "the minimums");
    assert!(raised > high, "the bar stands clear of its point");
    (wide, high, raised)
}

impl Selection {
    /// Draws the bars over each selected living unit and each the box being dragged holds
    /// ([`Self::boxed_now`]), then over the single unit `hovered`
    /// under the mouse (`DrawHealthBars_0050bc0b`): a complex unit's shaded status bars, its
    /// mana and its health (`FUN_0050b41f`, [`shaded_bar`]); a tree's plain health bar
    /// (`FUN_0050af9b`), centred above its point, the health left from the left in one colour,
    /// the rest in another. The hovered unit's are its render record's when
    /// `FillRenderRecord_00502622` keeps it in `DAT_00912530`: a complex unit the person has not
    /// selected, drawn after the selection's; the simple unit's slot `DAT_00912534` is cleared
    /// every frame (00500d10) and never set, so a hovered simple unit shows none.
    pub fn health_bars(
        &self,
        world: &World<'_>,
        camera: &Camera,
        (size, hovered): ((u32, u32), Option<u32>),
        pixels: &mut Canvas<'_>,
    ) {
        assert_eq!(pixels.len(), (size.0 * size.1) as usize, "a whole frame");
        let boxed = self.boxed_now(world, (camera, size));
        let ids = self.selected.iter().chain(boxed.iter().filter(|id| !self.selected.contains(id)));
        // As the rings, none for a unit aboard ([`Selection::rings`]).
        for unit in ids.filter_map(|id| world.unit(*id)).filter(|u| u.alive && !u.held) {
            self.unit_bars(world, (camera, size), unit, pixels);
        }
        if let Some(unit) = self.hovered_record(world, hovered) {
            self.unit_bars(world, (camera, size), unit, pixels);
        }
        assert!(self.selected.len() <= SELECTED_MAX);
        assert!(size.0 > 0 && size.1 > 0, "a frame");
    }

    /// The unit `hovered` under the mouse when the frame keeps its render record as the
    /// hovered one (`DAT_00912530`, `FillRenderRecord_00502622`): a living complex unit in
    /// sight that the person has not selected.
    pub fn hovered_record<'w>(
        &self,
        world: &'w World<'_>,
        hovered: Option<u32>,
    ) -> Option<&'w game::units::Unit> {
        let unit = hovered
            .filter(|id| !self.selected.contains(id))
            .and_then(|id| world.unit(id))
            .filter(|u| u.alive && in_sight(world, self.player, u))
            .filter(|u| world.class(u.class).is_some_and(|c| game::units::is_complex(c, u.class)));
        assert!(unit.is_none_or(|u| !self.selected.contains(&u.id)), "not selected");
        assert!(unit.is_none_or(|u| u.alive), "a living unit");
        unit
    }

    /// The pixel a unit's status bars stand on ([`Self::bar_stand`]), projected.
    pub fn bar_point(
        &self,
        world: &World<'_>,
        (camera, size): (&Camera, (u32, u32)),
        unit: &game::units::Unit,
    ) -> Option<(f32, f32)> {
        let point = camera.project(self.bar_stand(world, unit), size.0, size.1);
        assert!(size.0 > 0 && size.1 > 0, "a frame");
        assert!(point.is_none_or(|(x, y)| x.is_finite() && y.is_finite()), "a pixel");
        point
    }

    /// Where a unit's status bars stand: its model's point carried through the place the unit is
    /// drawn with (`DrawStackedUnitBars_00509fdd`, the record's transformation), so a flier's
    /// bars stand over it in the air and a site's rise with its walls.
    fn bar_stand(&self, world: &World<'_>, unit: &game::units::Unit) -> [f32; 3] {
        let lift = self.bar_heights.get(&unit.class).copied().unwrap_or(BAR_HEIGHT_TILES);
        assert!(lift.is_finite(), "a bar at some height");
        let ground = world.map().height_at(unit.x, unit.y).unwrap_or(0.0);
        let risen = crate::scene::risen(world, unit);
        let stance = crate::focus_points::stance(world, unit);
        let place = bar_place([unit.x, unit.y, ground], &stance, lift * risen);
        assert!(place.iter().all(|v| v.is_finite()), "a point on the map");
        place
    }

    /// The health of the units aboard `unit` as shares of their owners' maxima, which follow
    /// its own in the record's list (`+0x5c`, `FillRenderRecord_00502622`): none unless the person owns
    /// it or is at peace with its owner. Each is a bar of its own, a row above the last
    /// (`DrawUnitStatusBars_0050b41f`).
    pub fn passengers_health(&self, world: &World<'_>, unit: &game::units::Unit) -> Vec<f32> {
        let friendly = unit.owner == self.player || !world.at_war(unit.owner, self.player);
        if !friendly || world.class(unit.class).is_none_or(|c| c.transport_capacity == 0) {
            return Vec::new();
        }
        let aboard = game::transport::Ferry::Carried { transport: unit.id };
        let share = |u: &game::units::Unit| {
            let most = world.kind(u.owner, u.class).hit_points.max(1);
            #[allow(clippy::cast_precision_loss, reason = "hit points")]
            let share = u.hit_points as f32 / most as f32;
            share.clamp(0.0, 1.0)
        };
        let riders = world.living().filter(|u| u.ferry == aboard);
        let shares: Vec<f32> = riders.map(share).collect();
        assert!(shares.len() <= world.aboard(unit.id).0 as usize, "its own passengers");
        assert!(shares.iter().all(|s| (0.0..=1.0).contains(s)), "shares");
        shares
    }

    /// One unit's bars, as [`Self::health_bars`] draws them.
    fn unit_bars(
        &self,
        world: &World<'_>,
        (camera, size): (&Camera, (u32, u32)),
        unit: &game::units::Unit,
        pixels: &mut Canvas<'_>,
    ) {
        if let Some(bars) = self.bars_of(world, unit) {
            bars.draw((camera, size, size), pixels);
        }
        assert!(size.0 > 0 && size.1 > 0, "a frame");
        assert!(unit.alive, "a living unit's");
    }

    /// The bars `unit` shows while it is selected; none for a class without hit points, nor for
    /// a mine, a bush or a rock, whose record goes among the units' (`008d2d14`) with no mana
    /// and no health listed (`FillRenderRecord_00502622`): a ring and no bar.
    pub fn bars_of(&self, world: &World<'_>, unit: &game::units::Unit) -> Option<UnitBars> {
        let class = world.class(unit.class)?;
        let complex = game::units::is_complex(class, unit.class);
        let tree = class.resource_type == crate::shadows::TREE;
        if class.hit_points == 0 || !(complex || tree) {
            return None;
        }
        // Over the owner's maximum, with its techs and civilization (the unit's `+0x34`, at
        // `+0x144`: `FillRenderRecord_00502622`), not the class's as the tables give it.
        let kind = world.kind(unit.owner, unit.class);
        #[allow(clippy::cast_precision_loss, reason = "hit points")]
        let health = (unit.hit_points as f32 / kind.hit_points.max(1) as f32).clamp(0.0, 1.0);
        // A complex unit's status bars (`FUN_0050b41f`): a unit whose class regains mana
        // shows it at row 0 and its health a row up (the record's `+0x100`, set from the
        // class's `+0x57c` and the unit's `+0x2d0`), each shaded (`FUN_00509fdd`).
        let regains = complex && kind.mana_regeneration != 0 && kind.mana_maximum > 0;
        let mana = regains.then(|| {
            #[allow(clippy::cast_precision_loss, reason = "mana")]
            let share = unit.mana as f32 / kind.mana_maximum as f32;
            share.clamp(0.0, 1.0)
        });
        let mut shares = vec![health];
        if complex {
            shares.extend(self.passengers_health(world, unit));
        }
        let bars = UnitBars { place: self.bar_stand(world, unit), mana, shares, plain: !complex };
        assert!(bars.shares.iter().all(|s| (0.0..=1.0).contains(s)), "shares of the health");
        assert!(!bars.plain || bars.shares.len() == 1, "a tree carries none");
        Some(bars)
    }
}

/// A selected unit's status bars: where they stand on the map, its mana's share if its class
/// regains any, then its health's and its passengers', one row above another.
#[derive(Clone, Debug, PartialEq)]
pub struct UnitBars {
    place: [f32; 3],
    mana: Option<f32>,
    shares: Vec<f32>,
    /// A tree's selection is an object's (`008d2d24`): the plain bar (`FUN_0050af9b`).
    plain: bool,
}

impl UnitBars {
    /// Whether any row of the bars standing at `point` can touch a frame of `size`. The original
    /// gives bars only to the records of the units it draws, those on the tiles in view
    /// (`BuildObjectRenderQueues_00503b83`, `FUN_0050b41f`); a selected unit elsewhere has none.
    /// Just ahead of the camera's own plane a unit lands millions of pixels away, where a float
    /// no longer tells a bar's top from its bottom.
    fn reaches(
        &self,
        (px, py): (f32, f32),
        (wide, high, raised): (u32, f32, f32),
        size: (u32, u32),
    ) -> bool {
        assert!(px.is_finite() && py.is_finite(), "a projection");
        assert!(size.0 > 0 && size.1 > 0, "a frame");
        #[allow(clippy::cast_precision_loss, reason = "a few rows and pixels")]
        let (across, rows) = (wide as f32, (self.shares.len() + 1) as f32);
        #[allow(clippy::cast_precision_loss, reason = "screen sizes")]
        let (w, h) = (size.0 as f32, size.1 as f32);
        // The floors and the rhombi of at least a pixel move an edge by less than this.
        let slack = 4.0;
        let beside = across + slack;
        let above = rows * raised + slack;
        (-beside..=w + beside).contains(&px) && (-(high + slack)..=h + above).contains(&py)
    }

    /// Draws the bars on `pixels` of `size`, as `camera` projects into it; a bar's size follows
    /// the screen's, `screen` (the editor's map is a part of its screen).
    pub fn draw(
        &self,
        (camera, size, screen): (&Camera, (u32, u32), (u32, u32)),
        pixels: &mut Canvas<'_>,
    ) {
        assert_eq!(pixels.len(), (size.0 * size.1) as usize, "a whole frame");
        assert!(!self.shares.is_empty(), "its own health at least");
        let (wide, high, raised) = bar_size(screen);
        let Some((px, py)) = camera.project(self.place, size.0, size.1) else { return };
        if !self.reaches((px, py), (wide, high, raised), size) {
            return;
        }
        let mut frame = pixels.frame(size.0, size.1);
        let colours = (HEALTH_COLOUR, LOST_COLOUR);
        if self.plain {
            #[allow(clippy::cast_precision_loss, reason = "a few pixels")]
            let (left, top) = (px - (wide >> 1) as f32, py - raised);
            let share = self.shares[0];
            let filled = plain_bar(&mut frame, (left, top), (wide, high), share, colours);
            assert!(share < 1.0 || filled == wide, "full health fills the bar");
            return;
        }
        let place = Bar { point: (px, py), wide, high, raised };
        let mut row = 0;
        if let Some(share) = self.mana {
            shaded_bar(&mut frame, place, row, share, (MANA_COLOUR, NO_MANA_COLOUR));
            row += 1;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "rows")]
        let rows = high.ceil() as u32 + 1;
        for share in &self.shares {
            let drawn = shaded_bar(&mut frame, place, row, *share, colours);
            assert!(drawn <= wide * rows, "one bar's pixels at most");
            row += 1;
        }
    }
}

/// The edges of the pixels whose centres lie in `[from, to)`, the device's rule for a
/// rhombus's sides (a pixel is drawn when its centre is inside).
fn centres(from: f32, to: f32) -> (f32, f32) {
    let edges = ((from - 0.5).ceil(), (to - 0.5).ceil());
    assert!(edges.0 <= edges.1 || from > to, "in order when given in order");
    assert!(edges.0.is_finite() && edges.1.is_finite(), "on screen");
    edges
}

/// Draws a tree's plain health bar with its top left at `(left, top)` (`DrawHealthBar_0050af9b`):
/// full health one rhombus in the first colour, none one in the second, else the health's part
/// from the left, `wide × share` across and not rounded, then the rest over it. The rest starts
/// where the health ends but ends at the bar's left plus its width less the health's width
/// rounded (the machine code at 0050b1a1 to 0050b1c7, `fistp` then `fisub`), not at the bar's
/// end: short of it below half health, and above half turned back over the health's part, which
/// the device fills all the same (culling none, depth not written: `FUN_0050bc0b`). Returns the
/// pixels across the health's part as it shows.
fn plain_bar(
    frame: &mut view::interface::Frame<'_>,
    (left, top): (f32, f32),
    (wide, high): (u32, f32),
    share: f32,
    (full, empty): (u32, u32),
) -> u32 {
    assert!((0.0..=1.0).contains(&share), "a share of the bar");
    assert!(wide > 0 && high > 0.0, "a bar with pixels");
    let (top, bottom) = centres(top, top + high);
    #[allow(clippy::cast_precision_loss, reason = "a few pixels")]
    let across = wide as f32;
    let whole = centres(left, left + across);
    let span = |(from, to): (f32, f32)| Rectangle { left: from, top, right: to, bottom };
    if share >= 1.0 || share == 0.0 {
        let colour = if share >= 1.0 { full } else { empty };
        view::controls::fill(frame, span(whole), colour);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "pixels")]
        let shown = if share >= 1.0 { (whole.1 - whole.0) as u32 } else { 0 };
        return shown;
    }
    let product = across * share;
    // The x87 keeps the sums wide and rounds each to a float as it is stored.
    #[allow(clippy::cast_possible_truncation, reason = "stored as a float")]
    let health_right = (f64::from(across) * f64::from(share) + f64::from(left)) as f32;
    let rounded = product.round_ties_even();
    #[allow(clippy::cast_possible_truncation, reason = "stored as a float")]
    let rest_right = (f64::from(across) + f64::from(left) - f64::from(rounded)) as f32;
    let health = centres(left, health_right);
    view::controls::fill(frame, span(health), full);
    let rest = centres(health_right.min(rest_right), health_right.max(rest_right));
    view::controls::fill(frame, span(rest), empty);
    // The health's part shows where the rest does not cover it.
    let shown = if rest.0 < rest.1 { rest.0.min(health.1) } else { health.1 };
    assert!(shown >= health.0, "the health's part starts at the bar's left");
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "pixels")]
    let shown = (shown - health.0) as u32;
    shown
}

/// Where a complex unit's status bars stand: the projected point, the bar's width, its height
/// (`DAT_008a81b0`) and a row's lift (`DAT_008a81b4`), as `FUN_0050bc0b` sizes them.
#[derive(Clone, Copy, Debug)]
struct Bar {
    point: (f32, f32),
    wide: u32,
    high: f32,
    raised: f32,
}

/// One rhombus of a shaded bar (`GERhombus`): its left and right edges, top and bottom, and
/// its four corners' colours in the engine's order (top left, top right, bottom left, bottom
/// right, `GERhombus::ComputeRotation`).
type Rhombus = ([f32; 4], [u32; 4]);

/// Draws row `row` of a complex unit's status bars (`FUN_00509fdd`): the bar's left is the
/// point less half its width and its top the point less `row` lifts, both floored; the share
/// `share` of it from the left in the first colour and the rest in the second, each part as
/// two rhombi, the first over three quarters of the part (`_DAT_0082c420`) with its top right
/// corner shaded (`00912c88`), the second over the rest with its top left corner shaded, each
/// at least a pixel wide. A full bar is the first colour's two rhombi, an empty one the
/// second's. Returns the pixels written.
fn shaded_bar(
    frame: &mut view::interface::Frame<'_>,
    place: Bar,
    row: u32,
    share: f32,
    (full, empty): (u32, u32),
) -> u32 {
    assert!((0.0..=1.0).contains(&share), "a share of the bar");
    assert!(place.wide >= 24 && place.high >= 2.0, "the bar's minimums");
    #[allow(clippy::cast_precision_loss, reason = "a few rows and pixels")]
    let (wide, lifted) = (place.wide as f32, row as f32 * place.raised);
    #[allow(clippy::cast_precision_loss, reason = "a few pixels")]
    let left = (place.point.0 - (place.wide >> 1) as f32).floor();
    let top = (place.point.1 - lifted).floor();
    let bottom = top + place.high;
    let at_least = |from: f32, to: f32| if to - from < 1.0 { from + 1.0 } else { to };
    let pair = |from: f32, to: f32, colour: u32| -> [Rhombus; 2] {
        let middle = at_least(from, from + (to - from) * SHADED_SHARE);
        [
            ([from, middle, top, bottom], [colour, SHADE_COLOUR, colour, colour]),
            ([middle, to, top, bottom], [SHADE_COLOUR, colour, colour, colour]),
        ]
    };
    // The draws in the original's order: a full or empty bar's first rhombus then its second;
    // a partial bar's second then first, for the filled part and then the rest.
    let mut rhombi: [Option<Rhombus>; 4] = [None; 4];
    if share >= 1.0 || share == 0.0 {
        let [a, b] = pair(left, left + wide, if share >= 1.0 { full } else { empty });
        (rhombi[0], rhombi[1]) = (Some(a), Some(b));
    } else {
        let first = at_least(left, wide * SHADED_SHARE * share + left);
        let filled = at_least(first, wide * share + left);
        let rest = at_least(filled, filled + (wide - wide * share) * SHADED_SHARE);
        rhombi[0] = Some(([first, filled, top, bottom], [SHADE_COLOUR, full, full, full]));
        rhombi[1] = Some(([left, first, top, bottom], [full, SHADE_COLOUR, full, full]));
        rhombi[2] = Some(([rest, left + wide, top, bottom], [SHADE_COLOUR, empty, empty, empty]));
        rhombi[3] = Some(([filled, rest, top, bottom], [empty, SHADE_COLOUR, empty, empty]));
    }
    let written: u32 = rhombi.iter().flatten().map(|r| gouraud(frame, *r)).sum();
    assert!(top.fract() == 0.0 && left.fract() == 0.0, "floored to whole pixels");
    written
}

/// Fills a rhombus as Direct3D fills its two triangles (0, 1, 2) and (2, 1, 3) at whole-pixel
/// centres, the left and top edges in and the right and bottom out, each pixel's colour the
/// corners' interpolated across its triangle and rounded as the rasterizer rounds
/// (`render::raster`). Runs of one colour in a row go as one rectangle. Returns the pixels.
fn gouraud(frame: &mut view::interface::Frame<'_>, ([x0, x1, y0, y1], colours): Rhombus) -> u32 {
    let (lowest, highest) = (x0.min(x1), x0.max(x1));
    assert!(y1 > y0, "a rhombus with rows");
    let (across, down) = (x1 - x0, y1 - y0);
    let channel = |colour: u32, shift: u32| ((colour >> shift) & 0xff) as f32;
    let shade = |x: f32, y: f32| -> u32 {
        let (u, v) = ((x - x0) / across, (y - y0) / down);
        let mut rgb = 0u32;
        for shift in [16u32, 8, 0] {
            let [c0, c1, c2, c3] = colours.map(|c| channel(c, shift));
            let value = if u + v < 1.0 {
                c0 + u * (c1 - c0) + v * (c2 - c0)
            } else {
                c3 + (1.0 - u) * (c2 - c3) + (1.0 - v) * (c1 - c3)
            };
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a byte")]
            let byte = (value.clamp(0.0, 255.0) + 0.5) as u32;
            rgb |= byte.min(255) << shift;
        }
        rgb
    };
    #[allow(clippy::cast_possible_truncation, reason = "on screen")]
    let (first_x, end_x, first_y, end_y) =
        (lowest.ceil() as i64, highest.ceil() as i64, y0.ceil() as i64, y1.ceil() as i64);
    let (width, height) = (i64::from(frame.width), i64::from(frame.height));
    let mut written = 0u32;
    for y in first_y.max(0)..end_y.min(height) {
        let mut run: Option<(i64, u32)> = None;
        for x in first_x.max(0)..=end_x.min(width) {
            #[allow(clippy::cast_precision_loss, reason = "on screen")]
            let colour = (x < end_x.min(width)).then(|| shade(x as f32, y as f32));
            match (run, colour) {
                (Some((_, c)), Some(next)) if c == next => {}
                (Some((start, c)), _) => {
                    #[allow(clippy::cast_precision_loss, reason = "on screen")]
                    let place = Rectangle {
                        left: start as f32,
                        top: y as f32,
                        right: x as f32,
                        bottom: (y + 1) as f32,
                    };
                    written += view::controls::fill(frame, place, c);
                    run = colour.map(|next| (x, next));
                }
                (None, _) => run = colour.map(|next| (x, next)),
            }
        }
    }
    assert!(written <= frame.width * frame.height, "within the frame");
    written
}

/// A unit's position on screen, standing on the ground or the water.
fn on_screen(
    world: &World<'_>,
    projector: &view::scene::Projector,
    unit: &game::units::Unit,
) -> Option<(f32, f32)> {
    assert!(crate::picker::stands(world, unit), "only what stands on the map is picked");
    let z = crate::focus_points::footing(world, unit);
    let pixel = projector.project([unit.x, unit.y, z])?;
    assert!(pixel.0.is_finite(), "projections are numbers");
    Some(pixel)
}

/// Whether `player` may click `unit` to inspect it: a unit in the player's sight now
/// (`IsUnitVisibleToPlayer_00631b64`), or a building (anything that never moves) the player has
/// explored (`IsUnitExploredByPlayer_00631ab5`), each by any tile of its footprint, or anything
/// when the player sees the whole map. An order's target is asked the same (00403cf1).
/// Whether the person playing `player` sees `unit` now, as the scene draws it.
pub(crate) fn in_sight(world: &World<'_>, player: u8, unit: &game::units::Unit) -> bool {
    // A player whose sight is off sees all (`IsUnitVisibleToPlayer_00631b64`'s first test).
    if !world.sight_on(player) {
        return true;
    }
    let (x, y) = unit.tile();
    let side = world.map().side();
    if x >= side || y >= side || crate::scene::waits_unseen(unit, player) {
        return false;
    }
    let counter = world.ground_known(player, unit);
    let still = world.kind(unit.owner, unit.class).maximum_velocity <= 0.0;
    // What the scene draws (`scene::seen`, and its remembered buildings): nature on explored
    // ground, another's units in sight and their buildings as last seen.
    let remembered = still || unit.owner == 0;
    let sighted = world.sees_all(player) || counter >= 2 || (remembered && counter >= 1);
    assert!(x < side && y < side, "a tile of the map");
    assert!(!sighted || counter > 0 || world.sees_all(player), "never an unexplored tile");
    sighted
}

/// Whether a click may make `unit`, not `player`'s, the viewed unit (`EEPlayer::SelectUnit`
/// 0055b2e2): it must be drawn ([`in_sight`]) and not only remembered. The original refuses a
/// unit the player holds a fog image of (`HasEntryForPlayerAndId_0040e1b5` on the unit's
/// `+0x14`: an entry of the tile's list for this player and this unit), unless the unit is the
/// player's own or the player is out (`+0x465`, which sees everything). The images are the
/// memory's (`game::remembered`, `CreateDoppelgangersOnUnseenTile_0040e41e`, dropped as the
/// player sees a tile again, `RemovePlayerDoppelgangersOnTile_0040e85e`); `remembered` holds
/// the ids `player` has one of ([`remembered_ids`]).
pub(crate) fn viewable(
    world: &World<'_>,
    player: u8,
    unit: &game::units::Unit,
    remembered: &std::collections::BTreeSet<u32>,
) -> bool {
    if !in_sight(world, player, unit) {
        return false;
    }
    let fogged = remembered.contains(&unit.id);
    // A unit without hit points (a resource) is looked at only with an amount left, when it is
    // not object 0x2a, and with no fog image whoever sees what (0055b2e2's second path).
    let viewable = if unit.hit_points > 0 || unit.owner == player {
        world.sees_all(player) || unit.owner == player || !fogged
    } else {
        unit.amount > 0 && unit.class != NOT_VIEWED_RESOURCE && !fogged
    };
    assert!(!viewable || in_sight(world, player, unit), "only what is drawn");
    assert!(viewable || unit.owner != player, "the player's own is never refused");
    viewable
}

/// The object `SelectUnit` never lets a resource's look reach (`+0x4b8` 0x2a).
const NOT_VIEWED_RESOURCE: u16 = 0x2a;

/// The ids of the units `player` holds a fog image of in `memory`.
pub(crate) fn remembered_ids(
    memory: &[game::remembered::Remembered],
    player: u8,
) -> std::collections::BTreeSet<u32> {
    let ids: std::collections::BTreeSet<u32> =
        memory.iter().filter(|e| e.player == player).map(|e| e.id).collect();
    assert!(ids.len() <= memory.len(), "an id per entry at most");
    assert!(usize::from(player) < game::world::PLAYER_COUNT_MAX, "a player slot");
    ids
}

/// Whether the picker lists `unit` at all (`AddUnitToPickList_0050f6e2`,
/// `crate::kinds::pickable`): clicks, the right click and the hover pointer reach only those.
fn picked_at_all(world: &World<'_>, unit: &game::units::Unit) -> bool {
    let listed = world.class(unit.class).is_some_and(|c| crate::kinds::pickable(c, unit.class));
    assert!(!listed || world.class(unit.class).is_some(), "a known class");
    listed
}

/// The last pixel's index across a frame `pixels` wide (or high).
fn frame_edge(pixels: u32) -> i32 {
    assert!(pixels > 0, "a frame with pixels");
    let edge = i32::try_from(pixels - 1).unwrap_or(i32::MAX);
    assert!(edge >= 0, "on the frame");
    edge
}

/// The standing unit whose body is under `at`, among those `wanted` keeps: of the units whose
/// class has a box in `boxes`, those whose box, turned by the unit's yaw and stood on the
/// ground under it, covers `at` on screen; of those, the one standing lowest on screen, nearest
/// the camera. The original casts the cursor's ray against each drawn unit's model
/// (`FUN_0050ec37`, `GEPhysicalModel::Intersects`) and keeps the nearest hit **[port: the
/// box's screen rectangle stands in for the model's polygons, and the feet's height on screen
/// for the hit's depth]**.
fn body_under(
    world: &World<'_>,
    (camera, size): (&Camera, (u32, u32)),
    at: (i32, i32),
    boxes: &std::collections::BTreeMap<u16, [[f32; 3]; 2]>,
    wanted: impl Fn(&game::units::Unit) -> bool,
) -> Option<u32> {
    #[allow(clippy::cast_precision_loss, reason = "pixels")]
    let (ax, ay) = (at.0 as f32 + 0.5, at.1 as f32 + 0.5);
    let projector = camera.projector(size.0, size.1);
    let mut best: Option<(f32, u32)> = None;
    for unit in standing(world).filter(|u| picked_at_all(world, u) && wanted(u)) {
        let Some([least, most]) = boxes.get(&unit.class).copied() else { continue };
        let Some((_, foot)) = on_screen(world, &projector, unit) else { continue };
        let ground = crate::focus_points::footing(world, unit);
        let (sine, cosine) = unit.yaw.sin_cos();
        let mut span = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for corner in 0..8u32 {
            let pick = |axis: u32| if corner >> axis & 1 == 0 { least } else { most };
            let (mx, my, mz) = (pick(0)[0], pick(1)[1], pick(2)[2]);
            // Turned as the scene turns the model (`scene::live`), then stood on the ground.
            let point =
                [unit.x + cosine * mx - sine * my, unit.y + sine * mx + cosine * my, ground + mz];
            let Some((px, py)) = projector.project(point) else { continue };
            span = (span.0.min(px), span.1.min(py), span.2.max(px), span.3.max(py));
        }
        let covered = (span.0..=span.2).contains(&ax) && (span.1..=span.3).contains(&ay);
        if covered && best.is_none_or(|(y, _)| foot > y) {
            best = Some((foot, unit.id));
        }
    }
    assert!(best.is_none_or(|(_, id)| world.unit(id).is_some()), "a unit of the world");
    assert!(best.is_none_or(|(y, _)| y.is_finite()), "a place on screen");
    best.map(|(_, id)| id)
}

/// The units the cursor may find ([`crate::picker::stands`]).
fn standing<'w>(world: &'w World<'_>) -> impl Iterator<Item = &'w game::units::Unit> {
    world.units().iter().filter(|u| crate::picker::stands(world, u))
}

/// The unit under the cursor, among the standing listed units `wanted` keeps: the one the
/// original's picker finds ([`model_under`]); with none, the nearest by its feet within
/// [`PICK_PIXELS`] **[port: the original's picker has no such fallback; it serves a world
/// without models and a click just beside a thin model]**.
fn nearest_unit(
    world: &World<'_>,
    (camera, size): (&Camera, (u32, u32)),
    at: (i32, i32),
    person: crate::picker::Person,
    wanted: impl Fn(&game::units::Unit) -> bool,
) -> Option<u32> {
    let picked = model_under(world, (camera, size), at, person, &wanted)
        .or_else(|| nearest_feet(world, camera, size, at, &wanted));
    assert!(picked.is_none_or(|id| world.unit(id).is_some()), "a unit of the world");
    assert!(size.0 > 0 && size.1 > 0, "a frame with pixels");
    picked
}

/// The unit the original's picker finds under the cursor (`FUN_0050ec37`, `crate::picker`),
/// among the standing listed units `wanted` keeps, for `person`.
fn model_under(
    world: &World<'_>,
    (camera, size): (&Camera, (u32, u32)),
    at: (i32, i32),
    person: crate::picker::Person,
    wanted: impl Fn(&game::units::Unit) -> bool,
) -> Option<u32> {
    let picked = crate::picker::under(world, (camera, size), at, person, |u| {
        picked_at_all(world, u) && wanted(u)
    });
    assert!(picked.is_none_or(|id| world.unit(id).is_some()), "a unit that exists");
    picked
}

/// The standing unit nearest `at` on screen by its feet, within [`PICK_PIXELS`], among those
/// `wanted` keeps.
fn nearest_feet(
    world: &World<'_>,
    camera: &Camera,
    size: (u32, u32),
    at: (i32, i32),
    wanted: impl Fn(&game::units::Unit) -> bool,
) -> Option<u32> {
    #[allow(clippy::cast_precision_loss, reason = "pixels")]
    let (ax, ay) = (at.0 as f32, at.1 as f32);
    let mut best: Option<(f32, u32)> = None;
    let projector = camera.projector(size.0, size.1);
    for unit in standing(world).filter(|u| picked_at_all(world, u) && wanted(u)) {
        let Some((px, py)) = on_screen(world, &projector, unit) else { continue };
        let distance = (px - ax).powi(2) + (py - ay).powi(2);
        if distance <= PICK_PIXELS * PICK_PIXELS && best.is_none_or(|(d, _)| distance < d) {
            best = Some((distance, unit.id));
        }
    }
    assert!(best.is_none_or(|(d, _)| d <= PICK_PIXELS * PICK_PIXELS));
    assert!(best.is_none_or(|(_, id)| world.unit(id).is_some()), "a unit that exists");
    best.map(|(_, id)| id)
}

/// The map point under pixel `at` as `PickMapPointAtScreen` (0066326e) finds it: where the
/// cursor's ray meets the terrain mesh, or the water plane when that is nearer
/// (`view::terrain_pick`, the water flag the right button passes), and only when the ray
/// finds nothing the centre of the map's nearest tile (`FUN_00511f4d`, [`ground_under`]'s)
/// with its mesh height (`GETerrainMesh::GetMeshZ`).
pub fn pick_point(
    map: &rts_engine::map::Map<'_>,
    camera: &Camera,
    size: (u32, u32),
    at: (i32, i32),
) -> Option<(f32, f32, f32)> {
    let projector = camera.projector(size.0.max(1), size.1.max(1));
    #[allow(clippy::cast_precision_loss, reason = "pixels")]
    let pixel = (at.0 as f32, at.1 as f32);
    let picked = crate::picker::cursor_line(camera, &projector, pixel, size)
        .and_then(|line| view::terrain_pick::pick(map, &line, true));
    let point = picked.map(|p| (p.point[0], p.point[1], p.point[2])).or_else(|| {
        let (x, y) = ground_under(map, camera, (size, at), true)?;
        let (x, y) = (f32::from(x) + 0.5, f32::from(y) + 0.5);
        Some((x, y, map.height_at(x, y).unwrap_or(0.0)))
    });
    assert!(point.is_none_or(|(x, y, z)| x.is_finite() && y.is_finite() && z.is_finite()));
    point
}

/// The map point of a click, its height left out (`pick_point`).
fn click_point(
    map: &rts_engine::map::Map<'_>,
    camera: &Camera,
    size: (u32, u32),
    at: (i32, i32),
) -> Option<(f32, f32)> {
    let point = pick_point(map, camera, size, at)?;
    assert!(point.0.is_finite() && point.1.is_finite(), "a point");
    Some((point.0, point.1))
}

/// The tile under pixel `at` (`EEPointUnitOrTileXY` 0066322b, its tile): where the cursor's ray
/// meets the terrain mesh, or with `water` the water plane when that is nearer, and past the
/// map the tile of its edge nearest the ray (`view::terrain_pick::tile`).
pub fn ground_under(
    map: &rts_engine::map::Map<'_>,
    camera: &Camera,
    (size, at): ((u32, u32), (i32, i32)),
    water: bool,
) -> Option<(u16, u16)> {
    assert!(map.side() > 0, "maps have tiles");
    let projector = camera.projector(size.0.max(1), size.1.max(1));
    #[allow(clippy::cast_precision_loss, reason = "pixels")]
    let pixel = (at.0 as f32, at.1 as f32);
    let line = crate::picker::cursor_line(camera, &projector, pixel, size)?;
    let top_down = camera.lens == view::scene::Lens::Orthographic;
    let (x, y) = view::terrain_pick::tile(map, &line, (water, top_down))?;
    assert!(x < map.side() && y < map.side(), "on the map");
    u16::try_from(x).ok().zip(u16::try_from(y).ok())
}

/// Whether the picker may find `unit` for `player`: its own, alive, and on the map. A unit held off
/// it (a passenger, an airplane in its Airport) keeps its holder's place here, but stands at
/// -10000 in the original, so no frame's draw list has it.
fn drawn_for(unit: &game::units::Unit, player: u8) -> bool {
    assert!(usize::from(player) < game::world::PLAYER_COUNT_MAX, "a player's slot");
    unit.alive && !unit.held && unit.owner == player
}

#[cfg(test)]
mod tests {
    use super::Selection;
    use platform::{Button, Event};
    use view::interface::Canvas;
    use view::scene::Camera;

    /// A tree's plain bar (`DrawHealthBar_0050af9b`): full health all in the first colour; a
    /// quarter of 24 pixels gives the health 6 and the rest from 6 to 24 − 6 = 18, short of the
    /// bar's end; four fifths give the health 19.2 and the rest turned back from 19.2 to
    /// 24 − 19 = 5, over all but the health's first 5 pixels, its last pixel's centre past 19.2.
    #[test]
    fn a_tree_bar_ends_its_rest_where_the_original_does() {
        let (full, empty, blank) = (super::HEALTH_COLOUR, super::LOST_COLOUR, 0x00ff_ffffu32);
        let draw = |share: f32| {
            let mut pixels = vec![blank; 32 * 8];
            let mut canvas = Canvas::new(&mut pixels);
            let mut frame = canvas.frame(32, 8);
            let shown = super::plain_bar(&mut frame, (4.0, 2.0), (24, 2.0), share, (full, empty));
            (shown, pixels[2 * 32..3 * 32].to_vec(), pixels[4 * 32])
        };
        let (shown, row, below) = draw(1.0);
        assert_eq!((shown, below), (24, blank), "the whole bar, two rows high");
        assert_eq!((row[3], &row[4..28], row[28]), (blank, &[full; 24][..], blank));
        let (shown, row, _) = draw(0.25);
        assert_eq!(shown, 6, "a quarter of the bar");
        assert_eq!((&row[4..10], &row[10..22], row[22]), (&[full; 6][..], &[empty; 12][..], blank));
        let (shown, row, _) = draw(0.8);
        assert_eq!(shown, 5, "the rest turned back over the health");
        assert_eq!((&row[4..9], &row[9..23], row[23]), (&[full; 5][..], &[empty; 14][..], blank));
        let (shown, row, _) = draw(0.0);
        assert_eq!((shown, &row[4..28]), (0, &[empty; 24][..]), "none: all the second colour");
    }

    /// A unit of the slot with the largest army, so that its neighbours share its owner.
    fn army_unit(
        world: &game::world::World<'_>,
        classes: &[game::classes::Class],
    ) -> game::units::Unit {
        let movable = |u: &&game::units::Unit| {
            u.alive && u.owner > 0 && classes[usize::from(u.class)].maximum_velocity > 0.0
        };
        let mut armies = [0u32; game::world::PLAYER_COUNT_MAX];
        for u in world.units().iter().filter(movable) {
            armies[usize::from(u.owner)] += 1;
        }
        let largest = (0..armies.len()).max_by_key(|p| armies[*p]).unwrap();
        *world.units().iter().filter(movable).find(|u| usize::from(u.owner) == largest).unwrap()
    }

    /// Over Waterloo's running world, a unit-selection hot key's cycle: the first press takes the
    /// lowest id of the type and centres on it, each press after the next id up, wrapping to
    /// the lowest; with Shift the next joins the selection and the camera stays.
    #[test]
    fn hot_keys_cycle_a_type() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let mut classes = vec![game::classes::Class::default(); game::classes::CLASS_COUNT_MAX];
        let objects = std::fs::read(root.join("game/data/db/dbobjects.dat")).unwrap();
        game::classes::load(&objects, &mut classes).unwrap();
        let world = simulation.world().unwrap();
        let unit = army_unit(&world, &classes);
        let same = |u: &game::units::Unit| u.class == unit.class;
        let mut ids: Vec<u32> = world
            .units()
            .iter()
            .filter(|u| u.alive && u.owner == unit.owner && same(u))
            .map(|u| u.id)
            .collect();
        ids.sort_unstable();
        let mut selection = Selection::new(unit.owner);
        let first = selection.cycle(&world, same, false);
        assert!(first.is_some(), "the camera centres");
        assert_eq!(selection.selected, [ids[0]], "the lowest id first");
        for want in ids.iter().skip(1).chain(ids.first()) {
            selection.cycle(&world, same, false);
            assert_eq!(selection.selected, [*want], "the next id up, then around");
        }
        if ids.len() > 1 {
            assert_eq!(selection.cycle(&world, same, true), None, "Shift leaves the camera");
            assert_eq!(selection.selected, [ids[0], ids[1]], "and adds the next");
        }
        let none = selection.cycle(&world, |_| false, false);
        assert!(none.is_none(), "nothing of the type, nothing chosen");
    }

    /// Over Waterloo, the frame's filing order the picker walks (`crate::picker::drawn_order`):
    /// every living unit on a tile once, by tile row then column, a tile's newest listed first;
    /// a held unit in none.
    #[test]
    fn the_pick_list_follows_the_tiles_and_their_lists() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let world = simulation.world().unwrap();
        let order = crate::picker::drawn_order(&world, |u| u.alive);
        let keys: Vec<(u32, u32)> = order
            .iter()
            .map(|slot| world.tile_listing(&world.units()[*slot as usize]).unwrap())
            .collect();
        assert!(keys.len() > 100, "a battle's units: {}", keys.len());
        assert!(keys.windows(2).all(|w| w[0].0 < w[1].0 || (w[0].0 == w[1].0 && w[0].1 >= w[1].1)));
        let mut slots = order.clone();
        slots.sort_unstable();
        slots.dedup();
        assert_eq!(slots.len(), order.len(), "each unit once");
        let held = world.units().iter().filter(|u| u.alive && u.held).count();
        let placed = world.units().iter().filter(|u| u.alive && !u.held).count();
        assert!(
            order.len() <= placed
                && held + order.len() <= world.units().iter().filter(|u| u.alive).count()
        );
    }

    /// The selection between frames. Of two soldiers selected on the map, the one that boards
    /// leaves (`TakeUnitOffMap_005ef8a8`) without a word to the simulation, which took it out
    /// itself. Added back by its saved group while it is aboard (004bc2bd asks nothing about
    /// where it is), it stays, as `RemoveInvalidUnits` 005f960d keeps it for its `+0x2b`; set
    /// down and aboard once more, it leaves again. The dead leave.
    #[test]
    fn a_unit_selected_aboard_stays_and_one_that_boards_leaves() {
        let soldier = |id: u32, alive: bool, held: bool| {
            let mut unit = game::units::Unit::default();
            (unit.id, unit.owner, unit.alive, unit.held) = (id, 1, alive, held);
            Some(unit)
        };
        let mut selection = Selection::new(1);
        (selection.selected, selection.told) = (vec![7, 8], vec![7, 8]);
        selection.placed = vec![7, 8];
        selection.sweep(|id| soldier(id, true, id == 8));
        assert_eq!(selection.selected, [7], "it boarded");
        assert_eq!(selection.told, [7], "and the simulation knows");
        super::add_group(&mut selection.selected, &[8]);
        selection.placed = vec![7];
        selection.sweep(|id| soldier(id, true, id == 8));
        assert_eq!(selection.selected, [7, 8], "selected aboard, it stays");
        selection.placed = vec![7, 8];
        selection.sweep(|id| soldier(id, true, id == 8));
        assert_eq!(selection.selected, [7], "aboard once more");
        selection.sweep(|id| soldier(id, false, false));
        assert!(selection.selected.is_empty(), "the dead leave");
    }

    /// Of `player`'s units on one spot, the box is offered a transport and an Airport but not the
    /// passenger and the airplane held inside them, nor a dead unit or another player's; so the
    /// box over the Airport takes the Airport (`crate::lasso::picks` prefers any other unit).
    #[test]
    fn a_box_finds_no_unit_held_inside_another() {
        let unit = |id: u32, held: bool| {
            let mut unit = game::units::Unit::default();
            (unit.id, unit.owner, unit.alive, unit.held) = (id, 1, true, held);
            unit
        };
        let (transport, passenger) = (unit(1, false), unit(2, true));
        let (airport, airplane) = (unit(3, false), unit(4, true));
        assert!(super::drawn_for(&transport, 1), "the transport");
        assert!(!super::drawn_for(&passenger, 1), "not its passenger");
        assert!(!super::drawn_for(&transport, 2), "not another player's");
        let mut dead = transport;
        dead.alive = false;
        assert!(!super::drawn_for(&dead, 1), "not the dead");
        let found: Vec<(u32, bool)> = [airport, airplane]
            .iter()
            .filter(|u| super::drawn_for(u, 1))
            .map(|u| (u.id, u.id == airport.id))
            .collect();
        assert_eq!(crate::lasso::picks(&found, false), [airport.id], "the Airport itself");
    }

    /// Over Waterloo's running world: a click on a unit's projected position selects exactly
    /// that unit, a right click 80 pixels away sends it walking there, and a drag over the whole
    /// frame selects every one of its owner's units in view.
    #[test]
    fn click_selects_and_right_click_moves() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let mut classes = vec![game::classes::Class::default(); game::classes::CLASS_COUNT_MAX];
        let objects = std::fs::read(root.join("game/data/db/dbobjects.dat")).unwrap();
        game::classes::load(&objects, &mut classes).unwrap();
        let mut world = simulation.world().unwrap();
        let unit = army_unit(&world, &classes);
        let size = (320, 240);
        let camera = Camera::top_down((unit.x, unit.y, 0.0), 1.0);
        let mut selection = Selection::new(unit.owner);
        let z = world.map().height_at(unit.x, unit.y).unwrap_or(0.0);
        let (px, py) = camera.project([unit.x, unit.y, z], size.0, size.1).unwrap();
        #[allow(clippy::cast_possible_truncation)]
        let (cx, cy) = (px.round() as i32, py.round() as i32);
        for event in [
            Event::MouseDown { button: Button::Left, x: cx, y: cy },
            Event::MouseUp { button: Button::Left, x: cx, y: cy },
        ] {
            selection.handle(&event, &mut world, &camera, size);
        }
        assert_eq!(selection.selected.len(), 1, "a click picks one unit");
        let picked = selection.selected[0];
        let start = *world.unit(picked).unwrap();
        let away = Event::MouseUp { button: Button::Right, x: cx + 80, y: cy };
        selection.handle(
            &Event::MouseDown { button: Button::Right, x: cx + 80, y: cy },
            &mut world,
            &camera,
            size,
        );
        selection.handle(&away, &mut world, &camera, size);
        for _ in 0..200 {
            world.step();
        }
        let now = world.unit(picked).unwrap();
        let moved = (now.x - start.x).hypot(now.y - start.y);
        eprintln!("unit {picked:#x} moved {moved:.2} tiles");
        assert!(moved > 1.0, "the right click sent it walking");
        shift_right_clicks_queue(&mut selection, &mut world, &camera, (size, (cx, cy)));
        let (w, h) = (i32::try_from(size.0).unwrap(), i32::try_from(size.1).unwrap());
        for event in [
            Event::MouseDown { button: Button::Left, x: 0, y: 0 },
            Event::MouseMoved { x: w - 1, y: h - 1 },
        ] {
            selection.handle(&event, &mut world, &camera, size);
        }
        // While it is dragged, the box's units are drawn as selected: what its release takes.
        let boxed = selection.boxed_now(&world, (&camera, size));
        let release = Event::MouseUp { button: Button::Left, x: w - 1, y: h - 1 };
        selection.handle(&release, &mut world, &camera, size);
        eprintln!("a full-frame box selects {}", selection.selected.len());
        assert!(selection.selected.len() > 1, "the box takes its neighbours too");
        assert!(selection.selected.iter().all(|id| boxed.contains(id)), "highlighted first");
        assert!(selection.boxed_now(&world, (&camera, size)).is_empty(), "none once let go");
        double_click(&mut selection, &mut world, &camera, (size, picked));
        groups_and_shift(&mut selection, &mut world, &camera, size);
        let table = db::Table::parse(&objects, db::generated::dbobjects::RECORD_BYTES).unwrap();
        selection.ring_sizes = crate::scene::selection_sizes(&table);
        let mut pixels = vec![0u32; (size.0 * size.1) as usize];
        let mut canvas = Canvas::new(&mut pixels);
        assert_eq!(
            selection.rings(Some(&world), &camera).len(),
            selection.selected.len(),
            "a ring a unit"
        );
        inspects_another_players_unit(&mut world, &camera, size, unit);
        selection.health_bars(&world, &camera, (size, None), &mut canvas);
        assert!(pixels.contains(&super::HEALTH_COLOUR), "selected units show their health");
        bars_stand_at_their_models_heights(&world, &camera, size, unit);
        a_hovered_unit_shows_its_bars(&world, &camera, size, unit);
        assert_eq!(super::bar_size((800, 600)), (24, 2.0, 5.0), "the minimums at 800 x 600");
        assert_eq!(super::bar_size((2048, 1536)).0, 48, "wider on a wide screen");
    }

    /// Checks `PickMapPointAtScreen` (0066326e): the point the right press keeps is where the
    /// cursor's ray meets the terrain mesh (`view::terrain_pick`), so its height lies within its
    /// tile's corner heights (or the water's, 0), and its place is the point the order sends.
    fn a_right_click_meets_the_terrain_mesh(
        world: &game::world::World<'_>,
        camera: &Camera,
        (size, at): ((u32, u32), (i32, i32)),
        exact: (f32, f32),
    ) {
        let (x, y, z) = super::pick_point(world.map(), camera, size, at).unwrap();
        assert_eq!((x, y), exact, "the order's point is the press's");
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "on the map")]
        let corners = world.map().corners(x as u32, y as u32);
        let low = corners.iter().fold(0.0f32, |m, h| m.min(*h));
        let high = corners.iter().fold(0.0f32, |m, h| m.max(*h));
        assert!(z >= low - 1e-3 && z <= high + 1e-3, "{z} within {low}..{high} at ({x}, {y})");
    }

    /// With Shift held, right clicks on the ground send the selection a queued move
    /// (`Action::GroupMove` with `QUEUED`, a member per unit, first and last marked), one
    /// waypoint per click; released, a right click sends the plain move.
    fn shift_right_clicks_queue(
        selection: &mut Selection,
        world: &mut game::world::World<'_>,
        camera: &Camera,
        (size, (cx, cy)): ((u32, u32), (i32, i32)),
    ) {
        use game::command::Action;
        let selected = selection.selected.clone();
        selection.outbox = Some(Vec::new());
        selection.handle(&Event::KeyDown(platform::KEY_SHIFT), world, camera, size);
        for x in [cx - 60, cx - 30] {
            let click = [
                Event::MouseDown { button: Button::Right, x, y: cy },
                Event::MouseUp { button: Button::Right, x, y: cy },
            ];
            selection.handle_all(&click, world, camera, size);
        }
        selection.handle(&Event::KeyUp(platform::KEY_SHIFT), world, camera, size);
        let told = |a: &Action| matches!(a, Action::Select { .. } | Action::Unselect { .. });
        let mut sent = selection.outbox.replace(Vec::new()).unwrap();
        sent.retain(|a| !told(a));
        eprintln!("shift right clicks sent {sent:?}");
        assert_eq!(sent.len(), 2 * selected.len(), "a member per unit per click");
        let queued = |a: &Action| {
            matches!(a, Action::GroupMove { unit, settings, .. }
                if selected.contains(unit) && settings & u16::from(game::group_move::QUEUED) != 0)
        };
        assert!(sent.iter().all(queued), "each a queued member for a selected unit");
        let marks = |a: &Action| match a {
            Action::GroupMove { settings, .. } => {
                settings & u16::from(game::group_move::FIRST | game::group_move::LAST)
            }
            _ => 0,
        };
        assert_ne!(
            marks(&sent[0]) & u16::from(game::group_move::FIRST),
            0,
            "the first starts the move"
        );
        let n = selected.len();
        assert_ne!(marks(&sent[n - 1]) & u16::from(game::group_move::LAST), 0, "the last runs it");
        let inner = |(at, a): (usize, &Action)| at == 0 || at + 1 == n || marks(a) == 0;
        assert!(sent[..n].iter().enumerate().all(inner), "the rest are members");
        let point = |a: &Action| match a {
            Action::GroupMove { x, y, .. } => (*x, *y),
            _ => (0, 0),
        };
        assert_ne!(point(&sent[0]), point(&sent[sent.len() - 1]), "two waypoints");
        let click = [
            Event::MouseDown { button: Button::Right, x: cx - 60, y: cy },
            Event::MouseUp { button: Button::Right, x: cx - 60, y: cy },
        ];
        selection.handle_all(&click, world, camera, size);
        let mut plain = selection.outbox.take().unwrap();
        plain.retain(|a| !told(a));
        assert!(!plain.is_empty(), "an order");
        let plain_move = |a: &Action| matches!(a, Action::GroupMove { settings, .. } if settings & u16::from(game::group_move::QUEUED) == 0);
        assert!(plain.iter().all(plain_move), "without Shift, a plain move");
        // The move carries the exact point the pick found, not its tile's centre
        // (`IssueRightClickOrder` 00403cf1 passes `param_1`, `param_2` to the `EEMPathTo`).
        let at = (cx - 60, cy);
        let exact = super::click_point(world.map(), camera, size, at).unwrap();
        a_right_click_meets_the_terrain_mesh(world, camera, (size, at), exact);
        let sent_to = |a: &Action| match a {
            Action::GroupMove { x, y, .. } => (f32::from_bits(*x), f32::from_bits(*y)),
            _ => (0.0, 0.0),
        };
        assert!(plain.iter().all(|a| sent_to(a) == exact), "to the exact point {exact:?}");
        // Without Control the move keeps its no-engage byte; with it the walkers may fight on
        // the way (00403cf1's `local_d`, the key state's bit 1).
        let engage = |a: &Action| matches!(a, Action::GroupMove { settings, .. } if settings & game::group_move::ENGAGE != 0);
        assert!(!plain.iter().any(engage), "no-engage without Control");
        selection.control = true;
        selection.outbox = Some(Vec::new());
        selection.handle_all(&click, world, camera, size);
        selection.control = false;
        let mut engaged = selection.outbox.take().unwrap();
        engaged.retain(|a| !told(a));
        assert!(!engaged.is_empty() && engaged.iter().all(engage), "Control: {engaged:?}");
        let leader = world.unit(selection.selected[0]).map(|u| (u.x, u.y)).unwrap();
        minimap_orders(selection, world, leader);
        rally_right_click(selection, world, camera, (size, at));
        airport_rallies(world, selection.player);
        a_building_without_a_rally_does_nothing(selection, world, camera, (size, at));
    }

    /// A right click on the ground with a building selected whose class may set no rally point
    /// (`class+0x607` clear: a wall, a house) gives no order, as 00403cf1 sends none.
    fn a_building_without_a_rally_does_nothing(
        selection: &mut Selection,
        world: &mut game::world::World<'_>,
        camera: &Camera,
        (size, (x, y)): ((u32, u32), (i32, i32)),
    ) {
        use game::command::Action;
        let still = |u: &&game::units::Unit| {
            u.alive
                && !u.held
                && world.kind(u.owner, u.class).unit_class == 2
                && crate::kinds::of_unit(world, u.id) == crate::kinds::BUILDING
                && world.class(u.class).is_some_and(|c| !c.can_set_rally_point)
        };
        let building = *world.units().iter().find(still).expect("a building with no rally");
        let before = std::mem::replace(&mut selection.selected, vec![building.id]);
        let player = std::mem::replace(&mut selection.player, building.owner);
        selection.outbox = Some(Vec::new());
        for event in [
            Event::MouseDown { button: Button::Right, x, y },
            Event::MouseUp { button: Button::Right, x, y },
        ] {
            selection.handle(&event, world, camera, size);
        }
        let mut sent = selection.outbox.take().unwrap();
        sent.retain(|a| !matches!(a, Action::Select { .. } | Action::Unselect { .. }));
        assert_eq!(sent, [], "no order");
        (selection.selected, selection.player) = (before, player);
    }

    /// A right click on the ground with a building selected that may rally sends the exact point
    /// under the cursor (`Action::ClickPoint`) and then the rally on its tile, as the original's
    /// `EEMSetRallyGoal` carries the click's point (00403cf1: `param_1`, `param_2`).
    fn rally_right_click(
        selection: &mut Selection,
        world: &mut game::world::World<'_>,
        camera: &Camera,
        (size, at): ((u32, u32), (i32, i32)),
    ) {
        use game::command::Action;
        let rallies = |u: &game::units::Unit| {
            u.alive
                && u.owner == selection.player
                && world.kind(u.owner, u.class).unit_class == 2
                && crate::kinds::of_unit(world, u.id) == crate::kinds::BUILDING
                && world.class(u.class).is_some_and(|c| c.can_set_rally_point)
        };
        let Some(building) = world.units().iter().find(|u| rallies(u)).map(|u| u.id) else {
            return;
        };
        let before = std::mem::replace(&mut selection.selected, vec![building]);
        selection.outbox = Some(Vec::new());
        let click = [
            Event::MouseDown { button: Button::Right, x: at.0, y: at.1 },
            Event::MouseUp { button: Button::Right, x: at.0, y: at.1 },
        ];
        selection.handle_all(&click, world, camera, size);
        let mut sent = selection.outbox.take().unwrap();
        sent.retain(|a| !matches!(a, Action::Select { .. } | Action::Unselect { .. }));
        let exact = super::click_point(world.map(), camera, size, at).unwrap();
        let (x, y) = (exact.0.to_bits(), exact.1.to_bits());
        let tile = game::clicked_point::tile_of((x, y)).unwrap();
        let rally = |a: &Action| matches!(a, Action::SetRally { building: b, tile: t, .. } if *b == building && *t == tile);
        assert!(
            matches!(&sent[..], [Action::ClickPoint { x: px, y: py }, r] if *px == x && *py == y && rally(r)),
            "the exact point, then the rally on its tile: {sent:?}"
        );
        selection.selected = before;
    }

    /// An Airport's and an airplane's rally on one's own whole building with room name no unit, only the
    /// point (`crate::orders::rally_on`); a carrier's, a Barracks's and a Town Center's name it,
    /// and so does an Airport's on anything else: a damaged Granary, a foe's, a unit, itself,
    /// nothing.
    fn airport_rallies(world: &mut game::world::World<'_>, player: u8) {
        let (airport_class, plane_class, carrier_class) = (66, 5, 126);
        let (barracks, town, granary, citizen) = (34, 35, 52, 32);
        let foe = if player == 1 { 2 } else { 1 };
        #[allow(clippy::cast_precision_loss, reason = "a map's side")]
        let middle = (world.map().side() / 2) as f32 + 0.5;
        let mut put = |owner, class, hits| world.spawn(owner, class, middle, middle, hits).unwrap();
        let (airport, plane) = (put(player, airport_class, None), put(player, plane_class, None));
        let others = [carrier_class, barracks, town].map(|class| put(player, class, None));
        let on =
            [put(player, granary, Some(1)), put(foe, granary, None), put(player, citizen, None)];
        // Made as the game makes one, with the player's own full points.
        let whole = world.spawn_made(player, granary, (middle, middle)).unwrap();
        let points = |world: &game::world::World<'_>| world.unit(whole).unwrap().hit_points;
        assert_eq!(points(world), world.kind(player, granary).hit_points, "whole");
        let none = game::command::NO_TARGET;
        let sent = |building, target| crate::orders::rally_on(world, player, building, target);
        assert_eq!([airport, plane].map(|by| sent(by, whole)), [none; 2], "the point alone");
        assert_eq!(others.map(|by| sent(by, whole)), [whole; 3], "every other rally names it");
        for target in on.into_iter().chain([airport, none]) {
            for by in [airport, plane, others[0], others[1], others[2]] {
                assert_eq!(sent(by, target), target, "named as before");
            }
        }
    }

    /// A right press on the minimap (`Selection::order_to`): a selected army unit is sent a
    /// move to the centre of the tile under the point; a point past the map's edge is held to
    /// it; a selected building has its rally point set there instead.
    fn minimap_orders(
        selection: &mut Selection,
        world: &mut game::world::World<'_>,
        (x, y): (f32, f32),
    ) {
        use game::command::Action;
        let told = |a: &Action| matches!(a, Action::Select { .. } | Action::Unselect { .. });
        let unit = selection.selected[0];
        selection.outbox = Some(Vec::new());
        selection.order_to(world, (x + 6.5, y));
        let sent = selection.outbox.replace(Vec::new()).unwrap();
        // A lone unit is the move's first and last; the point is the tile's centre.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let centre = |v: f32| ((v as u16) as f32 + 0.5).to_bits();
        let both = u16::from(game::group_move::FIRST | game::group_move::LAST);
        assert!(
            matches!(sent[..], [Action::GroupMove { unit: u, x: px, y: py, settings, .. }]
                if u == unit && px == centre(x + 6.5) && py == centre(y)
                    && settings & both == both),
            "a move to the point's tile ({x}, {y}): {sent:?}"
        );
        // 00403542 sets "facing required" (`+0x1d` 1) and faces the point itself from the
        // selection's centre; no-engage (`+0x1c`) is set unless Control is held (bit 1).
        let (engage, required) = (game::group_move::ENGAGE, game::group_move::FACING_REQUIRED);
        let unit_at = world.unit(unit).map(|u| (u.x, u.y)).unwrap();
        let facing = rts_engine::scalar::atan2(-(x + 6.5 - unit_at.0), y - unit_at.1);
        assert!(
            matches!(sent[..], [Action::GroupMove { settings, yaw, .. }]
                if settings & required != 0 && settings & engage == 0
                    && yaw == facing.to_bits()),
            "facing the point, no-engage: {sent:?}"
        );
        selection.control = true;
        selection.order_to(world, (x + 6.5, y));
        selection.control = false;
        let engaged = selection.outbox.replace(Vec::new()).unwrap();
        assert!(
            matches!(engaged[..], [Action::GroupMove { settings, .. }] if settings & engage != 0),
            "Control lets the walkers fight on the way: {engaged:?}"
        );
        // Past the map, the nearest tile's centre, facing the point itself.
        #[allow(clippy::cast_precision_loss)]
        let far = (world.map().side() as f32 + 20.0, -5.0);
        selection.order_to(world, far);
        let (tx, ty) = game::closest_tile::closest_tile(world.map(), far);
        let on = u32::try_from(tx).ok().zip(u32::try_from(ty).ok());
        assert!(on.is_some_and(|(x, y)| world.map().tile(x, y).is_some()), "({tx}, {ty})");
        #[allow(clippy::cast_precision_loss)]
        let middle = |v: i64| (v as f32 + 0.5).to_bits();
        let facing = rts_engine::scalar::atan2(-(far.0 - unit_at.0), far.1 - unit_at.1);
        let held = selection.outbox.replace(Vec::new()).unwrap();
        assert!(
            matches!(held[..], [Action::GroupMove { x: px, y: py, yaw, .. }]
                if px == middle(tx) && py == middle(ty) && yaw == facing.to_bits()),
            "held to the map's edge: {held:?}"
        );
        // A building that does not fight: a tower's kind mask is a soldier's, and the original
        // walks a selection of towers (00403542 asks for the mask 0x10 exactly).
        let building = world.units().iter().find(|u| {
            u.alive
                && u.owner == selection.player
                && world.kind(u.owner, u.class).unit_class == 2
                && crate::kinds::of_unit(world, u.id) == crate::kinds::BUILDING
        });
        let Some(building) = building.map(|b| b.id) else { return };
        let before = std::mem::replace(&mut selection.selected, vec![building]);
        selection.order_to(world, (x, y));
        let mut rally = selection.outbox.take().unwrap();
        rally.retain(|a| !told(a));
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let tile = (x as u16, y as u16);
        let target = game::command::NO_TARGET;
        assert_eq!(
            rally,
            [Action::SetRally { building, tile, target }],
            "a building's rally point"
        );
        // A right click with buildings alone sets a rally point, its picker's flag up only when
        // every one is a Town Center, Capitol or Settlement (00403cf1); a unit among them makes
        // it an ordinary order.
        let object = world.unit(building).unwrap().class;
        let flag = super::RALLY_RESOURCE_OBJECTS.contains(&object);
        assert_eq!(
            selection.rallying(world, crate::kinds::of_selection(world, &selection.selected)),
            Some(flag),
            "object {object}"
        );
        selection.selected = vec![building, unit];
        assert_eq!(
            selection.rallying(world, crate::kinds::of_selection(world, &selection.selected)),
            None,
            "a unit among the buildings"
        );
        selection.selected = before;
        assert_eq!(
            selection.rallying(world, crate::kinds::of_selection(world, &selection.selected)),
            None,
            "units"
        );
    }

    /// A click on another player's unit that the person sees inspects it: nothing of the
    /// person's is selected, the inspected unit is what the box shows, and a right click then
    /// gives no order; a drag draws its box; a click on one of the person's own units ends the
    /// look.
    /// With nothing selected, the complex unit under the mouse shows its status bars
    /// (`DrawHealthBars_0050bc0b`'s `DAT_00912530`); hovering a selected unit draws nothing more,
    /// and a hovered unit out of the person's sight none.
    fn a_hovered_unit_shows_its_bars(
        world: &game::world::World<'_>,
        camera: &Camera,
        size: (u32, u32),
        unit: game::units::Unit,
    ) {
        let draw = |selection: &Selection, hovered| {
            let mut pixels = vec![0u32; (size.0 * size.1) as usize];
            selection.health_bars(world, camera, (size, hovered), &mut Canvas::new(&mut pixels));
            let bar = |p: &&u32| **p == super::HEALTH_COLOUR || **p == super::LOST_COLOUR;
            pixels.iter().filter(bar).count()
        };
        let complex =
            world.class(unit.class).is_some_and(|c| game::units::is_complex(c, unit.class));
        let mut nobody = Selection::new(unit.owner);
        assert_eq!(draw(&nobody, None), 0, "nothing selected, nothing hovered");
        let hovered = draw(&nobody, Some(unit.id));
        assert_eq!(hovered > 0, complex, "a hovered complex unit's bars, a simple one's none");
        nobody.selected = vec![unit.id];
        assert_eq!(draw(&nobody, Some(unit.id)), draw(&nobody, None), "drawn once when selected");
    }

    fn inspects_another_players_unit(
        world: &mut game::world::World<'_>,
        camera: &Camera,
        size: (u32, u32),
        unit: game::units::Unit,
    ) {
        let mut selection = Selection::new(unit.owner);
        let projector = camera.projector(size.0, size.1);
        #[allow(clippy::cast_precision_loss)]
        let on =
            |p: (f32, f32)| p.0 >= 0.0 && p.1 >= 0.0 && p.0 < size.0 as f32 && p.1 < size.1 as f32;
        let other = world.units().iter().copied().find(|u| {
            u.alive
                && u.owner != unit.owner
                && super::in_sight(world, unit.owner, u)
                && super::on_screen(world, &projector, u).is_some_and(on)
        });
        let Some(other) = other else {
            eprintln!("no other player's unit in sight on screen; skipping the inspection");
            return;
        };
        let (px, py) = super::on_screen(world, &projector, &other).unwrap();
        #[allow(clippy::cast_possible_truncation)]
        let (x, y) = (px.round() as i32, py.round() as i32);
        let person = crate::picker::Person { player: unit.owner, ..Default::default() };
        let own_there =
            super::nearest_unit(world, (camera, size), (x, y), person, |u| u.owner == unit.owner);
        if own_there.is_some() {
            eprintln!("one of the person's units stands over it; skipping the inspection");
            return;
        }
        let click = [
            Event::MouseDown { button: Button::Left, x, y },
            Event::MouseUp { button: Button::Left, x, y },
        ];
        selection.handle_all(&click, world, camera, size);
        assert!(selection.selected.is_empty(), "nothing of the person's selected");
        let inspected = selection.inspected.expect("the other's unit is inspected");
        assert_ne!(world.unit(inspected).unwrap().owner, unit.owner, "another player's");
        assert_eq!(selection.shown(), [inspected], "the box shows it");
        let orders = selection.orders;
        let right = [
            Event::MouseDown { button: Button::Right, x: x + 40, y },
            Event::MouseUp { button: Button::Right, x: x + 40, y },
        ];
        selection.handle_all(&right, world, camera, size);
        assert_eq!(selection.orders, orders, "an inspected unit takes no orders");
        selection.handle(
            &Event::MouseDown { button: Button::Left, x: 2, y: 2 },
            world,
            camera,
            size,
        );
        selection.handle(&Event::MouseMoved { x: 60, y: 50 }, world, camera, size);
        assert_eq!(selection.drag_box(), Some((2, 2, 60, 50)), "the drag's box");
        let mut pixels = vec![0u32; (size.0 * size.1) as usize];
        let drawn = selection.draw_drag_box(size, &mut Canvas::new(&mut pixels));
        assert!(drawn >= 2 * (58 + 48), "four sides");
        assert_eq!(pixels[(2 * size.0 + 30) as usize], 0x00ff_ffff, "on the top side");
        assert_eq!(pixels[(3 * size.0 + 30) as usize], 0, "its shadow one row under");
        assert_eq!(pixels[(20 * size.0 + 30) as usize], 0, "not inside");
        selection.handle(&Event::MouseUp { button: Button::Left, x: 2, y: 2 }, world, camera, size);
        assert!(selection.drag_box().is_none(), "released");
        let z = world.map().height_at(unit.x, unit.y).unwrap_or(0.0);
        let (ux, uy) = camera.project([unit.x, unit.y, z], size.0, size.1).unwrap();
        #[allow(clippy::cast_possible_truncation)]
        let (ux, uy) = (ux.round() as i32, uy.round() as i32);
        let mine = [
            Event::MouseDown { button: Button::Left, x: ux, y: uy },
            Event::MouseUp { button: Button::Left, x: ux, y: uy },
        ];
        selection.handle_all(&mine, world, camera, size);
        assert!(selection.inspected.is_none(), "the person's own selection ends the look");
    }

    /// The drag box's lines are `DrawPolygons` 00643274's: four black ones a pixel down and to
    /// the right, then four white ones, the top side a pixel longer and the bottom a row up.
    #[test]
    fn the_drag_box_is_eight_lines_black_then_white() {
        let lines = super::drag_lines((10, 20, 50, 80));
        assert_eq!(lines[0], (((11.0, 21.0), (51.0, 21.0)), 0), "the shadow's top");
        assert_eq!(lines[2], (((11.0, 80.0), (51.0, 80.0)), 0), "the shadow's bottom stays");
        assert_eq!(lines[3], (((51.0, 21.0), (51.0, 81.0)), 0), "the shadow's right");
        assert_eq!(lines[4], (((10.0, 20.0), (51.0, 20.0)), 0xff_ffff), "white, a pixel longer");
        assert_eq!(lines[6], (((10.0, 79.0), (50.0, 79.0)), 0xff_ffff), "the bottom a row up");
        assert_eq!(lines[7], (((50.0, 20.0), (50.0, 80.0)), 0xff_ffff), "the right side");
    }

    /// The data's selection sizes, the rings' (`view::rings`).
    #[test]
    fn the_selection_ring_is_sized_from_the_class() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Ok(objects) = std::fs::read(root.join("game/data/db/dbobjects.dat")) else {
            eprintln!("no game data; skipping the class sizes");
            return;
        };
        let table = db::Table::parse(&objects, db::generated::dbobjects::RECORD_BYTES).unwrap();
        let sizes = crate::scene::selection_sizes(&table);
        assert_eq!(sizes.get(&312), Some(&0.4), "Cav09 - Imperial Cuirassier Sword");
        assert!(sizes.values().all(|s| *s > 0.0 && *s <= 6.0), "sizes 0 to 6 in the data");
    }

    /// A test of which kind of unit one is.
    type Kind<'a> = dyn Fn(&game::units::Unit) -> bool + 'a;

    /// Waterloo's scenario path under the repository, when the user's game data is there.
    fn waterloo() -> Option<(std::path::PathBuf, String)> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return None;
        }
        Some((root, scenario.to_str().unwrap().to_owned()))
    }

    /// Reported in play: a drag box sometimes selected nothing on release. Over Waterloo's
    /// running world, with synthetic events: a press, moves and a release each in its own
    /// frame box the unit; a release past the frame's corner is taken at the corner and
    /// boxes too; a drag of three pixels is a click on the unit under it; with Shift a box
    /// round another unit adds it to the selection.
    #[test]
    fn drags_select_across_frames_and_past_the_frame() {
        let Some((root, path)) = waterloo() else { return };
        let mut simulation = crate::sim::Sim::from_path(&root, &path).unwrap();
        let mut classes = vec![game::classes::Class::default(); game::classes::CLASS_COUNT_MAX];
        let objects = std::fs::read(root.join("game/data/db/dbobjects.dat")).unwrap();
        game::classes::load(&objects, &mut classes).unwrap();
        let mut world = simulation.world().unwrap();
        let unit = army_unit(&world, &classes);
        let size = (320u32, 240u32);
        let camera = Camera::top_down((unit.x, unit.y, 0.0), 1.0);
        let at = |world: &game::world::World<'_>, u: &game::units::Unit| {
            let z = world.map().height_at(u.x, u.y).unwrap_or(0.0);
            let (px, py) = camera.project([u.x, u.y, z], size.0, size.1).unwrap();
            #[allow(clippy::cast_possible_truncation)]
            (px.round() as i32, py.round() as i32)
        };
        let (cx, cy) = at(&world, &unit);
        let mut selection = Selection::new(unit.owner);
        let left = Button::Left;
        for frame in [
            [Event::MouseDown { button: left, x: cx - 30, y: cy - 30 }],
            [Event::MouseMoved { x: cx, y: cy }],
            [Event::MouseMoved { x: cx + 30, y: cy + 30 }],
            [Event::MouseUp { button: left, x: cx + 30, y: cy + 30 }],
        ] {
            selection.handle_all(&frame, &mut world, &camera, size);
        }
        assert!(selection.selected.contains(&unit.id), "the box over four frames takes it");
        assert!(!selection.pressing(), "released");
        let past = [
            Event::MouseDown { button: left, x: cx - 30, y: cy - 30 },
            Event::MouseUp { button: left, x: 5000, y: 5000 },
        ];
        selection.selected.clear();
        selection.handle_all(&past, &mut world, &camera, size);
        assert!(selection.selected.contains(&unit.id), "a release past the corner boxes");
        let tiny = [
            Event::MouseDown { button: left, x: cx, y: cy },
            Event::MouseMoved { x: cx + 3, y: cy + 2 },
            Event::MouseUp { button: left, x: cx + 3, y: cy + 2 },
        ];
        selection.handle_all(&tiny, &mut world, &camera, size);
        assert_eq!(selection.selected.len(), 1, "a three-pixel drag is a click on one unit");
        let first = selection.selected[0];
        let far = |u: &&game::units::Unit| {
            let (x, y) = at(&world, u);
            u.alive
                && u.owner == unit.owner
                && (x - cx).abs() > 20
                && (x - cx).abs() < 140
                && (y - cy).abs() < 100
                && classes[usize::from(u.class)].maximum_velocity > 0.0
        };
        let Some(other) = world.units().iter().find(far).copied() else {
            eprintln!("no second unit on screen; skipping Shift");
            return;
        };
        let (ox, oy) = at(&world, &other);
        let shifted = [
            Event::KeyDown(platform::KEY_SHIFT),
            Event::MouseDown { button: left, x: ox - 6, y: oy - 6 },
            Event::MouseUp { button: left, x: ox + 6, y: oy + 6 },
            Event::KeyUp(platform::KEY_SHIFT),
        ];
        selection.handle_all(&shifted, &mut world, &camera, size);
        assert!(selection.selected.contains(&first), "Shift keeps the selection");
        assert!(selection.selected.contains(&other.id), "and adds the box's units");
    }

    /// Reported in play: another player's units could not be clicked to inspect them. Over
    /// Waterloo in the play camera (perspective, farthest zoom, 1024 × 768), a click on the
    /// body of each kind the original lets a player inspect, halfway up its model's box: an
    /// ally's or enemy's unit and building, a tree and an animal. Each is inspected (nothing
    /// of the person's selected, the status box shows it), and for the building the click
    /// was more than the feet's 12 pixels from every unit's feet, which the port's pick alone
    /// missed.
    #[test]
    fn clicks_inspect_every_kind_of_foreign_unit() {
        let Some((root, path)) = waterloo() else { return };
        let mut simulation = crate::sim::Sim::from_path(&root, &path).unwrap();
        let units = crate::scene::Units::from_path(&root, &path).unwrap();
        let models = crate::scene::models_of(&units);
        let boxes = crate::scene::pick_boxes(&units, &models);
        assert!(!boxes.is_empty(), "the models have boxes");
        let mut classes = vec![game::classes::Class::default(); game::classes::CLASS_COUNT_MAX];
        let objects = std::fs::read(root.join("game/data/db/dbobjects.dat")).unwrap();
        game::classes::load(&objects, &mut classes).unwrap();
        let mut world = simulation.world().unwrap();
        let player = 1u8;
        let size = (1024u32, 768u32);
        let mut memory = crate::scene::Remembered::new();
        memory.update(&world);
        let fogged = super::remembered_ids(memory.all(), player);
        let still = |u: &game::units::Unit| classes[usize::from(u.class)].maximum_velocity <= 0.0;
        let kinds: [(&str, &Kind<'_>); 4] = [
            ("another's unit", &|u| u.owner > 0 && u.owner != player && !still(u)),
            ("another's building", &|u| u.owner > 0 && u.owner != player && still(u)),
            ("a tree", &|u| u.owner == 0 && still(u)),
            ("an animal", &|u| u.owner == 0 && !still(u)),
        ];
        let mut inspected_kinds = 0;
        for (kind, matches) in kinds {
            let candidates: Vec<game::units::Unit> = world
                .units()
                .iter()
                .filter(|u| u.alive && matches(u) && boxes.contains_key(&u.class))
                .filter(|u| super::viewable(&world, player, u, &fogged))
                .copied()
                .collect();
            let Some(target) = candidates.first().copied() else {
                eprintln!("no {kind} in sight; skipping it");
                continue;
            };
            let ground = world.map().height_at(target.x, target.y).unwrap_or(0.0);
            let camera = Camera::perspective((target.x, target.y), ground, 1.0);
            let [least, most] = boxes[&target.class];
            let middle = [target.x, target.y, ground + 0.5 * (least[2] + most[2])];
            let (px, py) = camera.project(middle, size.0, size.1).unwrap();
            #[allow(clippy::cast_possible_truncation)]
            let (x, y) = (px as i32, py as i32);
            let mut selection = Selection::new(player);
            selection.pick_boxes = boxes.clone();
            let click = [
                Event::MouseDown { button: Button::Left, x, y },
                Event::MouseUp { button: Button::Left, x, y },
            ];
            selection.handle_all(&click, &mut world, &camera, size);
            let person = crate::picker::Person::default();
            let feet = super::nearest_unit(&world, (&camera, size), (x, y), person, |_| true);
            let shown = selection.inspected.and_then(|id| world.unit(id)).copied();
            eprintln!("{kind}: class {} at ({x}, {y}), feet near: {feet:?}", target.class);
            let shown = shown.unwrap_or_else(|| panic!("{kind} is inspected"));
            assert!(selection.selected.is_empty(), "nothing of the person's selected");
            assert_eq!(selection.shown(), [shown.id], "the status box shows it");
            assert!(matches(&shown), "{kind}: the kind clicked");
            if kind == "another's building" {
                // The picker's ray between the near and far planes may find the building's own model.
                assert!(
                    feet.is_none_or(|id| id == shown.id),
                    "the body, not the feet, was clicked"
                );
            }
            inspected_kinds += 1;
        }
        assert!(inspected_kinds >= 2, "Waterloo has others' units and nature in sight");
        // What is drawn only as remembered (a building or nature out of sight now) is not
        // viewed: the original holds a fog image of it (`EEPlayer::SelectUnit`'s fog test).
        let remembered = world.units().iter().copied().find(|u| {
            u.alive
                && u.owner != player
                && boxes.contains_key(&u.class)
                && super::in_sight(&world, player, u)
                && !super::viewable(&world, player, u, &fogged)
        });
        let Some(target) = remembered else {
            eprintln!("nothing remembered out of sight; skipping the fog test");
            return;
        };
        let ground = world.map().height_at(target.x, target.y).unwrap_or(0.0);
        let camera = Camera::perspective((target.x, target.y), ground, 1.0);
        let (px, py) = camera.project([target.x, target.y, ground], size.0, size.1).unwrap();
        #[allow(clippy::cast_possible_truncation)]
        let (x, y) = (px as i32, py as i32);
        let mut selection = Selection::new(player);
        selection.pick_boxes = boxes.clone();
        selection.remember(memory.all());
        let click = [
            Event::MouseDown { button: Button::Left, x, y },
            Event::MouseUp { button: Button::Left, x, y },
        ];
        selection.handle_all(&click, &mut world, &camera, size);
        assert_ne!(selection.inspected, Some(target.id), "a fog image is not viewed");
    }

    /// The farther zoom's clicks and boxes reach as far as it draws: over Waterloo, at the
    /// farthest zoom, a unit of the person's near the top of a 1024 × 768 frame, farther than
    /// the original's rear plane, is selected by a click and by a box.
    #[test]
    fn the_farther_zoom_selects_past_the_original_rear_plane() {
        use view::scene::{REAR, Reach};
        let Some((root, path)) = waterloo() else { return };
        let mut simulation = crate::sim::Sim::from_path(&root, &path).unwrap();
        let units = crate::scene::Units::from_path(&root, &path).unwrap();
        let models = crate::scene::models_of(&units);
        let mut world = simulation.world().unwrap();
        let size = (1024u32, 768u32);
        let player = 1;
        let mobile = |u: &&game::units::Unit| {
            u.alive && u.owner == player && world.kind(player, u.class).maximum_velocity > 0.0
        };
        let unit = *world.units().iter().find(mobile).expect("a unit of the person's");
        let ground = world.map().height_at(unit.x, unit.y).unwrap_or(0.0);
        // The camera looks along (−1, 1): 11 tiles short of the unit puts it up the frame.
        let short = 11.0 * core::f32::consts::FRAC_1_SQRT_2;
        let mut camera = Camera::perspective((unit.x + short, unit.y - short), ground, 1.0);
        camera.set_reach(Reach::FARTHER);
        let projector = camera.projector(size.0, size.1);
        let (px, py) = super::on_screen(&world, &projector, &unit).expect("in view");
        assert!(projector.depth([unit.x, unit.y, ground]) > REAR, "past the original's");
        assert!(py > 0.0 && px > 0.0, "on the frame");
        #[allow(clippy::cast_possible_truncation)]
        let (x, y) = (px.round() as i32, py.round() as i32);
        let left = Button::Left;
        for (from, to) in [((x, y), (x, y)), ((x - 25, y - 25), (x + 25, y + 25))] {
            let mut selection = Selection::new(player);
            selection.pick_boxes = crate::scene::pick_boxes(&units, &models);
            let drag = [
                Event::MouseDown { button: left, x: from.0, y: from.1 },
                Event::MouseUp { button: left, x: to.0, y: to.1 },
            ];
            selection.handle_all(&drag, &mut world, &camera, size);
            assert!(selection.selected.contains(&unit.id), "selected from {from:?} to {to:?}");
        }
    }

    /// Presses and releases `button` at the pixel over `target`'s feet, from above it in the
    /// play camera, and returns the pixel.
    fn click_on(
        selection: &mut Selection,
        world: &mut game::world::World<'_>,
        target: u32,
        button: Button,
    ) -> (i32, i32) {
        let size = (1024u32, 768u32);
        let unit = *world.unit(target).unwrap();
        let ground = world.map().height_at(unit.x, unit.y).unwrap_or(0.0);
        let camera = Camera::perspective((unit.x, unit.y), ground, 1.0);
        let (px, py) = camera.project([unit.x, unit.y, ground], size.0, size.1).unwrap();
        #[allow(clippy::cast_possible_truncation)]
        let (x, y) = (px.round() as i32, py.round() as i32);
        let click = [Event::MouseDown { button, x, y }, Event::MouseUp { button, x, y }];
        selection.handle_all(&click, world, &camera, size);
        (x, y)
    }

    /// Clicks both buttons all over a frame around `node`, which stands without hit points, with
    /// nothing selected and with `walker`, and asks for the pointer at each place and over the
    /// node: a click that finds no model looks at every standing unit's feet, this one's too.
    /// Reported in play: such a click ended the game on "only the living are drawn and picked".
    fn clicks_everywhere(world: &mut game::world::World<'_>, player: u8, walker: u32, node: u32) {
        let size = (1024u32, 768u32);
        let unit = *world.unit(node).unwrap();
        assert!(!unit.alive && crate::picker::stands(world, &unit), "it stands, struck to none");
        let ground = world.map().height_at(unit.x, unit.y).unwrap_or(0.0);
        let camera = Camera::perspective((unit.x, unit.y), ground, 1.0);
        let projector = camera.projector(size.0, size.1);
        let (px, py) = super::on_screen(world, &projector, &unit).expect("in view");
        #[allow(clippy::cast_possible_truncation)]
        let at = (px.round() as i32, py.round() as i32);
        let found = super::nearest_feet(world, &camera, size, at, |u| u.id == node);
        assert_eq!(found, Some(node), "its feet are found");
        for selected in [vec![], vec![walker]] {
            let shown = crate::hover::pointer(world, player, &selected, Some(node));
            assert!(usize::from(shown) < crate::pointer::FILES.len(), "a pointer the game has");
            for at in 0..48i32 {
                let (x, y) = (at % 8 * 128 + 60, at / 8 * 128 + 60);
                for button in [Button::Left, Button::Right] {
                    let mut selection = Selection::new(player);
                    selection.selected = selected.clone();
                    let click =
                        [Event::MouseDown { button, x, y }, Event::MouseUp { button, x, y }];
                    selection.handle_all(&click, world, &camera, size);
                }
            }
        }
    }

    /// Reported in play: once a citizen had taken from a patch, a mine or a tree it could not be
    /// clicked again, nor could a dead animal. The gatherers' strikes take its hit points before
    /// the first take, and the original's clicks ask for a resource left, not hit points
    /// (0055b2e2, 00403cf1). Over Waterloo's running world, a citizen sent by a right click
    /// takes from one of each (an untouched one is inspected first); then a left click inspects
    /// it, it stays inspected with its ring and its amount, and a right click has the citizen,
    /// walked away, gather from it again. Emptied, no click finds it.
    #[test]
    fn a_resource_taken_from_is_still_clicked() {
        use game::behavior::Target;
        let Some((root, path)) = waterloo() else { return };
        let mut simulation = crate::sim::Sim::from_path(&root, &path).unwrap();
        let mut world = simulation.world().unwrap();
        let player = 1u8;
        let class = |id: u16| world.class(id).copied().unwrap();
        // Beside the person's walker farthest from every other player's units.
        let on_map = |u: &&game::units::Unit| u.alive && !u.held;
        let far = |u: &game::units::Unit| {
            let others = world.units().iter().filter(on_map).filter(|o| o.owner > 0);
            let others = others.filter(|o| o.owner != player);
            others.map(|o| (o.x - u.x).hypot(o.y - u.y)).fold(f32::MAX, f32::min)
        };
        let walkers = world
            .units()
            .iter()
            .filter(on_map)
            .filter(|u| u.owner == player && class(u.class).maximum_velocity > 0.0);
        let home = *walkers.max_by(|a, b| far(a).total_cmp(&far(b))).expect("a walker");
        let classes = || (0..u16::MAX).take_while(|c| world.class(*c).is_some());
        let of = |resource: i32, animal: bool| {
            let fits = |c: &u16| {
                let class = class(*c);
                class.resource_type == resource
                    && class.animal == animal
                    && (animal || class.unit_class <= 1)
                    && class.hit_points > 0
                    && crate::kinds::pickable(&class, *c)
            };
            classes().find(fits)
        };
        let nodes = [
            ("a tree", of(3, false)),
            ("a patch", of(2, false)),
            ("a gold mine", of(5, false)),
            ("an animal", of(2, true)),
        ];
        let citizens: Vec<u16> = classes().filter(|c| class(*c).unit_class == 6).collect();
        let mut struck = Vec::new();
        for (kind, node) in nodes {
            let node = node.unwrap_or_else(|| panic!("a class of {kind}"));
            // Some tiles off, on a tile with nothing within three tiles of it.
            let near = |world: &mut game::world::World<'_>, owner: u8, class: u16| {
                let offsets = (4..60u8).flat_map(|r| (0..64u8).map(move |a| (r, a)));
                let even = world.class(class).is_some_and(|c| c.tile_size % 2 == 0);
                let middle = if even { 0.0 } else { 0.5 };
                let clear = |x: f32, y: f32| {
                    let near = |u: &game::units::Unit| (u.x - x).hypot(u.y - y) < 3.0;
                    !world.units().iter().any(near)
                };
                let (x, y) = offsets
                    .map(|(r, a)| (f32::from(r), f32::from(a) * core::f32::consts::PI / 32.0))
                    .map(|(r, a)| (home.x + r * a.cos(), home.y + r * a.sin()))
                    .map(|(x, y)| (x.floor() + middle, y.floor() + middle))
                    .find(|(x, y)| clear(*x, *y))
                    .unwrap_or_else(|| panic!("room for class {class}"));
                world.spawn(owner, class, x, y, None).unwrap()
            };
            let id = near(&mut world, 0, node);
            let citizen = citizens.iter().find_map(|c| {
                let citizen = near(&mut world, player, *c);
                world.may_gather(citizen, id).then_some(citizen)
            });
            let citizen = citizen.unwrap_or_else(|| panic!("a citizen who gathers {kind}"));
            for _ in 0..20 {
                world.step();
            }
            let gathers = |world: &game::world::World<'_>| {
                let goal = world.unit(citizen).unwrap().goal;
                // A living animal is hunted first.
                match goal.target {
                    Target::Gather { resource, .. } => resource == Some(id),
                    Target::Unit { id: prey, .. } => prey == id,
                    _ => false,
                }
            };
            let mut selection = Selection::new(player);
            click_on(&mut selection, &mut world, id, Button::Left);
            assert_eq!(selection.inspected, Some(id), "{kind}, untouched");
            selection.selected = vec![citizen];
            click_on(&mut selection, &mut world, id, Button::Right);
            world.step();
            assert!(gathers(&world), "{kind}, untouched: sent to gather");
            let whole = world.unit(id).unwrap().amount;
            let taken = (0..6_000).any(|_| {
                world.step();
                world.unit(id).is_some_and(|u| u.amount < whole)
            });
            assert!(taken, "{kind}: the citizen takes from it");
            let node = *world.unit(id).unwrap();
            assert!(!node.alive && node.hit_points == 0, "{kind}: struck to no hit points");
            // The citizen goes off, so that no click finds it instead.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a tile")]
            let away =
                game::command::Action::Move { unit: citizen, goal: (home.x as u16, home.y as u16) };
            selection.command(&mut world, away);
            for _ in 0..100 {
                world.step();
            }
            assert!(!gathers(&world), "{kind}: the citizen left it");
            let mut selection = Selection::new(player);
            click_on(&mut selection, &mut world, id, Button::Left);
            assert_eq!(selection.inspected, Some(id), "{kind}, taken from: inspected");
            selection.handle_all(&[], &mut world, &Camera::top_down((1.0, 1.0, 0.0), 1.0), (8, 8));
            assert_eq!(selection.shown(), [id], "{kind}: it stays inspected");
            let held = crate::panel::carried(&world, id).expect("an amount shown");
            assert_eq!(held.amount, world.unit(id).unwrap().amount, "{kind}: what is left");
            selection.selected = vec![citizen];
            selection.inspected = None;
            click_on(&mut selection, &mut world, id, Button::Right);
            world.step();
            assert!(gathers(&world), "{kind}, taken from: gathered from again");
            struck.push(id);
            eprintln!("{kind}: class {} {whole} to {}", node.class, node.amount);
            let mut empty = node;
            empty.amount = 0;
            assert!(crate::picker::stands(&world, &node), "{kind} is found");
            assert!(!crate::picker::stands(&world, &empty), "{kind} emptied is not");
        }
        assert_eq!(struck.len(), nodes.len(), "one of each");
        for id in struck {
            clicks_everywhere(&mut world, player, home.id, id);
        }
    }

    /// One selected unit's bar stands where its class's height puts it: raised from half a tile
    /// to three tiles, its top row moves up the screen; and it is drawn in the original's pure
    /// green and red.
    fn bars_stand_at_their_models_heights(
        world: &game::world::World<'_>,
        camera: &Camera,
        size: (u32, u32),
        unit: game::units::Unit,
    ) {
        let mut alone = Selection::new(unit.owner);
        alone.selected = vec![unit.id];
        let top_row = |selection: &Selection| {
            let mut pixels = vec![0u32; (size.0 * size.1) as usize];
            selection.health_bars(world, camera, (size, None), &mut Canvas::new(&mut pixels));
            let bar = |p: &u32| *p == super::HEALTH_COLOUR || *p == super::LOST_COLOUR;
            pixels.iter().position(bar).map(|at| at / size.0 as usize)
        };
        alone.bar_heights.insert(unit.class, 0.5);
        let low = top_row(&alone).expect("a bar half a tile up");
        alone.bar_heights.insert(unit.class, 3.0);
        let high = top_row(&alone).expect("a bar three tiles up");
        eprintln!("the bar's top row: {low} at half a tile, {high} at three");
        assert!(high < low, "a taller model's bar stands higher on the screen");
        assert_eq!((super::HEALTH_COLOUR, super::LOST_COLOUR), (0x0000_ff00, 0x00ff_0000));
    }

    /// A bar stands over its model: straight up from a level unit on the ground, above a flier
    /// by its height in the air, and to the side of one banked a quarter turn.
    #[test]
    fn a_bar_stands_where_its_model_does() {
        let ground = [10.0, 20.0, 1.0];
        let level = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
        assert_eq!(super::bar_place(ground, &(level, 0.0), 2.0), [10.0, 20.0, 3.0]);
        assert_eq!(super::bar_place(ground, &(level, 5.0), 2.0), [10.0, 20.0, 8.0]);
        let banked = [0.0, 0.0, 1.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0];
        assert_eq!(super::bar_place(ground, &(banked, 5.0), 2.0), [12.0, 20.0, 6.0]);
    }

    /// A selected unit out of view just ahead of the camera's own plane shows no bars, and the
    /// frame is drawn. A group ordered to a far target, with the camera moved there, walked
    /// through that plane in a game NeoEE had joined, and the host's game ended on it.
    #[test]
    fn a_unit_beside_the_camera_shows_no_bars() {
        let size = (1024u32, 768u32);
        let camera = Camera::perspective((39.0, 71.5), 0.0, 1.0);
        let projector = camera.projector(size.0, size.1);
        let on_map = |t: f32| [39.0, 71.5 + 200.0 * t, 0.0];
        let ahead = |t: f32| projector.project(on_map(t)).is_some();
        // The camera stands south or north of what it looks at.
        let behind = if ahead(1.0) { -1.0f32 } else { 1.0 };
        assert!(ahead(0.0) && !ahead(behind), "the plane crosses the ground between");
        let (mut near, mut far) = (0.0f32, behind);
        for _ in 0..80 {
            let middle = (near + far) * 0.5;
            if ahead(middle) { near = middle } else { far = middle }
        }
        let mut pixels = vec![0u32; (size.0 * size.1) as usize];
        for (plain, mana) in [(false, None), (false, Some(0.5)), (true, None)] {
            let shares = vec![0.5];
            let bars = super::UnitBars { place: on_map(near), mana, shares, plain };
            bars.draw((&camera, size, size), &mut Canvas::new(&mut pixels));
        }
        let (_, y) = projector.project(on_map(near)).expect("ahead of the camera");
        assert!(y.abs() + 2.0 == y.abs(), "too far away to tell two pixels: {y}");
        assert!(pixels.iter().all(|p| *p == 0), "nothing drawn");
        let bars =
            super::UnitBars { place: on_map(0.0), mana: None, shares: vec![0.5], plain: false };
        bars.draw((&camera, size, size), &mut Canvas::new(&mut pixels));
        assert!(pixels.contains(&super::HEALTH_COLOUR), "a unit in view has its bar");
    }

    /// Reported in play: a building's bar in the world filled before the building was whole.
    /// Over Waterloo, the player is granted techs until one raises the maximum hit points of a
    /// class above the tables'; a unit of that class with the tables' hit points then shows
    /// that share of the raised maximum, not a full bar.
    #[test]
    fn a_bar_is_a_share_of_the_owners_maximum() {
        let Some((root, path)) = waterloo() else { return };
        let mut simulation = crate::sim::Sim::from_path(&root, &path).unwrap();
        let mut world = simulation.world().unwrap();
        let player = 1u8;
        let classes: Vec<u16> = (0..u16::MAX).take_while(|c| world.class(*c).is_some()).collect();
        let raised = |world: &game::world::World<'_>| {
            classes.iter().copied().find(|c| {
                let class = world.class(*c).unwrap();
                game::units::is_complex(class, *c)
                    && class.hit_points > 0
                    && world.kind(player, *c).hit_points > class.hit_points
            })
        };
        let mut granted = 0;
        while raised(&world).is_none() && granted < 4000 {
            world.grant(player, granted);
            granted += 1;
        }
        let class = raised(&world).expect("a tech that raises hit points");
        let base = world.class(class).unwrap().hit_points;
        let most = world.kind(player, class).hit_points;
        let home = *world.units().iter().find(|u| u.alive && u.owner == player).unwrap();
        let id = world.spawn(player, class, home.x, home.y, Some(base)).unwrap();
        let unit = *world.unit(id).unwrap();
        assert_eq!(unit.hit_points, base, "the tables' hit points, short of the maximum");
        let bars = Selection::new(player).bars_of(&world, &unit).expect("bars");
        #[allow(clippy::cast_precision_loss, reason = "hit points")]
        let share = base as f32 / most as f32;
        assert!(share < 1.0, "not whole");
        assert_eq!(bars.shares[0], share, "{base} of {most}");
    }

    /// A status bar half full at row 0, as `FUN_00509fdd` lays it on a 64 × 16 frame from the
    /// point (32.4, 8.7): its left floored from 32.4 − 12 to 20, its top to 8, two rows high;
    /// the health's three quarters to 29 shaded at its top right, its quarter to 32 shaded at
    /// its top left, the loss's to 41 and 44 the same; nothing outside. Row 1 stands a lift
    /// (5) higher, and a full bar has no red.
    #[test]
    fn a_status_bar_is_shaded_as_the_original_lays_it() {
        let (width, height) = (64u32, 16u32);
        let place = super::Bar { point: (32.4, 8.7), wide: 24, high: 2.0, raised: 5.0 };
        let mut pixels = vec![0u32; (width * height) as usize];
        let colours = (super::HEALTH_COLOUR, super::LOST_COLOUR);
        let written = {
            let mut canvas = Canvas::new(&mut pixels);
            let mut frame = canvas.frame(width, height);
            super::shaded_bar(&mut frame, place, 0, 0.5, colours)
        };
        assert_eq!(written, 48, "24 by 2 pixels");
        let at = |x: u32, y: u32| pixels[(y * width + x) as usize];
        assert_eq!(at(20, 8), super::HEALTH_COLOUR, "the corner left unshaded");
        assert_eq!(at(29, 8), super::SHADE_COLOUR, "the second rhombus's shaded corner");
        assert_eq!(at(41, 8), super::SHADE_COLOUR, "the loss's second rhombus");
        assert_eq!(at(43, 9), super::LOST_COLOUR, "the loss away from its shading");
        let between = at(28, 8);
        assert!(between >> 16 > 0xc0 && between >> 16 < 0xe5, "shading toward the corner");
        assert_eq!((at(19, 8), at(44, 8), at(30, 10), at(30, 7)), (0, 0, 0, 0), "nothing outside");
        let mut full = vec![0u32; (width * height) as usize];
        {
            let mut canvas = Canvas::new(&mut full);
            let mut frame = canvas.frame(width, height);
            assert_eq!(super::shaded_bar(&mut frame, place, 1, 1.0, colours), 48);
        }
        assert!(full[(3 * width + 20) as usize] == super::HEALTH_COLOUR, "row 1 at 8.7 − 5");
        assert!(!full.contains(&super::LOST_COLOUR), "a full bar has no loss");
    }

    /// Control with 1 stores the selection as group 1; Shift with a click on a selected unit
    /// takes it out and another puts it back; 1 alone brings the whole group back.
    fn groups_and_shift(
        selection: &mut Selection,
        world: &mut game::world::World<'_>,
        camera: &Camera,
        size: (u32, u32),
    ) {
        // Control with 1 stores the box as group 1; a click on the one unit then picks it alone,
        // Shift with a click on it keeps it, Control with a click takes it out and puts it
        // back, and 1 brings the whole group back.
        let boxed = selection.selected.clone();
        let one = platform::KEY_DIGITS[0];
        // Making a group sorts the selection too, and the group is its copy.
        let mut mixed: Vec<u32> = (world.units().iter())
            .filter(|u| u.alive && !u.held && u.hit_points > 0 && u.owner == selection.player)
            .map(|u| u.id)
            .take(40)
            .collect();
        let mut sorted = mixed.clone();
        world.saved_group_order(selection.player, &mut sorted);
        if sorted == mixed {
            mixed.reverse();
            sorted.clone_from(&mixed);
            world.saved_group_order(selection.player, &mut sorted);
        }
        assert_ne!(sorted, mixed, "units the sort moves");
        selection.selected = mixed;
        selection.save_group(9, world);
        assert_eq!(selection.selected, sorted);
        assert_eq!(selection.groups[9], sorted);
        selection.selected.clone_from(&boxed);
        for event in [
            Event::KeyDown(platform::KEY_CONTROL),
            Event::KeyDown(one),
            Event::KeyUp(platform::KEY_CONTROL),
        ] {
            selection.handle(&event, world, camera, size);
        }
        let first = selection.selected[0];
        selection.selected = vec![first];
        selection.handle(&Event::KeyDown(platform::KEY_SHIFT), world, camera, size);
        selection.click(Some(first));
        assert_eq!(selection.selected, [first], "Shift and a click never take a unit out");
        selection.handle(&Event::KeyUp(platform::KEY_SHIFT), world, camera, size);
        selection.handle(&Event::KeyDown(platform::KEY_CONTROL), world, camera, size);
        selection.click(Some(first));
        assert!(selection.selected.is_empty(), "Control and a click take a selected unit out");
        selection.click(Some(first));
        assert_eq!(selection.selected, [first], "and put it back");
        selection.handle(&Event::KeyUp(platform::KEY_CONTROL), world, camera, size);
        // Control's press of the digit counts for a double press too: this one is long after it.
        selection.digits = [None; super::GROUPS];
        selection.handle(&Event::KeyDown(one), world, camera, size);
        assert_eq!(selection.selected, boxed, "the digit recalls the group");
        // The same digit again at once centres the camera on the group's first unit.
        assert!(selection.jump.is_none(), "one press does not move the camera");
        selection.handle(&Event::KeyDown(one), world, camera, size);
        let leader = world.unit(boxed[0]).unwrap();
        assert_eq!(selection.jump.take(), Some((leader.x, leader.y)), "a second press centres");
        // Shift with a digit adds the group to a selection of one, keeping that one first.
        selection.selected = vec![boxed[0]];
        let zero = platform::KEY_ZERO;
        for event in [Event::KeyDown(platform::KEY_CONTROL), Event::KeyDown(zero)] {
            selection.handle(&event, world, camera, size);
        }
        selection.handle(&Event::KeyUp(platform::KEY_CONTROL), world, camera, size);
        selection.selected = boxed[1..].to_vec();
        selection.handle(&Event::KeyDown(platform::KEY_SHIFT), world, camera, size);
        selection.handle(&Event::KeyDown(zero), world, camera, size);
        selection.handle(&Event::KeyUp(platform::KEY_SHIFT), world, camera, size);
        let mut joined = boxed[1..].to_vec();
        joined.push(boxed[0]);
        assert_eq!(selection.selected, joined, "0 is the tenth group, and Shift adds it");
        // With nothing selected Control and the digit leave the group; Alt and the digit select
        // it and centre at once; two modifiers together are no binding.
        let kept = selection.groups[super::GROUPS - 1].clone();
        let (alt, control) = (platform::KEY_ALT, platform::KEY_CONTROL);
        let mut with = |selection: &mut Selection, held: &[platform::Key]| {
            let downs = held.iter().chain([&zero]).map(|k| Event::KeyDown(*k));
            for event in downs.chain(held.iter().map(|k| Event::KeyUp(*k))) {
                selection.handle(&event, world, camera, size);
            }
            selection.selected.clone()
        };
        selection.selected.clear();
        selection.jump = None;
        assert!(with(selection, &[control]).is_empty());
        assert_eq!(selection.groups[super::GROUPS - 1], kept, "nothing selected keeps the group");
        assert!(with(selection, &[control, alt]).is_empty(), "two modifiers");
        assert!(selection.jump.is_none());
        assert_eq!(with(selection, &[alt]), kept, "the group");
        assert!(selection.jump.take().is_some(), "and its place");
        let player = selection.player;
        let mine: Vec<u32> = world
            .units()
            .iter()
            .filter(|u| u.alive && u.hit_points > 0 && u.owner == player)
            .map(|u| u.id)
            .take(3)
            .collect();
        // The same units in another order send no command, and the new order is kept.
        assert!(mine.len() > 1, "units to put in another order");
        selection.selected.clone_from(&mine);
        selection.tell(world);
        let outbox = selection.outbox.replace(Vec::new());
        selection.selected.reverse();
        selection.tell(world);
        assert_eq!(selection.outbox.as_ref().map(Vec::len), Some(0), "nothing to tell");
        assert_ne!(selection.selected, mine, "in the new order");
        // A group that holds a unit twice, recalled over its own units, selects it once, where it
        // stands first (005f9383 passes over a unit held), and there is nothing to tell.
        let zero_group = super::GROUPS - 1;
        let before = selection.groups[zero_group].clone();
        selection.selected.clone_from(&mine);
        selection.tell(world);
        selection.groups[zero_group] = [&mine[..], &mine[..1]].concat();
        selection.recall(zero_group, world);
        assert_eq!(selection.selected, mine, "each once");
        selection.tell(world);
        assert_eq!(selection.outbox.as_ref().map(Vec::len), Some(0), "nothing to tell");
        selection.groups[zero_group] = before;
        selection.outbox = outbox;
        buttons_and_icons(selection, world, camera, size, &mine);
    }

    /// The saved-group buttons and the icon bar (`notes/interface.md` 7.1, 7.2): a click on an
    /// empty button makes its group of the selection, one on a set button recalls it, a right
    /// click clears it; on the bar, Shift picks collect units and letting Shift go selects
    /// exactly those, a right click takes a unit out, Control keeps one class.
    fn buttons_and_icons(
        selection: &mut Selection,
        world: &mut game::world::World<'_>,
        camera: &Camera,
        size: (u32, u32),
        boxed: &[u32],
    ) {
        use crate::icon_bar::Click;
        assert!(boxed.len() >= 2, "a box of a few units");
        let last = boxed.len() - 1;
        selection.selected = vec![boxed[0]];
        selection.group_button(3, world);
        let first_class = world.unit(boxed[0]).map(|u| u.class);
        assert_eq!(selection.group_leader(3, world), first_class, "the button shows its leader");
        selection.selected = boxed.to_vec();
        selection.group_button(3, world);
        assert_eq!(selection.selected, [boxed[0]], "a set button recalls its group");
        selection.clear_group(3);
        assert_eq!(selection.group_leader(3, world), None, "a right click clears it");
        selection.selected = boxed.to_vec();
        selection.handle(&Event::KeyDown(platform::KEY_SHIFT), world, camera, size);
        selection.icon_clicked(Click::Collect(boxed[last]), 2, world);
        selection.icon_clicked(Click::Collect(boxed[0]), 1, world);
        selection.release_collected();
        assert_eq!(selection.selected, boxed, "nothing changes while Shift is held");
        selection.handle(&Event::KeyUp(platform::KEY_SHIFT), world, camera, size);
        selection.release_collected();
        assert_eq!(selection.selected, [boxed[last], boxed[0]], "Shift let go selects the picks");
        selection.icon_clicked(Click::Remove(boxed[last]), 0, world);
        assert_eq!(selection.selected, [boxed[0]], "a right click takes a unit out");
        selection.selected = boxed.to_vec();
        let class = world.unit(boxed[1]).unwrap().class;
        selection.icon_clicked(Click::SelectClass(class), 1, world);
        assert!(selection.selected.iter().all(|id| world.unit(*id).unwrap().class == class));
        selection.icon_clicked(Click::Select(boxed[0]), 0, world);
        assert_eq!(selection.selected, [boxed[0]], "a plain click selects one");
    }

    /// A second press under 250 ms after the first is a double press; one at 250 ms is not, and
    /// the third after a double press starts again.
    #[test]
    fn a_double_press_is_quick_and_forgets_the_first() {
        use super::{DOUBLE_CLICK, double_press};
        let start = std::time::Instant::now();
        let after = |ms| start + std::time::Duration::from_millis(ms);
        let mut last = None;
        assert!(!double_press(&mut last, start, DOUBLE_CLICK), "a first press");
        assert!(double_press(&mut last, after(249), DOUBLE_CLICK), "quick");
        assert!(!double_press(&mut last, after(250), DOUBLE_CLICK), "a third starts again");
        assert!(!double_press(&mut last, after(500), DOUBLE_CLICK), "too slow");
        assert!(double_press(&mut last, after(749), DOUBLE_CLICK), "from the last press");
        // Presses the selection never gets, as those on the panel, count as well.
        let mut selection = Selection::new(1);
        let press = [Event::MouseDown { button: Button::Left, x: 1, y: 1 }];
        selection.count_presses(&press, start);
        assert_eq!(selection.counted, Some(false));
        selection.count_presses(&[], after(100));
        assert_eq!(selection.counted, None, "no press this frame");
        selection.count_presses(&press, after(200));
        assert_eq!(selection.counted, Some(true), "the second, wherever the first was");
        selection.count_presses(&press, after(300));
        assert_eq!(selection.counted, Some(false), "and a third starts again");
    }

    /// Adding a saved group to the selection appends the members it lacks, once each, and stops
    /// at the selection's limit.
    #[test]
    fn adding_a_group_skips_members_already_selected() {
        let mut selected = vec![1, 2];
        super::add_group(&mut selected, &[2, 3, 1, 4]);
        assert_eq!(selected, [1, 2, 3, 4]);
        let mut full: Vec<u32> = (0..u32::try_from(super::SELECTED_MAX).unwrap()).collect();
        super::add_group(&mut full, &[9999]);
        assert_eq!(full.len(), super::SELECTED_MAX, "a full selection takes no more");
    }

    /// Two clicks on `picked`, where it stands now, select every one of its kind on screen.
    fn double_click(
        selection: &mut Selection,
        world: &mut game::world::World<'_>,
        camera: &Camera,
        (size, picked): ((u32, u32), u32),
    ) {
        // The view looks down at a slant, so a neighbour's model may stand before the unit's
        // feet: the clicks go to the first pixel, up from the feet, where the unit itself shows.
        let walked = *world.unit(picked).unwrap();
        let z = world.map().height_at(walked.x, walked.y).unwrap_or(0.0);
        let (px, py) = camera.project([walked.x, walked.y, z], size.0, size.1).unwrap();
        #[allow(clippy::cast_possible_truncation)]
        let (dx, feet) = (px.round() as i32, py.round() as i32);
        let person = selection.person(world, false);
        let shows = |y: i32| {
            super::model_under(world, (camera, size), (dx, y), person, |_| true) == Some(picked)
        };
        let dy = (0..40).map(|up| feet - up).find(|y| shows(*y)).expect("the unit's model shows");
        // The second press alone names the unit, wherever the first was, and as it goes down.
        selection.last_press = None;
        let corner = Event::MouseDown { button: Button::Left, x: 0, y: 0 };
        selection.handle(&corner, world, camera, size);
        assert!(selection.pressing(), "an ordinary press");
        let second = Event::MouseDown { button: Button::Left, x: dx, y: dy };
        selection.handle(&second, world, camera, size);
        assert!(!selection.pressing(), "its release does nothing");
        let at_the_press = selection.selected.clone();
        selection.selected.clear();
        for _ in 0..2 {
            for event in [
                Event::MouseDown { button: Button::Left, x: dx, y: dy },
                Event::MouseUp { button: Button::Left, x: dx, y: dy },
            ] {
                selection.handle(&event, world, camera, size);
            }
        }
        assert_eq!(selection.selected, at_the_press, "the same units");
        let class = world.unit(picked).unwrap().class;
        let asked = crate::lasso::objects_asked(class);
        let full = selection.selected.len() == 63;
        assert!(full || selection.selected.contains(&picked), "the double click keeps the unit");
        assert!(selection.selected.len() <= 63, "the message carries 63 at most");
        assert!(
            selection.selected.iter().all(|s| asked.contains(&Some(world.unit(*s).unwrap().class)))
        );
        eprintln!("a double click selects {} of its kind", selection.selected.len());
    }
}
