//! Font files on Linux, found by face name without fontconfig: the game asks for its faces by
//! name (`Arial`, `Tahoma`, `Times New Roman`), and a Linux system keeps TrueType files under
//! `/usr/share/fonts` and the user's own font folders, named by no single rule. A face is its
//! own file where the system has one (the Microsoft core fonts package names them `Arial.ttf`
//! and `Arial_Bold.ttf`; a copy from Windows `arial.ttf` and `arialbd.ttf`). Arial, Times New
//! Roman and Courier New are otherwise their metric-compatible Liberation faces, which most
//! distributions install and which fontconfig itself puts in their place; any other face the
//! system lacks is none, and the game falls back to Arial as it does elsewhere.

use std::path::{Path, PathBuf};

/// Folders looked through, at most this deep below each.
const DEPTH_MAX: u32 = 4;
/// Entries read at most in one search, so a huge font tree cannot hold the game up.
const ENTRIES_MAX: u32 = 20_000;
/// The longest face name matched.
const FACE_BYTES_MAX: u64 = 256;

/// The metric-compatible stand-ins: a face's key, and the Liberation file's stem without its
/// `-Regular` or `-Bold`.
const STAND_INS: [(&str, &str); 3] = [
    ("arial", "LiberationSans"),
    ("timesnewroman", "LiberationSerif"),
    ("couriernew", "LiberationMono"),
];

/// A name as compared: lower case, without spaces, underscores and hyphens
/// (`Times_New_Roman_Bold` and `times new roman bold` are both `timesnewromanbold`).
fn key(name: &str) -> String {
    let key: String = name
        .chars()
        .filter(|c| !matches!(c, ' ' | '_' | '-'))
        .map(|c| c.to_ascii_lowercase())
        .collect();
    assert!(key.len() <= name.len(), "only removed and lowered");
    assert!(!key.contains(' '), "no spaces");
    key
}

/// Whether a file's stem (its name without `.ttf`) is `face`'s regular file, or its bold one:
/// the face's key alone, with `regular`, or with `bold` or Windows' `bd`.
fn is_face(stem: &str, face: &str, bold: bool) -> bool {
    assert!(!face.is_empty(), "a face");
    let (stem, face) = (key(stem), key(face));
    let Some(rest) = stem.strip_prefix(face.as_str()) else {
        return false;
    };
    let found =
        if bold { rest == "bold" || rest == "bd" } else { rest.is_empty() || rest == "regular" };
    assert!(!found || stem.len() >= face.len(), "the face's own name leads");
    found
}

/// The folders the system and the user keep fonts in: the system's, then the user's own.
fn folders() -> Vec<PathBuf> {
    let mut folders =
        vec![PathBuf::from("/usr/share/fonts"), PathBuf::from("/usr/local/share/fonts")];
    if let Some(data) = std::env::var_os("XDG_DATA_HOME").filter(|d| !d.is_empty()) {
        folders.push(PathBuf::from(data).join("fonts"));
    }
    if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        folders.push(PathBuf::from(&home).join(".local/share/fonts"));
        folders.push(PathBuf::from(home).join(".fonts"));
    }
    assert!(folders.len() >= 2, "the system's folders");
    assert!(folders.len() <= 5, "and the user's");
    folders
}

/// The first TrueType file under `roots` (breadth first, each folder's entries in name order)
/// whose stem `wanted` accepts.
fn find(roots: &[PathBuf], wanted: &dyn Fn(&str) -> bool) -> Option<PathBuf> {
    let mut level: Vec<PathBuf> = roots.to_vec();
    let mut entries = 0u32;
    for _ in 0..=DEPTH_MAX {
        let mut below = Vec::new();
        for folder in &level {
            let Ok(read) = std::fs::read_dir(folder) else { continue };
            let mut names: Vec<PathBuf> = read.flatten().map(|e| e.path()).collect();
            names.sort();
            for path in names {
                entries += 1;
                if entries > ENTRIES_MAX {
                    return None;
                }
                let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                let true_type = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("ttf"));
                if true_type && wanted(stem) && path.is_file() {
                    return Some(path);
                }
                if path.is_dir() {
                    below.push(path);
                }
            }
        }
        level = below;
    }
    assert!(entries <= ENTRIES_MAX, "a bounded search");
    None
}

/// The file of `face`, regular or bold, under `roots`: the face's own, else its stand-in's.
fn face_under(roots: &[PathBuf], face: &str, bold: bool) -> Option<PathBuf> {
    assert!(!face.is_empty(), "a face's name");
    assert!(face.len() as u64 <= FACE_BYTES_MAX, "of a bounded length");
    if let Some(own) = find(roots, &|stem| is_face(stem, face, bold)) {
        return Some(own);
    }
    let face_key = key(face);
    let (_, stand_in) = STAND_INS.iter().find(|(name, _)| *name == face_key)?;
    let wanted = format!("{stand_in}-{}", if bold { "Bold" } else { "Regular" });
    let found = find(roots, &|stem| stem == wanted);
    assert!(found.as_ref().is_none_or(|f| f.to_string_lossy().contains(stand_in)), "its own");
    found
}

/// The TrueType file of `face`, regular or bold, as `platform::font_file` gives it.
pub(crate) fn font_file(face: &str, bold: bool) -> Option<String> {
    if face.is_empty() || face.len() as u64 > FACE_BYTES_MAX {
        return None;
    }
    let found = face_under(&folders(), face, bold)?.to_str()?.to_owned();
    assert!(found.starts_with('/'), "an absolute path");
    assert!(found.to_ascii_lowercase().ends_with(".ttf"), "TrueType");
    Some(found)
}

/// The bold file beside a regular one: in the same folder, the file whose stem is the regular's
/// (without `regular`) with `bold` or `bd`; a bold file is its own bold.
pub(crate) fn bold_font_file(regular: &str) -> Option<String> {
    let path = Path::new(regular);
    let stem = key(path.file_stem()?.to_str()?);
    let base = stem.strip_suffix("regular").unwrap_or(&stem);
    if base.is_empty() {
        return None;
    }
    if base.ends_with("bold") || base.ends_with("bd") {
        return Some(regular.to_owned());
    }
    let folder = path.parent()?.to_path_buf();
    let bold =
        |s: &str| key(s).strip_prefix(base).is_some_and(|rest| rest == "bold" || rest == "bd");
    let found = find(std::slice::from_ref(&folder), &bold)?.to_str()?.to_owned();
    assert!(found != regular, "another file");
    assert!(found.to_ascii_lowercase().ends_with(".ttf"), "TrueType");
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::{bold_font_file, face_under, is_face, key};
    use std::path::PathBuf;

    /// Names compare without case, spaces, underscores and hyphens; a face's file is its name
    /// alone or with `Regular`, its bold with `Bold` or Windows' `bd`, and another face that
    /// begins with the same letters is not it.
    #[test]
    fn faces_are_matched_by_name() {
        assert_eq!(key("Times_New Roman-Bold"), "timesnewromanbold");
        assert!(is_face("Arial", "Arial", false));
        assert!(is_face("arial", "Arial", false));
        assert!(is_face("Times_New_Roman", "Times New Roman", false));
        assert!(is_face("Arial_Bold", "Arial", true));
        assert!(is_face("arialbd", "Arial", true));
        assert!(is_face("Tahoma-Regular", "Tahoma", false));
        assert!(!is_face("Arial_Bold", "Arial", false));
        assert!(!is_face("Arial_Black", "Arial", false));
        assert!(!is_face("Arial", "Arial", true));
        assert!(!is_face("ArialNarrow", "Arial", false));
        assert!(!is_face("Aria", "Arial", false));
    }

    /// In a folder of fonts made for the test: a face present is its own file, regular and bold;
    /// Arial without its own file is Liberation Sans; a face with neither is none; and a regular
    /// file leads to its bold beside it.
    #[test]
    fn faces_are_found_in_folders() {
        let root = std::env::temp_dir().join(format!("platform-fonts-{}", std::process::id()));
        let folder = root.join("truetype/some");
        std::fs::create_dir_all(&folder).unwrap();
        for name in [
            "Tahoma.ttf",
            "Tahoma_Bold.ttf",
            "LiberationSans-Regular.ttf",
            "LiberationSans-Bold.ttf",
            "Verdana.otf",
        ] {
            std::fs::write(folder.join(name), b"").unwrap();
        }
        let roots = [root.clone()];
        let name = |p: Option<PathBuf>| p.and_then(|p| Some(p.file_name()?.to_str()?.to_owned()));
        assert_eq!(name(face_under(&roots, "Tahoma", false)).as_deref(), Some("Tahoma.ttf"));
        assert_eq!(name(face_under(&roots, "tahoma", true)).as_deref(), Some("Tahoma_Bold.ttf"));
        let arial = face_under(&roots, "Arial", false);
        assert_eq!(name(arial.clone()).as_deref(), Some("LiberationSans-Regular.ttf"));
        let bold = name(face_under(&roots, "Arial", true));
        assert_eq!(bold.as_deref(), Some("LiberationSans-Bold.ttf"));
        assert_eq!(face_under(&roots, "Verdana", false), None, "not TrueType");
        assert_eq!(face_under(&roots, "Times New Roman", false), None, "no stand-in here");
        let arial = arial.unwrap().to_str().unwrap().to_owned();
        let arial_bold = bold_font_file(&arial).unwrap();
        assert!(arial_bold.ends_with("LiberationSans-Bold.ttf"), "{arial_bold}");
        assert_eq!(bold_font_file(&arial_bold).as_deref(), Some(arial_bold.as_str()), "its own");
        let tahoma = folder.join("Tahoma.ttf").to_str().unwrap().to_owned();
        assert!(bold_font_file(&tahoma).unwrap().ends_with("Tahoma_Bold.ttf"));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
