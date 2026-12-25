//! Lays out the user's interface databases (`game/data/db`, git-ignored), if present: every form
//! on a screen of its designed size, then every control inside its form, by `view::layout`. A
//! layout read rightly puts nearly every control inside its form; the count that are not is
//! printed and bounded. Nothing is saved.

use db::generated::{dbuicontrols, dbuiforms};
use std::collections::BTreeMap;
use std::path::PathBuf;
use view::layout::{Edge, Kind, Layout, Rectangle};

fn edge(kind: u32, offset: f32) -> Edge {
    Edge { kind: Kind::from_stored(kind), offset }
}

#[test]
fn controls_sit_inside_their_forms() {
    let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game/data/db");
    let (Ok(forms), Ok(controls)) = (
        std::fs::read(folder.join("dbuiforms.dat")),
        std::fs::read(folder.join("dbuicontrols.dat")),
    ) else {
        eprintln!("no game/data/db; skipping");
        return;
    };
    let forms = db::Table::parse(&forms, dbuiforms::RECORD_BYTES).unwrap();
    let controls = db::Table::parse(&controls, dbuicontrols::RECORD_BYTES).unwrap();
    let mut placed_forms = BTreeMap::new();
    for row in (0..forms.count()).filter_map(|p| forms.record(p).and_then(dbuiforms::Row::new)) {
        let (width, height) = (row.designed_width_pixels(), row.designed_height_pixels());
        if width <= 0 || height <= 0 {
            continue;
        }
        #[allow(clippy::cast_precision_loss)]
        let screen = Rectangle { left: 0.0, top: 0.0, right: width as f32, bottom: height as f32 };
        let layout = Layout {
            left: edge(row.left_offset_type(), row.left_offset()),
            top: edge(row.top_offset_type(), row.top_offset()),
            right: edge(row.right_offset_type(), row.right_offset()),
            bottom: edge(row.bottom_offset_type(), row.bottom_offset()),
        };
        let form = layout.place(&screen, false);
        assert!(
            form.right > form.left && form.bottom > form.top,
            "form {} has an area",
            row.form_id()
        );
        assert!(form.left >= 0.0 && form.right <= screen.right, "form {} on screen", row.form_id());
        placed_forms.insert(row.form_id(), form);
    }
    let (mut inside, mut outside, mut empty) = (0u32, 0u32, 0u32);
    for row in
        (0..controls.count()).filter_map(|p| controls.record(p).and_then(dbuicontrols::Row::new))
    {
        let Some(form) = placed_forms.get(&row.form_id()) else { continue };
        let layout = Layout {
            left: edge(row.left_offset_type(), row.left_offset()),
            top: edge(row.top_offset_type(), row.top_offset()),
            right: edge(row.right_offset_type(), row.right_offset()),
            bottom: edge(row.bottom_offset_type(), row.bottom_offset()),
        };
        let placed = layout.place(form, false);
        assert!(placed.left.is_finite() && placed.bottom.is_finite());
        if placed.right <= placed.left || placed.bottom <= placed.top {
            empty += 1;
        } else if placed.left >= form.left - 1.0
            && placed.top >= form.top - 1.0
            && placed.right <= form.right + 1.0
            && placed.bottom <= form.bottom + 1.0
        {
            inside += 1;
        } else {
            outside += 1;
        }
    }
    eprintln!(
        "{} forms; controls: {inside} inside, {outside} outside, {empty} empty",
        placed_forms.len()
    );
    assert!(inside > 1000, "the interface has controls");
    assert!(outside * 50 < inside, "nearly every control sits inside its form");
}
