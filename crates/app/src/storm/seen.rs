//! What a frame showed, for the storm to aim at: the open form's controls, the panel's, the
//! units on the screen and on the map.

#![cfg(test)]

use game::world::World;

/// A unit the storm may aim at.
#[derive(Clone, Copy, Debug)]
pub struct Unit {
    pub id: u32,
    pub class: u16,
    pub owner: u8,
    pub alive: bool,
    /// Its place on the map, and on the screen when it is in view.
    pub at: (f32, f32),
    pub pixel: Option<(i32, i32)>,
}

#[derive(Clone, Debug, Default)]
pub struct Seen {
    /// The form over everything, by its number (0 for a message box, negative for the LAN
    /// screen), and the places of its controls.
    pub form: Option<i32>,
    pub controls: Vec<(i32, i32)>,
    /// The panel's controls, and the command squares that hold a button.
    pub panel: Vec<(i32, i32)>,
    pub squares: Vec<(i32, i32)>,
    pub minimap: Option<[i32; 4]>,
    pub units: Vec<Unit>,
    /// The person, the players there are, the map's side and whether a mode is aimed.
    pub person: u8,
    pub players: u8,
    pub side: u32,
    pub aiming: bool,
    /// The units selected or looked at, and their classes.
    pub selected: Vec<u32>,
    pub chosen: Vec<u16>,
    /// How many classes there are.
    pub classes: u16,
    /// The camera's point.
    pub looking: (f32, f32),
    /// The options form's Exit and Resign, while it shows, or the statistics' Exit.
    pub ways_out: Vec<(i32, i32)>,
    /// The world's tick, and whether the person is in a game over the network.
    pub tick: u32,
    pub linked: bool,
    /// The options form's Save Game, or the save form's Save.
    pub way_on: Option<(i32, i32)>,
    /// How many units each player has alive.
    pub alive: Vec<u32>,
}

/// What a frame of a game was drawn from.
pub struct Shown<'a, 'w> {
    pub world: Option<&'a World<'w>>,
    pub camera: &'a view::scene::Camera,
    pub selection: &'a crate::select::Selection,
    pub session: &'a crate::session::Session,
    pub dressing: &'a crate::hud::Dressing<'a>,
}

#[allow(clippy::cast_possible_truncation, reason = "a pixel of a frame")]
fn pixel((x, y): (f32, f32)) -> (i32, i32) {
    (x as i32, y as i32)
}

/// The middles of `shown`'s buttons.
fn message_buttons(shown: &crate::message_box::MessageBox, size: (u32, u32)) -> Vec<(i32, i32)> {
    let places = shown.layout(size, 0).buttons.into_iter().flatten();
    places.map(|p| pixel(((p.left + p.right) / 2.0, (p.top + p.bottom) / 2.0))).collect()
}

impl Seen {
    pub fn game(shown: Shown<'_, '_>) -> Seen {
        let Shown { world, camera, selection, session, dressing } = shown;
        let size = crate::display::frame();
        let mut seen = Seen {
            person: selection.player,
            aiming: session.aim.is_some() || session.flaring,
            looking: (camera.target.0, camera.target.1),
            tick: world.map_or(0, World::tick),
            linked: session.network.is_some(),
            ..Seen::default()
        };
        let form = session.summary.map(|s| s.form()).or(session.open);
        if let Some(message) = &session.message {
            (seen.form, seen.controls) = (Some(0), message_buttons(message, size));
        } else if let Some(flow) = session.civ.flow.borrow().as_ref() {
            seen.look_at_form(&flow.menus);
        } else if let Some(number) = form {
            seen.form = Some(number);
            seen.controls =
                dressing.forms.get(&number).map_or_else(Vec::new, |f| f.storm_places(size));
        }
        if form == Some(crate::hud::OPTIONS_FORM) && seen.form == form {
            let form = &dressing.forms[&crate::hud::OPTIONS_FORM];
            let ways = [crate::hud::EXIT, crate::hud::RESIGN];
            seen.ways_out = ways.iter().filter_map(|w| form.storm_place(*w, size)).collect();
        }
        let on = match seen.form {
            Some(crate::hud::OPTIONS_FORM) => Some(crate::hud::SAVE_GAME),
            Some(crate::saves::SAVE_FORM) => Some(crate::saves::SAVE_BUTTON),
            _ => None,
        };
        if let (Some(control), Some(number)) = (on, seen.form) {
            let form = dressing.forms.get(&number);
            seen.way_on = form.and_then(|f| f.storm_place(control, size));
        }
        if form == Some(crate::summary::SUMMARY_FORM) && seen.form == form {
            let form = dressing.forms.get(&crate::summary::SUMMARY_FORM);
            let way = form.and_then(|f| f.storm_place(crate::summary::EXIT, size));
            seen.ways_out = way.into_iter().collect();
        }
        if let Some(panels) = dressing.panels.as_ref() {
            seen.panel = panels.storm_places(size);
            seen.squares = panels.storm_squares(size);
            seen.minimap = panels.minimap_area(size.0, size.1).map(|r| {
                let ((left, top), (right, bottom)) =
                    (pixel((r.left, r.top)), pixel((r.right, r.bottom)));
                [left, top, right, bottom]
            });
        }
        if let Some(world) = world {
            seen.look_at_world(world, camera, selection);
        }
        seen
    }

    fn look_at_world(
        &mut self,
        world: &World<'_>,
        camera: &view::scene::Camera,
        selection: &crate::select::Selection,
    ) {
        let (width, height) = crate::display::frame();
        let projector = camera.projector(width, height);
        #[allow(clippy::cast_precision_loss, reason = "a frame's size")]
        let (wide, high) = (width as f32, height as f32);
        self.side = world.map().side();
        self.players = world.player_count();
        self.classes = (0..u16::MAX).find(|c| world.class(*c).is_none()).unwrap_or(u16::MAX);
        self.alive = vec![0; usize::from(self.players)];
        for unit in world.units() {
            if let Some(count) = self.alive.get_mut(usize::from(unit.owner)) {
                *count += u32::from(unit.alive);
            }
            let ground = world.map().height_at(unit.x, unit.y).unwrap_or(0.0);
            let place = projector.project([unit.x, unit.y, ground]);
            let inside = |p: &(f32, f32)| p.0 >= 0.0 && p.1 >= 0.0 && p.0 < wide && p.1 < high;
            self.units.push(Unit {
                id: unit.id,
                class: unit.class,
                owner: unit.owner,
                alive: unit.alive,
                at: (unit.x, unit.y),
                pixel: place.filter(inside).map(pixel),
            });
        }
        self.selected = selection.shown().to_vec();
        let classes = self.selected.iter().filter_map(|id| world.unit(*id)).map(|u| u.class);
        self.chosen = classes.collect();
    }

    pub fn menus(menus: &mut crate::menus::Menus) -> Seen {
        let mut seen = Seen::default();
        seen.look_at_form(menus);
        if let Some(lan) = menus.lan.as_mut() {
            (seen.form, seen.controls) = (Some(-1), lan.storm_places());
        }
        seen
    }

    fn look_at_form(&mut self, menus: &crate::menus::Menus) {
        let size = crate::display::frame();
        self.form = Some(menus.showing);
        self.controls = match menus.messages.last() {
            Some(message) => message_buttons(message, size),
            None => menus.current().storm_places(size),
        };
    }
}
