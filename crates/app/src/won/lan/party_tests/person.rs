//! A person of a LAN game at their own machine, for the tests that play through the app's own
//! frame (its input, its network, its lines, its forms).

use super::*;
use crate::hud::Dressing;
use crate::select::Selection;
use crate::session::Session;
use game::computer::Computers;
use platform::Event;

/// A person at their machine: the app's state beside the world.
pub struct Person<'a> {
    pub selection: Selection,
    pub session: Session,
    camera: view::scene::Camera,
    speaker: crate::speaker::Speaker<'a>,
}

impl<'a> Person<'a> {
    /// The person the room's `started` seats, over the world built for it.
    pub fn of(started: Started, world: &World<'_>, bank: &'a [(String, Vec<u8>)]) -> Person<'a> {
        let mut selection = Selection::new(started.own);
        selection.outbox = Some(Vec::new());
        let mut session = Session::new();
        session.network = Some(crate::lan_peer(started, Some(world)).unwrap());
        let speaker = crate::speaker::Speaker::new(bank, true);
        let camera = view::scene::Camera::top_down((10.0, 10.0, 0.0), 1.0);
        Person { selection, session, camera, speaker }
    }

    /// One frame of the app, as `crate::step_game` runs it, without the units' models.
    pub fn frame(
        &mut self,
        events: &[Event],
        dressing: &Dressing<'_>,
        world: &mut World<'_>,
        computers: Option<&mut Computers<'_>>,
    ) {
        let peer = self.session.network.as_mut().expect("a game over the network");
        peer.playing().pass(FRAME_MS, false);
        let person = self.selection.player;
        let mut playing = crate::Playing::of(
            &mut self.camera,
            &mut self.selection,
            &mut self.session,
            &mut self.speaker,
        );
        crate::interact(events, dressing, (world, None), &mut playing);
        crate::network_pause::frame(playing.session, world.over());
        let played = std::time::Duration::ZERO;
        crate::advance_ticks(world, (computers, None), played, (&mut playing, false));
        let heard = (&mut *playing.session, &mut *playing.speaker);
        crate::civilization_timer_lines(dressing, world, person, heard);
        let mine = (&mut *playing.selection, &mut *playing.session);
        crate::civ_in_game::frame(world, None, mine);
        assert_eq!(self.selection.player, person, "the same seat");
    }

    /// The form over the game as the frame draws it, which is when it takes its clicks.
    pub fn draw(&self) -> Vec<u32> {
        let (width, height) = crate::display::frame();
        let mut pixels = vec![0x0020_4020_u32; (width * height) as usize];
        let mut canvas = view::interface::Canvas::new(&mut pixels);
        crate::civ_in_game::draw(&self.session, (1, 1), &mut canvas);
        pixels
    }
}
