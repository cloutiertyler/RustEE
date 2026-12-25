//! `cargo mac-app [TARGET.app] [--program PATH]`: puts the built game into a Mac application,
//! `Empire Earth.app`, which opens from the Finder by a double click.
//!
//! macOS asks whether a program may use the local network only of one that says why, in its
//! `Info.plist`; one without a bundle is refused unasked when started on its own
//! (`notes/neoee_host.md`, "Local Network privacy"). The application holds the program and
//! that
//! list, and none of the game's files: those stay in the folder `game` beside it
//! (`crates/app/src/game_folder.rs`). It is signed ad hoc, as everything on an Apple chip must be,
//! so that the list is sealed to the program; nobody's certificate is involved, and macOS will
//! ask about a copy that was downloaded.
//!
//! The program is built in release, or taken from `--program`. The application is made beside the
//! target under another name and put in its place when whole; only an application this command
//! made is ever replaced.

use std::path::{Path, PathBuf};
use std::process::Command;

const USAGE: &str = "usage: cargo mac-app [TARGET.app] [--program PATH]\n\
                     (default: target/Empire Earth.app, the program built in release)";
/// The application's name to macOS: its permissions are kept under it, so it never changes.
const IDENTIFIER: &str = "org.empire-earth-rs.game";
const PROGRAM: &str = "empire-earth";
/// The oldest macOS Rust builds for on an Apple chip, which the program itself is marked with.
const SYSTEM_MINIMUM: &str = "11.0";
/// What macOS shows under its question about the local network.
const NETWORK_REASON: &str =
    "Empire Earth finds and plays games with the other computers on your network.";
/// And under its questions about folders it protects, if the game's files lie in one.
const FOLDER_REASON: &str = "Empire Earth's files are in this folder.";
const FOLDER_KEYS: [&str; 5] = [
    "NSDesktopFolderUsageDescription",
    "NSDocumentsFolderUsageDescription",
    "NSDownloadsFolderUsageDescription",
    "NSNetworkVolumesUsageDescription",
    "NSRemovableVolumesUsageDescription",
];

pub fn run(arguments: &[String]) -> Result<Vec<String>, String> {
    let (target, program) = parsed(arguments)?;
    if !cfg!(target_os = "macos") {
        return Err("a Mac application is made on a Mac".to_owned());
    }
    let program = match program {
        Some(program) => program,
        None => built()?,
    };
    make(&program, &target)?;
    let shown = std::path::absolute(&target).unwrap_or_else(|_| target.clone());
    assert!(target.is_dir(), "made");
    assert!(shown.is_absolute(), "a place to go to");
    Ok(vec![
        format!("{}", shown.display()),
        "Put it beside the folder named \"game\" and open it by a double click.".to_owned(),
    ])
}

/// The target and the program the arguments name.
fn parsed(arguments: &[String]) -> Result<(PathBuf, Option<PathBuf>), String> {
    let (mut target, mut program) = (None, None);
    let mut words = arguments.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "--program" if program.is_none() => {
                program = Some(PathBuf::from(words.next().ok_or(USAGE)?));
            }
            name if target.is_none() && name.ends_with(".app") => target = Some(name.into()),
            _ => return Err(USAGE.to_owned()),
        }
    }
    let target = target.unwrap_or_else(|| PathBuf::from("target/Empire Earth.app"));
    assert!(target.extension().is_some_and(|e| e == "app"), "an application");
    Ok((target, program))
}

/// The game built in release.
fn built() -> Result<PathBuf, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = Command::new(&cargo)
        .args(["build", "--quiet", "--release", "--package", "app"])
        .status()
        .map_err(|e| format!("cargo build: {e}"))?;
    if !status.success() {
        return Err("the game did not build".to_owned());
    }
    let program = crate::game_executable();
    assert!(program.is_file(), "the game built");
    Ok(program)
}

/// Makes the application at `target` from `program`.
fn make(program: &Path, target: &Path) -> Result<(), String> {
    let at = |path: &Path, error: std::io::Error| format!("{}: {error}", path.display());
    if target.exists() && !own(target) {
        return Err(format!("{} is something else and is left alone", target.display()));
    }
    let making = target.with_extension("app-making");
    if making.exists() {
        std::fs::remove_dir_all(&making).map_err(|e| at(&making, e))?;
    }
    let contents = making.join("Contents");
    let folder = contents.join("MacOS");
    std::fs::create_dir_all(&folder).map_err(|e| at(&folder, e))?;
    // `fs::copy` keeps the permissions, the right to run it among them.
    std::fs::copy(program, folder.join(PROGRAM)).map_err(|e| at(program, e))?;
    let list = contents.join("Info.plist");
    std::fs::write(&list, information()).map_err(|e| at(&list, e))?;
    let kind = contents.join("PkgInfo");
    std::fs::write(&kind, "APPL????").map_err(|e| at(&kind, e))?;
    command("/usr/bin/plutil", &["-lint", "-s"], &list)?;
    command("/usr/bin/codesign", &["--force", "--sign", "-"], &making)?;
    command("/usr/bin/codesign", &["--verify", "--strict"], &making)?;
    if target.exists() {
        std::fs::remove_dir_all(target).map_err(|e| at(target, e))?;
    }
    std::fs::rename(&making, target).map_err(|e| at(target, e))?;
    assert!(own(target), "ours to replace next time");
    assert!(!making.exists(), "in its place");
    Ok(())
}

/// Whether `target` is an application this command made.
fn own(target: &Path) -> bool {
    let list = std::fs::read_to_string(target.join("Contents/Info.plist")).unwrap_or_default();
    let own = list.contains(&format!("<string>{IDENTIFIER}</string>"));
    assert!(!own || target.is_dir(), "a folder with our list");
    own
}

/// Runs one of macOS's own tools on `path`.
fn command(tool: &str, arguments: &[&str], path: &Path) -> Result<(), String> {
    assert!(tool.starts_with("/usr/bin/"), "the system's own");
    let ran = Command::new(tool)
        .args(arguments)
        .arg(path)
        .output()
        .map_err(|e| format!("{tool}: {e}"))?;
    if !ran.status.success() {
        return Err(format!("{tool}: {}", String::from_utf8_lossy(&ran.stderr).trim()));
    }
    Ok(())
}

/// The application's `Info.plist`.
fn information() -> String {
    let version = env!("CARGO_PKG_VERSION");
    let mut texts = vec![
        ("CFBundleDevelopmentRegion", "en"),
        ("CFBundleDisplayName", "Empire Earth"),
        ("CFBundleExecutable", PROGRAM),
        ("CFBundleIdentifier", IDENTIFIER),
        ("CFBundleInfoDictionaryVersion", "6.0"),
        ("CFBundleName", "Empire Earth"),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleShortVersionString", version),
        ("CFBundleVersion", version),
        ("LSApplicationCategoryType", "public.app-category.strategy-games"),
        ("LSMinimumSystemVersion", SYSTEM_MINIMUM),
        ("NSLocalNetworkUsageDescription", NETWORK_REASON),
        ("NSPrincipalClass", "NSApplication"),
    ];
    texts.extend(FOLDER_KEYS.map(|key| (key, FOLDER_REASON)));
    let mut list = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \
         \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n",
    );
    for (key, text) in &texts {
        assert!(!text.contains(['<', '>', '&']), "plain text");
        list.push_str(&format!("\t<key>{key}</key>\n\t<string>{text}</string>\n"));
    }
    // Drawn at a Retina screen's own pixels.
    list.push_str("\t<key>NSHighResolutionCapable</key>\n\t<true/>\n</dict>\n</plist>\n");
    assert!(list.contains(IDENTIFIER), "named");
    list
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    use super::{IDENTIFIER, PROGRAM};
    use super::{information, parsed};

    /// The list has each key once, the network's reason among them, and is well formed enough
    /// for every opened tag to close.
    #[test]
    fn the_information_names_each_key_once() {
        let list = information();
        let keys: Vec<&str> = list
            .split("<key>")
            .skip(1)
            .map(|rest| rest.split("</key>").next().unwrap_or_default())
            .collect();
        let mut sorted = keys.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), keys.len(), "once each");
        for key in ["NSLocalNetworkUsageDescription", "NSHighResolutionCapable"] {
            assert!(keys.contains(&key), "{key}");
        }
        assert_eq!(list.matches("<string>").count(), list.matches("</string>").count());
    }

    /// The target and the program are read in any order; anything else is refused.
    #[test]
    fn the_arguments_are_read() {
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<String>>();
        let (target, program) = parsed(&[]).unwrap();
        assert!(target.ends_with("Empire Earth.app") && program.is_none());
        let (target, program) = parsed(&words(&["--program", "p", "a/B.app"])).unwrap();
        assert_eq!((target.to_str(), program.unwrap().to_str()), (Some("a/B.app"), Some("p")));
        for wrong in [&["B"][..], &["--program"], &["A.app", "B.app"]] {
            assert!(parsed(&words(wrong)).is_err(), "{wrong:?}");
        }
    }

    /// The application holds the program, its list, its kind and its signature, and nothing
    /// else; the system's own tools find it sound; it is made again over itself, and never over
    /// something else.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_application_holds_the_program_alone() {
        let folder = std::env::temp_dir().join(format!("ee-app-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let target = folder.join("Empire Earth.app");
        // Any program will do: this one.
        let program = std::env::current_exe().unwrap();
        for _ in 0..2 {
            super::make(&program, &target).unwrap();
        }
        let mut found = Vec::new();
        let mut folders = vec![target.clone()];
        while let Some(at) = folders.pop() {
            for entry in std::fs::read_dir(at).unwrap().flatten() {
                if entry.path().is_dir() {
                    folders.push(entry.path());
                } else {
                    let path = entry.path();
                    found.push(path.strip_prefix(&target).unwrap().to_str().unwrap().to_owned());
                }
            }
        }
        found.sort();
        let program = format!("Contents/MacOS/{PROGRAM}");
        let signature = "Contents/_CodeSignature/CodeResources";
        assert_eq!(found, ["Contents/Info.plist", &program, "Contents/PkgInfo", signature]);
        let signed = std::process::Command::new("/usr/bin/codesign")
            .args(["-d", "-v"])
            .arg(&target)
            .output()
            .unwrap();
        let signed = String::from_utf8_lossy(&signed.stderr).into_owned();
        assert!(signed.contains(&format!("Identifier={IDENTIFIER}")), "{signed}");
        let other = folder.join("Other.app");
        std::fs::create_dir_all(&other).unwrap();
        assert!(super::make(&std::env::current_exe().unwrap(), &other).is_err(), "left alone");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
