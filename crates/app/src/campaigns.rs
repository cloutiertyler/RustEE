//! The campaigns the campaign screens offer (`notes/interface.md` 11): the user's campaign
//! archives (`data\Campaigns\<name>.ssa`, `scenario::campaign`), each one's scenarios in play
//! order, a scenario's introduction, and the scenario itself written out under the git-ignored
//! `game/` for the game to load as it loads any scenario file.

/// Where the user's install keeps the campaigns.
pub const FOLDER: &str = "game/installed/Empire Earth/Data/Campaigns";
/// Where a campaign scenario is written for the game to load.
pub const OUT: &str = "game/campaign";

/// The play campaign form's four campaign buttons (`dbuicontrols` 398 to 401, "PC (Greek)
/// Campaign I Button" and on) and the archive each plays: the campaigns' names are static
/// strings in that order (`InitStaticWideString_EETheGreeks_00533fd2` and the three after; the
/// buttons' handlers, 005d1a8d and the three after it, start each).
pub const BUTTONS: [(u32, &str); 4] =
    [(398, "EETheGreeks"), (399, "EETheBritish"), (400, "EETheGermans"), (401, "EETheFuture")];

/// The campaigns the game ships, each with the `Language.dll` string holding its archive's
/// expected checksum (`ReadNumericResourceStrings_00534a18` reads strings 0x32 to 0x37 into the
/// six values `FUN_00675bfd` returns, the names the static strings from 00533fd2 on). The demo
/// and the learning campaign take 0x37 and 0x36, in that order **[sure: the reader's pushes]**.
pub const SHIPPED: [(&str, u32); 6] = [
    ("EETheGreeks", 0x32),
    ("EETheBritish", 0x33),
    ("EETheGermans", 0x34),
    ("EETheFuture", 0x35),
    ("EEDemo", 0x37),
    ("EELearningCampaign", 0x36),
];
/// A shipped campaign's expected checksum when its string does not read: the value the
/// executable's data holds before the reader runs (1 at 008aa06c and the five after).
const EXPECTED_UNREAD: u32 = 1;

/// The checksum the game expects of campaign `name`'s archive when it is one it ships (the
/// name compared ignoring case, `_mbsicmp`), else 0 (`FUN_00675bfd`). The custom campaign
/// lists leave out every campaign whose value is not 0 (`FUN_005c335a`, `FUN_0067483e`), and
/// the campaign screen's opening (`EEUIECSSEFormOpen` 005c100c) refuses one that sums to
/// another value ([`altered`]).
pub fn expected_checksum(strings: Option<&[u8]>, name: &str) -> u32 {
    let Some(&(_, id)) = SHIPPED.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)) else {
        return 0;
    };
    let mut text = [0u16; 64];
    let read = strings.and_then(|dll| db::strings::string(dll, id, &mut text).ok());
    let value = read.map_or(EXPECTED_UNREAD, |length| strtoul(&text[..length.min(text.len())]));
    assert!((0x32..=0x37).contains(&id), "one of the six strings");
    assert!(SHIPPED.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)), "a shipped campaign");
    value
}

/// Whether the archive of campaign `name`, whose checksum is `sum`, is refused as not the one
/// shipped: its name has an expected checksum, other than the 1 of a string unread, and the
/// archive's is another (`FillCampaignScenarioSelectForm_005c11b7`, handed the value at
/// 005c11a2).
pub fn altered(strings: Option<&[u8]>, name: &str, sum: i32) -> bool {
    let expected = expected_checksum(strings, name);
    let altered = expected > EXPECTED_UNREAD && expected != u32::from_ne_bytes(sum.to_ne_bytes());
    assert!(!altered || expected != 0, "only a shipped campaign");
    assert!(!altered || SHIPPED.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)), "shipped");
    altered
}

/// `strtoul` in base 10 over a string's characters: leading white space, an optional sign, then
/// the digits, saturating at `u32::MAX`; a minus negates the value modulo 2^32; no digits give 0.
fn strtoul(text: &[u16]) -> u32 {
    let space = |c: u16| c == 0x20 || (0x09..=0x0d).contains(&c);
    let start = text.iter().position(|c| !space(*c)).unwrap_or(text.len());
    let rest = &text[start..];
    let (negative, digits) = match rest.first() {
        Some(&c) if c == u16::from(b'-') => (true, &rest[1..]),
        Some(&c) if c == u16::from(b'+') => (false, &rest[1..]),
        _ => (false, rest),
    };
    let mut value: u64 = 0;
    for &c in digits.iter().take_while(|c| (u16::from(b'0')..=u16::from(b'9')).contains(c)) {
        value = (value * 10 + u64::from(c - u16::from(b'0'))).min(u64::from(u32::MAX) + 1);
    }
    let value = u32::try_from(value).unwrap_or(u32::MAX);
    assert!(start <= text.len(), "within the text");
    if negative { value.wrapping_neg() } else { value }
}

/// One campaign: its archive's bytes and its scenarios' names, in play order.
pub struct Campaign {
    pub name: String,
    bytes: Vec<u8>,
    pub scenarios: Vec<String>,
    /// The `CampaignDescription` tag, which the screen's text area shows as it opens.
    pub description: String,
}

impl Campaign {
    /// Campaign `name` from the user's install under `root`: its tags must read (the four
    /// required ones, `FUN_00672f9f`), and its list names its scenarios.
    pub fn load(root: &std::path::Path, name: &str) -> Result<Campaign, String> {
        assert!(!name.is_empty() && !name.contains('/'), "a campaign's file name");
        let path = root.join(FOLDER).join(format!("{name}.ssa"));
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let archive = ssa::Archive::parse(&bytes).map_err(|e| format!("{name}: {e:?}"))?;
        let tags =
            scenario::campaign::Campaign::read(&archive).map_err(|e| format!("{name}: {e:?}"))?;
        let description = String::from_utf8_lossy(tags.description).into_owned();
        let list = entry(&archive, scenario::campaign::LIST_ENTRY)?;
        let mut scenarios = Vec::new();
        for found in scenario::campaign::scenario_names(&list) {
            let found = found.map_err(|e| format!("{name}: the scenario list: {e:?}"))?;
            scenarios.push(String::from_utf8_lossy(found).into_owned());
        }
        assert!(scenarios.len() <= scenario::campaign::SCENARIO_COUNT_MAX as usize, "bounded");
        assert!(scenarios.iter().all(|s| !s.is_empty()), "named scenarios");
        let made = Campaign { name: name.to_string(), bytes, scenarios, description };
        assert!(!made.bytes.is_empty(), "an archive has bytes");
        Ok(made)
    }

    /// The scenario list's lines: each scenario's name less its last four characters when it
    /// is longer than four (`OpenCampaignArchive_00672f9f` cuts the `.scn` as it reads the
    /// list, so "The Early Helladic Peoples.scn" shows as "The Early Helladic Peoples").
    pub fn lines(&self) -> Vec<String> {
        let lines: Vec<String> = self.scenarios.iter().map(|name| line_of(name)).collect();
        assert_eq!(lines.len(), self.scenarios.len(), "a line a scenario");
        assert!(lines.iter().zip(&self.scenarios).all(|(l, s)| s.starts_with(l.as_str())));
        lines
    }

    /// The campaign file's check value, which names the player's progress file
    /// (`crate::campaign_progress::checksum`).
    pub fn checksum(&self) -> i32 {
        assert!(!self.bytes.is_empty(), "an archive has bytes");
        let sum = crate::campaign_progress::checksum(&self.bytes);
        assert!(self.bytes.len() > 8_000_000 || sum > 0, "a small archive sums without wrapping");
        sum
    }

    /// Scenario `index`'s bytes, from the archive's `scenarios\` entries.
    pub fn scenario(&self, index: usize) -> Result<Vec<u8>, String> {
        let name = self.scenarios.get(index).ok_or("no such scenario")?;
        let archive = ssa::Archive::parse(&self.bytes).map_err(|e| format!("{e:?}"))?;
        let mut wanted = [0u8; scenario::campaign::ENTRY_BYTES_MAX as usize];
        let length = scenario::campaign::scenario_entry(name.as_bytes(), &mut wanted)
            .map_err(|e| format!("{name}: {e:?}"))?;
        let body = entry(&archive, &wanted[..length as usize])?;
        assert!(index < self.scenarios.len(), "one of the campaign's");
        assert!(length as usize > name.len(), "the name under its folder and prefix");
        assert!(!body.is_empty() || name.is_empty(), "a scenario has bytes");
        Ok(body)
    }

    /// Scenario `index`'s introduction: the text the briefing shows first (the header's sixth
    /// text, as `crate::sim` reads it), shown on the campaign screen when it is selected
    /// (`EEUIECSSESelectScenario` 005c1c78 reads the scenario's header into the screen's
    /// multi-line label).
    pub fn introduction(&self, index: usize) -> Result<String, String> {
        let bytes = self.scenario(index)?;
        let header = scenario::Scenario::parse(&bytes).map_err(|e| format!("{e:?}"))?.header;
        let text = String::from_utf8_lossy(header.texts[5]).trim_end_matches('\0').to_string();
        assert!(!text.ends_with('\0'), "no padding");
        assert!(index < self.scenarios.len(), "one of the campaign's");
        assert!(header.texts[5].len() <= bytes.len(), "read from the scenario");
        Ok(text)
    }

    /// The campaign's background picture: its `BackgroundImage` tag names a JPEG under
    /// `scenarios\` with the archive's prefix (`FUN_005c11b7` builds `Scenarios\` + the name
    /// and shows it full-screen as the form opens), decoded as the engine's library decodes it
    /// (`texture::jpeg`).
    pub fn background(&self) -> Result<crate::campaign_screen::Picture, String> {
        let archive = ssa::Archive::parse(&self.bytes).map_err(|e| format!("{e:?}"))?;
        let tags = scenario::campaign::Campaign::read(&archive).map_err(|e| format!("{e:?}"))?;
        let image = tags.background_image.ok_or("no BackgroundImage tag")?;
        let mut wanted = [0u8; scenario::campaign::ENTRY_BYTES_MAX as usize];
        let length = scenario::campaign::scenario_entry(image, &mut wanted)
            .map_err(|e| format!("{}: {e:?}", self.name))?;
        let bytes = entry(&archive, &wanted[..length as usize])?;
        let picture = crate::campaign_screen::Picture::decode(&bytes)?;
        assert!(!image.is_empty(), "a named picture");
        assert!(picture.width >= 1 && picture.height >= 1, "a decoded picture");
        Ok(picture)
    }

    /// Writes scenario `index` under `root`'s [`OUT`] and returns the path to start it from
    /// (`EEUIECSSEStartScenario` 005c1f05 loads it from the mounted archive instead). As Start
    /// Game does, a scenario whose header does not load (`EEPSaveGameHeader::LoadFromFile`) is
    /// refused before anything starts.
    pub fn write_out(
        &self,
        root: &std::path::Path,
        index: usize,
    ) -> Result<std::path::PathBuf, String> {
        let bytes = self.scenario(index)?;
        let parsed = scenario::Scenario::parse(&bytes).map_err(|e| format!("{e:?}"))?;
        scenario::header::read(parsed.header_bytes).map_err(|e| format!("header: {e:?}"))?;
        let folder = root.join(OUT).join(&self.name);
        std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
        let name = &self.scenarios[index];
        let safe: String = name.chars().filter(|c| !matches!(c, '/' | '\\' | ':')).collect();
        let path = folder.join(&safe);
        std::fs::write(&path, &bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        assert!(path.starts_with(root.join(OUT)), "under the output folder");
        assert!(!safe.is_empty(), "a file name");
        assert!(path.extension().is_some_and(|e| e.eq_ignore_ascii_case("scn")), "a scenario");
        Ok(path)
    }
}

/// Start Game's refusal of a scenario that does not open (`EEUIECSSEStartScenario` 005c1f05):
/// string 0x1bf0, then on a line of its own the scenario's line in the list in double quotes
/// (the strings at 008af864, a line feed and a quote, and 008a9164, a quote).
pub fn unopened_scenario(strings: Option<&[u8]>, line: &str) -> String {
    let text = format!("{}\n\"{line}\"", crate::message_box::string(strings, 0x1bf0));
    assert!(text.ends_with('"'), "closed by a quote");
    assert!(text.contains(line), "names the scenario");
    text
}

/// Why the loader refuses campaign `name` under `root` (`OpenCampaignArchive_00672f9f`): the
/// file is not there or no archive (0x1bf0), or a required tag or the list is not in it (0x1bfc).
pub fn unopened(root: &std::path::Path, name: &str) -> u32 {
    assert!(!name.is_empty(), "a campaign's name");
    let bytes = std::fs::read(root.join(FOLDER).join(format!("{name}.ssa"))).unwrap_or_default();
    let opens = ssa::Archive::parse(&bytes).is_ok();
    assert!(!opens || !bytes.is_empty(), "an archive has bytes");
    if opens { crate::campaign_editor::TAG_UNREAD } else { crate::campaign_editor::NOT_OPENED }
}

/// The unpacked bytes of the archive's entry named `name` (case ignored, as the archive's lookup
/// does **[likely]**).
pub(crate) fn entry(archive: &ssa::Archive<'_>, name: &[u8]) -> Result<Vec<u8>, String> {
    let found = archive
        .entries()
        .take(1 << 16)
        .filter_map(Result::ok)
        .find(|e| e.name.eq_ignore_ascii_case(name))
        .ok_or_else(|| format!("no entry {}", String::from_utf8_lossy(name)))?;
    let mut body = vec![0u8; found.unpacked_bytes() as usize];
    let read = found.read_into(&mut body).map_err(|e| format!("{e:?}"))?;
    assert_eq!(read as usize, body.len(), "the whole entry");
    assert!(found.name.eq_ignore_ascii_case(name), "the entry asked for");
    Ok(body)
}

/// A scenario's line in the list: its name less the last four characters when it has more
/// than four (`OpenCampaignArchive_00672f9f`: `InsertString` of nothing at the length less
/// four, cutting the rest).
pub fn line_of(name: &str) -> String {
    let count = name.chars().count();
    let line: String = if count > 4 { name.chars().take(count - 4).collect() } else { name.into() };
    assert!(name.starts_with(line.as_str()), "a prefix of the name");
    assert!(count <= 4 || line.chars().count() == count - 4, "four characters cut");
    line
}

#[cfg(test)]
mod tests {
    /// Start Game's refusal names the scenario's line in double quotes after string 0x1bf0.
    #[test]
    fn a_scenario_that_does_not_open_is_named_in_quotes() {
        let text = super::unopened_scenario(None, "Thermopylae");
        assert!(text.ends_with("\n\"Thermopylae\""), "{text}");
    }

    /// The list's lines cut a name's last four characters (its `.scn`), as the original's
    /// reader of the list does, and leave a name of four or fewer whole.
    #[test]
    fn lines_cut_the_extension() {
        assert_eq!(super::line_of("The Early Helladic Peoples.scn"), "The Early Helladic Peoples");
        assert_eq!(super::line_of("abcde"), "a");
        assert_eq!(super::line_of(".scn"), ".scn");
    }

    /// `strtoul` as the C library's: white space and a sign before the digits, saturation, and
    /// a minus taken modulo 2^32.
    #[test]
    fn expected_checksums_parse_as_strtoul() {
        let wide = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
        assert_eq!(super::strtoul(&wide(" 12345x")), 12345);
        assert_eq!(super::strtoul(&wide("-1")), u32::MAX);
        assert_eq!(super::strtoul(&wide("99999999999")), u32::MAX);
        assert_eq!(super::strtoul(&wide("none")), 0);
        assert_eq!(super::expected_checksum(None, "MyCampaign"), 0, "not shipped");
        assert_eq!(super::expected_checksum(None, "eethegreeks"), 1, "shipped, its string unread");
        assert!(!super::altered(None, "EETheGreeks", 7), "nothing to compare with");
        assert!(!super::altered(None, "MyCampaign", 7), "a campaign of one's own");
    }

    /// The shipped campaigns' archives in the user's install sum to the checksums the game's
    /// strings expect (`SumGameFileChecksum_00534814` against strings 0x32 to 0x35), which pins
    /// the port's checksum, the progress files' key, to the original's. Skips without `game/`.
    #[test]
    fn the_shipped_campaigns_sum_to_their_expected_checksums() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let Some(strings) = crate::hud::language_dll(&root) else { return };
        let mut checked = 0;
        for (name, _) in super::SHIPPED {
            let Ok(campaign) = super::Campaign::load(&root, name) else { continue };
            let expected = super::expected_checksum(Some(&strings), name);
            #[allow(clippy::cast_sign_loss, reason = "the checksum's bits, as strtoul's")]
            let sum = campaign.checksum() as u32;
            assert_eq!(sum, expected, "{name}");
            assert!(!super::altered(Some(&strings), name, campaign.checksum()), "opens");
            assert!(super::altered(Some(&strings), name, !campaign.checksum()), "refused");
            checked += 1;
        }
        let installed = root.join(super::FOLDER).join("EETheGreeks.ssa").exists();
        assert!(!installed || checked >= 4, "the four campaigns, when installed");
    }
}
