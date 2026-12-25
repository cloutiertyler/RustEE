//! The single-player menu's Player Name box ("SP Player Name Edit Box", control 3117 of form 6),
//! which names the person of a random map game.
//!
//! The form's opening (the event at 005d80b8) fills the box with the options' Player Name. Play
//! Random Map (`EEUIESPERandomMap::ProcessEvent` 005d817a) reads it back: a name typed becomes
//! the options' (the same one the LAN lobby uses), an empty box plays as string 0x5048, and a
//! name the game refuses shows 0x2714 and opens nothing.

use super::{Menus, PLAYER_NAME_INVALID, SETUP_FORM, SINGLE_PLAYER_FORM, valid_name};
use view::controls::TextBox;
use view::interface::Canvas;

/// The box's `dbuicontrols` position.
pub(super) const NAME_BOX: u32 = 3117;
/// The registry's name for what it holds.
const PLAYER_NAME: &str = "Player Name";

/// The options' Player Name in the file at `path`, "Unknown" when none was given.
pub fn player_name(path: &std::path::Path) -> String {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let registry = crate::registry_options::Registry::from_text(&text);
    let name = registry.text(PLAYER_NAME).filter(|n| !n.is_empty());
    let name = name.unwrap_or(crate::registry_options::UNKNOWN).to_owned();
    assert!(!name.is_empty(), "a person is called something");
    assert!(!name.contains('\n'), "one line");
    name
}

impl Menus {
    /// A frame of the single-player menu's box: filled as the form opens, typed into while it
    /// has the form's tab stop, and drawn. Any other form forgets it, as the next opening fills
    /// it again.
    pub(super) fn name_frame(
        &mut self,
        events: &[platform::Event],
        size: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) {
        if self.showing != SINGLE_PLAYER_FORM {
            self.name = None;
            return;
        }
        let Some(form) = self.forms.get(&SINGLE_PLAYER_FORM) else { return };
        let options = &self.options;
        let typing = self.name.get_or_insert_with(|| {
            let limit = form.text_box_limit().filter(|l| *l > 0);
            let mut made = TextBox::new(limit.unwrap_or(NAME_CHARACTERS), false);
            for c in player_name(options).chars() {
                made.insert(c);
            }
            made
        });
        let typed_into = form.widgets.focused() == Some(NAME_BOX) && self.messages.is_empty();
        if typed_into {
            super::civ::type_into(typing, events);
        }
        form.draw_text_box((typing, typed_into), size, pixels);
        assert!(typing.text().len() <= typing.limit() as usize, "within the box's limit");
        assert!(self.name.is_some(), "the form has its name");
    }

    /// Play Random Map: the setup form, with the name in the box kept in the options, unless the
    /// name is one the game refuses.
    pub(super) fn open_random_map(&mut self) -> i32 {
        let typed: String =
            self.name.as_ref().map_or_else(String::new, |t| t.text().iter().collect());
        if let Some(lobby) = self.lobby.as_mut() {
            lobby.name_person(&typed);
        }
        if typed.is_empty() {
            return SETUP_FORM;
        }
        if typed != player_name(&self.options)
            && let Err(error) =
                crate::registry_options::write_text(&self.options, PLAYER_NAME, &typed)
        {
            eprintln!("the player's name: {error}");
        }
        if valid_name(&typed) {
            return SETUP_FORM;
        }
        let before = self.messages.len();
        self.refuse(self.showing, PLAYER_NAME_INVALID);
        assert!(self.messages.len() > before, "said so");
        assert!(self.showing != SETUP_FORM, "not opened");
        self.showing
    }
}

/// The most characters typed when the record gives none.
const NAME_CHARACTERS: u32 = 32;

#[cfg(test)]
mod tests {
    use super::super::tests::{centre_of, options, root};
    use super::*;

    /// The box opens with the options' name, takes typing once clicked, and Play Random Map
    /// keeps what was typed; a name the game refuses shows its box and opens nothing.
    #[test]
    fn the_single_player_menu_names_the_player() {
        let test = "the_single_player_menu_names_the_player";
        let path = options(test);
        let Some(mut menus) = Menus::load_with(&root(), 2, &path) else {
            eprintln!("no game data; skipping");
            return;
        };
        let size = (800, 600);
        let mut pixels = vec![0u32; 800 * 600];
        menus.press(super::super::SINGLE_PLAYER);
        menus.name_frame(&[], size, &mut Canvas::new(&mut pixels));
        let shown = |m: &Menus| m.name.as_ref().unwrap().text().iter().collect::<String>();
        assert_eq!(shown(&menus), crate::registry_options::UNKNOWN);
        assert!(pixels.iter().any(|p| *p != 0), "the box drawn");
        // Typing goes nowhere until the box is clicked.
        let text = [platform::Event::Text('x')];
        menus.name_frame(&text, size, &mut Canvas::new(&mut pixels));
        assert_eq!(shown(&menus), crate::registry_options::UNKNOWN);
        let (x, y) = centre_of(NAME_BOX).expect("the box");
        let down = platform::Event::MouseDown { button: platform::Button::Left, x, y };
        menus.current().track_press(&[down], size);
        menus.name_frame(&text, size, &mut Canvas::new(&mut pixels));
        assert_eq!(shown(&menus), "Unknownx");
        assert_eq!(menus.open_random_map(), SETUP_FORM);
        assert_eq!(player_name(&path), "Unknownx", "kept");
        // Emptied, the person is "Human" in the setup and in the game it describes, and the
        // options keep the name they had.
        let unnamed = |m: &Menus| m.lobby.as_ref().map(|l| l.unnamed());
        assert_eq!(unnamed(&menus), Some(false));
        menus.name = Some(TextBox::new(NAME_CHARACTERS, false));
        assert_eq!(menus.open_random_map(), SETUP_FORM);
        assert_eq!((unnamed(&menus), player_name(&path).as_str()), (Some(true), "Unknownx"));
        menus.name.as_mut().unwrap().insert('x');
        let refused = [platform::Event::Text('@')];
        menus.name_frame(&refused, size, &mut Canvas::new(&mut pixels));
        assert_eq!(menus.open_random_map(), SINGLE_PLAYER_FORM);
        assert_eq!(menus.messages.len(), 1, "said why");
        std::fs::remove_file(&path).unwrap();
    }
}
