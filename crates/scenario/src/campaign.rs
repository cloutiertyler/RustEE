//! Campaigns (`data\Campaigns\<name>.ssa`, `notes/scenario-campaigns-format.md`).
//!
//! A campaign is an `.ssa` archive. Its tags describe it (author, name, description, the
//! civilization it requires, the background picture); its entry
//! `campaigns\een1ve1s_scenariolist.txt` lists the scenarios in the order they are played,
//! each a string as `UString::Save` writes it; the scenarios, pictures and sounds are entries
//! under `scenarios\` and `sounds\`, each name carrying the same `een1ve1s_` prefix.
//!
//! The crate never allocates: the campaign borrows the archive, and the list decodes on access.

use crate::{Cursor, Error, index};

/// The prefix the editor gives every entry of a campaign archive (`InitStaticWideString_
/// een1ve1s_005340fe`).
pub const PREFIX: &[u8] = b"een1ve1s_";
/// The entry that lists the scenarios.
pub const LIST_ENTRY: &[u8] = b"campaigns\\een1ve1s_scenariolist.txt";
/// The directory, inside the archive, of the scenarios.
pub const SCENARIO_DIRECTORY: &[u8] = b"scenarios\\";
/// The most scenarios a list may name; the shipped campaigns have 6 to 8.
pub const SCENARIO_COUNT_MAX: u32 = 256;
/// The longest entry name [`scenario_entry`] builds.
pub const ENTRY_BYTES_MAX: u32 = 512;

/// A campaign's tags as the loader (`FUN_00672f9f`) reads them. The first four are required:
/// the loader refuses a campaign without one. The password is kept as stored (the game
/// decrypts it with `UEDecryptUString`, `FUN_00672e2d`); no shipped campaign has one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Campaign<'a> {
    pub name: &'a [u8],
    pub description: &'a [u8],
    pub author_name: &'a [u8],
    pub author_email: &'a [u8],
    pub password: Option<&'a [u8]>,
    pub required_civilization: Option<&'a [u8]>,
    pub background_image: Option<&'a [u8]>,
}

impl<'a> Campaign<'a> {
    /// Reads the tags of a campaign archive. A required tag missing, or tags that do not read,
    /// is [`Error::Malformed`].
    pub fn read(archive: &ssa::Archive<'a>) -> Result<Campaign<'a>, Error> {
        if archive.tags().map_err(|_| Error::Malformed)?.any(|tag| tag.is_err()) {
            return Err(Error::Malformed);
        }
        let required = |key: &[u8]| archive.tag(key).ok_or(Error::Malformed);
        let campaign = Campaign {
            name: required(b"CampaignName")?,
            description: required(b"CampaignDescription")?,
            author_name: required(b"AuthorName")?,
            author_email: required(b"AuthorEmail")?,
            password: archive.tag(b"CampaignPassword").filter(|p| !p.is_empty()),
            required_civilization: archive.tag(b"RequiredCivName"),
            background_image: archive.tag(b"BackgroundImage"),
        };
        assert!(archive.tag(b"CampaignName").is_some(), "required");
        assert_eq!(archive.tag(b"AuthorEmail"), Some(campaign.author_email), "found by key");
        assert!(campaign.password.is_none_or(|p| !p.is_empty()), "an empty password is none");
        Ok(campaign)
    }
}

/// The scenario names of a list entry's contents, in play order: strings until the end, as the
/// loader reads them (`UString::Load` until it fails). Each name is the scenario's file name
/// as the player sees it (`The Basics.scn`), without the archive's prefix. Iteration stops
/// after the first malformed name, yielded as an error.
pub fn scenario_names(list: &[u8]) -> ScenarioNames<'_> {
    assert!(u32::try_from(list.len()).is_ok(), "lists are small");
    let names = ScenarioNames { cursor: Cursor { bytes: list, offset: 0 }, read: 0, failed: false };
    assert!(names.cursor.offset == 0, "from the start");
    names
}

/// See [`scenario_names`].
#[derive(Clone, Copy, Debug)]
pub struct ScenarioNames<'a> {
    cursor: Cursor<'a>,
    read: u32,
    failed: bool,
}

impl<'a> Iterator for ScenarioNames<'a> {
    type Item = Result<&'a [u8], Error>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed || self.cursor.at_end() {
            return None;
        }
        if self.read == SCENARIO_COUNT_MAX {
            self.failed = true;
            return Some(Err(Error::Malformed));
        }
        let before = self.cursor.offset;
        let name = self.cursor.string();
        self.failed = name.is_err();
        self.read += 1;
        assert!(self.failed || self.cursor.offset >= before + 4, "a length at least");
        assert!(self.read <= SCENARIO_COUNT_MAX);
        assert!(index(self.cursor.offset) <= self.cursor.bytes.len(), "inside the list");
        Some(name)
    }
}

/// Writes a list entry's contents into `output`, as the campaign editor saves one
/// (`FUN_00672cf6`: `UString::Save` of each name, which writes the length with the NUL, the
/// bytes and the NUL). Returns the bytes written.
pub fn write_scenario_names(names: &[&[u8]], output: &mut [u8]) -> Result<u32, Error> {
    if u32::try_from(names.len()).map_or(true, |count| count > SCENARIO_COUNT_MAX) {
        return Err(Error::Malformed);
    }
    let mut at = 0usize;
    for name in names {
        let length = u32::try_from(name.len() + 1).map_err(|_| Error::Malformed)?;
        if length > crate::STRING_BYTES_MAX || name.contains(&0) {
            return Err(Error::Malformed);
        }
        crate::put(output, &mut at, &length.to_le_bytes())?;
        crate::put(output, &mut at, name)?;
        crate::put(output, &mut at, &[0])?;
        assert_eq!(output[at - 1], 0, "each name ends in its NUL");
    }
    let written = u32::try_from(at).map_err(|_| Error::TooLarge)?;
    assert!(index(written) <= output.len(), "inside the output");
    assert!(written >= 5 * u32::try_from(names.len()).expect("checked"), "a length and a NUL each");
    Ok(written)
}

/// The archive entry of scenario `name` from a list: `scenarios\`, the prefix, then the name in
/// lower case, which is how every shipped archive stores them (the archive's lookup ignores
/// case **[likely]**). Writes into `output` and returns the bytes written.
pub fn scenario_entry(
    name: &[u8],
    output: &mut [u8; ENTRY_BYTES_MAX as usize],
) -> Result<u32, Error> {
    let length = SCENARIO_DIRECTORY.len() + PREFIX.len() + name.len();
    if name.is_empty() || length > output.len() {
        return Err(Error::Malformed);
    }
    let mut at = 0usize;
    crate::put(output, &mut at, SCENARIO_DIRECTORY)?;
    crate::put(output, &mut at, PREFIX)?;
    crate::put(output, &mut at, name)?;
    output[at - name.len()..at].make_ascii_lowercase();
    assert_eq!(at, length, "the three parts");
    assert!(output[..at].starts_with(SCENARIO_DIRECTORY), "under the scenarios");
    assert!(!output[..at].iter().any(u8::is_ascii_uppercase), "all lower case");
    Ok(u32::try_from(at).expect("under ENTRY_BYTES_MAX"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Names written as the editor writes them read back in order; a list cut inside a name is
    /// an error after the whole names; an entry name is built lower case under the prefix.
    #[test]
    fn scenario_lists_round_trip() {
        let mut list = [0u8; 64];
        let names: [&[u8]; 2] = [b"The Basics.scn", b"Combat.scn"];
        let written = write_scenario_names(&names, &mut list).unwrap();
        assert_eq!(written, 4 + 15 + 4 + 11);
        let list = &list[..index(written)];
        let mut read = scenario_names(list);
        assert_eq!(read.next(), Some(Ok(&b"The Basics.scn"[..])));
        assert_eq!(read.next(), Some(Ok(&b"Combat.scn"[..])));
        assert_eq!(read.next(), None);
        let mut cut = scenario_names(&list[..list.len() - 1]);
        assert!(cut.next().unwrap().is_ok());
        assert_eq!(cut.next(), Some(Err(Error::Truncated)));
        assert_eq!(cut.next(), None);
        let mut entry = [0u8; ENTRY_BYTES_MAX as usize];
        let length = scenario_entry(b"The Basics.scn", &mut entry).unwrap();
        assert_eq!(&entry[..index(length)], b"scenarios\\een1ve1s_the basics.scn");
        assert_eq!(scenario_entry(b"", &mut entry), Err(Error::Malformed));
        assert_eq!(write_scenario_names(&[b"a\0b"], &mut [0u8; 16]), Err(Error::Malformed));
        assert_eq!(write_scenario_names(&names, &mut [0u8; 8]), Err(Error::OutputSmall));
    }
}
