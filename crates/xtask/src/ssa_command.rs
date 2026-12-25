//! `cargo ssa list ARCHIVE` and `cargo ssa extract ARCHIVE TARGET`.
//!
//! Paths inside an archive are input, so extraction refuses absolute paths and `..` rather than
//! write outside TARGET.

use std::{fs, path::PathBuf};

pub fn run(arguments: &[String]) -> Result<Vec<String>, String> {
    assert!(arguments.iter().all(|a| !a.contains('\0')), "arguments cannot hold NUL");
    let usage = "usage: cargo ssa list ARCHIVE | cargo ssa extract ARCHIVE TARGET";
    let (command, archive_path) = match arguments {
        [command, archive, ..] => (command.as_str(), archive),
        _ => return Err(usage.to_owned()),
    };
    let bytes = fs::read(archive_path).map_err(|e| format!("{archive_path}: {e}"))?;
    let archive = ssa::Archive::parse(&bytes).map_err(|e| format!("{archive_path}: {e:?}"))?;
    match (command, arguments.get(2)) {
        ("list", None) => list(&archive),
        ("extract", Some(target)) => extract(&archive, &PathBuf::from(target)),
        _ => Err(usage.to_owned()),
    }
}

fn list(archive: &ssa::Archive<'_>) -> Result<Vec<String>, String> {
    let mut lines = vec![String::from("name\tstored_bytes\tunpacked_bytes\tpacked")];
    for entry in archive.entries() {
        let entry = entry.map_err(|e| format!("{e:?}"))?;
        let packed = if entry.packed().is_some() { "yes" } else { "no" };
        lines.push(format!(
            "{}\t{}\t{}\t{packed}",
            String::from_utf8_lossy(entry.name),
            entry.data.len(),
            entry.unpacked_bytes()
        ));
    }
    assert!(!lines.is_empty());
    Ok(lines)
}

/// `civilizations\austria.civ` -> `civilizations/austria.civ`, refusing anything that could
/// escape the target directory.
fn relative_path(name: &[u8]) -> Result<PathBuf, String> {
    assert!(!name.is_empty(), "the archive rejects empty names");
    let text = String::from_utf8_lossy(name).replace('\\', "/");
    let components: Vec<&str> = text.split('/').collect();
    let safe = !text.starts_with('/')
        && !text.contains(':')
        && components.iter().all(|part| !part.is_empty() && *part != ".." && *part != ".");
    if !safe {
        return Err(format!("refusing unsafe archive path {text:?}"));
    }
    let path: PathBuf = components.iter().collect();
    assert!(path.is_relative());
    Ok(path)
}

fn extract(archive: &ssa::Archive<'_>, target: &std::path::Path) -> Result<Vec<String>, String> {
    assert!(!target.as_os_str().is_empty());
    let mut count: u32 = 0;
    let mut total_bytes: u64 = 0;
    for entry in archive.entries() {
        let entry = entry.map_err(|e| format!("{e:?}"))?;
        let path = target.join(relative_path(entry.name)?);
        assert!(path.starts_with(target), "relative_path cannot escape the target");
        let mut output = vec![0u8; entry.unpacked_bytes() as usize];
        let written =
            entry.read_into(&mut output).map_err(|e| format!("{}: {e:?}", path.display()))?;
        output.truncate(written as usize);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&path, &output).map_err(|e| format!("{}: {e}", path.display()))?;
        count += 1;
        total_bytes += u64::from(written);
    }
    Ok(vec![format!("extracted {count} files, {total_bytes} bytes, into {}", target.display())])
}

#[cfg(test)]
mod tests {
    use super::relative_path;

    #[test]
    fn refuses_paths_that_escape() {
        assert!(relative_path(b"civilizations\\austria.civ").is_ok());
        assert!(relative_path(b"..\\..\\etc\\passwd").is_err());
        assert!(relative_path(b"\\absolute").is_err());
        assert!(relative_path(b"C:\\windows").is_err());
        assert!(relative_path(b"a\\\\b").is_err());
    }
}
