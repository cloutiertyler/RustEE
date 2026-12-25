//! The language DLL's string table (`Language.dll`, `notes/interface.md` 4): the game's text by
//! id, as Windows string resources.
//!
//! A Windows module keeps resources in a tree under its resource data directory: type, then
//! name, then language, then a data entry giving the resource's address and size. Strings are
//! type 6, sixteen to a block: string `id` is entry `id mod 16` of block `id / 16 + 1`, and a
//! block is sixteen counted UTF-16 strings, each a 16-bit length then that many code units.
//! The first language under a block is read.

/// Resource type of string tables.
const STRING_TYPE: u32 = 6;
/// Directory entries one level may hold, a bound on the walk.
const ENTRIES_MAX: u32 = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StringError {
    /// The module is not a Windows module with resources the reader understands.
    NotAModule,
    /// The module is cut short or points outside itself.
    Truncated,
    /// No string has this id.
    Missing,
}

fn u16_at(bytes: &[u8], at: u32) -> Result<u16, StringError> {
    let at = at as usize;
    let pair = bytes.get(at..at + 2).ok_or(StringError::Truncated)?;
    assert_eq!(pair.len(), 2);
    assert!(at + 2 <= bytes.len(), "read inside the module");
    Ok(u16::from_le_bytes([pair[0], pair[1]]))
}

fn u32_at(bytes: &[u8], at: u32) -> Result<u32, StringError> {
    let at = at as usize;
    let quad = bytes.get(at..at + 4).ok_or(StringError::Truncated)?;
    assert_eq!(quad.len(), 4);
    assert!(at + 4 <= bytes.len(), "read inside the module");
    Ok(u32::from_le_bytes([quad[0], quad[1], quad[2], quad[3]]))
}

/// The module's resource section: its file offset and the address it is loaded at.
fn resources(module: &[u8]) -> Result<(u32, u32), StringError> {
    if module.get(0..2) != Some(b"MZ") {
        return Err(StringError::NotAModule);
    }
    let header = u32_at(module, 0x3c)?;
    if module.get(header as usize..header as usize + 4) != Some(b"PE\0\0") {
        return Err(StringError::NotAModule);
    }
    let sections = u32::from(u16_at(module, header + 6)?);
    let optional = u32::from(u16_at(module, header + 20)?);
    let magic = u16_at(module, header + 24)?;
    // The data directories follow the optional header's fixed part (96 bytes for PE32, 112 for
    // PE32+); resources are the third.
    let directories = header + 24 + if magic == 0x20b { 112 } else { 96 };
    assert!(directories > header, "the directories follow the header");
    let address = u32_at(module, directories + 2 * 8)?;
    if address == 0 {
        return Err(StringError::NotAModule);
    }
    let table = header + 24 + optional;
    for n in 0..sections.min(96) {
        assert!(n < 96, "a bounded section table");
        let section = table + n * 40;
        let (size, start) = (u32_at(module, section + 8)?, u32_at(module, section + 12)?);
        let (raw_size, raw) = (u32_at(module, section + 16)?, u32_at(module, section + 20)?);
        if (start..start.saturating_add(size.max(raw_size))).contains(&address) {
            let offset = raw + (address - start);
            assert!(address >= start);
            return Ok((offset, address - offset));
        }
    }
    Err(StringError::NotAModule)
}

/// The entry of directory `directory` (an offset into the resource section) whose id is `id`,
/// or its first entry when `id` is `None`: the entry's offset field.
fn entry(module: &[u8], base: u32, directory: u32, id: Option<u32>) -> Result<u32, StringError> {
    let named = u32::from(u16_at(module, base + directory + 12)?);
    let numbered = u32::from(u16_at(module, base + directory + 14)?);
    let total = (named + numbered).min(ENTRIES_MAX);
    assert!(total <= ENTRIES_MAX, "a bounded directory");
    for n in 0..total {
        let at = base + directory + 16 + n * 8;
        let (name, target) = (u32_at(module, at)?, u32_at(module, at + 4)?);
        if id.is_none_or(|wanted| name == wanted) {
            assert!(n < total);
            return Ok(target);
        }
    }
    Err(StringError::Missing)
}

/// String `id` from the language DLL `module`, as UTF-16 code units copied into `out`; returns
/// how many. An empty string is a string; an id with no string is `Missing`.
pub fn string(module: &[u8], id: u32, out: &mut [u16]) -> Result<usize, StringError> {
    let (base, delta) = resources(module)?;
    let subdirectory = |target: u32| -> Result<u32, StringError> {
        if target & 0x8000_0000 == 0 {
            return Err(StringError::Truncated);
        }
        Ok(target & 0x7fff_ffff)
    };
    let names = subdirectory(entry(module, base, 0, Some(STRING_TYPE))?)?;
    let languages = subdirectory(entry(module, base, names, Some(id / 16 + 1))?)?;
    assert!(names != 0 && languages != 0, "two levels below the root");
    let data = entry(module, base, languages, None)?;
    if data & 0x8000_0000 != 0 {
        return Err(StringError::Truncated);
    }
    let (address, size) = (u32_at(module, base + data)?, u32_at(module, base + data + 4)?);
    let block = address.checked_sub(delta).ok_or(StringError::Truncated)?;
    assert!(block <= address, "a file offset at or before its address");
    let end = block.checked_add(size).ok_or(StringError::Truncated)?;
    // Skip the strings before this one in the block.
    let mut cursor = block;
    for _ in 0..id % 16 {
        let length = u32::from(u16_at(module, cursor)?);
        cursor += 2 + length * 2;
    }
    let length = usize::from(u16_at(module, cursor)?);
    if cursor + 2 + u32::try_from(length * 2).map_err(|_| StringError::Truncated)? > end {
        return Err(StringError::Truncated);
    }
    let copied = length.min(out.len());
    for (k, slot) in out.iter_mut().take(copied).enumerate() {
        *slot = u16_at(module, cursor + 2 + u32::try_from(k * 2).expect("a short string"))?;
    }
    assert!(copied <= out.len());
    assert_eq!(copied, length.min(out.len()), "as much as fits");
    assert!(cursor <= end, "inside the block");
    Ok(copied)
}
