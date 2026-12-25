//! A run that ends by a mistake of the program: the panic's words are kept in [`CRASHES`] before
//! the window goes, and told in a box where no terminal shows them
//! (`crate::game_folder::tell`), so that they can be sent on. With it, what a program started by
//! a double click needs to start itself again and to read its arguments from the folder it moved
//! to **[port]**.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// The panics of every run, each with its time, build and place.
pub const CRASHES: &str = "game/crash.txt";
/// Where a panic was written, for the message box.
static CRASHED: Mutex<String> = Mutex::new(String::new());

/// The command line's `arguments` as they read from another folder than `here`: a word naming a
/// file or folder by its place under `here` becomes its whole path.
pub fn from_elsewhere(arguments: &[String], here: &Path) -> Vec<String> {
    let moved = |word: &String| {
        let path = here.join(word);
        let names = !word.is_empty() && !word.starts_with('-') && path.exists();
        if names { path.to_string_lossy().into_owned() } else { word.clone() }
    };
    let found: Vec<String> = arguments.iter().map(moved).collect();
    assert_eq!(found.len(), arguments.len(), "word for word");
    assert!(found.iter().zip(arguments).all(|(f, a)| f.ends_with(a.as_str())), "the same names");
    found
}

/// A panic as it is kept: when (seconds since 1970), the build, the thread, the panic's own
/// words with its place, and the calls that led there.
fn crash_text(thread: &str, panic: &str, calls: &str) -> String {
    let build = crate::fingerprint_shown::BUILD;
    let system = std::env::consts::OS;
    let seconds = lan::seconds_now();
    let text = format!(
        "Time {seconds}, build {build}, {system}, thread {thread}\n{panic}\n{calls}\n\
         ----------------------------------------\n"
    );
    assert!(text.contains(panic), "its words kept");
    assert!(text.ends_with('\n'), "whole lines");
    text
}

/// Adds `text` to the end of the file at `path`, or where that cannot be written of a file of
/// the same name in the system's temporary folder. Where it went.
fn keep(path: &Path, text: &str) -> Option<PathBuf> {
    assert!(!text.is_empty(), "something to keep");
    let name = path.file_name()?;
    let places = [path.to_path_buf(), std::env::temp_dir().join(name)];
    let kept = places.into_iter().find(|place| {
        let file = std::fs::OpenOptions::new().create(true).append(true).open(place);
        file.is_ok_and(|mut f| f.write_all(text.as_bytes()).and_then(|()| f.flush()).is_ok())
    });
    assert!(kept.as_ref().is_none_or(|k| k.ends_with(name)), "the file asked for");
    kept
}

/// Has every panic from now on written to [`CRASHES`] before it is printed as always.
pub fn keep_panics() {
    assert!(!std::thread::panicking(), "before anything goes wrong");
    assert!(Path::new(CRASHES).file_name().is_some(), "a file to keep them in");
    let printed = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        let calls = std::backtrace::Backtrace::force_capture().to_string();
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("unnamed");
        let text = crash_text(name, &panic.to_string(), &calls);
        if let Some(place) = keep(Path::new(CRASHES), &text) {
            let place = std::path::absolute(&place).unwrap_or(place);
            let words = format!("{panic}\n\nKept in {}", place.display());
            *CRASHED.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = words;
        }
        printed(panic);
    }));
}

/// The last panic in words for the person: what it said and where it is kept.
pub fn crash() -> String {
    let kept = CRASHED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let text = format!("The game stopped because of a mistake in it.\n\n{kept}");
    assert!(text.ends_with(kept.as_str()), "its own words");
    assert!(!text.is_empty(), "something to say");
    text
}

/// This program, to be started again with other arguments (a game from the menus, the menus
/// after it). One that let its console go (`crate::game_folder::by_hand`) gives the next none
/// to show either, rather than a black window that comes and goes.
pub fn this_program() -> std::io::Result<std::process::Command> {
    let program = std::env::current_exe()?;
    assert!(program.is_absolute(), "the program's whole path");
    #[allow(unused_mut, reason = "changed on Windows only")]
    let mut command = std::process::Command::new(program);
    #[cfg(windows)]
    if crate::game_folder::by_hand() {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
    }
    crate::kept_options::hand_on(&mut command);
    assert!(command.get_args().next().is_none(), "no argument yet");
    Ok(command)
}

/// Starts this program again beside this run, with `arguments`. A test starts none: a storm
/// takes them up itself (`crate::storm`).
pub fn start_again(arguments: Vec<std::ffi::OsString>) -> std::io::Result<()> {
    assert!(!arguments.is_empty(), "something to start with");
    assert!(arguments.iter().all(|a| a.len() < 4096), "words of a command line");
    #[cfg(test)]
    crate::storm::takes(&arguments);
    if !cfg!(test) {
        this_program()?.args(&arguments).spawn()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{crash_text, from_elsewhere, keep};
    use std::path::{Path, PathBuf};

    /// A new folder of this test's own, its name with a space and accents, as people's have.
    fn folder(name: &str) -> PathBuf {
        let unique =
            format!("ee \u{e9}t\u{e9} \u{142}\u{f3}d\u{17a} {name} {}", std::process::id());
        let folder = std::env::temp_dir().join(unique);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    /// A file named by its place under the first folder is found from the second; flags and
    /// other words stay.
    #[test]
    fn arguments_still_name_their_files() {
        let here = folder("here");
        std::fs::write(here.join("my map.scn"), b"x").unwrap();
        let words = ["--scenario", "my map.scn", "--lan", "Ann", ""].map(str::to_owned);
        let found = from_elsewhere(&words, &here);
        assert_eq!(Path::new(&found[1]), here.join("my map.scn"));
        assert_eq!((found[0].as_str(), found[3].as_str()), ("--scenario", "Ann"));
        std::fs::remove_dir_all(&here).unwrap();
    }

    /// Panics are added one after the other, each with the build; where the file cannot be
    /// written the temporary folder has it.
    #[test]
    fn a_panic_keeps_its_words() {
        let here = folder("crash");
        let path = here.join("crash test.txt");
        for words in ["first", "second"] {
            let text = crash_text("main", words, "0: a call");
            assert!(text.contains(crate::fingerprint_shown::BUILD), "{text}");
            assert_eq!(keep(&path, &text), Some(path.clone()));
        }
        let kept = std::fs::read_to_string(&path).unwrap();
        assert!(kept.find("first") < kept.find("second"), "{kept}");
        let name = format!("ee-crash-{}.txt", std::process::id());
        let elsewhere = keep(&here.join("no folder").join(&name), "text").expect("kept");
        assert_eq!(elsewhere, std::env::temp_dir().join(&name));
        std::fs::remove_file(elsewhere).unwrap();
        std::fs::remove_dir_all(&here).unwrap();
    }
}
