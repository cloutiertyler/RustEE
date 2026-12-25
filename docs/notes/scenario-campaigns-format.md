# The original's campaign files

Read from the campaign loader and the archive reader; checked against the five campaigns in
the user's install (`data\Campaigns\*.ssa`). Ported as `ssa::Archive::tags` and
`scenario::campaign`, tested by `crates/scenario/tests/users_campaigns.rs`.

## 1. A campaign is an archive **[sure]**

There is no separate campaign format. A campaign is an `.ssa` archive (the same container as
`data.ssa`, `crates/ssa`) in `data\Campaigns\`, named after the campaign. `FUN_00672f9f` opens
it as an `FSArchive` (`FSArchive::Open`, 1001ee56, which reads the header, the directory and
then the tags), reads the tags, then the scenario list, and mounts the archive so that the
scenarios load through the ordinary file layer (the scenario loader near `LAB_00525d67`
adds it with `FSArchive::SetArchive` and `FSPath::AddArchive`).

Every entry is named under one of three directories with a fixed prefix: `campaigns\`,
`scenarios\` and `sounds\`, then `een1ve1s_`, then the file's name in lower case. The prefix is
a static string of the game (`InitStaticWideString_een1ve1s_005340fe`); what it stands for is
**[gap]**.

## 2. The tags **[sure for the layout, likely for which global is which key]**

`FSArchive::ReadTags` (1001f1f7) reads them right after the directory, before the first
entry's data: a `u32` count, then that many pairs of `UWideString`s, key then value, each a
`u32` length and that many bytes ending in a NUL. The tags go into a sorted map, so
`GetTag` (1001ed4b) finds them by key; the shipped archives store them sorted.

The keys are eight static strings built next to each other (initializers 0067288e to
006729ec): `AuthorName`, `AuthorEmail`, `CampaignName`, `CampaignDescription`,
`CampaignPassword`, `RequiredCivName`, `BackgroundImage`, and the file name
`ScenarioList.txt`. The loader refers to them through globals 0x18 bytes apart, from
`DAT_009435a0` to `DAT_00943648`; the scenario list's global is the one it appends to the
path, so the globals run in the reverse order of the initializers **[likely]**. With that
order the loader:

- refuses the campaign (resource string 0x1bfc) without `CampaignName`, `CampaignDescription`,
  `AuthorName` or `AuthorEmail`;
- takes `BackgroundImage` and `RequiredCivName` when present (the second compared with a
  constant at `DAT_008a4d8c` first **[gap: which]**);
- decrypts `CampaignPassword` with `UEDecryptUString` (`FUN_00672e2d`) when it is not empty.

Every shipped campaign has exactly the six tags other than the password, with the author name
and e-mail both `None provided`. `CampaignName` is the archive's file name; `RequiredCivName`
is the civilization the campaign plays (`Tutorial` for the learning campaign); the background
image names a picture entry under `scenarios\`.

## 3. The scenario list **[sure]**

The entry `campaigns\een1ve1s_scenariolist.txt` (the name the loader builds is `Campaigns\` +
prefix + `ScenarioList.txt`; the archive's lookup ignores case **[likely]**) is a run of
`UString`s until the end of the entry, read with `UString::Load` until it fails: each a `u32`
length that counts a trailing NUL, the bytes, the NUL. Each is a scenario's file name as the
player sees it (`The Battle of Hastings.scn`), in the order the campaign plays them. When
asked to check, the loader looks each one up under `Scenarios\` and refuses the campaign
(0x1bfb) if one is missing.

The campaign editor writes the list back the same way (`FUN_00672cf6`: `UString::Save` of each
name with `.scn` appended to the stored stem). In the user's data the list written again is
the stored entry byte for byte, and each name, lower-cased under `scenarios\een1ve1s_`, is a
scenario entry of the archive: 8 + 8 + 6 + 7 + 8 = 37, the 37 campaign scenarios.

## 4. The player's progress **[sure unless marked]**

A player's progress through a campaign is an archive of the same format, written by the engine's
`FSArchive::Create` (Low-Level Engine 1001e816), at `Users\<player>\<campaign><checksum>.ssa`
under the game's folder (`EECampaignProgress::Load` 0067650f, `SaveCompletedScenario` 006769f7).
The player is the profile's name (`DAT_0094111c`, "default" until one is chosen); the checksum is
`SumGameFileChecksum_00534814` of `Campaigns\<campaign>.ssa`, the sum of its bytes in an `int`
(`EECampaignFormManager::UpdateChecksum` 00675ca2), written with `%d`. Its tags, sorted as the
engine's map keeps them:

- `Checksum`: the checksum again;
- `NumScenariosCompleted`: the count, read with `atoi`;
- `ScenarioName%.03d` (`%s%.03d`, 008b97ac, from 000): each completed scenario's name as the
  campaign's list has it, in the order they were won;
- `NumCivPointsAvailable%.03d`: the civilization points the player had left
  (`EECivilization+0x34` of the local player, `EECCFire::virtual_3` 004aab0a on `player+0x468`).

Its files are one civilization file (`db::civilization`) per completed scenario,
`civilizations\<key>.civ` lower-cased, the key `%s.%s.%d` of the campaign, the scenario and the
checksum (`MakeKey` 00675ef2): the local player's civilization as the scenario ended
(`CreateLocalEditableCivilization_0066892f`, `CivBuilderSaveCivilization`). `Load` reads the count,
then each name (a missing tag keeps the text last read), its points (0 when missing) and checks
its civilization file is in the archive: one missing clears the whole progress.

The engine's directory is a sorted map of lower-cased names; each file is offered to
`FSMemoryFile::Compress` (1002313f), which keeps a file under 13 bytes as it is and otherwise
implodes it with a 4 KiB dictionary into a buffer the file's length, storing it as is when the
compressor refuses (0x16) **[likely: that the refusal means it did not fit]**. The header's
directory size counts the directory only; the tags follow it.

When a campaign game ends with the local player's victory (`EEPhysics::EndGame_00545d2a`: the
campaign flag `DAT_0091879c`, its checksum `DAT_0091880c`, and `player+0xa30` 1), the progress
is loaded (extracting the civilization files into `Users\<player>\Civilizations\`) and the
scenario saved: a new name (compared ignoring case) is appended with the civilization and the
points; one already there keeps its place and takes the new points and file; the archive is
written again and the extracted files deleted.

**The carried civilization [sure unless marked].** `EEWorld::SetUpGame` (`FUN_0052e7c8`, near
its end, when the game is a campaign's: `DAT_00918ba8` and `DAT_00918c18` set) calls
`LoadCampaignCivilization_00675f8a` with the campaign, the scenario's name and the checksum. It
loads the progress (`Load`, extracting); when that succeeds it opens the progress archive,
takes the completed names (`GetCompletedScenarios` 00675f19), appends the scenario's name when
an exact search (`FUN_00542061`) does not find it (`FUN_0054227d`), and walks the names to the
first that matches it ignoring case (`_mbsicmp`), remembering at each step past the first the
name and the points (the progress's points vector, `+0x24`) of the step before. With a name
remembered, the civilization file of its key (`MakeKey`) is found in the archive and extracted
to `Users\<player>\Civilizations\`, applied to the local player (`EEApplyCivilizationFile`
00668465, the player `(&DAT_00918374)[DAT_00918e84]`), and when that succeeds and the points are
not 0 they are added (`EECivilization::AddPoints_00521b3f`: both point counters); the extracted
file is then deleted. So a scenario starts with the civilization and points the player finished
the scenario before it in the completed list with; the first scenario, or the first listed,
carries nothing.

The port (`campaign_progress::Progress::carried`, `Game::carried`, `main::carry_civilization`,
`sim::Sim::carry_civilization`) gives the person's slot the carried file's powers in place of
the scenario's as the world is built, and adds the points after the civilizations are applied
**[likely: that applying the file before `SetUpGame`'s civilization bonuses and replacing the
scenario's is equivalent to the original's order is not read]**; not for a saved game. Test
`campaign_progress::tests::a_scenario_carries_the_civilization_completed_before_it`.

The port: `ssa::write` writes archives as `Create` does; `crates/app/src/campaign_progress.rs`
reads and writes progress and makes the campaign screen's list
(`notes/interface.md` 11). Not ported: the extracting mode, which the port does not need.

**The shipped campaigns' expected checksums [sure].** At start-up
`ReadNumericResourceStrings_00534a18` reads `Language.dll` strings 0x32 to 0x37 with `strtoul`
into six values (each 1 in the executable's data until then), and `FUN_00675bfd` returns the one
for a shipped campaign's name (`_mbsicmp` against the static names from 00533fd2: EETheGreeks
0x32, EETheBritish 0x33, EETheGermans 0x34, EETheFuture 0x35, EEDemo 0x37, EELearningCampaign
0x36), else 0. A changed shipped campaign is refused: the campaign screen's opening
(`EEUIECSSEFormOpen` 005c100c) keeps the value (005c1036) and hands it to
`FillCampaignScenarioSelectForm_005c11b7` (005c11a2; the decompiler shows another variable),
which compares any value but 0 and 1 with the archive's sum (`UpdateChecksum` 00675ca2) and
says string 0x1bf0 with the file's path instead of opening it (the port: `campaigns::altered`).
The screen's second filler (005c1bf1) hands 0 and checks nothing. The two custom campaign lists
(`FUN_005c335a`, the campaign editor's `FUN_0067483e`) use it only to leave the shipped
campaigns out. The user's four campaigns and the learning campaign sum exactly to their strings'
values, which pins the port's `SumGameFileChecksum` (`crate::campaigns::expected_checksum`, test
`the_shipped_campaigns_sum_to_their_expected_checksums`).

How the sounds and pictures under `scenarios\` and `sounds\` are tied to each scenario (by name
from the scenario's own texts, it seems) was not read.
