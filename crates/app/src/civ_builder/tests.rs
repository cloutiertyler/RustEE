//! Tests of the Civilization Builder's civilization on the user's databases, skipped without them.

use super::{Builder, Catalog, Line, Refusal, load, names, percent, save};

fn root() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn catalog() -> Option<Catalog> {
    Catalog::load(&root())
}

/// A folder of the test's own under the system's temporary folder, empty.
fn folder(test: &str) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("ee-civ-{}-{test}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    assert!(!path.exists(), "a fresh folder");
    path
}

/// The percentage column prints as C's `%6.2g%%` does, less the padding: two significant
/// digits, an exponent from 100 up.
#[test]
fn percentages_print_as_printf_does() {
    assert_eq!(percent(0.5), "50");
    assert_eq!(percent(0.15), "15");
    assert_eq!(percent(0.075), "7.5");
    assert_eq!(percent(0.04), "4");
    assert_eq!(percent(0.005), "0.5");
    assert_eq!(percent(1.0), "1e+02");
    assert_eq!(percent(1.5), "1.5e+02");
    assert_eq!(percent(0.0), "0");
}

/// The lists are made from the user's tables: premade civilizations by their records, a
/// heading per category with a bonus, and no bonus whose value is 0.
#[test]
fn the_catalog_lists_the_bonuses() {
    let Some(catalog) = catalog() else {
        eprintln!("no game data; skipping");
        return;
    };
    assert_eq!(catalog.premade.len(), 21, "the 21 premade civilizations");
    assert!(catalog.reserved("Babylon") && catalog.reserved("babylon"), "without case");
    assert!(!catalog.reserved("My Civ"));
    let builder = Builder::new("Default");
    let lines = builder.available(&catalog);
    let headings = lines.iter().filter(|l| matches!(l, Line::Heading { .. })).count();
    assert!(headings > 20, "a heading a category with bonuses ({headings})");
    // Sorted by their words, as the original's picture of the builder has them: the last
    // headings are the ships', the siege weapons' and the tanks'.
    if let Some(strings) = crate::hud::language_dll(&root()) {
        let rows = builder.rows(&catalog, &lines, (Some(&strings), true));
        let titles: Vec<&str> = rows
            .iter()
            .filter(|r| matches!(r.line, Line::Heading { .. }))
            .map(|r| r.text[0].as_str())
            .collect();
        assert!(titles.windows(2).all(|pair| pair[0] <= pair[1]), "headings in order");
        assert_eq!(titles.first(), Some(&"Aircraft - Bombers"));
        assert_eq!(titles.last(), Some(&"Tanks"));
    }
    assert!(builder.bought_lines(&catalog).is_empty(), "nothing bought yet");
    for line in &lines {
        if let Line::Bonus { code } = line {
            let (value, _) =
                game::civilization_record::level_of(catalog.categories(), *code).unwrap();
            assert!(value != 0.0, "a bonus with a value");
        }
    }
}

/// Buying adds the price to the points spent and moves the bonus to the bought list; the price
/// of the next in its category rises by the category's increase; the bought list's prices add
/// up to the points spent; and returning every bonus spends nothing again.
#[test]
fn buying_and_returning_balance() {
    let Some(catalog) = catalog() else {
        eprintln!("no game data; skipping");
        return;
    };
    let mut builder = Builder::new("Default");
    let available = builder.available(&catalog);
    let codes: Vec<u16> = available
        .iter()
        .filter_map(|l| if let Line::Bonus { code } = l { Some(*code) } else { None })
        .collect();
    // Two bonuses of the first category, then one of another.
    let first = codes[0];
    let second = codes[1];
    let price = builder.cost(&catalog, first);
    assert!(price > 0, "a price");
    assert!(builder.buy(&catalog, first));
    assert_eq!(builder.spent(), price, "the price spent");
    assert!(!builder.buy(&catalog, first), "a bonus once");
    let increase = game::civilization_record::cost_increase(catalog.categories(), second);
    let base = game::civilization_record::base_cost(catalog.categories(), second);
    assert_eq!(builder.cost(&catalog, second), base + increase, "dearer after one pick");
    assert!(builder.buy(&catalog, second));
    let other = *codes.iter().find(|c| *c >> 6 != first >> 6).unwrap();
    assert!(builder.buy(&catalog, other));
    let bought = builder.bought_lines(&catalog);
    let rows = builder.rows(&catalog, &bought, (None, false));
    let listed: i32 = rows
        .iter()
        .filter(|r| matches!(r.line, Line::Bonus { .. }))
        .map(|r| r.text[2].parse::<i32>().unwrap())
        .sum();
    assert_eq!(listed, builder.spent(), "the lines add up to what was spent");
    assert!(!builder.available(&catalog).contains(&Line::Bonus { code: first }));
    for code in [first, second, other] {
        assert!(builder.give_back(&catalog, code));
    }
    assert_eq!(builder.spent(), 0, "everything refunded");
    assert!(!builder.give_back(&catalog, first), "not bought");
}

/// A civilization saves as the reader reads it and loads back with its name, its bonuses in
/// order and the points they cost; a premade civilization's name is refused, an existing file
/// asks first, and an empty name is no name.
#[test]
fn files_round_trip() {
    let Some(catalog) = catalog() else {
        eprintln!("no game data; skipping");
        return;
    };
    let folder = folder("round-trip");
    let mut builder = Builder::new("Default");
    assert!(builder.rename("Sea Peoples"));
    assert!(!builder.rename("   "), "an empty name is no name");
    let codes: Vec<u16> = builder
        .available(&catalog)
        .iter()
        .filter_map(|l| if let Line::Bonus { code } = l { Some(*code) } else { None })
        .step_by(7)
        .take(5)
        .collect();
    for code in &codes {
        assert!(builder.buy(&catalog, *code));
    }
    assert_eq!(save(&builder, (&catalog, &folder), " ", false), Err(Refusal::NoName));
    assert_eq!(save(&builder, (&catalog, &folder), "babylon", false), Err(Refusal::Reserved));
    let path = save(&builder, (&catalog, &folder), "sea", false).unwrap();
    assert_eq!(save(&builder, (&catalog, &folder), "sea", false), Err(Refusal::Exists));
    assert!(save(&builder, (&catalog, &folder), "sea", true).is_ok(), "written over");
    assert_eq!(names(&folder), vec!["sea".to_owned()]);
    let loaded = load(&catalog, &path, "Default").unwrap();
    assert_eq!(loaded.name, "Sea Peoples");
    assert_eq!(loaded.bought(), builder.bought(), "bonuses in order");
    assert_eq!(loaded.spent(), builder.spent(), "and what they cost");
    assert_eq!(loaded.file_name.as_deref(), Some("sea"));
    let _ = std::fs::remove_dir_all(&folder);
}

/// Every premade civilization's file loads, naming itself and buying each bonus it holds.
#[test]
fn the_premade_civilizations_load() {
    let Some(catalog) = catalog() else {
        eprintln!("no game data; skipping");
        return;
    };
    let dir = root().join("game/data/civilizations");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        eprintln!("no civilizations; skipping");
        return;
    };
    let mut loaded = 0;
    for path in entries.flatten().map(|e| e.path()) {
        if path.extension().is_none_or(|e| e != "civ") {
            continue;
        }
        let builder = load(&catalog, &path, "Default").unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let held = db::civilization::Civilization::parse(&bytes).unwrap().bonus_count() as usize;
        assert_eq!(builder.bought().len(), held, "{}: every bonus bought", path.display());
        assert!(builder.spent() > 0, "{}: bonuses cost points", path.display());
        assert!(catalog.reserved(&builder.name) || builder.name.len() > 2, "named");
        loaded += 1;
    }
    assert!(loaded >= 20, "the premade files ({loaded})");
}

/// A civilization as a game's builder holds it: `codes` bought, `left` points to spend.
fn held(codes: &[u16], left: i32) -> super::Held {
    super::Held { codes: codes.to_vec(), name: "Rome".to_owned(), left, total: left + 10 }
}

/// A civilization has choices once a bonus is picked or its name differs from the one it started
/// from, and the codes go to the host in the order picked.
#[test]
fn the_choices_are_the_picks_and_the_name() {
    let mut builder = Builder::in_game(held(&[], 40), "Default");
    assert!(!builder.has_choices(), "nothing chosen");
    assert!(builder.rename("Other") && builder.has_choices(), "the name differs");
    assert!(builder.rename("Rome") && !builder.has_choices(), "the civilization's own name");
    builder.bought.extend([0x30, 0x20]);
    assert!(builder.has_choices(), "a bonus picked");
    assert_eq!(builder.upgrade_ids(), vec![0x30, 0x20], "in the order picked");
}

/// A game's builder spends the points the player has: a bonus the civilization holds already is
/// among the bought ones, is neither sold nor returned, and raises the price of the next in its
/// category; a pick comes off the points left, one past them is refused, and a return gives
/// them back (00665331, 00665446, 00665484, 00667243).
#[test]
fn a_games_builder_spends_the_points_left() {
    let Some(catalog) = Catalog::load(&root()) else {
        eprintln!("no game data; skipping");
        return;
    };
    let codes = catalog.shown_codes(0);
    let (first, second) = (codes[0], codes[1]);
    let fresh = Builder::new("Default");
    let alone = fresh.cost(&catalog, second);
    let mut builder = Builder::in_game(held(&[first], 0), "Default");
    assert!(builder.cost(&catalog, second) >= alone, "dearer after the one held");
    assert!(!builder.buy(&catalog, second), "no points left");
    assert!(!builder.give_back(&catalog, first), "the civilization's own stays");
    let price = builder.cost(&catalog, second);
    builder = Builder::in_game(held(&[first], price), "Default");
    assert!(!builder.buy(&catalog, first), "held already");
    assert!(builder.buy(&catalog, second), "just enough");
    assert_eq!((builder.points_left(), builder.points_spent()), (Some(0), 10 + price));
    let bonuses =
        |lines: Vec<Line>| lines.iter().filter(|l| matches!(l, Line::Bonus { .. })).count();
    assert_eq!(bonuses(builder.bought_lines(&catalog)), 2, "the held and the picked");
    assert!(builder.give_back(&catalog, second), "the pick returns");
    assert_eq!(builder.points_left(), Some(price), "and its points");
}

/// Each way of opening the builder shows its own buttons (`CivBuilderOpen` 00668967,
/// `EEUIECBShowOrHideButtons` 00668c29): Accept and Load before a purchase, Accept and Exit
/// for a campaign's points, Exit alone after, and the tools' Exit, Load and Save.
#[test]
fn each_opening_shows_its_buttons() {
    use super::{ACCEPT_BUTTON, EXIT_BUTTON, LOAD_BUTTON, Mode, SAVE_BUTTON};
    let shown = |mode: Mode| {
        let hidden = mode.hidden();
        [ACCEPT_BUTTON, EXIT_BUTTON, LOAD_BUTTON, SAVE_BUTTON].map(|b| !hidden.contains(&b))
    };
    assert_eq!(shown(Mode::Choosing), [true, false, true, false]);
    assert_eq!(shown(Mode::Points), [true, true, false, false]);
    assert_eq!(shown(Mode::Viewing), [false, true, false, false]);
    assert_eq!(shown(Mode::Tools), [false, true, true, true]);
}
