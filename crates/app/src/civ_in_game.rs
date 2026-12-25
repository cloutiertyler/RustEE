//! The Civilization Builder over a game (`notes/interface.md` 15.1): the blinking button that
//! opens it, what it shows, and the person's civilization request.
//!
//! - **The button** ("SRMCiv Selector/Builder", 252, and the large alert, 3066) blinks
//!   (`SetCivBuilderButtonBlinking_00667a8a`) from the game's first tick while the options allow
//!   a purchase (`EEPhysics::UpdateCivilizationTimer_0054778a`), from the start of a campaign's
//!   or scenario's game, or a loaded one, with points to spend (00547aad's neighbour at `+0xe1`,
//!   0055a78b), and when a trigger gives points, with sound 0x1b7 (`EESMEffect::Execute`, player
//!   kind 6). It stops as the builder opens and as the game ends (00545d2a).
//! - **Opening** (`OpenCivBuilderForm_006677da`, the button's press, and on every peer the
//!   purchase's time running out, 004b50b0): without the custom civilizations option the
//!   predefined civilizations (form 35), once; with it the builder (form 7) over the person's
//!   own civilization (`CivBuilderBeginCreateCivilization` 00668d2d, `CivBuilderOpen` 00668967).
//!   The scenario and campaign games, whose options the port keeps apart, open the builder.
//! - **Accepting** sends the choice to the host as message 0x7e (`EECBEditableCivilization::
//!   Apply` 006651d9, `EEUIEPDCSOk` 005d5b00), which answers with the purchase (0x7f) for
//!   everyone (`game::civilization_request`). With no network the request runs at once; here it
//!   takes the next tick and the purchase the one after **[port]**.
//! - The flags are the player's `+0xb45` (the builder was open: its lists take no more
//!   selections) and `+0xb46` (the purchase is done with). Both are saved with the
//!   player and come back with it (`EEPlayer::Load` 005575f3, step 24; [`State::restore`]). The
//!   port's own saves do not hold them: there, and in files the port wrote before it kept them,
//!   both follow from whether the civilization was bought (`+0xb47`) **[port]**.

use crate::civ_builder::{self, BUILDER_FORM, Held, Mode};
use crate::menus::civ::{Closed, InGame};
use crate::menus::{Menus, civ};
use crate::select::Selection;
use crate::session::Session;
use game::civilization_purchase::CODES_PER_PART;
use game::civilization_request::{PremadeTable, REFUSED_STRING};
use game::command::Action;
use game::world::{PLAYER_COUNT_MAX, World};
use std::path::Path;

/// The sound points given by a trigger play (0x1b7).
pub const POINTS_SOUND: u16 = 0x1b7;

/// The builder's forms open over the game, and the input they have yet to see: they take a
/// frame's events as they are drawn.
pub struct Flow {
    pub(crate) menus: Menus,
    events: Vec<platform::Event>,
}

impl std::fmt::Debug for Flow {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Flow").field("form", &self.menus.showing).finish_non_exhaustive()
    }
}

/// A request sent and not answered yet.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Asked {
    codes: Vec<u16>,
    name: String,
}

/// What a session keeps of the person's civilization purchase.
#[derive(Debug, Default)]
pub struct State {
    pub(crate) flow: std::cell::RefCell<Option<Flow>>,
    /// The builder was open (`+0xb45`), and the purchase is done with (`+0xb46`).
    visited: bool,
    closed: bool,
    /// When the button began to blink, in the session's milliseconds.
    blinking: Option<u64>,
    /// Each player's points at the last frame; none before the first.
    points: Option<[i32; PLAYER_COUNT_MAX]>,
    asked: Option<Asked>,
    /// The civilization timer's messages already said (`World::civilization_timer`).
    pub timer_seen: u32,
}

impl State {
    /// Whether the purchase is done with, so the timer's messages say nothing (004b4f9c).
    pub fn closed(&self) -> bool {
        self.closed
    }

    /// Whether the builder was open (`+0xb45`) and the purchase is done with (`+0xb46`), as a
    /// saved game holds them.
    pub fn flags(&self) -> [u8; 2] {
        [u8::from(self.visited), u8::from(self.closed)]
    }

    /// Takes the flags a saved game holds, before the game's first frame.
    pub fn restore(&mut self, flags: [u8; 2]) {
        assert!(self.points.is_none(), "before the first frame");
        (self.visited, self.closed) = (flags[0] != 0, flags[1] != 0);
        assert_eq!(self.flags(), flags, "as saved");
    }

    /// The buttons' blink now: the button's and the alert's opacity.
    pub fn blink(&self, now: u64) -> Option<f32> {
        let since = self.blinking?;
        let opacity =
            crate::hud::blink_opacity_over(now.saturating_sub(since), crate::hud::CIV_BLINK_MS);
        assert!((0.0..=1.0).contains(&opacity), "an opacity");
        Some(opacity)
    }

    fn set_blinking(&mut self, blinking: bool, now: u64) {
        self.blinking = if blinking { self.blinking.or(Some(now)) } else { None };
        assert_eq!(self.blinking.is_some(), blinking, "as asked");
    }
}

/// Whether `form` is one of the builder's over a game.
pub fn shows(form: Option<i32>) -> bool {
    let shown = form == Some(BUILDER_FORM) || form == Some(crate::predefined_civ::FORM);
    assert!(!shown || form.is_some(), "a form");
    shown
}

/// Whether the game's options allow a purchase (`EEGameOptions::CanBuyCivilization` 00524ebb:
/// not the editor's test play, and no scenario's game).
fn can_buy(world: &World<'_>, session: &Session) -> bool {
    !session.from_editor && !world.scenario_game()
}

/// Once a frame after the ticks: the button's blinking, the answers to the requests the world
/// ran, and the sound a trigger's points play (returned).
pub fn frame(
    world: &mut World<'_>,
    strings: Option<&[u8]>,
    (selection, session): (&mut Selection, &mut Session),
) -> Option<u16> {
    let own = selection.player;
    let points = core::array::from_fn(|at| {
        world.civilization_points(u8::try_from(at).expect("a player slot"))
    });
    let now = session.now_ms();
    let before = session.civ.points.replace(points);
    let mut sound = None;
    match before {
        None => {
            let bought = world.civilizations().bought(own);
            session.civ.closed |= bought;
            session.civ.visited |= bought;
            let free = can_buy(world, session) && !session.civ.closed;
            let asked = free || points[usize::from(own)] > 0;
            session.civ.set_blinking(asked && !session.person_out && own > 0, now);
        }
        Some(before) if before.iter().zip(&points).any(|(b, p)| p > b) => {
            session.civ.set_blinking(true, now);
            sound = Some(POINTS_SOUND);
        }
        Some(_) => {}
    }
    if session.presentation.over.is_some() || selection.watching {
        session.civ.set_blinking(false, now);
    }
    // A recorded network game's answers are its host's, which runs them again.
    if session.network.is_none() && !session.tape.plays_network() {
        answer(world, strings, (selection, session));
    }
    session.players.purchase_window = session.civ.flags();
    assert!(session.civ.points == Some(points), "remembered");
    assert!(sound.is_none() || before.is_some(), "points given in play");
    sound
}

/// The answers to the requests this peer's world ran (`SendCivUpgradesPurchased_00668783`): the
/// person's own granted one is bought, and a refused one's string 0x7c63 says whose civilization
/// is not compatible.
fn answer(
    world: &mut World<'_>,
    strings: Option<&[u8]>,
    (selection, session): (&mut Selection, &mut Session),
) {
    let (answers, count) = world.take_civilization_answers();
    let own = selection.player;
    for answer in answers[..count].iter().filter(|a| a.player == own) {
        let Some(asked) = session.civ.asked.take() else { continue };
        if answer.granted {
            for action in purchase(own, &asked.codes) {
                selection.command(world, action);
            }
            session.labels.entry(own).or_default().1 = asked.name;
        } else {
            let person = session.labels.get(&own).map_or("", |l| l.0.as_str()).to_owned();
            let format = crate::message_box::string(strings, REFUSED_STRING);
            let line = crate::fill_strings(&format, &[&person, &asked.name, &person]);
            if !line.trim().is_empty() {
                session.announce(line);
            }
        }
    }
    assert!(count <= PLAYER_COUNT_MAX, "a bounded outbox");
}

/// The purchase of `codes` for `player` as the world's actions (0x7f as its reader makes it).
fn purchase(player: u8, codes: &[u16]) -> Vec<Action> {
    let codes = &codes[..codes.len().min(game::civilization::POWERS_MAX)];
    let parts = codes.len().div_ceil(CODES_PER_PART).max(1);
    let mut actions = Vec::with_capacity(parts);
    for part in 0..parts {
        let start = part * CODES_PER_PART;
        let held = &codes[start..codes.len().min(start + CODES_PER_PART)];
        let mut list = [0u16; CODES_PER_PART];
        list[..held.len()].copy_from_slice(held);
        actions.push(Action::CivilizationPurchase {
            player,
            codes: list,
            count: u8::try_from(held.len()).expect("a part's codes"),
            first: part == 0,
            last: part + 1 == parts,
        });
    }
    assert!(!actions.is_empty(), "a message has a part");
    assert!(actions.len() <= game::civilization_purchase::PARTS_MAX, "four at most");
    actions
}

/// `OpenCivBuilderForm_006677da`: the predefined civilizations or the builder, unless one is
/// open, the person is out or the game decided.
pub fn open(root: &Path, world: &World<'_>, (player, session): (u8, &mut Session)) -> bool {
    // A watcher buys nothing: the recording holds what was bought, and the form would stop the
    // time it is shown in.
    let watched = session.tape.plays();
    if watched || shows(session.open) || session.person_out || session.presentation.over.is_some() {
        return false;
    }
    if player == 0 || world.player(player).is_none() {
        return false;
    }
    let builder = world.civilizations().points_limited() || world.scenario_game();
    if !builder && session.civ.closed {
        return false;
    }
    let Some(mut menus) = Menus::for_game(root) else { return false };
    let form = if builder {
        let opened = open_builder(&mut menus, world, (player, session));
        opened.then_some(BUILDER_FORM)
    } else {
        menus.open_predefined().then_some(crate::predefined_civ::FORM)
    };
    let Some(form) = form else { return false };
    if !builder {
        session.civ.visited = true;
    }
    session.civ.closed = true;
    session.civ.set_blinking(false, 0);
    *session.civ.flow.borrow_mut() = Some(Flow { menus, events: Vec::new() });
    session.open = Some(form);
    assert!(shows(session.open), "a form of the builder's");
    assert!(session.civ.blinking.is_none(), "seen");
    true
}

/// The builder over `player`'s civilization, with the buttons `CivBuilderOpen` (00668967) picks.
fn open_builder(
    menus: &mut Menus,
    world: &World<'_>,
    (player, session): (u8, &mut Session),
) -> bool {
    let buys = can_buy(world, session);
    let mode = match (buys, session.civ.closed) {
        (false, _) => Mode::Points,
        (true, false) => Mode::Choosing,
        (true, true) => Mode::Viewing,
    };
    let civilizations = world.civilizations();
    let multiplayer = session.network.as_ref().is_some_and(crate::won::peer::Peer::multiplayer);
    let untouched = civilizations.record(player).unchanged && !civilizations.bought(player);
    let game = InGame {
        mode,
        locked: session.civ.visited,
        editable: !multiplayer || untouched,
        multiplayer,
    };
    let codes = civilizations.record(player).powers().to_vec();
    let left = world.civilization_points(player);
    let name = session.labels.get(&player).map_or_else(String::new, |l| l.1.clone());
    let paid = menus.tools.catalog.as_ref().map_or(0, |c| civ_builder::price_of(c, &codes));
    let total = left.wrapping_add(paid);
    session.civ.visited |= buys;
    assert!(codes.len() <= game::civilization::POWERS_MAX, "a civilization's codes");
    menus.open_builder_in_game(Held { codes, name, left, total }, game)
}

/// A frame's input over the open builder, and what it decided as it was last drawn: a choice
/// goes to the host and the form closes. Returns the sounds to play.
pub fn input(
    events: &[platform::Event],
    world: &mut World<'_>,
    (selection, session): (&mut Selection, &mut Session),
) -> Vec<String> {
    let Some(mut flow) = session.civ.flow.take() else {
        session.open = None;
        return Vec::new();
    };
    flow.events.extend_from_slice(events);
    let sounds = flow.menus.take_sounds();
    match decided(&mut flow.menus) {
        None => *session.civ.flow.borrow_mut() = Some(flow),
        Some(choice) => {
            session.open = None;
            if let Some(asked) = choice {
                request(world, (asked, &flow.menus.root), (selection, session));
            }
        }
    }
    assert!(session.civ.flow.borrow().is_some() == shows(session.open), "open while it shows");
    sounds
}

/// What the builder's forms decided: nothing yet, to close, or a choice.
fn decided(menus: &mut Menus) -> Option<Option<Asked>> {
    if let Some(name) = menus.tools.predefined_choice.take() {
        let folder = crate::predefined_civ::folder(&menus.root);
        let file = crate::predefined_civ::file_of(&folder, &name)?;
        let read = civ_builder::load(menus.tools.catalog.as_ref()?, &file, "").ok();
        return Some(read.map(|b| Asked { codes: b.upgrade_ids(), name: b.name }));
    }
    let session = menus.tools.session.as_ref()?;
    let choice = match session.closed? {
        Closed::Unchanged => None,
        Closed::Accepted => {
            let builder = &session.builder;
            assert!(builder.has_choices(), "something to apply");
            Some(Asked { codes: builder.upgrade_ids(), name: builder.name.clone() })
        }
    };
    Some(choice)
}

/// Sends the person's choice: over the original's protocol as its message for the host; else as
/// the request every peer runs, whose premade check this peer makes from the name.
fn request(
    world: &mut World<'_>,
    (mut asked, root): (Asked, &Path),
    (selection, session): (&mut Selection, &mut Session),
) {
    use lockstep::original_civilization::{ANSWER_BYTES_MAX, Request, encode_request};
    // A campaign's own name for the civilization stands (`GetCampaignMapName` 00524e74).
    let campaign = session.campaign.as_ref().and_then(|c| c.civilization_name());
    if let Some(name) = campaign {
        asked.name = name.to_owned();
    }
    let own = selection.player;
    if let Some(peer) = session.network.as_mut() {
        peer.request_civilization(&asked.codes, asked.name.as_bytes());
        session.labels.entry(own).or_default().1 = asked.name;
        return;
    }
    let premades = std::fs::read(root.join("game/data/db/dbpremadecivs.dat"))
        .ok()
        .and_then(|b| PremadeTable::load(&b).ok())
        .unwrap_or_default();
    let mut message = [0u8; ANSWER_BYTES_MAX];
    let slots = (own, own);
    let read = encode_request(slots, &asked.codes, asked.name.as_bytes(), &mut message)
        .and_then(|length| Request::read(&message[..length as usize], &premades));
    match read {
        Ok(read) => {
            let mut actions = [Action::Resign; game::civilization_purchase::PARTS_MAX];
            let count = read.actions(&mut actions) as usize;
            for action in &actions[..count] {
                selection.command(world, *action);
            }
            session.civ.asked = Some(asked);
        }
        Err(error) => eprintln!("the civilization request: {error:?}"),
    }
    assert!(own > 0, "a person's civilization");
}

/// Draws the open builder, if one is, over the game, with the input of the frame.
pub fn draw(session: &Session, mouse: (i32, i32), pixels: &mut view::interface::Canvas<'_>) {
    let size = crate::display::frame();
    let now = session.now_ms();
    if let Some(flow) = session.civ.flow.borrow_mut().as_mut() {
        let events = std::mem::take(&mut flow.events);
        flow.menus.frame_over_game(&events, (mouse, now), size, pixels);
        assert!(flow.events.is_empty(), "seen");
    }
    assert!(size.0 > 0 && size.1 > 0, "a frame");
}

const _: () = assert!(civ::ACCEPT_CONFIRMED != civ::OVERWRITE_CONFIRMED, "answers of their own");

#[cfg(test)]
mod tests;

#[cfg(test)]
mod network_tests;
