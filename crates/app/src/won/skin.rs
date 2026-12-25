//! The lobby's skin (`_LobbySkin.cfg`, `notes/neoee_host.md` 9): images cut from the skin
//! files and exported under names (`CFG_Bitmap1`), stretched by their borders, the button
//! skins with an image and a text colour for each state, and which skin each kind of control
//! takes (`SetPushButton`, `AddButtonType`).
//!
//! **Cutting [likely: the names `MultiCropExport`, `MultiHorzCrop` and `MultiExport` with the
//! files' sizes: `Buttons.png` is 255 pixels wide for 5 states of 51, `Scrollbar.png` 740 for
//! 37 of 20].** `MultiCropExport: N, file, Prefix` and `MultiHorzCrop: N, Prefix` cut a file
//! into N equal pieces side by side, exported as `Prefix1` to `PrefixN`; `MultiExport: N,
//! @CFG_Base, Prefix, First` exports `BaseFirst` onwards again as `Prefix1` to `PrefixN` with the
//! block's borders.
//!
//! **Stretching [likely].** `Borders: left, top, right, bottom` keep the image's corners whole,
//! stretch its edges along their length and its middle both ways (`SkipCenter` leaves the
//! middle out); the two flags after the borders (the dialog's `true, true`) tile the edges and
//! the middle instead **[guess: the dialog art reads the same either way]**.

use std::collections::BTreeMap;

/// A piece of an image file: its path under the lobby's resources, the region of the file,
/// and the borders it stretches by.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Piece {
    pub path: String,
    /// Left, top, width, height in the file; a zero width means the whole file.
    pub region: [i32; 4],
    pub borders: Option<[i32; 4]>,
    pub skip_center: bool,
    /// The size its `Size:` gives it whatever its file's, when it has one.
    pub size: Option<(i32, i32)>,
}

/// A button state: normal, pressed, disabled, over, default and the checked ones.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum State {
    Normal,
    Pressed,
    Disabled,
    Over,
    Default,
    CheckedNormal,
    CheckedPressed,
    CheckedDisabled,
    CheckedOver,
}

impl State {
    pub fn parse(word: &str) -> Option<State> {
        let state = match word.trim().to_ascii_lowercase().as_str() {
            "normal" => State::Normal,
            "pressed" => State::Pressed,
            "disabled" => State::Disabled,
            "over" => State::Over,
            "default" => State::Default,
            "checkednormal" => State::CheckedNormal,
            "checkedpressed" => State::CheckedPressed,
            "checkeddisabled" => State::CheckedDisabled,
            "checkedover" => State::CheckedOver,
            _ => return None,
        };
        assert!(state <= State::CheckedOver, "a state");
        Some(state)
    }
}

/// A button's skin.
#[derive(Clone, Debug)]
pub struct ButtonSkin {
    pub states: BTreeMap<State, (Piece, Option<u32>)>,
    /// Left, top, right, bottom (`+0xcc` to `+0xd8`): `TextPadding:` sets all four,
    /// `HorzTextPad:` the left one (and the right when given), which is where a check box's
    /// text starts.
    pub text_padding: [i32; 4],
    /// `ScaleImage:` (`+0xf9`): the images stretch to the button, so its size ignores them.
    pub scale_image: bool,
    /// The text sits at the left padding rather than centred between the paddings (`+0xfd`
    /// of 0, which `WONHeaderButton`'s constructor 007043e0 sets through 00703920; the text
    /// is placed by 00703ff0) [sure].
    pub left_aligned: bool,
    /// `ComponentFlags: +Translucent`: what is behind the button shows through at half its
    /// brightness.
    pub translucent: bool,
    /// A font resource's name.
    pub font: String,
}

/// Whether a component is translucent after `ComponentFlags: arguments`, when it was or was not
/// before (`+Translucent`, `-Translucent`): what is behind it shows through at half its
/// brightness, again for each such component over another. In NeoEE's pictures the room's
/// background is whole between the panes and half under them, and the game list's headers, over
/// the list, are a quarter **[sure for the pixels; the code that darkens is not read]**.
pub fn translucent(arguments: &str, before: bool) -> bool {
    let mut now = before;
    for flag in arguments.split([' ', ',', '\t']).take(32) {
        if flag.eq_ignore_ascii_case("+Translucent") {
            now = true;
        } else if flag.eq_ignore_ascii_case("-Translucent") {
            now = false;
        }
    }
    assert!(now == before || arguments.contains(['+', '-']), "only a flag changes it");
    now
}

/// A `WONButton`'s text padding until a skin sets it: 8 each side, 4 above and below (its
/// constructor 00702e80, whose fields the skin copies to each button, 00703bb0) [sure].
pub const BUTTON_PADDING: [i32; 4] = [8, 4, 8, 4];

/// A `WONHeaderButton`'s: 4 each side (007043e0) [sure].
pub const HEADER_PADDING: [i32; 4] = [4, 4, 4, 4];

impl Default for ButtonSkin {
    fn default() -> ButtonSkin {
        ButtonSkin {
            states: BTreeMap::new(),
            text_padding: BUTTON_PADDING,
            scale_image: false,
            left_aligned: false,
            translucent: false,
            font: String::new(),
        }
    }
}

impl ButtonSkin {
    /// The size a button of this skin wants for text of `text` (width, height), as
    /// `WONButton::GetDesiredSize` (00703880) gives it: the text's, grown to each state's
    /// image unless the images scale, then the paddings on each side [sure].
    pub fn desired(&self, text: (i32, i32)) -> (i32, i32) {
        let (mut width, mut height) = text;
        if !self.scale_image {
            for (piece, _) in self.states.values() {
                width = width.max(piece.region[2]);
                height = height.max(piece.region[3]);
            }
        }
        let [left, top, right, bottom] = self.text_padding;
        let desired = (width + left + right, height + top + bottom);
        assert!(desired.0 >= text.0 + left + right, "never narrower than its text");
        desired
    }
}

impl ButtonSkin {
    /// The piece and text colour for a state, falling back as the original's buttons do to the
    /// normal (or checked normal) state when a state has no image.
    pub fn state(&self, state: State) -> Option<&(Piece, Option<u32>)> {
        let checked = state >= State::CheckedNormal;
        let fallback = if checked { State::CheckedNormal } else { State::Normal };
        let found = self.states.get(&state).or_else(|| self.states.get(&fallback));
        assert!(found.is_some() || !self.states.contains_key(&State::Normal) || checked);
        found.or_else(|| self.states.get(&State::Normal))
    }
}

/// The skin's tables.
#[derive(Clone, Debug, Default)]
pub struct Skins {
    pub buttons: BTreeMap<String, ButtonSkin>,
    /// Images exported by name (`CFG_` dropped).
    pub exports: BTreeMap<String, Piece>,
    /// Roles (`PushButton`, `Checkbox`, `TabButton`, `CloseButton`, `ComboButton`,
    /// `DialogBack`, `HeaderButton`) and button types (`Option`, `Menu`) to skin names.
    pub roles: BTreeMap<String, String>,
    /// The tab control's frame and the dialog back's image.
    pub tab_frame: Option<Piece>,
    pub dialog_back: Option<Piece>,
    pub dialog_pads: [i32; 4],
}

impl Skins {
    /// The button skin for a role or type, by the role's name.
    pub fn for_role(&self, role: &str) -> Option<&ButtonSkin> {
        let name = self.roles.get(&role.to_ascii_lowercase())?;
        self.buttons.get(&name.to_ascii_lowercase())
    }
}

/// Splits a region into `count` equal pieces side by side.
pub fn cut(region: [i32; 4], count: i32, index: i32) -> [i32; 4] {
    assert!(count >= 1, "a piece at least");
    assert!((0..count).contains(&index), "a piece of the strip");
    let width = region[2] / count;
    [region[0] + width * index, region[1], width, region[3]]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_cut_into_equal_pieces() {
        // `Buttons.png` (255 by 18) holds five states of 51 pixels.
        assert_eq!(cut([0, 0, 255, 18], 5, 0), [0, 0, 51, 18]);
        assert_eq!(cut([0, 0, 255, 18], 5, 4), [204, 0, 51, 18]);
        assert_eq!(cut([0, 0, 740, 20], 37, 36), [720, 0, 20, 20]);
    }

    /// `ComponentFlags` turns the veil on and off among other flags, and leaves it otherwise.
    #[test]
    fn component_flags_set_the_veil() {
        assert!(translucent("+GrabBG +Translucent", false));
        assert!(!translucent("-Translucent", true));
        assert!(translucent("+GrabBG", true) && !translucent("+GrabBG", false));
    }

    #[test]
    fn missing_states_fall_back_to_normal() {
        // A skin with only a normal image draws it for every state.
        let mut skin = ButtonSkin::default();
        let piece = Piece { path: "skin/a.png".to_owned(), ..Piece::default() };
        skin.states.insert(State::Normal, (piece.clone(), Some(0xffffff)));
        assert_eq!(skin.state(State::Over).map(|s| &s.0), Some(&piece));
        assert_eq!(skin.state(State::CheckedOver).map(|s| s.1), Some(Some(0xffffff)));
        assert_eq!(State::parse("CheckedNormal"), Some(State::CheckedNormal));
        assert_eq!(State::parse("sideways"), None);
    }

    #[test]
    fn a_button_wants_its_text_or_images_and_its_paddings() {
        // 00703880: the check box skin's 20 square images and `HorzTextPad: 24` with the
        // WONButton's own 8 right and 4 above and below: a short line is 28 high, a tall one
        // its own height plus 8; with scaled images only the text and paddings count.
        let mut skin = ButtonSkin::default();
        assert_eq!(skin.text_padding, BUTTON_PADDING);
        let piece = Piece { region: [0, 0, 20, 20], ..Piece::default() };
        skin.states.insert(State::Normal, (piece, None));
        skin.text_padding[0] = 24;
        assert_eq!(skin.desired((0, 0)), (52, 28));
        assert_eq!(skin.desired((100, 17)), (132, 28));
        assert_eq!(skin.desired((100, 25)), (132, 33));
        skin.scale_image = true;
        assert_eq!(skin.desired((0, 0)), (32, 8));
    }
}
