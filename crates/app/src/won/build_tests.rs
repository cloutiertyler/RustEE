//! The script interpreter's small parts, from scripts held in memory (no install needed):
//! the colour, boolean and alignment arguments, the integer expressions (`Box.width + 4`),
//! the `$Define$` substitution, includes that are missing, recursive or too many, and scripts
//! that do not parse or are made of noise. The interpreter reads untrusted theme files
//! (NeoEE's own), so a bad one gives a note or an error, never a panic or a hang.

use super::build::{Build, Files, FontSpec, Measure, align, boolean, colour, hex};
use super::tree::{Align, Colour};
use std::collections::BTreeMap;

/// Eight pixels a character and images of 100 by 20, as the layout tests use.
struct Fixed;

impl Measure for Fixed {
    fn width(&self, _: &FontSpec, text: &str) -> i32 {
        8 * i32::try_from(text.chars().count()).unwrap_or(0)
    }
    fn height(&self, font: &FontSpec) -> i32 {
        font.pixels() + 3
    }
    fn image_size(&self, _: &str) -> Option<(i32, i32)> {
        Some((100, 20))
    }
}

struct Memory(BTreeMap<String, String>);

impl Files for Memory {
    fn read(&self, path: &str) -> Option<Vec<u8>> {
        self.0.get(&path.to_ascii_lowercase()).map(|s| s.as_bytes().to_vec())
    }
}

fn memory(files: &[(&str, &str)]) -> Memory {
    Memory(files.iter().map(|(n, t)| ((*n).to_owned(), (*t).to_owned())).collect())
}

/// Runs `main.cfg` and returns the build's notes.
fn notes_of(script: &str) -> Vec<String> {
    let files = memory(&[("main.cfg", script)]);
    let mut build = Build::new(&files, &Fixed);
    let _ = build.run_file("main.cfg");
    build.notes
}

/// Colours are up to six hex digits, with or without `0x`, or a scheme entry in parentheses;
/// seven digits, no digits and non-hex are not colours.
#[test]
fn colours_booleans_and_alignments_read_as_the_scripts_write_them() {
    assert_eq!(hex("ff00aa"), Some(0xff_00aa));
    assert_eq!(hex("  0xFF  "), Some(0xff));
    assert_eq!(hex("123456 trailing"), Some(0x12_3456));
    assert_eq!(hex("1234567"), None, "seven digits");
    assert_eq!(hex(""), None);
    assert_eq!(hex("0x"), None);
    assert_eq!(hex("zz"), None);
    assert_eq!(colour("(STD, ButtonText)"), Some(Colour::Scheme("buttontext".to_owned())));
    assert_eq!(colour("(STD)"), None, "a scheme colour needs its name");
    assert_eq!(colour("00ff00"), Some(Colour::Value(0x00_ff00)));
    assert_eq!(colour("nothing"), None);
    for yes in ["true", "TRUE", " 1 ", "Yes", "on"] {
        assert!(boolean(yes), "{yes}");
    }
    for no in ["", "false", "0", "no", "off", "2", "truee"] {
        assert!(!boolean(no), "{no}");
    }
    assert_eq!(align("Center"), Align::Center);
    assert_eq!(align("centre"), Align::Center);
    assert_eq!(align(" RIGHT "), Align::End);
    assert_eq!(align("bottom"), Align::End);
    assert_eq!(align("left"), Align::Start);
    assert_eq!(align("anything else"), Align::Start);
}

/// Expressions sum products left to right with a leading minus allowed; a division by zero,
/// a missing operand, a leading plus, an unknown path and an overflow are no value.
#[test]
fn expressions_evaluate_left_to_right_or_give_nothing() {
    let files = memory(&[]);
    let build = Build::new(&files, &Fixed);
    let at = build.root;
    let value = |text: &str| build.expression(at, text);
    assert_eq!(value("7"), Some(7));
    assert_eq!(value("2 + 3 * 4"), Some(14), "products before sums");
    assert_eq!(value("10 - 2 - 3"), Some(5), "left to right");
    assert_eq!(value("8 / 2 * 3"), Some(12), "products and quotients left to right");
    assert_eq!(value("7 / 2"), Some(3), "integer division");
    assert_eq!(value("-5 + 2"), Some(-3), "a leading minus");
    assert_eq!(value("  3+4 "), Some(7), "spaces");
    assert_eq!(value("8 / 0"), None, "no division by zero");
    assert_eq!(value("1 + "), None);
    assert_eq!(value("* 2"), None);
    assert_eq!(value("+5"), None, "no unary plus");
    assert_eq!(value(""), None);
    assert_eq!(value("   "), None);
    assert_eq!(value("nothing.width"), None, "no such component or image");
    assert_eq!(value("word"), None, "neither a number nor a path");
    assert_eq!(value("2147483647 + 1"), None, "past an i32");
    assert_eq!(value("46341 * 46341"), None, "a product past an i32");
    assert_eq!(value("-2147483647 + 0"), Some(-2_147_483_647));
    assert_eq!(value("2147483648"), None, "a number past an i32");
}

/// A component's measures are read by path: a container's size from its own `Size:`.
#[test]
fn expressions_read_component_measures() {
    let script = "Container Box {\n Size: 120,40\n}\n";
    let files = memory(&[("main.cfg", script)]);
    let mut build = Build::new(&files, &Fixed);
    build.run_file("main.cfg").unwrap();
    let root = build.root;
    assert_eq!(build.expression(root, "Box.width"), Some(120));
    assert_eq!(build.expression(root, "Box.height * 2 + 1"), Some(81));
    assert_eq!(build.expression(root, "box.WIDTH"), Some(120), "names ignore case");
    assert_eq!(build.expression(root, "Box.nonsense"), None, "an unknown measure");
}

/// `$Name$` takes the value of a defined name, any case; an unknown name, a lone `$` and an
/// unclosed one stay as written; a name defined as itself does not loop.
#[test]
fn substitution_replaces_only_defined_names() {
    let script = "Define: Name First\n\
        Define: Loop $Loop$\n\
        Container Box {\n\
          Label A { Text: \"$NAME$ and $name$\" }\n\
          Label B { Text: \"$Unknown$ $ cost\" }\n\
          Label C { Text: \"$Loop$\" }\n\
          Label D { Text: \"half $Name\" }\n\
        }\n";
    let files = memory(&[("main.cfg", script)]);
    let mut build = Build::new(&files, &Fixed);
    build.run_file("main.cfg").unwrap();
    let box_ = build.tree.child(build.root, "Box").unwrap();
    let text = |name: &str| {
        let id = build.tree.child(box_, name).unwrap();
        build.tree.node(id).props.text.clone()
    };
    assert_eq!(text("A"), "First and First");
    assert_eq!(text("B"), "$Unknown$ $ cost");
    assert_eq!(text("C"), "$Loop$", "the value, itself a name, is not read again");
    assert_eq!(text("D"), "half $Name");
}

/// A missing include is noted, an optional one is not; a file that includes itself stops at
/// the nesting limit; an absent main file is an error; more files than the limit are noted.
#[test]
fn includes_are_bounded() {
    assert_eq!(notes_of("IncludeFile: gone.cfg\n"), ["missing gone.cfg"]);
    assert!(notes_of("IncludeFile: gone.cfg, optional\n").is_empty());
    let files = memory(&[("main.cfg", "IncludeFile: main.cfg\n")]);
    let mut build = Build::new(&files, &Fixed);
    build.run_file("main.cfg").unwrap();
    assert!(build.notes.iter().any(|n| n.contains("too deep")), "{:?}", build.notes);
    let mut build = Build::new(&files, &Fixed);
    assert_eq!(build.run_file("absent.cfg"), Err("no absent.cfg".to_owned()));

    let mut script = String::new();
    for n in 0..600 {
        script.push_str(&format!("IncludeFile: file{n}.cfg\n"));
    }
    struct Many(String);
    impl Files for Many {
        fn read(&self, path: &str) -> Option<Vec<u8>> {
            let text = if path == "main.cfg" { self.0.as_str() } else { "Define: X 1\n" };
            Some(text.as_bytes().to_vec())
        }
    }
    let files = Many(script);
    let mut build = Build::new(&files, &Fixed);
    build.run_file("main.cfg").unwrap();
    assert!(build.notes.iter().any(|n| n.contains("too many files")), "{:?}", build.notes);
}

/// Scripts that do not parse come back as an error from the parser's reading, with a note for
/// the person running it; they build nothing.
#[test]
fn a_script_that_does_not_parse_is_noted_and_builds_nothing() {
    for bad in ["}\n", "Container Box {\n", "Container Box {\n Label A {\n}\n", "Label\n"] {
        let files = memory(&[("main.cfg", bad)]);
        let mut build = Build::new(&files, &Fixed);
        assert!(build.run_file("main.cfg").is_err(), "{bad:?}");
        assert!(!build.notes.is_empty(), "{bad:?}");
        assert!(build.tree.child(build.root, "Box").is_none(), "{bad:?}");
    }
}

/// Noise made of the script language's own pieces, seeded: whatever the order, the build
/// ends, with its tree no larger than the tree's limit.
#[test]
fn noise_never_panics_or_hangs() {
    const WORDS: [&str; 30] = [
        "Container",
        "Label",
        "WONButton",
        "Modify",
        "IfDefined",
        "else",
        "Resource",
        "WONSkin",
        "GroupDefine",
        "{",
        "}",
        "Define: A 1",
        "IncludeGroup: G",
        "IncludeFile: main.cfg",
        "Layout: a, SameLeft, this, 1",
        "Size: 10,20",
        "Add: x, y",
        "Text: \"$A$\"",
        "A",
        "B",
        "G",
        ":",
        ",",
        ";",
        "\n",
        "\n",
        "(STD, text)",
        "\"",
        "//",
        "Font: @F",
    ];
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut next = move || {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        state.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33
    };
    for _ in 0..300 {
        let mut script = String::new();
        for _ in 0..(next() % 60) {
            script.push_str(WORDS[usize::try_from(next() % 30).unwrap()]);
            script.push(' ');
        }
        let files = memory(&[("main.cfg", &script)]);
        let mut build = Build::new(&files, &Fixed);
        let _ = build.run_file("main.cfg");
        assert!(build.tree.nodes.len() <= super::tree::NODES_MAX, "{script:?}");
    }
}

/// Parentheses group as `ParseIntExpression_0076e9c0` reads them: a `(` where a term is due
/// opens an expression closed by `)`, and dreXmod's row 10 offset `0 - (Option9.Position.Width
/// / 2)` reads the label inside the row. Unbalanced ones are no value.
#[test]
fn expressions_group_with_parentheses() {
    let script = "Container Option9 {\n Label Position { Text: \"9.\"; Size: 22,10 }\n}\n";
    let files = memory(&[("main.cfg", script)]);
    let mut build = Build::new(&files, &Fixed);
    build.run_file("main.cfg").unwrap();
    let at = build.root;
    let value = |text: &str| build.expression(at, text);
    assert_eq!(value("(2 + 3) * 4"), Some(20));
    assert_eq!(value("2 * (3 + 4) - 1"), Some(13));
    assert_eq!(value("((7))"), Some(7));
    assert_eq!(value("-(2 + 3)"), Some(-5), "a minus before a group");
    assert_eq!(value("2 * -3"), Some(-6), "a minus after an operator");
    assert_eq!(value("0 - (Option9.Position.Width / 2)"), Some(-11));
    assert_eq!(value("-7 / 2"), Some(-3), "quotients truncate toward zero, as idiv");
    assert_eq!(value("(1 + 2"), None, "unclosed");
    assert_eq!(value("1 + 2)"), None, "closed without opening");
    assert_eq!(value("()"), None, "an empty group");
    assert_eq!(value("2 (3)"), None, "two terms with no operator");
}

/// `ClearRightLayout: target, dx, others...` puts the target `dx` right of the rightmost of
/// the others and keeps its top (007229e0): `CommonOptions.cfg`'s default-tab combo goes 10
/// right of the widest check. `Pos` places a component (`Component::SetPos` 006dfc70),
/// `PosSize` sizes it too, and `SetCheck` checks a box (0076d2e0).
#[test]
fn clear_right_position_and_check_instructions() {
    let script = "Container Box {\n\
        Size: 400,300\n\
        Label A { Text: \"abc\" }\n\
        Label B { Text: \"abcdefgh\"; Pos: 30, 40 }\n\
        Label C { Text: \"x\"; PosSize: 5, 6, 70, 8 }\n\
        WONCheckBox D { Text: \"d\"; SetCheck: true }\n\
        Label T { Text: \"t\"; Pos: 0, 90 }\n\
        ClearRightLayout: T, 10, A, B, C\n\
        Add: A, B, C, D, T\n\
        }\n";
    let files = memory(&[("main.cfg", script)]);
    let mut build = Build::new(&files, &Fixed);
    build.run_file("main.cfg").unwrap();
    assert!(build.notes.is_empty(), "{:?}", build.notes);
    let screen = build.tree.child(build.root, "Box").unwrap();
    let rect = |name| build.tree.node(build.tree.child(screen, name).unwrap()).rect;
    assert_eq!((rect("B").x, rect("B").y), (30, 40));
    assert_eq!(rect("C"), super::tree::Rect { x: 5, y: 6, width: 70, height: 8 });
    // The rightmost of the others is B's right edge, 30 + 64, beyond A's 24 and C's 75.
    assert_eq!(rect("B").right(), 94);
    assert_eq!((rect("T").x, rect("T").y), (104, 90), "10 right of B, its top kept");
    let d = build.tree.child(screen, "D").unwrap();
    assert!(build.tree.node(d).props.checked);
}
