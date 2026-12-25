//! The status box of the Units tab (`EEUIFMGStatusBox`, built for the editor by
//! `BuildStatusBoxControls_00594c3f` and filled by 006549c1): the first unit chosen, its icon at
//! (6, 451), its name beside it, under the icon its bars (hit points at y 489, flight time,
//! garrison or mana at y 526, each 51 by 35) and from (62, 466) its stats, each an icon of 17 and
//! the value, five in the first column and the rest in the second from (156, 486).
//!
//! The game's own panel fills the same box from `crate::panel` (`box_buttons`, `status_bars`),
//! and so does this one, from the editor's world, seen by the unit's owner. "Armor" (0x76d7),
//! the label over the second column, is made hidden and nothing shows it.
//!
//! In the editor the stats and the bars are buttons that change the class's level for the unit's owner
//! (`EEUIBUpgrade` with its flag `+0x12c`; a bar is one, `EEUIFMGStatusBar`, of the hit points or
//! of the flight time or mana, but a garrison's takes no click, `+0x14f`): a left click gives a level more (`ButtonUp`
//! 006402dc), refused for a stat the class lacks, and a right click takes one back
//! (`MouseRButtonUp` 006409bb), refused at the first, each without a maximum
//! (`EEAUpgradeImprovement` 004058e7, `ChangeUpgradeLevel_0055c0e0`). A change sounds as a unit
//! chosen, a refusal as one picked with Shift. The original changes its living world and keeps
//! each unit's share of its hit points, flight time or mana; the file holds those as shares, so
//! here the level alone changes and the world built from the file agrees.

use super::panel::{Control, Look, rect, to_design, to_frame};
use super::{Brush, Editing};
use crate::game_sounds::{CHOSEN, PICKED};
use crate::hud::{self, UpgradeButton};
use crate::panel::{Gauge, StatusBar, box_buttons, editor_stat_dimmed, lock_caption, status_bars};
use platform::{Button, Event};
use view::interface::{Frame, Picture};
use view::layout::Rectangle;

/// The unit shown, worked out once for each state of the scenario.
pub(super) struct Status {
    /// The unit, and how many states undo and redo held when it was asked.
    key: (u32, usize, usize),
    owner: u8,
    class: u32,
    /// Whether the class has an upgrade record: without one no level changes.
    upgradable: bool,
    /// The gate's lock string, if it is one (`crate::panel::lock_caption`).
    lock: Option<u32>,
    portrait: Option<(u32, u32, Vec<u32>)>,
    bars: [Option<StatusBar>; 2],
    stats: Vec<UpgradeButton>,
    /// Each stat's help string, in the order of `stats`.
    tips: Vec<String>,
    /// Each bar's, by its place.
    bar_tips: [String; 2],
}

/// The highest level the editor gives **[port: the original has no limit; no file with a higher
/// one is read, `game::player_records::LEVEL_MAX`]**.
const LEVEL_MAX: i32 = game::player_records::LEVEL_MAX;

/// A bar's width and height, its left edge, and the two bars' tops.
const BAR: (f32, f32) = (51.0, 35.0);
const BAR_LEFT: f32 = 6.0;
const BAR_TOPS: [f32; 2] = [489.0, 526.0];
/// The share of a bar's height its picture takes, and the ground above and below the bar
/// (`_DAT_00834c1c`).
const BAR_PICTURE: f32 = 0.43;
/// The stats' lines: 20 apart, five in the first column.
const STAT_PITCH: f32 = 20.0;
const STAT_ROWS: u8 = 5;
const STAT_ICON: f32 = 17.0;

/// Where stat `index`'s icon and its text lie.
fn stat_places(index: u8) -> (Rectangle, Rectangle) {
    let first = index < STAT_ROWS;
    let (left, top, row) = if first { (62.0, 466.0, index) } else { (156.0, 486.0, index - 5) };
    let y = top + f32::from(row) * STAT_PITCH;
    let wide = if first { 57.0 } else { 48.0 };
    assert!(index < 9, "nine stats at most");
    assert!(y + STAT_ICON <= super::panel::DESIGN.1, "on the panel");
    (rect(left, y, STAT_ICON, STAT_ICON), rect(left + 19.0, y, wide, 16.0))
}

impl Editing {
    /// Works out the status box for the unit chosen first while the Units tab shows, when it or
    /// the scenario changed.
    pub(super) fn refresh_status(&mut self, brush: &Brush) {
        let shown = (brush.tab == super::Tab::Units).then(|| brush.selection.first()).flatten();
        let Some(id) = shown else {
            self.live.status = None;
            return;
        };
        let key = (id, self.undo.len(), self.redo.len());
        if self.live.status.as_ref().is_some_and(|s| s.key == key) {
            return;
        }
        let dll = self.live.strings.take();
        let found = self.with_world(|world| {
            let (owner, class) = world.unit(id).map(|u| (u.owner, u.class))?;
            let mut bars = status_bars(world, owner, id);
            for bar in bars.iter_mut().flatten() {
                bar.dimmed = editor_stat_dimmed(world, class, bar.stat);
            }
            let mut stats = box_buttons(world, (owner, owner), id);
            for stat in &mut stats {
                stat.dimmed = editor_stat_dimmed(world, class, stat.stat);
            }
            let lock = lock_caption(world, id);
            let tip = |stat: u8| {
                crate::help_text::editor_upgrade(world, (owner, id), stat, dll.as_deref())
            };
            Some(Status {
                key,
                owner,
                class: u32::from(class),
                upgradable: world.has_upgrade(owner, class),
                lock,
                portrait: None,
                bars,
                bar_tips: bars.map(|bar| bar.map_or_else(String::new, |bar| tip(bar.stat))),
                tips: stats.iter().map(|s| tip(s.stat)).collect(),
                stats,
            })
        });
        self.live.strings = dll;
        let mut status = found.ok().flatten();
        if let Some(status) = status.as_mut() {
            status.portrait = hud::class_portrait(self.live.root(), status.class);
        }
        assert!(status.as_ref().is_none_or(|s| s.key.0 == id), "the unit asked for");
        assert!(status.as_ref().is_none_or(|s| s.stats.len() <= 9), "nine stats at most");
        self.live.status = status;
    }

    /// A click on a stat or a bar of the box: a level more with the left button, one less with the
    /// right, as the module's top says; whether the scenario changed.
    fn click_stat(&mut self, brush: &Brush, stat: u8, button: Button) -> bool {
        // The box as the scenario stands: a click before the frame drew it finds it too.
        self.refresh_status(brush);
        let Some(status) = self.live.status.as_ref() else { return false };
        let of_stats = status.stats.iter().map(|s| (s.stat, s.dimmed, s.resource.is_none()));
        let of_bars = status.bars.iter().flatten().map(|b| (b.stat, b.dimmed, b.clickable));
        let shown = of_stats.chain(of_bars).find(|(of, _, takes)| *of == stat && *takes);
        let Some((_, lacks, _)) = shown else { return false };
        let (player, class) = (u32::from(status.owner), status.class);
        let upgradable = status.upgradable;
        let level = scenario::upgrade_levels::level(&self.players, player, class, stat);
        let Ok(Some(level)) = level else { return false };
        let (refused, to) = match button {
            Button::Left => (lacks || level >= LEVEL_MAX, level.saturating_add(1)),
            _ => (level < 2, level.saturating_sub(1)),
        };
        self.live.sounds.push(if refused { PICKED } else { CHOSEN });
        assert!(self.live.sounds.len() <= super::live::SOUNDS_MAX, "played every frame");
        if refused || !upgradable {
            return false;
        }
        let mut changed = false;
        self.edit(|editing| {
            let mut out =
                vec![0u8; editing.players.len() + scenario::upgrade_levels::GROWTH_MAX as usize];
            let asked = (player, class, stat);
            let made = scenario::upgrade_levels::set_level(&editing.players, asked, to, &mut out);
            if let Ok(Some(length)) = made {
                out.truncate(length as usize);
                editing.players = out;
                changed = true;
            }
            changed
        });
        // A full history keeps its length, which the box is known by.
        self.live.status = None;
        assert!(to >= 1, "a level");
        changed
    }
}

/// A button of the box.
struct Spot<'a> {
    stat: u8,
    place: Rectangle,
    /// Whether it takes a click: a garrison's bar takes none.
    clickable: bool,
    /// Its help string, empty for none.
    tip: &'a str,
}

/// The stat or bar of the box under `at` of the design, if one lies there. What the unit carries
/// is no button's.
fn stat_under(status: Option<&Status>, at: (f32, f32)) -> Option<Spot<'_>> {
    let status = status?;
    assert_eq!(status.stats.len(), status.tips.len(), "a tip each");
    let stats = status.stats.iter().zip(&status.tips).filter(|(s, _)| s.resource.is_none());
    let stats = stats.map(|(s, tip)| {
        let place = stat_places(s.index).0;
        Spot { stat: s.stat, place, clickable: true, tip }
    });
    let bars = status.bars.iter().zip(&status.bar_tips).zip(BAR_TOPS);
    let bars = bars.filter_map(|((bar, tip), top)| {
        let bar = bar.as_ref()?;
        let place = rect(BAR_LEFT, top, BAR.0, BAR.1);
        Some(Spot { stat: bar.stat, place, clickable: bar.clickable, tip })
    });
    let found = stats.chain(bars).find(|spot| {
        (spot.place.left..spot.place.right).contains(&at.0)
            && (spot.place.top..spot.place.bottom).contains(&at.1)
    });
    assert!(found.as_ref().is_none_or(|f| usize::from(f.stat) < game::upgrades::STATS), "a stat");
    found
}

/// The help string of the stat or bar under `at`, over its button.
pub(super) fn tip(status: Option<&Status>, at: (f32, f32)) -> Option<Control> {
    let found = stat_under(status, at).filter(|spot| !spot.tip.is_empty())?;
    assert!(found.place.top >= BAR_TOPS[0] - STAT_PITCH * 2.0, "in the box");
    let action = super::panel::Action::Tab(super::Tab::Units);
    Some(super::toolbar::tip_box(found.tip, found.place, action))
}

/// The stat of the bar held down with the mouse at `pointer` of the design still over it: its
/// picture stands a pixel right and down (`OffsetPressedPicture_00653151`), for a stat the class
/// has.
pub(super) fn held(status: &Status, brush: &Brush, pointer: (f32, f32)) -> Option<u8> {
    let (_, stat) = brush.stat_pressed?;
    let over = stat_under(Some(status), pointer).is_some_and(|spot| spot.stat == stat);
    let bar = status.bars.iter().flatten().find(|b| b.stat == stat && b.clickable && !b.dimmed);
    assert!(usize::from(stat) < game::upgrades::STATS, "a stat index");
    assert!(bar.is_none_or(|b| b.gauge != Gauge::Garrison), "which takes no click");
    bar.filter(|_| over).map(|bar| bar.stat)
}

/// Gives the box `event`: a button pressed on a stat or a bar and let go there is a click on it. Whether
/// the box took the event.
pub(super) fn handle(event: &Event, editing: &mut Editing, brush: &mut Brush) -> bool {
    let (button, at, down) = match *event {
        Event::MouseDown { button, x, y } => (button, (x, y), true),
        Event::MouseUp { button, x, y } => (button, (x, y), false),
        _ => return false,
    };
    if brush.tab != super::Tab::Units || button == Button::Middle {
        return false;
    }
    let at = to_design(at, crate::display::frame());
    let under = stat_under(editing.live.status.as_ref(), at);
    let under = under.filter(|spot| spot.clickable).map(|spot| spot.stat);
    if down {
        brush.stat_pressed = under.map(|stat| (button, stat));
        return under.is_some();
    }
    let Some(pressed) = brush.stat_pressed.take_if(|(b, _)| *b == button) else { return false };
    assert!(usize::from(pressed.1) < game::upgrades::STATS, "a stat index");
    if under == Some(pressed.1) {
        editing.click_stat(brush, pressed.1, button);
    }
    assert!(brush.stat_pressed.is_none(), "let go");
    true
}

/// The sounds of the box's clicks, by name, from the user's `dbsounds`.
pub(super) fn click_sounds(root: &std::path::Path) -> Vec<(u16, String)> {
    let entries = crate::game_sounds::load_sounds(root);
    let named = |position: u16| {
        let entry = entries.get(usize::from(position)).and_then(Option::as_ref);
        entry.map(|e| (position, e.name.clone()))
    };
    let sounds: Vec<(u16, String)> = [CHOSEN, PICKED].into_iter().filter_map(named).collect();
    assert!(sounds.len() <= 2, "the two");
    assert!(sounds.iter().all(|(_, name)| !name.is_empty()), "named");
    sounds
}

/// Draws the box, the bar of the stat `held` pressed; `name` gives a class's name and `lock` a lock string's words.
pub(super) fn draw(
    look: &Look,
    status: Option<(&Status, Option<u8>)>,
    (name, lock): (&dyn Fn(u32) -> String, &dyn Fn(u32) -> String),
    size: (u32, u32),
    pixels: &mut [u32],
) {
    let Some((status, held)) = status else { return };
    assert_eq!(pixels.len(), (size.0 * size.1) as usize, "a whole frame");
    if let Some((w, h, texels)) = &status.portrait {
        let target = to_frame(rect(6.0, 451.0, 30.0, 30.0), size);
        #[allow(clippy::cast_precision_loss, reason = "a texture's size")]
        let source = rect(0.0, 0.0, *w as f32, *h as f32);
        let picture = Picture { width: *w, height: *h, texels };
        let mut frame = Frame::new(size.0, size.1, pixels);
        view::interface::blit(&mut frame, (target, target), picture, source, false);
    }
    let mut title = name(status.class);
    title.extend(status.lock.map(lock));
    text(look, (&title, 0, false), rect(40.0, 451.0, 199.0, 14.0), size, pixels);
    for (bar, top) in status.bars.iter().zip(BAR_TOPS) {
        if let Some(bar) = bar {
            let place = rect(BAR_LEFT, top, BAR.0, BAR.1);
            draw_bar(look, (bar, held == Some(bar.stat)), place, size, pixels);
        }
    }
    for stat in &status.stats {
        let (icon, label) = stat_places(stat.index);
        let source = match stat.resource {
            Some(resource) => look.status[2].as_ref().zip(hud::resource_icon(resource)),
            None if stat.stat == game::upgrades::TRANSPORT_CAPACITY => {
                look.status[1].as_ref().zip(Some(hud::GAUGE_ICONS[3]))
            }
            None => look.status[0].as_ref().zip(hud::stat_icon(stat.stat)),
        };
        if let Some(((w, h, texels), source)) = source {
            let target = to_frame(icon, size);
            let picture = Picture { width: *w, height: *h, texels };
            let mut frame = Frame::new(size.0, size.1, pixels);
            view::interface::blit(&mut frame, (target, target), picture, source, true);
        }
        text(look, (&stat.text, 0, false), label, size, pixels);
    }
    assert!(!title.is_empty(), "a unit has a name to show");
}

/// Draws `bar` in its control at `place` (`EEUIFMGStatusBar` 006526e7 with its flag set): the
/// gauge's picture in the corner, the bar across the width under it, the bonus over the bar and
/// "cur/max" under it, both white and flush right. `pressed` moves the picture a pixel.
fn draw_bar(
    look: &Look,
    (bar, pressed): (&StatusBar, bool),
    place: Rectangle,
    size: (u32, u32),
    pixels: &mut [u32],
) {
    let side = (place.bottom - place.top) * BAR_PICTURE;
    let (icon, colour) = match bar.gauge {
        Gauge::HitPoints => (hud::GAUGE_ICONS[0], hud::HEALTH_GREEN),
        Gauge::Flight => (hud::GAUGE_ICONS[1], hud::FLIGHT_GREEN),
        Gauge::Mana => (hud::GAUGE_ICONS[2], hud::MANA_BLUE),
        Gauge::Garrison => (hud::GAUGE_ICONS[3], hud::GARRISON_YELLOW),
    };
    let line = Rectangle {
        left: place.left + 1.0,
        top: place.top + side,
        right: place.right - 3.0,
        bottom: place.bottom - side,
    };
    #[allow(clippy::cast_precision_loss, reason = "a gauge's values")]
    let share = (bar.now as f32 / bar.most.max(1) as f32).clamp(0.0, 1.0);
    let filled = Rectangle { right: line.left + (line.right - line.left) * share, ..line };
    {
        let mut frame = Frame::new(size.0, size.1, pixels);
        if let Some((w, h, texels)) = &look.status[1] {
            let target = to_frame(rect(place.left + 1.0, place.top + 1.0, side, side), size);
            let shift = if pressed { 1.0 } else { 0.0 };
            let target = Rectangle {
                left: target.left + shift,
                top: target.top + shift,
                right: target.right + shift,
                bottom: target.bottom + shift,
            };
            let picture = Picture { width: *w, height: *h, texels };
            view::interface::blit(&mut frame, (target, target), picture, icon, true);
        }
        hud::solid(&mut frame, to_frame(line, size), (hud::BAR_GREY, 1.0));
        hud::solid(&mut frame, to_frame(filled, size), (colour, 1.0));
    }
    let white = 0x00ff_ffff;
    let inner = Rectangle { left: place.left + 1.0, right: place.right - 1.0, ..place };
    let under = Rectangle { top: line.bottom + 2.0, bottom: place.bottom - 1.0, ..inner };
    let value = format!("{}/{}", bar.now, bar.most);
    text(look, (&value, white, true), under, size, pixels);
    if let Some(bonus) = bar.bonus {
        let over = Rectangle { top: place.top + 3.0, bottom: line.top, ..inner };
        text(look, (&format!("+ {bonus}"), white, true), over, size, pixels);
    }
    assert!(line.bottom > line.top, "a bar with height");
    assert!((0.0..=1.0).contains(&share), "a share");
}

/// Writes `words` in `colour` across the middle of `place`, flush right or left.
fn text(
    look: &Look,
    (words, colour, right): (&str, u32, bool),
    place: Rectangle,
    size: (u32, u32),
    pixels: &mut [u32],
) {
    let font = look.font.as_deref().and_then(|b| view::font::Font::parse(b).ok());
    let Some(font) = font else { return };
    let r = to_frame(place, size);
    let high = (r.bottom - r.top).max(6.0) * 0.8;
    let wide: f32 = font.width(words.chars(), high);
    let x = if right { r.right - wide } else { r.left };
    let at = (x, (r.top + r.bottom) * 0.5 + high * 0.35);
    let mut frame = Frame::new(size.0, size.1, pixels);
    let mut scratch = crate::text_scratch::take();
    view::font::draw_text(&font, words, (high, colour), at, &mut frame, &mut scratch);
    assert!(high.is_finite() && high > 0.0, "a size");
    assert!(r.right >= r.left, "a place to write in");
}

#[cfg(test)]
mod tests {
    use super::super::{Words, tests};
    use super::*;

    /// The stats stand where the constructor puts them, none over another or over the bars.
    #[test]
    fn the_stats_stand_in_two_columns() {
        assert_eq!(stat_places(0).0, rect(62.0, 466.0, 17.0, 17.0));
        assert_eq!(stat_places(4).0.top, 546.0, "the fifth");
        assert_eq!(stat_places(5).0, rect(156.0, 486.0, 17.0, 17.0), "the second column");
        for index in 0..9 {
            let (icon, label) = stat_places(index);
            assert!(icon.left > BAR_LEFT + BAR.0, "right of the bars");
            assert!(label.left > icon.right && label.right < 240.0, "the value beside it");
        }
    }

    /// With the user's data, the box shows the unit chosen first with its hit points and stats,
    /// draws over the panel, follows the choice and goes with it.
    #[test]
    fn the_unit_chosen_fills_the_box() {
        let Some((mut editing, copy)) = tests::waterloo("status") else { return };
        std::fs::remove_file(&copy).unwrap();
        let words = Words::load(&tests::root(), editing.world.colours.len());
        let mut brush = Brush::new(&editing, &words);
        brush.tab = super::super::Tab::Units;
        editing.refresh_status(&brush);
        assert!(editing.live.status.is_none(), "nothing chosen");
        let soldier = editing
            .with_world(|w| {
                let fights = |u: &&game::units::Unit| {
                    u.alive && w.class(u.class).is_some_and(|c| c.attack > 0.0 && c.hit_points > 0)
                };
                w.units().iter().find(fights).map(|u| u.id)
            })
            .unwrap()
            .expect("a soldier at Waterloo");
        editing.click_unit(&mut brush, Some(soldier));
        editing.refresh_status(&brush);
        let status = editing.live.status.as_ref().expect("the soldier");
        let bar = status.bars[0].expect("hit points");
        assert!(bar.now > 0 && bar.now <= bar.most, "its own");
        assert!(status.stats.iter().any(|s| s.stat == 1), "its attack");
        assert!(status.portrait.is_some(), "its icon");
        let look = Look::load(&tests::root());
        let (size, mut pixels) = ((800, 600), vec![0u32; 800 * 600]);
        let name = |class: u32| words.class_name(class);
        draw(&look, Some((status, None)), (&name, &|_| String::new()), size, &mut pixels);
        assert!(pixels[451 * 800..].iter().any(|p| *p != 0), "drawn on the panel");
        assert!(pixels[..451 * 800].iter().all(|p| *p == 0), "and not over the map");
        brush.tab = super::super::Tab::Terrain;
        editing.refresh_status(&brush);
        assert!(editing.live.status.is_none(), "only on its tab");
        brush.tab = super::super::Tab::Units;
        levels_change(&mut editing, &mut brush);
        the_bar_takes_a_level(&mut editing, &mut brush);
        a_garrisons_bar_takes_no_click(&mut editing, &mut brush);
    }

    /// The button pressed and let go at `at` of the design, on the box.
    fn clicked(editing: &mut Editing, brush: &mut Brush, button: Button, at: (f32, f32)) {
        let place = to_frame(rect(at.0, at.1, 1.0, 1.0), crate::display::frame());
        #[allow(clippy::cast_possible_truncation, reason = "a pixel")]
        let (x, y) = (place.left.ceil() as i32, place.top.ceil() as i32);
        handle(&Event::MouseDown { button, x, y }, editing, brush);
        handle(&Event::MouseUp { button, x, y }, editing, brush);
        assert!(brush.stat_pressed.is_none(), "let go");
    }

    /// A click on the hit points' bar gives the class a level of them, which its tip names, and
    /// a right click takes it back; held, its picture is pressed while the mouse is over it.
    fn the_bar_takes_a_level(editing: &mut Editing, brush: &mut Brush) {
        editing.refresh_status(brush);
        let at = (BAR_LEFT + 5.0, BAR_TOPS[0] + 5.0);
        let bar = |editing: &Editing| editing.live.status.as_ref().unwrap().bars[0].unwrap();
        let before = bar(editing);
        assert!(!before.dimmed && before.stat == game::upgrades::HIT_POINTS, "{before:?}");
        assert!(tip(editing.live.status.as_ref(), at).is_some(), "the gain told");
        brush.stat_pressed = Some((Button::Left, before.stat));
        let status = editing.live.status.as_ref().unwrap();
        assert_eq!(held(status, brush, at), Some(before.stat));
        assert_eq!(held(status, brush, (300.0, 460.0)), None, "off it");
        brush.stat_pressed = None;
        editing.live.sounds.clear();
        clicked(editing, brush, Button::Left, at);
        assert_eq!(std::mem::take(&mut editing.live.sounds), [CHOSEN]);
        editing.refresh_status(brush);
        let after = bar(editing);
        assert!(after.most > before.most && after.bonus > before.bonus, "{before:?} {after:?}");
        assert!(after.now > before.now, "its share kept");
        clicked(editing, brush, Button::Right, at);
        editing.refresh_status(brush);
        assert_eq!(bar(editing), before, "and back");
        editing.live.sounds.clear();
    }

    /// A unit with room for others shows its garrison in the second bar, whose stat's tip shows
    /// but which takes no click (006549c1 clears its `+0x14f`).
    fn a_garrisons_bar_takes_no_click(editing: &mut Editing, brush: &mut Brush) {
        let holder = editing.with_world(|w| {
            let roomy = |u: &&game::units::Unit| {
                let bars = status_bars(w, u.owner, u.id);
                u.alive && bars[1].is_some_and(|b| b.gauge == Gauge::Garrison)
            };
            w.units().iter().find(roomy).map(|u| u.id)
        });
        let holder = holder.unwrap().expect("a garrison at Waterloo");
        brush.selection.clear();
        brush.selection.add(holder, false);
        editing.refresh_status(brush);
        let at = (BAR_LEFT + 5.0, BAR_TOPS[1] + 5.0);
        let spot = stat_under(editing.live.status.as_ref(), at).expect("the garrison");
        assert!(!spot.clickable && !spot.tip.is_empty());
        let undo = editing.undo.len();
        clicked(editing, brush, Button::Left, at);
        assert_eq!((editing.undo.len(), editing.live.sounds.len()), (undo, 0), "nothing at all");
    }

    /// Clicks on the stats of the unit chosen: the attack rises by the gain its tip tells and
    /// falls back, not under its first level, each a step undo takes back.
    fn levels_change(editing: &mut Editing, brush: &mut Brush) {
        editing.refresh_status(brush);
        let shown = |editing: &Editing| {
            let status = editing.live.status.as_ref().expect("the soldier");
            let at = status.stats.iter().position(|s| s.stat == 1).expect("its attack");
            (status.stats[at].index, status.stats[at].text.clone(), status.tips[at].clone())
        };
        let (index, before, told) = shown(editing);
        assert!(told.contains(" + ") && told.ends_with(' '), "the gain told: {told:?}");
        let gain: i32 = told.trim().rsplit(' ').next().unwrap().parse().expect("a number");
        let place = stat_places(index).0;
        let under = stat_under(editing.live.status.as_ref(), (place.left + 1.0, place.top));
        assert_eq!(under.map(|spot| (spot.stat, spot.clickable)), Some((1, true)));
        assert!(tip(editing.live.status.as_ref(), (place.left, place.top)).is_some(), "a tip");
        let bonus = |text: &str| text.rsplit('+').next().unwrap().parse::<i32>().unwrap();
        let (undo, first) = (editing.undo.len(), bonus(&before));
        assert!(!editing.click_stat(brush, 1, Button::Right), "the first level already");
        assert_eq!(std::mem::take(&mut editing.live.sounds), [PICKED]);
        assert!(editing.click_stat(brush, 1, Button::Left));
        assert_eq!(std::mem::take(&mut editing.live.sounds), [CHOSEN]);
        editing.refresh_status(brush);
        assert_eq!(bonus(&shown(editing).1), first + gain, "a level more");
        assert_eq!(editing.undo.len(), undo + 1, "one step");
        assert!(editing.click_stat(brush, 1, Button::Right));
        editing.refresh_status(brush);
        assert_eq!(shown(editing).1, before, "and back");
    }
}
