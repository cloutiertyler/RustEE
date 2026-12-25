//! The custom campaign chooser (form 34) and the predefined civilization chooser (form 35)
//! over the menus: their buttons and frames (`crate::custom_campaign`, `crate::predefined_civ`).

use super::{CAMPAIGN_FORM, CUSTOM_FORM, Menus, PLAY_CAMPAIGN_FORM};
use crate::{custom_campaign as custom, predefined_civ as predefined};
use view::interface::Canvas;

impl Menus {
    /// The chooser buttons: Custom Campaign on the play campaign form, the custom chooser's OK
    /// and Cancel, the predefined chooser's OK and Cancel. `None` for any other control.
    pub(super) fn chooser_pressed(&mut self, control: u32) -> Option<i32> {
        let next = match (self.showing, control) {
            (PLAY_CAMPAIGN_FORM, custom::BUTTON) => self.open_custom(),
            (CUSTOM_FORM, custom::CANCEL) => PLAY_CAMPAIGN_FORM,
            (CUSTOM_FORM, custom::OK) => self.custom_ok(),
            (predefined::FORM, predefined::OK) => self.predefined_ok(),
            (predefined::FORM, predefined::CANCEL) => self.predefined_back(),
            _ => return None,
        };
        Some(next)
    }

    /// Opens the custom campaign chooser (`EEUIECCCEFormOpen::ProcessEvent` 005c335a): the
    /// campaigns listed and the first selected; with none, the notice (0x1c07) closes it.
    fn open_custom(&mut self) -> i32 {
        let page = self.forms.get(&CUSTOM_FORM).map_or(1, |f| f.list_page(crate::display::frame()));
        let screen = custom::Screen::open(&self.root, page);
        let none = screen.names.is_empty();
        self.tools.custom = Some(screen);
        if none {
            self.refuse(CUSTOM_FORM, custom::NONE_FOUND);
            self.tools.close_after_notice = true;
        }
        CUSTOM_FORM
    }

    /// OK: the selected campaign on the campaign screen, whose Back returns here.
    fn custom_ok(&mut self) -> i32 {
        let Some(name) = self.tools.custom.as_ref().and_then(|s| s.selected()).map(str::to_owned)
        else {
            return CUSTOM_FORM;
        };
        let opened = self.open_campaign(&name, false);
        if opened == CAMPAIGN_FORM {
            self.tools.campaign_from = Some(CUSTOM_FORM);
        }
        assert!(opened == CAMPAIGN_FORM || opened == self.showing, "a screen, or still here");
        opened
    }

    /// Opens the predefined civilization chooser over the form showing (a game opens it from
    /// the Civilization Builder button, `OpenCivBuilderForm_006677da`); Cancel and OK return to
    /// that form (over a game, `crate::civ_in_game` closes it).
    pub fn open_predefined(&mut self) -> bool {
        let Some(catalog) = self.tools.catalog.as_ref() else { return false };
        let size = crate::display::frame();
        let pages = self.forms.get(&predefined::FORM).map_or((1, 1), |f| {
            (
                f.list_page_of(Some(predefined::LIST), size),
                f.list_page_of(Some(predefined::STATS), size),
            )
        });
        let mut screen = predefined::Screen::open(catalog, pages);
        // Filling the list selects its first line that is not a heading, and the open event
        // then runs the selection's (`EEUIEPDCSFormOpen` 005d54e7).
        let folder = predefined::folder(&self.root);
        let refused = screen.select(1, (catalog, &folder)).is_err();
        self.tools.predefined = Some(screen);
        self.tools.predefined_from = self.showing;
        self.showing = predefined::FORM;
        if refused {
            self.refuse(predefined::FORM, predefined::COULD_NOT_OPEN);
        }
        true
    }

    fn predefined_back(&mut self) -> i32 {
        let back = self.tools.predefined_from;
        self.tools.predefined = None;
        back
    }

    /// OK on the predefined chooser: the civilization chosen is kept in
    /// [`Tools::predefined_choice`](super::civ::Tools), or the refusal's notice shows.
    fn predefined_ok(&mut self) -> i32 {
        let folder = predefined::folder(&self.root);
        let (Some(catalog), Some(screen)) =
            (self.tools.catalog.as_ref(), self.tools.predefined.as_ref())
        else {
            return self.showing;
        };
        match screen.ok((catalog, &folder)) {
            Ok(at) => {
                self.tools.predefined_choice =
                    catalog.premade.get(at as usize).map(|p| p.name.clone());
                self.predefined_back()
            }
            Err(refusal) => {
                self.refuse(predefined::FORM, refusal.string());
                self.showing
            }
        }
    }

    /// The custom chooser's frame: its list takes the wheel, the scroll bar, a click and Up and
    /// Down; the description shows in its text box.
    pub(super) fn custom_frame(
        &mut self,
        events: &[platform::Event],
        (mouse, now): ((i32, i32), u64),
        size: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) {
        let Some(form) = self.forms.get(&CUSTOM_FORM) else { return };
        let Some(screen) = self.tools.custom.as_mut() else { return };
        let held =
            form.scroll_list((events, mouse, now), &mut screen.list, &mut self.scrolling, size);
        let before = screen.list.selected();
        let line = if held { None } else { form.list_line_at(events, &screen.list, size) };
        if let Some(line) = line {
            screen.select(line, &self.root);
        }
        super::list_keys(&mut screen.list, events);
        if screen.list.selected() != before
            && let Some(line) = screen.list.selected()
        {
            screen.select(line, &self.root);
        }
        form.draw_list((&screen.names, &screen.list), size, pixels);
        form.draw_text_area(&screen.description, size, pixels);
    }

    /// The predefined chooser's frame: a click on a civilization selects it and lists its
    /// bonuses (or tells the file did not open); Up and Down move over the eras' headings.
    pub(super) fn predefined_frame(
        &mut self,
        events: &[platform::Event],
        (mouse, now): ((i32, i32), u64),
        size: (u32, u32),
        pixels: &mut Canvas<'_>,
    ) {
        let folder = predefined::folder(&self.root);
        let Some(form) = self.forms.get(&predefined::FORM) else { return };
        let (Some(catalog), Some(screen)) =
            (self.tools.catalog.as_ref(), self.tools.predefined.as_mut())
        else {
            return;
        };
        let held = form.scroll_list_of(
            Some(predefined::LIST),
            (events, mouse, now),
            &mut screen.list,
            &mut self.scrolling,
            size,
        );
        let mut refused = false;
        let clicked = if held {
            None
        } else {
            form.list_line_of(Some(predefined::LIST), events, &screen.list, size)
        };
        if let Some(line) = clicked {
            refused = screen.select(line, (catalog, &folder)).is_err();
        }
        for event in events {
            let down = match *event {
                platform::Event::KeyDown(platform::KEY_DOWN) => true,
                platform::Event::KeyDown(platform::KEY_UP) => false,
                _ => continue,
            };
            if let Some(line) = screen.beside(down) {
                refused = screen.select(line, (catalog, &folder)).is_err();
            }
        }
        let rows = screen.list_rows(catalog, form.strings());
        let eras = (rows.as_slice(), &screen.list, predefined::ERA_COLOUR);
        form.draw_bonus_list(predefined::LIST, eras, size, pixels);
        let rows = screen.rows(catalog, form.strings());
        let bonuses = (rows.as_slice(), &screen.stats, predefined::BONUS_COLOUR);
        form.draw_bonus_list(predefined::STATS, bonuses, size, pixels);
        if refused {
            self.refuse(predefined::FORM, predefined::COULD_NOT_OPEN);
        }
    }
}
