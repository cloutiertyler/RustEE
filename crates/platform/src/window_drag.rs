//! Dragging a window by its title bar and its edges, worked out here rather than by Windows
//! (`windows::Window`). Windows' own drag (`DefWindowProcW` on `WM_NCLBUTTONDOWN`) does not
//! return until the button comes up: the game would stand still all that while, and a LAN game
//! with it on every machine. No system call is made here, so it is tested without a window, on
//! every system.

/// A window's outer rectangle in screen pixels: left, top, right and bottom, y down.
pub(crate) type Area = (i32, i32, i32, i32);

/// What was pressed: the title bar (`HTCAPTION`), or the edges moved with the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Grip {
    Title,
    Edges { left: bool, top: bool, right: bool, bottom: bool },
}

/// The smallest window an edge can be dragged to, in pixels.
pub(crate) const SIDE_MIN: (i32, i32) = (320, 240);
/// Positions past this are no screen's: they are cut, so that sums cannot overflow.
const PLACE_MAX: i32 = 1 << 24;
const _: () = assert!(SIDE_MIN.0 > 0 && SIDE_MIN.1 > 0, "a window with room");

/// The grip of a hit-test code (`WM_NCHITTEST`'s answer, `WM_NCLBUTTONDOWN`'s `wParam`):
/// `HTCAPTION` 2, and `HTLEFT` 10 to `HTBOTTOMRIGHT` 17. None for the buttons, the menus and the
/// content.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn grip(hit: usize) -> Option<Grip> {
    let edges = |left, top, right, bottom| Some(Grip::Edges { left, top, right, bottom });
    let found = match hit {
        2 => Some(Grip::Title),
        10 => edges(true, false, false, false),
        11 => edges(false, false, true, false),
        12 => edges(false, true, false, false),
        13 => edges(true, true, false, false),
        14 => edges(false, true, true, false),
        15 => edges(false, false, false, true),
        16 => edges(true, false, false, true),
        17 => edges(false, false, true, true),
        _ => None,
    };
    assert!(found.is_some() == (hit == 2 || (10..=17).contains(&hit)), "the codes dragged by");
    assert!(
        !matches!(found, Some(Grip::Edges { left: true, right: true, .. })),
        "one side of a pair"
    );
    found
}

/// The system command a title bar's button asks for (`WM_SYSCOMMAND`'s `wParam`): the hit codes
/// `HTMINBUTTON` 8 (`SC_MINIMIZE`), `HTMAXBUTTON` 9 (`SC_MAXIMIZE`, or `SC_RESTORE` for a
/// window already maximized) and `HTCLOSE` 20 (`SC_CLOSE`). None for anything else.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub(crate) fn title_command(hit: usize, maximized: bool) -> Option<usize> {
    let found = match hit {
        8 => Some(0xF020),
        9 if maximized => Some(0xF120),
        9 => Some(0xF030),
        20 => Some(0xF060),
        _ => None,
    };
    assert!(found.is_some() == matches!(hit, 8 | 9 | 20), "the three buttons");
    assert!(found.is_none() || grip(hit).is_none(), "a button is no grip");
    found
}

/// Where a window that was at `area` goes when the pointer, pressed on `grip`, has moved by
/// `moved`: the whole window, or the edges held, the opposite ones staying where they are and
/// [`SIDE_MIN`] between them.
pub(crate) fn dragged(area: Area, grip: Grip, moved: (i32, i32)) -> Area {
    let cut = |v: i32| v.clamp(-PLACE_MAX, PLACE_MAX);
    let (x, y) = (cut(moved.0), cut(moved.1));
    let (left, top, right, bottom) = (cut(area.0), cut(area.1), cut(area.2), cut(area.3));
    assert!(right >= left && bottom >= top, "a rectangle");
    let found = match grip {
        Grip::Title => (left + x, top + y, right + x, bottom + y),
        Grip::Edges { left: l, top: t, right: r, bottom: b } => (
            if l { (left + x).min(right - SIDE_MIN.0) } else { left },
            if t { (top + y).min(bottom - SIDE_MIN.1) } else { top },
            if r { (right + x).max(left + SIDE_MIN.0) } else { right },
            if b { (bottom + y).max(top + SIDE_MIN.1) } else { bottom },
        ),
    };
    assert!(found.2 >= found.0 && found.3 >= found.1, "still a rectangle");
    found
}

#[cfg(test)]
mod tests {
    use super::{Grip, dragged, grip, title_command};

    const AREA: super::Area = (100, 50, 900, 650);

    /// The title bar moves the whole window, also onto a screen left of the main one; the
    /// buttons and the content are no grip.
    #[test]
    fn the_title_bar_moves_the_window() {
        assert_eq!(grip(2), Some(Grip::Title));
        assert_eq!(dragged(AREA, Grip::Title, (-1500, 20)), (-1400, 70, -600, 670));
        for other in [0, 1, 3, 5, 8, 9, 18, 20, usize::MAX] {
            assert_eq!(grip(other), None, "{other}");
        }
        let far = dragged(AREA, Grip::Title, (i32::MAX, i32::MIN));
        assert_eq!((far.2 - far.0, far.3 - far.1), (800, 600), "no overflow, the same size");
    }

    /// Minimize, maximize (restore when maximized) and close; nothing else.
    #[test]
    fn the_buttons_ask_for_their_commands() {
        assert_eq!(title_command(8, false), Some(0xF020));
        assert_eq!(title_command(9, false), Some(0xF030));
        assert_eq!(title_command(9, true), Some(0xF120));
        assert_eq!(title_command(20, false), Some(0xF060));
        for other in [0, 1, 2, 3, 10, 17, 21, usize::MAX] {
            assert_eq!(title_command(other, false), None, "{other}");
        }
    }

    /// Each edge moves alone, a corner its two edges, and neither passes the opposite one: the
    /// window stops at its smallest size with the other edge where it was.
    #[test]
    fn the_edges_size_the_window() {
        let to = |hit, moved| dragged(AREA, grip(hit).expect("an edge"), moved);
        assert_eq!(to(10, (30, 99)), (130, 50, 900, 650), "left");
        assert_eq!(to(11, (30, 99)), (100, 50, 930, 650), "right");
        assert_eq!(to(12, (99, 30)), (100, 80, 900, 650), "top");
        assert_eq!(to(15, (99, 30)), (100, 50, 900, 680), "bottom");
        assert_eq!(to(13, (-10, -20)), (90, 30, 900, 650), "top left");
        assert_eq!(to(17, (10, 20)), (100, 50, 910, 670), "bottom right");
        assert_eq!(to(13, (5000, 5000)), (580, 410, 900, 650), "held at the smallest");
        assert_eq!(to(17, (-5000, -5000)), (100, 50, 420, 290), "held at the smallest");
    }
}
