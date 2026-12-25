//! Reads the string table of the user's `Language.dll` (under `game/`, git-ignored), if present:
//! the face names `dbuifonts` refers to by string id are short, printable names, and an id past
//! the table is missing rather than a panic.

use std::path::PathBuf;

fn language_dll() -> Option<Vec<u8>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../game");
    let mut stack = vec![root];
    for _ in 0..4096 {
        let folder = stack.pop()?;
        for entry in std::fs::read_dir(&folder).ok()?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("language.dll")) {
                return std::fs::read(path).ok();
            }
        }
    }
    None
}

#[test]
fn the_font_face_names_read() {
    let Some(dll) = language_dll() else {
        eprintln!("no Language.dll; skipping");
        return;
    };
    let mut out = [0u16; 256];
    for id in [1u32, 2, 4] {
        let length = db::strings::string(&dll, id, &mut out).unwrap();
        let name = String::from_utf16_lossy(&out[..length]);
        eprintln!("font face {id}: {name:?}");
        assert!(!name.is_empty() && name.len() < 64, "a face name");
        assert!(name.chars().all(|c| c.is_ascii_graphic() || c == ' '), "printable");
    }
    assert_eq!(
        db::strings::string(&dll, 0x00ff_fff0, &mut out),
        Err(db::strings::StringError::Missing),
        "no block that far"
    );
}
