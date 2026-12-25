//! Saves in the middle of a LAN game. A save changes the game that goes on (`game::saving`), so
//! every machine must make the same saves at the same tick, and none of its own.

use super::*;
use crate::session::Session;

/// Runs `act` with `peer` in its place in the app's `session`.
fn in_session<T>(
    session: &mut Session,
    peer: &mut Option<Peer>,
    act: impl FnOnce(&mut Session) -> T,
) -> T {
    session.network = peer.take();
    let done = act(session);
    *peer = session.network.take();
    done
}

/// The person presses Save on the save screen, or the quick save's key, through the app's own
/// handlers. Neither changes this world by itself.
pub(super) fn press(
    quick: bool,
    (session, player): (&mut Session, u8),
    peer: &mut Option<Peer>,
    world: &mut World<'_>,
) {
    let before = Digest::of(world);
    in_session(session, peer, |session| {
        if quick {
            let key = crate::hotkeys::Hotkey::SaveOrLoad(crate::quick_save::Key::Save);
            let mut selection = crate::select::Selection::new(1);
            crate::quick_save_keys((&[key], None), (world, None), (&mut selection, session));
            return;
        }
        session.typing.clear();
        "By hand".chars().for_each(|c| assert!(session.typing.insert(c), "typed"));
        let mut selection = crate::select::Selection::new(player);
        let control = (crate::saves::SAVE_BUTTON, None);
        crate::options_action(control, (world, None), (&mut selection, session));
    });
    assert_eq!(before.differing(&Digest::of(world)).count(), 0, "nothing saved alone");
}

/// The options of each peer: the host's saves every minute of play, the others' more often,
/// never, and keeping none.
const OPTIONS: [&str; 4] = [
    "reg.AutoSave In Milliseconds=60000\nreg.Number Of AutoSaves=3\n",
    "reg.AutoSave In Milliseconds=20000\n",
    "reg.AutoSave In Milliseconds=0\n",
    "reg.Number Of AutoSaves=0\n",
];

/// Peer `at`'s app looks whether an automatic save is due, as `crate::autosave_frame` does each
/// frame, and asks for it.
pub(super) fn watch(at: usize, session: &mut Session, peer: &mut Option<Peer>, world: &World<'_>) {
    in_session(session, peer, |session| {
        if crate::autosave_due(world, session, || OPTIONS[at % OPTIONS.len()].to_owned()) {
            let host = session.network.as_mut().expect("a game over the network");
            assert!(host.runs_server(), "only the host's");
            host.request_save("AutoSave party.ees", Asked::Automatic);
        }
    });
}

/// A save this machine cannot write: its folder is a file.
pub(super) fn refused(world: &World<'_>, table: &crate::lan_saves::Table, seed: u64) {
    let file = std::env::temp_dir().join(format!("party-full-{}-{seed}", std::process::id()));
    std::fs::write(&file, b"not a folder").unwrap();
    if world.units_waiting() {
        return;
    }
    let labels = crate::sim::Labels::new();
    let groups = crate::control_groups::Groups::default();
    let kept = (&[][..], (&labels, &groups), Some(table));
    let written = crate::save_world(world, None, &file.join("party.eesv"), kept);
    assert!(written.is_err(), "the disk refuses it");
}

/// Three people and four computers. The host presses Save and the quick save's key, which both
/// save for everybody, so do guests, whose presses save nothing, and the host's own clock saves every minute, while the guests' options say
/// otherwise and one guest's disk writes nothing: every checksum is equal to the end, also
/// where the network loses, repeats and delays. `EE_PARTY_TICKS=14000` leaves 10,000 ticks
/// after the last save by hand.
#[test]
fn saves_by_hand_and_by_the_clock_keep_everyone_together() {
    if !data() {
        return;
    }
    let table = Table { people: 3, computers: 4, ..Table::default() };
    let pressed = [
        (300, Happening::PressSave(0)),
        (500, Happening::PressSave(1)),
        (600, Happening::QuickSave(1)),
        (700, Happening::QuickSave(2)),
        (900, Happening::PressSave(0)),
        (950, Happening::PressSave(2)),
        (1500, Happening::QuickSave(0)),
        (1900, Happening::PressSave(0)),
        (3900, Happening::PressSave(0)),
    ];
    let bad = Trouble { lost: 5, repeated: 20, late: 20, own_saves: true, ..Trouble::default() };
    let good = Trouble { own_saves: true, ..Trouble::default() };
    for (seed, trouble) in [(61, good), (62, bad)] {
        let Some(started) = meet(&table) else { return };
        let ticks = length(2800);
        let played = play(started, (seed, ticks), trouble, &pressed);
        undisturbed(&played);
        let made = |at: usize, by_clock: bool| {
            let wanted =
                |n: &&Note| matches!(n, Note::Save { autosave, .. } if *autosave == by_clock);
            played.notes[at].iter().filter(wanted).count()
        };
        let by_hand = pressed
            .iter()
            .filter(|(tick, _)| *tick < ticks - 200)
            .filter(|(_, what)| matches!(what, Happening::PressSave(0) | Happening::QuickSave(0)));
        let by_hand = by_hand.count();
        for at in 0..3 {
            assert_eq!(made(at, false), by_hand, "peer {at}: only the host's presses save");
            assert!(made(at, true) >= (ticks / 1400) as usize, "peer {at}: the host's clock");
            assert_eq!(made(at, true), made(0, true), "peer {at}");
        }
        // Every copy keeps the host's clock, whoever's machine writes it.
        let clocks = |at: usize| -> Vec<u32> {
            let clock =
                |n: &Note| if let Note::Save { clock, .. } = n { Some(*clock) } else { None };
            played.notes[at].iter().filter_map(clock).collect()
        };
        assert!(clocks(0).iter().all(|c| *c != 0), "a clock's");
        assert!((1..3).all(|at| clocks(at) == clocks(0)), "the same in every copy");
        assert!(played.saves[2].is_empty(), "nothing written there");
        assert!(played.compared >= ticks / 7, "compared at {} ticks", played.compared);
    }
}
