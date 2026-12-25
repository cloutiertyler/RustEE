//! The message box over the editor (`EEUIFError`, `crate::message_box`): what the story tab says
//! or asks (`ShowLobbyRefusalMessage_0065c6a9`, a message with OK, and
//! `ShowErrorFormQuestion_0065c6e5`, a question whose Yes runs a callback). The editor behind it
//! gets no events while it is open.

use super::story_page::Question;
use crate::hud::Hud;
use crate::message_box::{MessageBox, Then};
use std::path::{Path, PathBuf};

/// Something to say, or to ask when `yes` says what its Yes does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Notice {
    pub text: String,
    pub yes: Option<Question>,
}

/// The box while it is open, drawn with the save form's faces and strings, read when first
/// needed.
pub(super) struct Notices {
    root: PathBuf,
    form: Option<Hud>,
    shown: Option<(MessageBox, Option<Question>)>,
}

impl Notices {
    pub(super) fn new(root: &Path) -> Notices {
        let notices = Notices { root: root.to_path_buf(), form: None, shown: None };
        assert!(notices.shown.is_none(), "nothing said yet");
        assert!(notices.form.is_none(), "read when needed");
        notices
    }

    /// A frame: `notice`, if there is one, opens the box, and while it is open the clicks are
    /// its buttons' and the editor gets no events. The question answered Yes comes back.
    pub(super) fn frame<'a>(
        &mut self,
        notice: &mut Option<Notice>,
        input: crate::Input<'a>,
    ) -> (crate::Input<'a>, Option<Question>) {
        if let Some(Notice { text, yes }) = notice.take() {
            if self.form.is_none() {
                self.form = Hud::load(&self.root, crate::saves::SAVE_FORM).ok();
            }
            let strings = self.form.as_ref().and_then(Hud::strings);
            let made = if yes.is_some() {
                MessageBox { text, ..MessageBox::question(strings, 0, Then::Control(0)) }
            } else {
                MessageBox::message(strings, text, true)
            };
            if self.form.is_none() {
                eprintln!("{}", made.text);
            }
            self.shown = self.form.is_some().then_some((made, yes));
            return (input, None);
        }
        let Some((shown, yes)) = &mut self.shown else { return (input, None) };
        assert!(self.form.is_some(), "only a loaded box shows");
        let layout = shown.layout(crate::display::frame(), 0);
        let button = input.events.iter().find_map(|e| match *e {
            platform::Event::MouseUp { button: platform::Button::Left, x, y } => {
                #[allow(clippy::cast_precision_loss, reason = "pixels")]
                let point = (x as f32, y as f32);
                shown.button_at(&layout, point)
            }
            _ => None,
        });
        let answer = button.map(|button| shown.answer(button));
        let yes = if matches!(answer, Some(Then::Control(_))) { yes.take() } else { None };
        if answer.is_some() {
            self.shown = None;
        }
        assert!(yes.is_none() || self.shown.is_none(), "answered, closed");
        (crate::Input { events: &[], held: &[], ..input }, yes)
    }

    /// Draws the box over the editor's frame, when it is open.
    pub(super) fn draw(&self, (width, height): (u32, u32), pixels: &mut [u32]) {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        if let (Some(form), Some((shown, _))) = (&self.form, &self.shown) {
            let mut canvas = view::interface::Canvas::new(pixels);
            assert!(!shown.text.is_empty(), "it says something");
            form.draw_message_box(shown, (width, height), &mut canvas);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Notice, Notices};
    use crate::editor::story_page::Question;

    /// A question keeps the editor's events until its Yes is clicked, which gives back what it
    /// does and closes it. Skipped without the user's data.
    #[test]
    fn a_question_waits_for_its_answer() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        if !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let mut notices = Notices::new(&root);
        let input = |events| crate::Input {
            held: &[1],
            mouse: (5, 5),
            events,
            turns: crate::hand::Turns::default(),
        };
        let question = Question::Export("a.lcl".into());
        let mut notice = Some(Notice { text: "Replace?".to_owned(), yes: Some(question.clone()) });
        notices.frame(&mut notice, input(&[]));
        assert!(notice.is_none(), "taken up");
        let keys = [platform::Event::Text('s')];
        let (left, answer) = notices.frame(&mut notice, input(&keys));
        assert!(left.events.is_empty() && answer.is_none(), "it waits");
        let size = crate::display::frame();
        let mut pixels = vec![0u32; (size.0 * size.1) as usize];
        notices.draw(size, &mut pixels);
        assert!(pixels.iter().any(|p| *p != 0), "drawn");
        let layout = notices.shown.as_ref().unwrap().0.layout(size, 0);
        let yes = layout.buttons[0].expect("Yes");
        #[allow(clippy::cast_possible_truncation, reason = "pixels")]
        let (x, y) = (yes.left as i32 + 2, yes.top as i32 + 2);
        let click = [platform::Event::MouseUp { button: platform::Button::Left, x, y }];
        let (_, answer) = notices.frame(&mut notice, input(&click));
        assert_eq!(answer, Some(question));
        assert_eq!(notices.frame(&mut notice, input(&keys)).0.events.len(), 1, "closed");
    }
}
