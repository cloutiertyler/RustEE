//! The message box (`EEUIFError`, `notes/interface.md` 5.3): a form the game builds in code, not
//! from `dbuiforms`, with a text label, three buttons (OK, No, Cancel), a password box and a
//! gold-framed generic background (`EEUIFError::EEUIFError` 0064aab7). Five calls show it, each
//! with its own dialog mode (`+0x1b0`), and `EEUIFError::Open` (0064b678) lays it out by mode:
//!
//! | Mode | Shown by | Buttons |
//! | --- | --- | --- |
//! | 0 | `DisplayMessage` 0064b244 | OK (0x7614), when asked |
//! | 1 | `DisplayQuestion` 0064b350 | Yes (0x7650) and No (0x7651) |
//! | 2 | `DisplayYesNoCancel` 0064b4b5 | Yes, No and Cancel (0x7611) |
//! | 3 | `DisplayPassword` 0064afd6 | OK, over a password box |
//! | 4 | `DisplayCancel` 0064b13b | Cancel: not needed |
//!
//! Mode 4's only opener is `ShowErrorFormCancel_0065c66d`, whose six callers are all waits on
//! Sierra's online service (`EEWonNet::SelectServer` 004c60b0, `JoinRoomByName` 004c881c,
//! `LoadCDKey` 004c91a3, 004c9883, `OpenUpdateAccount` 004ca2e5, `GetAccountCallback` 004ca3d0),
//! which is gone: no box of a game RustEE plays has this mode.
//!
//! Every rectangle is a fraction of the screen (`UILayoutUtility` kind 4 on all four edges),
//! rounded and exclusive as `CalculateRectangle` makes it. Its texts are Tahoma at 16 pixels on
//! a 768-line screen, scaled with the screen's height (`UIFontTable::CreateClosestFont` on
//! `dbuifonts` 28, `gFontTahoma16`'s height times the screen's over 768).

/// The dialog modes, as `+0x1b0` holds them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Message = 0,
    Question = 1,
    YesNoCancel = 2,
    Password = 3,
}

/// The form's three buttons, by the slot each holds (`+0x1a0`, `+0x1a4`, `+0x1a8`): the first
/// is OK or Yes, the second No, the third Cancel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    First = 0,
    Second = 1,
    Third = 2,
}

/// The buttons' strings in the language DLL: OK, Yes, No, Cancel.
pub const OK_STRING: u32 = 0x7614;
pub const YES_STRING: u32 = 0x7650;
pub const NO_STRING: u32 = 0x7651;
pub const CANCEL_STRING: u32 = 0x7611;

/// A rectangle as fractions of the screen: left, right, top, bottom, the order the layout
/// utility keeps its offsets in (`CalculateRectangle` 10076012 reads `+0` and `+4` across,
/// `+8` and `+0xc` down).
type Fractions = [f32; 4];

/// The background (`EEUIFError::EEUIFError`): 0.288 to 0.713 across, 0.341 to 0.659 down.
const BACKGROUND: Fractions = [0.288_085_94, 0.712_890_6, 0.341_145_83, 0.658_854_2];
/// The text label in modes 0, 1, 2 and 4, and in mode 3 above the password box.
const TEXT: Fractions = [0.317_382_8, 0.682_617_2, 0.390_625, 0.598_958_3];
const TEXT_ABOVE_BOX: Fractions = [0.317_382_8, 0.682_617_2, 0.390_625, 0.546_875];
const PASSWORD_BOX: Fractions = [0.317_382_8, 0.682_617_2, 0.559_895_8, 0.598_958_3];
/// The buttons' row, 0.605 to 0.639 down, and their spans across: one in the middle; two either
/// side of it (mode 1); three side by side (mode 2).
const BUTTONS_TOP: f32 = 0.605_468_75;
const BUTTONS_BOTTOM: f32 = 0.639_322_9;
const MIDDLE: [f32; 2] = [0.440_429_7, 0.559_570_3];
const LEFT_OF_TWO: [f32; 2] = [0.378_906_25, 0.498_046_88];
const RIGHT_OF_TWO: [f32; 2] = [0.501_953_1, 0.621_093_75];
const LEFT_OF_THREE: [f32; 2] = [0.317_382_8, 0.436_523_44];
const RIGHT_OF_THREE: [f32; 2] = [0.563_476_56, 0.682_617_2];
/// The fonts: Tahoma 16 scaled from a 768-line screen (`_DAT_0082c440` = 1/768), and the label's
/// line height, `gFontTahoma12`'s 12 pixels, by which mode 0 centres a short text.
pub const FONT_PIXELS_AT_768: f32 = 16.0;
const LINE_PIXELS: f32 = 12.0;
/// The background's fill (`DAT_009425b8`: 0.91, 0.85, 0.73) at full opacity, framed from the
/// gold atlas with its large corners (flags 3), sized by the screen over 1024 × 768 (`Open`
/// sets the background's `+0x80` and `+0x84`); the buttons' white at 0.4 (`EEUIFEBOK::
/// DrawPolygons` 0064a8bd, `DAT_00942608`, `_DAT_0083458c`); the texts black (`DAT_009425f8`).
pub const FILL: u32 = 0x00e8_d9ba;
pub const ATLAS: &str = "eegenericback_gold";
pub const BUTTON_COLOUR: u32 = 0x00ff_ffff;
pub const BUTTON_OPACITY: f32 = 0.4;
pub const TEXT_COLOUR: u32 = 0;

const _: () = assert!(BACKGROUND[0] < TEXT[0] && TEXT[1] < BACKGROUND[1], "the text inside");
const _: () = assert!(BUTTONS_BOTTOM < BACKGROUND[3], "the buttons inside");
const _: () = assert!(LEFT_OF_TWO[1] < RIGHT_OF_TWO[0], "two buttons apart");

/// A rectangle in pixels, right and bottom inclusive as the exclusive layout leaves them.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// Where the form's parts go on a screen of one size.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub background: Place,
    pub text: Place,
    pub buttons: [Option<Place>; 3],
    pub password: Option<Place>,
    /// The texts' height in pixels.
    pub font_pixels: f32,
    /// The background frame's scale across and down, the screen's size over 1024 by 768.
    pub scale: (f32, f32),
}

/// What the person's answer does: the control of the options form whose action a Yes carries
/// out (Resign, Restart Game, Exit), or nothing more than closing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    Close,
    Control(u32),
}

/// A message box being shown: its mode, its text, the buttons' labels and what each does.
#[derive(Clone, Debug, PartialEq)]
pub struct MessageBox {
    pub mode: Mode,
    pub text: String,
    /// Each slot's label, and whether the slot shows.
    pub labels: [Option<String>; 3],
    pub answers: [Then; 3],
}

/// The string `id` of the language DLL, empty when it cannot be read.
pub fn string(dll: Option<&[u8]>, id: u32) -> String {
    let mut buffer = [0u16; 512];
    let length = dll.and_then(|d| db::strings::string(d, id, &mut buffer).ok()).unwrap_or(0);
    let text = String::from_utf16_lossy(&buffer[..length]);
    assert!(length <= buffer.len(), "within the buffer");
    assert!(text.chars().count() <= length, "a character per unit at most");
    text
}

impl MessageBox {
    /// The question box (mode 1, `DisplayQuestion`): string `text` of the DLL, Yes doing `yes`
    /// and No closing, as the options form's Resign (0x273c), Restart Game (0x273d) and Exit
    /// (0x273b) ask it (`EEUIEMGOEResign::ProcessEvent` 005d0578 and its kin).
    pub fn question(dll: Option<&[u8]>, text: u32, yes: Then) -> MessageBox {
        let made = MessageBox {
            mode: Mode::Question,
            text: string(dll, text),
            labels: [Some(string(dll, YES_STRING)), Some(string(dll, NO_STRING)), None],
            answers: [yes, Then::Close, Then::Close],
        };
        assert!(made.labels[2].is_none(), "no Cancel in a question");
        assert_eq!(made.answers[1], Then::Close, "No only closes");
        made
    }

    /// The three-button box (mode 2, `DisplayYesNoCancel` 0064b4b5): string `text` of the DLL,
    /// Yes (0x7650) doing `yes`, No (0x7651) doing `no` and Cancel (0x7611) only closing, as
    /// the callbacks it takes are set on the first two buttons alone.
    pub fn yes_no_cancel(dll: Option<&[u8]>, text: u32, yes: Then, no: Then) -> MessageBox {
        let made = MessageBox {
            mode: Mode::YesNoCancel,
            text: string(dll, text),
            labels: [
                Some(string(dll, YES_STRING)),
                Some(string(dll, NO_STRING)),
                Some(string(dll, CANCEL_STRING)),
            ],
            answers: [yes, no, Then::Close],
        };
        assert!(made.labels.iter().all(Option::is_some), "three buttons");
        assert_eq!(made.answers[2], Then::Close, "Cancel only closes");
        made
    }

    /// The plain message (mode 0, `DisplayMessage`): `text`, with its OK button when `ok`.
    pub fn message(dll: Option<&[u8]>, text: String, ok: bool) -> MessageBox {
        let made = MessageBox {
            mode: Mode::Message,
            text,
            labels: [ok.then(|| string(dll, OK_STRING)), None, None],
            answers: [Then::Close; 3],
        };
        assert_eq!(made.labels[0].is_some(), ok, "OK when asked");
        assert!(made.labels[1].is_none() && made.labels[2].is_none(), "one button at most");
        made
    }

    /// A refusal as the lobby and the menus show one (`ShowLobbyRefusalMessage_0065c6a9`: a new
    /// box over the form, `DisplayMessage` with string `text` and its OK button), which OK
    /// closes.
    pub fn refusal(dll: Option<&[u8]>, text: u32) -> MessageBox {
        let made = MessageBox::message(dll, string(dll, text), true);
        assert_eq!(made.mode, Mode::Message, "a plain message");
        assert!(made.labels[0].is_some(), "with OK");
        made
    }

    /// Where the parts go on a `width × height` screen (`Open` 0064b678 and the five layouts,
    /// 0064bda9, 0064ba58, 0064bbdd, 0064b8d4, 0064b796). `lines` is how many lines the text
    /// takes, by which mode 0 centres a short text: the label holds its height over 12 pixels,
    /// less two, lines; with fewer, it shrinks by half the lines left over at each end.
    pub fn layout(&self, (width, height): (u32, u32), lines: u32) -> Layout {
        #[allow(clippy::cast_precision_loss, reason = "a screen's size")]
        let (w, h) = (width as f32, height as f32);
        let place = |[left, right, top, bottom]: Fractions| Place {
            left: round(left * w),
            right: round(right * w) - 1.0,
            top: round(top * h),
            bottom: round(bottom * h) - 1.0,
        };
        let button =
            |[left, right]: [f32; 2]| Some(place([left, right, BUTTONS_TOP, BUTTONS_BOTTOM]));
        let buttons = match self.mode {
            Mode::Message | Mode::Password => [button(MIDDLE), None, None],
            Mode::Question => [button(LEFT_OF_TWO), button(RIGHT_OF_TWO), None],
            Mode::YesNoCancel => [button(LEFT_OF_THREE), button(MIDDLE), button(RIGHT_OF_THREE)],
        };
        let shown = |slot: usize| buttons[slot].filter(|_| self.labels[slot].is_some());
        let password = (self.mode == Mode::Password).then(|| place(PASSWORD_BOX));
        let mut text = place(if password.is_some() { TEXT_ABOVE_BOX } else { TEXT });
        if self.mode == Mode::Message {
            text = centred(text, lines);
        }
        let layout = Layout {
            background: place(BACKGROUND),
            text,
            buttons: [shown(0), shown(1), shown(2)],
            password,
            font_pixels: round(h * FONT_PIXELS_AT_768 / 768.0).max(1.0),
            scale: (w / 1024.0, h / 768.0),
        };
        assert!(layout.text.left >= layout.background.left, "the text inside the box");
        assert!(layout.font_pixels >= 1.0, "a readable font");
        layout
    }

    /// The button under `point`, if it shows there.
    pub fn button_at(&self, layout: &Layout, (x, y): (f32, f32)) -> Option<Button> {
        let on = |p: &Place| x >= p.left && x <= p.right && y >= p.top && y <= p.bottom;
        let slot = layout.buttons.iter().position(|b| b.as_ref().is_some_and(on))?;
        let button = [Button::First, Button::Second, Button::Third][slot];
        assert!(self.labels[slot].is_some(), "only a shown button is clicked");
        assert!(slot < 3, "three slots");
        Some(button)
    }

    /// What pressing `button` does.
    pub fn answer(&self, button: Button) -> Then {
        let then = self.answers[button as usize];
        assert!(self.labels[button as usize].is_some(), "a shown button");
        assert!(
            then == Then::Close
                || button == Button::First
                || (button == Button::Second && self.mode == Mode::YesNoCancel),
            "only the first acts, and the second of three"
        );
        then
    }
}

/// `GERectangle::RoundToNearest`: the floor of the value plus a half.
fn round(value: f32) -> f32 {
    let rounded = (value + 0.5).floor();
    assert!((rounded - value).abs() <= 0.5, "to the nearest");
    rounded
}

/// Mode 0's label shrunk about its middle for a text of `lines` lines (`FUN_0064bda9`): it
/// holds `floor(height / 12) − 2` lines, and for each it does not need, half a 12-pixel line
/// comes off the top and half off the bottom.
fn centred(text: Place, lines: u32) -> Place {
    let height = text.bottom - text.top;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a few lines")]
    let holds = ((height / LINE_PIXELS).floor().max(0.0) as u32).saturating_sub(2);
    #[allow(clippy::cast_precision_loss, reason = "a few lines")]
    let shift = if lines < holds { (holds - lines) as f32 * LINE_PIXELS * 0.5 } else { 0.0 };
    let shrunk = Place { top: text.top + shift, bottom: text.bottom - shift, ..text };
    assert!(shrunk.top <= shrunk.bottom + LINE_PIXELS, "never turned inside out by much");
    assert!(shift >= 0.0, "shrunk, never grown");
    shrunk
}

#[cfg(test)]
mod tests {
    use super::*;

    /// At 1024 × 768 the question box's parts land where the original's fractions put them:
    /// the background 295 to 729 across and 262 to 505 down, Yes and No side by side on one
    /// row, the text above them, Tahoma at 16 pixels.
    #[test]
    fn the_question_box_lays_out_as_the_original() {
        let asked = MessageBox::question(None, 0x273c, Then::Control(2972));
        let layout = asked.layout((1024, 768), 1);
        assert_eq!(
            layout.background,
            Place { left: 295.0, top: 262.0, right: 729.0, bottom: 505.0 }
        );
        let (yes, no) = (layout.buttons[0].unwrap(), layout.buttons[1].unwrap());
        assert_eq!((yes.left, yes.right, yes.top, yes.bottom), (388.0, 509.0, 465.0, 490.0));
        assert_eq!((no.left, no.right), (514.0, 635.0));
        assert!(layout.buttons[2].is_none(), "no Cancel");
        assert_eq!(layout.text.top, 300.0, "the text from 0.39 down");
        assert_eq!(layout.font_pixels, 16.0);
        assert_eq!(asked.button_at(&layout, (400.0, 470.0)), Some(Button::First));
        assert_eq!(asked.button_at(&layout, (520.0, 470.0)), Some(Button::Second));
        assert_eq!(asked.button_at(&layout, (511.0, 470.0)), None, "between the two");
        assert_eq!(asked.answer(Button::First), Then::Control(2972));
        assert_eq!(asked.answer(Button::Second), Then::Close);
    }

    /// Mode 0 centres a short text: its label (300 to 459 down at 768, 13 lines of 12 less
    /// two, 11) shrinks by half a line each end for each line it does not need; a long text
    /// keeps the whole label. OK shows only when asked.
    #[test]
    fn a_short_message_is_centred_in_its_label() {
        let shown = MessageBox::message(None, "two\nlines".to_owned(), true);
        let full = shown.layout((1024, 768), 40).text;
        assert_eq!((full.top, full.bottom), (300.0, 459.0));
        let short = shown.layout((1024, 768), 2).text;
        assert_eq!((short.top, short.bottom), (300.0 + 54.0, 459.0 - 54.0), "nine lines spare");
        assert!(shown.layout((1024, 768), 2).buttons[0].is_some(), "OK");
        let bare = MessageBox::message(None, String::new(), false);
        assert!(bare.layout((1024, 768), 0).buttons.iter().all(Option::is_none), "no button");
    }

    /// The three-button box shows Yes, No and Cancel at the third layout's rectangles; Yes and
    /// No carry their callbacks and Cancel only closes (`DisplayYesNoCancel` 0064b4b5).
    #[test]
    fn yes_no_cancel_has_three_answers() {
        let asked = MessageBox::yes_no_cancel(None, 0x273b, Then::Control(7), Then::Control(8));
        assert_eq!(asked.mode, Mode::YesNoCancel);
        let layout = asked.layout((1024, 768), 1);
        let (yes, no, cancel) =
            (layout.buttons[0].unwrap(), layout.buttons[1].unwrap(), layout.buttons[2].unwrap());
        assert!(yes.right < no.left && no.right < cancel.left, "abreast");
        assert_eq!(asked.button_at(&layout, (no.left, no.top)), Some(Button::Second));
        assert_eq!(asked.answer(Button::First), Then::Control(7));
        assert_eq!(asked.answer(Button::Second), Then::Control(8));
        assert_eq!(asked.answer(Button::Third), Then::Close);
    }

    /// The modes place their buttons as their layouts do: one in the middle for a
    /// message and a password; three abreast for yes, no and cancel; the password box
    /// under a shorter text.
    #[test]
    fn each_mode_has_its_buttons() {
        let label = || Some(String::from("x"));
        let made = |mode| MessageBox {
            mode,
            text: String::new(),
            labels: [label(), label(), label()],
            answers: [Then::Close; 3],
        };
        let size = (1600, 1200);
        let middle = made(Mode::Message).layout(size, 0).buttons[0].unwrap();
        assert_eq!(made(Mode::Password).layout(size, 0).buttons[0], Some(middle));
        let three = made(Mode::YesNoCancel).layout(size, 0).buttons;
        assert!(three.iter().all(Option::is_some), "three buttons");
        assert_eq!(three[1], Some(middle), "No in the middle");
        let password = made(Mode::Password).layout(size, 0);
        assert!(password.text.bottom < password.password.unwrap().top, "the box under the text");
        assert!(made(Mode::Question).layout(size, 0).password.is_none());
    }
}
