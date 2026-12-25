# Players: defeat and the end of the game

How the original decides that a player is out and that a game is over, read from the code. The
functions behind each claim are named; confidence is marked **[sure]**, **[likely]** or
**[guess]** as in the other notes.

## 1. Who keeps a player in the game **[sure]**

`EEPlayer::virtual_2` (`FUN_005554fb`) walks the player's units and writes two counts. Its one
caller is the post-load `EEPlayer::Update` (0055a091, slot 8, at 0055a27f), which
`CreatePlayers_0052f327` runs for every player as a scenario or saved game loads (the world's
loaded flag `+0x4fc`); between loads both words are running counts, raised and lowered as units
come and go (below, and 9.6) **[sure, from the disassembly: no other call of slot 2 or write of
`+0xb14` was found]**:

- `EEPlayer + 0xb10`: the population of its living units (class slot 0x6c), skipping only units
  whose holder (`+0x1d8`) is a fortress (the holder's unit class `+0x4b4 == 0x1d`, 29); a
  transport's passengers and an airport's airplanes count (§9.3).
- `EEPlayer + 0xb14`: its living units (hit points `+0x3c > 0`) whose class has the flag at
  `+0x60d`, that are not inside a container (`+0x1cc == 0`), and for which class slot 0x54
  returns false or the unit's `+0x340` is set **[likely: slot 0x54 asks whether the class is
  built, `+0x340` that it is finished; §9.6]**.

The class flag `+0x60d` is copied by `EEUnitClass::EEUnitClass` (0061c35b) from byte 0x246 of
the `dbobjects` record, named `keeps_player_alive` in `schemas/dbobjects.tsv`. In the user's
data, 344 of 724 classes set it: citizens, fishing boats, every soldier, ship and aircraft,
priests and prophets, and the main buildings (town center, capitol, settlements, barracks,
stables, archery ranges, docks, temples, fortresses, wonders). Houses, farms, granaries,
walls, towers, resources and projectiles do not.

## 2. Defeat **[sure]** (routines) / **[likely]** (the setting's meaning)

`FUN_00531913` runs once per physics tick from the world's update (`FUN_00546c63`, after
triggers) unless the world is in the editor-like mode `DAT_00918ea0`. For each player not yet
out (`+0x467 == 0`), if the game's setting `+0xb96` is on and the player's `+0xb14 < 1`, the
player is defeated: `FUN_0052e2b7` marks it out (`FUN_00531233` sets `+0x467`) and
`FUN_0055bcea(2)` reports the defeat. The setting comes from the game setup (`+0x408` of the
setup record, copied in `FUN_0052e7c8`) **[likely: the conquest
victory condition]**.

Leaving takes the other path, `PlayerLeft_00530bf8` (a removal from a network game or a
dropped player): a player not yet out gets `+0xb44` (it left before being beaten), then it
leaves its teams (`FUN_00530c2f`), is marked out (`FUN_00531233`) and its network slot byte
`+0x464` becomes 0xff. It gets no result, no out time and no whole-map sight. Resigning from
the options form is not leaving: the Resign button's confirmation (005d05cc) sends `EEMResign`
(0xa3, built by `FUN_005d125d`) to everyone, and `EEMResign::Execute` (004bb906) takes a player
still in out with defeat, `MarkPlayerOut(0, p)` then `SetGameResult(2)`, as a conquest does
**[sure]** (the port's `Action::Concede`; `Action::Resign` is the leaving).

**Going out, in order [sure]** (`MarkPlayerOut_0052e2b7(forced, p)`): `FUN_00531233` sets
`+0x467` and writes 2 into word 0 of the world's options block for the player (`0x9183d8 +
0x38 p`, read only by the scenario editor's player screen and a saved header); `FUN_00530c2f`
takes it out of its teams; whole-map sight `+0x465` is set unless the world's `+0x519` (the
options' `+0x409`, a scenario's game, §9.2) is set and the call is not forced; the out time
`+0x7a8` is the game clock; `EndCinematic`; and for the local player the minimap is redrawn.
The callers: the victory check (defeat, not forced; the named winners and the end, forced when
the result is victory), the end of the game (`EndGame_00545d2a`, every player still in),
`EEMResign` and the migration's slot info (not forced, then `SetGameResult(2)`), and a trigger's
victory or defeat (`EESMEffect::Execute` 005ad29b, player kinds 0 and 2: `SetGameResult` first,
forced for a victory, then a computer player stops, `SetActive(0)` 0043f3e7, out or not). The end
of the game also marks out again the players who left without a result, so their out time is
the end's.

## 3. The end of the game **[likely]**

The same routine counts the players still in the game that are human (`EEPlayer` slot 29 is
`IsHuman`: false in the base and computer player, true in `EEHumanPlayer`). A player's
`+0xa30` holds its result once decided (1 for a winner). The routine returns 0 while the game
goes on, 1 when the players left all win, and 2 when they all lose; the world's update then
calls `FUN_00545d2a`, which gives every player still in the game that result and stops the
session. The multiplayer details (no humans left, a recorded winner) were not settled.

## 4. Victory conditions and game variants

Read with an agent; the `dbworld` values were checked in the user's data.

**Which conditions exist [sure].** Three: conquest (§2), wonders, and scenario triggers (the
`EESETSETPlayerVictory` effect, `notes/triggers.md`). `EEVictoryCondition` has one subclass,
`EEVCWonder`; there is no territory, score, time-limit or regicide condition. A game's
"victory allowed" setting gates both automatic ones: with it off, the per-tick check
(`FUN_00531913`) skips wonders and defeats no one by conquest.

**Where the settings live [sure].** The lobby's `EEGameOptions` (`DAT_0091881c`) and a
scenario or save header (`FUN_0052501a`) hold them: in the header's ten words, word 2 is the
game variant and word 8 the wonders needed; of its eight flags, flag 0 is "victory allowed".
Copying the options caps the wonder count at `dbworld` row 77 (6, NeoEE 30). At game start
(`FUN_0052e7c8`) the game keeps victory allowed at `+0xb96` and the wonders needed at `+0xb88`.

**Wonders [sure for the mechanism, likely for "completed"].** Each team owns a wonder condition.
A player gaining a unit of the wonder category records it with the game time
(`EEPlayer::virtual_26`, `FUN_0055542d`). A team qualifies when its players hold at least N
wonders between them (N the wonders needed, above 0); the countdown runs from the N-th earliest
of their wonder times, and the team wins when `dbworld` row 34 (1800 s, half an hour) has
passed since it. Falling below N resets it, since it is worked out afresh each check, and
forming an alliance restamps both players' wonders to the present. Checked every tick: the
first team whose condition holds wins, its players marked winners and every other undecided
player a loser, and the game ends; conquest is judged only when no team won by wonders.

**Game variants [sure for the data, likely for the effects].** `dbgamevariant` holds Standard,
Tournament and Scenarios (the last not offered in the lobby). They change epoch advance speed,
some unit sets' costs or strength and building morale; none changes a victory rule (§7).

**Random draws.** None on these paths; the only nearby one is a random starting epoch drawn
before the first tick when the starting epoch setting is 14.

**Correction to §2.** The flag the game keeps at `+0xb96` is "victory allowed" (options
`+0x400`): the game-state record holds its copy of the options 8 bytes in, so the earlier
reading of it as setup `+0x408` was off by that much, and it gates wonders as well as conquest.

**The port** (`game::victory`): with victory allowed (`World::set_conquest`) and the wonders
needed set (`set_wonders_needed`, at most 6), each wonder (a unit whose class's tech node is of
kind 4, as `OnUnitGained` 00555ce7 and `ResolveReferences` 005e6024 ask) is stamped as it first stands finished; a team holding the
wonders needed wins once half an hour has passed since its N-th earliest, judged before
conquest. Teams are the original's (§10, `game::teams`), and a mutual alliance restamps.
The live game takes
both settings from the scenario's header (flag 0, word 8): Waterloo, a campaign scenario,
has victory off (its triggers decide) and 3 wonders.

**Shared sight.** Traced in §9.1: allies at peace both ways share sight when both keep the
shared line-of-sight flag (`EEPlayer-SharedLOSFlag`, `+0xb3f`).

**Open.** Whether a captured wonder counts like a completed one; how a defeated player's wonder
times shift (`FUN_005a18d0`); two teams qualifying in one tick; the lobby flag `+0x408`.

## 5. Tributes

The diplomacy form has five tribute buttons on each other player's row (`D Food Button N`,
`D Wood Button N`, `D Stone Button N`, `D Gold Button N`, `D Iron Button N`) and five stock labels
of the person's own (`D Player's Food Label` to `D Player's Iron Label`), which the form's
opening (`EEUIEDSOpen` 005c3a3a) sets from the person's stockpile (`player+0xaf8..+0xb08`, slots
2 to 6) **[sure]**.

**A tribute is paid as it is set [sure].** A left click (`EEUIEDSTributeLClick` 005c5737, read
with the disassembly at 005c57c4) raises the button's amount by 100, or 500 with the modifier
key held (key state 0xe1 at least 1: `(state < 1) - 1 & 400`), held to 99,999 and to the amount
already set plus the resource's stock label (`GetTributeLimit` 005c52e3, the label's value
and the tax: `trunc((label + 0.0001) / (tax + 1.0001))`): `new = min(old + step, 99999)` unless
`old + limit` is less, when it is that (so a label below 0 would lower it). A right click (005c5879) takes 100 or 500 away, never
below 0. **The person pays a tax on top**: `player+0xa38`, 0.4 at the start (`DAT_0082d12c`), 0.25
after the tech with attribute 38 (005ba6d6, effect 937). Below, `change` is
`trunc((old - new + 0.0001) * (tax + 1.0001))` (005c5832, 005c594e), so 100 costs 140, and the
receiver gets 100. When the amount changes, `AddTribute` (005c5672) moves the stock label by `change`
and sends an ordered `EEMAddRemoveResources` (005c5e25, type 0x9b) for the local player
(`player+0x45c`), the resource (`GetTributeResource` 005c5369: the button's column, 2 food to 6
iron), `|change|` and whether `change` is above 0 (adds). Its `Execute` (004b3357, read from
the disassembly) works on the message's player, not its sender: adding goes through `EEPlayer`
slot 18 (004a0215, an `int` add to `+0xaf0 + 4 × resource`); taking happens only when the amount
is above 0 and no more than the stockpile compared unsigned (`EEPlayer::SubtractResource`
0055be18). Cancel (005c5dfa) and Clear Tributes (`EEUIEDSClearTribute` 005c5ca8, which also sets
every button's text back) give everything back (`RefundTributes` 005c53a4: for each resource
the rows' total, when above 0, one `AddTribute` that adds `total + trunc(tax * total)`, 005c5584); Cancel then posts 0x419 with 0 (back
to the game).

On OK (`EEUIEDSOKButton` 005c5995), each row with any non-zero amount becomes one ordered
message (`EEMPayTribute`, constructor 005c5e67, 0x28 bytes, type 0x44). It carries the receiver
at `+0x24` and the five amounts at `+0x10` (food), `+0x14` (gold), `+0x18` (iron), `+0x1c`
(stone) and `+0x20` (wood) **[sure]**. Its `Execute` (004ba6be) handles each non-zero amount: it
counts it as sent in the sender's tribute statistics (`FUN_004c00d8` row 0), adds it to the
receiver's stockpile (slot 18) and counts it as received (row 1); then it posts a chat line to
the two players. It takes nothing from the sender: the form did, as each amount was set.

**The port** (`crate::tributes`, `main::diplomacy`, `main::refund_tributes`;
`game::command::Action::AddRemoveResources`, `World::order_add_remove`, `World::order_tribute`)
does the same: each change sends `AddRemoveResources` at once, OK sends one `Action::Tribute` per
non-zero button (in slot and resource order), which go to an original game as the original's one
message a row (`original_guest_orders::Orders::push_run`), since it shows a chat line a message; and the form closed in any other way (Cancel,
Escape) or Clear Tributes gives every amount back. The modifier is Shift **[guess]**. The chat lines (`EEMPayTribute::Execute`, read
from the disassembly at 004ba86b..004baa26): the sender and the receiver, when the local player is one,
see `sprintf("%s %s ", ...)` of 0x7b72 "You tribute " and the receiver's name, or the sender's name and
0x7b70 "tributes you", then for each non-zero amount in the order food, wood, stone, gold, iron
"<amount> <word> " (0x75a4..0x75a8), as a chat entry spoken by the sender (name and colour), for
a chat line's time. `EEMSetDiplomaticStance::Execute` (004bddcc) tells everyone "<sender> changes
diplomatic stance to Hostile|Friendly" (0x7b71, 0x734a for war, 0x7349), likewise. The world raises
them as `game::alerts::DiplomacyLine` (never saved or hashed) and `main::diplomacy_lines` posts them;
the port's one command a resource makes one line a sender, receiver and tick **[port]**.

**The form's opening fills its rows [sure unless marked]** (`EEUIEDSOpen` 005c3a3a, with the
floats from the binary). The person's row: its status bitmap (form index 11, "D Player's Status
Bitmap", `textures\Network`), its name and civilization (12, 13) and the five stock labels (14
to 18, `UITextLabel::SetText` of `+0xaf8..+0xb08`) in its colour (`+0x438`). Then one row a slot
from 1, the person's skipped, eleven controls a row from form index 19: the status bitmap, the
custom chat box, the name, the civilization, the stance label, the allied box and the five
tribute buttons. A slot with no player hides its bitmap; a player out of the game (`+0x467`),
defeated (result 2), or a human with `+0x464` at −1 hides the rest of its row. The stance label
says 0x7349 or 0x734a by the other player's stance toward the person (its `+0x9e4[person]`), the
allied box is ticked while the person's toward it is 0, and the texts and the buttons' captions
take the row's player colour. The bitmap shows a 24-texel cell of `Network` by state (u from 0,
0.1953, 0.3906 or 0.5859 of the texture, v 0 to 0.1875): in the game, the flagged human, out,
and defeated; the person's and humans' on (0.667, 0.616, 0), computers' on 0.85 grey (the
control's background colour, at the record's opacity, 0.75, behind the white cell, as NeoEE
draws it; 2026-12-21). The port: `Hud::draw_diplomacy_status`,
`Hud::draw_diplomacy`, `Hud::all_rows` (the rows numbered by slot as above); the flagged human
(`+0x464` at −1, a human who left, `PlayerLeft` 00530bf8; the port's `resigned`) takes the 0.1953 cell ahead of
the out cell, and hides its row (`hud::status_region`); the tribute buttons' captions take the row's colour (`Hud::draw_tributes`).
Test: `hud::tests` (`diplomacy_rows_show`). Over the original's wire
both messages are encoded as the original's (`lockstep::original_encode`). Tests
`tributes::tests`, `world::tests::tributes_are_paid_as_the_form_sets_them`.

Each `Action::Tribute` counts in the sender's and receiver's tribute records and rows 17 and 18
(§12, `crate::player_records`), at the message's amount.

## 6. Game setup: population limit and game variant

**Where the options travel [sure].** A game's options are one `EEGameOptions` value (0x40c
bytes): sixteen player blocks of 0x38 bytes at `+0`, four strings at `+0x380..+0x3bc`, ten
words at `+0x3d4..+0x3f8`, a word at `+0x3fc` and flag bytes at `+0x400..+0x409`. The game-state
record at `0x917588` holds one 8 bytes in (`0x917590`); a scenario or save header fills it
(`FUN_0052501a`), and the lobby keeps its own at `DAT_0091881c`. At game start
(`FUN_0052e7c8`, `this` = the world at `0x918300`) the options are copied into the world at
`world+0x110` (`0x918410`) by the options' checked assignment `FUN_00524b8f`, which puts each
out-of-range word back to a default. So the world's copy is where the simulation reads options:
`DAT_009187f8` is options `+0x3e8`, `DAT_00918800` is `+0x3f0`, and so on. Player slot `i`
(1..16; slot 0 is nature) owns options block `i-1`, which is why the code addresses it as
`0x9183d8 + 0x38·i` (`FUN_00531233`); the 0x38 bytes at `world+0xd8` are not a player block.

The header's ten words are the options words in this file order: `+0x3d4`, `+0x3d8`, `+0x3e8`,
`+0x3dc`, `+0x3e0`, `+0x3e4`, `+0x3ec`, `+0x3f0`, `+0x3f4`, `+0x3f8`; then flags `+0x400..+0x406`
and `+0x408`, two skipped words, `+0x3fc` and `+0x409` **[sure]**. So word 2 is `+0x3e8`, word 7
`+0x3f0` and word 8 `+0x3f4`.

**Population limit [sure].** Header word 7 (options `+0x3f0`) is the game's population limit,
for all players together. `FUN_0052e7c8` passes it (record `+0x3f8`) to the world's slot 8
(`EEWorld::virtual_8`, `FUN_005311af`), which stores it at `world+0xd0` (`DAT_009183d0`,
`RTSWorld::virtual_8` `FUN_0053ba3c`; the `RTSWorld` constructor's default is 800), then zeroes
every player's bonus `+0xb1c` and reapplies the team bonus (`FUN_0052d3fe`). `DAT_009183d4` is
not block-copied: it is `world+0xd4`, written by `RTSWorld::virtual_1` (`FUN_0053b728`) as
`world+0xd0 / n` in unsigned integer division, where `n` counts the player slots 1.. that exist
and for which player slot 5 (`FUN_00556a76`) holds; 0 when `n` is 0. Slot 5 is false only for a
player marked out (`+0x467`) with no result recorded (`+0xa30 == 0`). So the population cap of
`notes/economy.md` §1.2 is each player's even share of the game's limit, plus its bonuses; this
corrects that section's reading of `DAT_009183d4` as the limit itself. Slot 1 runs from
`SetPlayerCount` (`FUN_005311f1` → `RTSWorld` slot 7 `FUN_0053ba28`, with argument 1, which also
has every player recount its units). In `FUN_0052e7c8` the order is: player count, limit (slot
8), players created (`FUN_0052f327`), player count again, so the share is worked out with the
new limit and the real players **[sure]**. No other caller of slot 1 was found, so the share is
not recomputed when a player is defeated **[likely]**. A lobby's spectator is marked out as it is
made (005262c9), before the second count, so it has no share: 500 for two players and a spectator
is 250 each (the port: `World::population_even_share`, `Player::spectates`). Loading a
game counts again, without those who left before the save (the port: `World::count_for_shares`);
until then a leaver is still counted, since nothing counts in play. A `.ees` file is counted once
its players' records are in, as they say who is out (`original::load_file`; seen in NeoEE's own
saves made after a person had left). The scenario editor's settings dialog
(`FUN_005688b9`) sets the limit the same way, through slot 8.

Limits and defaults **[sure]**: `dbworld` row 26 gives the range (integer 50, second integer
1200: `FUN_00524b8f` replaces a value above 1200 with 50); row 27 (500) is the default of the
lobby's fresh options (`FUN_00524ed6`); the bare constructor (`FUN_00524987`) uses 50. The lobby's
drop-down offers `50 + 50·k` (`FUN_005cf7db`, which sends option message 6). In the user's
campaigns the limit varies by scenario, from 60 to 1050 (Waterloo 334). NeoEE's row 26 is 200 and
4000 (`notes/neoee.md` 4) and the port uses that range for both games, since no base game writes or
sends a limit past 1200; with the base range a port guest of a NeoEE game of 3500 played with 50.
A file's chunk brings its limit to the world unchecked (record `+0x3f8`, 0053fe1f, then 0053ba3c),
so the port keeps a saved game's limit whatever it is.

**Game variant [sure for storage, likely for the position].** Header word 2 (options `+0x3e8`)
is the game variant, as a position in the loaded variant list: `FUN_004aa988(n)` returns entry
`n` of the vector at `DAT_008cf52c`, which the `dbgamevariant` loader (around `0040f7cd`) fills
by appending each record in file order. So 0 is Scenarios (id 5), 1 Tournament (id 2), 2 Standard
(id 1). `FUN_00524b8f` and `FUN_0052501a` replace a position past the list, or with no entry, by
0. The current variant is not a stored pointer: every reader looks it up from the world's copy,
`FUN_004aa988(DAT_009187f8)` (also `FUN_005be772`, from `this+0x4f8`). Every campaign scenario in the
user's data has word 2 = 0, so campaigns play under Scenarios (calamity factor 2.86, its epoch and
unit-set factors). Both option constructors default to 0. The lobby lists only variants whose
in-memory flag `+0x80` is 1 and sends the chosen position as option message 8
(`FUN_005cf682`); which variant a fresh lobby shows first is
**[gap]**.

**The port** applies the whole range check to a header's words (`game::set_up::assign_checked`),
for a scenario and a saved game alike.

**The rest of the options [likely unless marked].** From the checks in `FUN_00524b8f`, the
constructors and the user's campaigns:

| Word | Offset | Range, default | Reading |
| --- | --- | --- | --- |
| 0 | `+0x3d4` | below 4, 1 | **[gap]**; campaigns 1 |
| 1 | `+0x3d8` | below 5, 0 | map source: 0 takes the map name string `+0x3a8` **[guess]**; campaigns 1 |
| 3 | `+0x3dc` | below 6, 1 | **[gap]**; campaigns 0 or 1 |
| 4 | `+0x3e0` | below 15, 14 | starting epoch; 14 is the random one (§4); campaigns 0, 9 or 14 |
| 5 | `+0x3e4` | at most 13, 13 | ending epoch, not below the starting one unless that is 14 |
| 6 | `+0x3ec` | below the `DAT_008d1f94` count | the starting resources: `DAT_008d1f94` is the vector `LoadStartingResources_004d4bc3` fills with every `dbstartingresources` record (0x84 bytes, pushed by `FUN_004d4ce4`) **[sure]**; `FUN_00431141` tests 4, `FUN_00431156` 5 |
| 9 | `+0x3f8` | below 3, 0 | **[gap]** |

Flag 0 (`+0x400`) is victory allowed (§4); flag 1 (`+0x401`), teams locked, goes to the world's
`+0xb9f`, flag 4 (`+0x404`), cheat codes, to `+0xb9a` **[sure]**. The registry's game options
name all seven (`LoadRegistryGameOptions_0052a19a`, its object 4 bytes before the options):
victory allowed, lock teams, lock speed, reveal map, cheat codes, record game and allow custom
civilizations, `+0x400..+0x406` (`notes/recorded_games.md` 2). Fields of the
game-state record outside the options also reach the simulation in `FUN_0052e7c8`: the game
speed `DAT_009183c0` (record `+0x4dc`, `notes/world.md`), the local player (`+0x4e0`), and
values passed to `FUN_00531292`, `FUN_005334dc`, `FUN_00531191` and `FUN_0053115b` **[gap]**.

**For the port.** Before the first tick, a scenario game sets the population limit from header
word 7 and gives each player `limit / n` (integer), `n` the players other than nature; and sets
the game variant to `dbgamevariant` position `word 2` (Scenarios for every campaign scenario).

## 7. What the game variant changes in play

Read with an agent from the loader's copies (`FUN_0040f5fc`, `schemas/dbgamevariant.tsv`) and
the readers below; the values were checked in the user's data. Every reader looks the variant
up afresh from the world's options (§6), so nothing is cached per player.

**Victory [sure].** No variant field reaches the victory check (`FUN_00531913`) or the wonder
condition: §4 stands, and there are no further victory conditions to port.

**Delivered resources [sure].** A drop-off credits `round(load × variant+0x2c)` before the
garrison bonus (`FUN_0062f4d3`, `notes/economy.md` 2.4). It is 1.0 in all three variants, so
it changes nothing with the shipped data.

**Epoch prices [sure].** `EETechTreeEpoch::GetCost` (005bd5d2) compares the tree's current
epoch (`+0x4e4`) with its starting epoch (`+0x4e8`, set with the highest epoch by
`FUN_005bc8d9` from a stored tree, or by `FUN_005bc8f6` from the settings) as an unsigned
difference: 0 multiplies the factor by `+0x30 × +0x38` (advance × same epoch), 1 by
`+0x30 × +0x3c` (advance × one apart), anything else (a current epoch below the start
included) by `+0x30` alone, before the node's ordinary price (`notes/economy.md` 4.4). So the
first advance of a game is the cheapest: in Standard 1.32 of the record's cost, the second
2.112, later ones 2.64; in Tournament 0.2, 0.5, then 1. A scenario's tree stores its starting
epoch as the word after the current one (`EETechTree_cpp_005bc1f2`).

**The bonus unit set [sure].** `EETechTreeNode::GetCost` (005be8b4) multiplies a unit's or
building's price by `+0x40` when the object is in set `+0x7c`: Standard doubles the wonders
(set 132), Tournament raises set 108 by 1.2, Scenarios has factor 1. The class's own cost
multiplier (civilization slot 23) applies after it, then the 0.0001 nudge and truncation.

**Building morale [sure].** `EEAEMoraleFromBuildings` (006641ca) takes its strength as the
template's amount plus `+0x74` (Standard 2, the others 0), when the effect is created.

**Unit-set factors [likely / gap].** The ten (factor, unit set) pairs are looked up by
`FUN_0040f834` (the first slot whose set contains the class, else 0). One caller
(part-031, a civilization bonus kind 2 path) passes `(factor + a constant) × a dbworld value`
to `ApplyCivilizationHitPoints_00638c1b`, which raises the class's maximum hit points by its
base times that and rescales live units. So Tournament's negative factors (−0.5, −0.7, −0.4 on
sets 141, 144, 143) weaken some classes' hit points. `FUN_005564fb` is a wonder's power 2
(`game::wonders`). `CreatePlayers_0052f327` applies the factor alone to every class of every
player after its tree's start replay **[sure]**, so in a Tournament game set 141 has half its
hit points, 144 three tenths and 143 six tenths; the units standing are rescaled only while
`DAT_00918e98` is down, a generated game, and a file's keep their own
(`World::start_variant_hit_points`). Two more callers take the factor plus 1.0
(`DAT_008254dc`): a civilization's hit point power (`EECBProcessUpgrade`'s slot 1, 0066a078,
slot 2 only) multiplies its value by it, and a tech's effect on hit points (attribute 6,
005ba8e6) multiplies the class's base by it and truncates **[sure]**. So in a Tournament game
Byzantine Rome's buildings gain 0.5 × 0.6 of their base, not 0.5: NeoEE's own save of a network
game (PT 196) and the checksum it sent at PT 189 agree on a Capitol of 4500, where the port had
5500 until 2026-12-20 (`cargo scenario state`). No
other stat asks the variant **[sure]**: every read of its table (`DAT_008cf52c`) or index
(`DAT_009187f8`) in the executable is one of the uses in this section, the calamities' damage
(004aa743) or the settings screen's list (005254ec, 005cd813, 005cea64, 005cf6b1), so attack,
armour, speed, range, cost, build time and area powers and effects are the same in every
variant. They are 0 in Scenarios and Standard.

**Shared sight.** No variant field touches it; it is a per-player flag (§9.1).

**The port** (`game::variant`): `World::set_variant` takes the delivered factor, the three
epoch factors, the bonus set and its factor, and the building morale bonus;
`set_starting_epoch` takes each player's starting epoch from its scenario tree. Epoch research
is paid and refunded at `research_price`, units and buildings at `price` with the bonus set,
drop-offs scale the load, and kind 5 area effects add the bonus. The live game reads them from
the scenario's variant (Scenarios for every campaign, where all are neutral). They are saved
(version 35) and checksummed. Not ported: the wonder's own epoch surcharge (kind 4,
`notes/economy.md` 4.4), shared sight.

## 8. Statistics, the unit list and cinematics

**The statistics object [sure].** Each player holds an `EEPlayerStatistics` at `+0x4a8`
(constructor 0055db1b, cleared by 0055dde0): 31 rows of 0x18 bytes from `+0x1c`, each a vector
of (value, time) pairs, the highest value at row `+0x28` and a flag at `+0x2c` (set by `Clear`
for rows 12 to 16). `EEPlayer::ReportStatistic_0055dc0d(id, value)` raises the highest and
appends (value, game ms) (`FUN_0055e2a0`); a row without the flag first drops its last pair
(`FUN_0055e2cc`), so only rows 12 to 16 keep a full history **[sure]**: a cleared row holds one
(0, 0) pair (`ClearStatisticHistory_0055e3da` resizes the vector to one), so the drop always
has a pair to take. Raising
(`RecordKillStatistic_0055dbcf`) reports the last value plus the amount, and lowering
(`EEPlayerStatistics::Lower` 0055db8e) the last value less the amount when the last value is
at least the amount (unsigned), and otherwise reports nothing **[sure: read from the
disassembly at 0055dbb5]**. `GetLastValue` (0055dcd3) reads the last pair, 0 when empty.
Saved with the player (`Save` 0055df33: the highest, the flag and the pairs of all 31 rows;
`Restore` 0055de34 reads as many rows as the file lists over the cleared ones, and reads each
row's flag into a local it drops).

**When a report is recorded [sure].** `ReportStatistic` records nothing during shutdown
(`UShutdownInProgress`) or while the loading flag `DAT_00918e98` is up: `SetUpGameFromFile`
(004ceb70) raises it for game kinds 1, 2 and 4 (a scenario, a saved game, a campaign) across
the game's creation and `EEWorld::SetUpGame` (0052e7c8), and `LoadSavedGame` (00540d3b) across
its load. So a file's units, epochs, techs and first sights record nothing: its statistics are
the file's. A random map (kind 0) records its set-up. In the scenario editor's test play (`+0x13c` of the
session object `DAT_009197a0`, `EEUIManager`, set by `StartScenarioEditor` 0065c75d; not a network flag, which the port had taken it for), until `DAT_00918e94` byte 3 is up (raised as the game starts,
`RestartLoadedGame_0065f4c6` and its kin), only rows 12 to 16 and 19 are recorded: the
starting units' sight, for one, explores nothing on the record.

**Who reads them [sure].** The statistics form and timeline (`EEUIFMGGStatistics::Update`
00651497, `ShowTimeLine` 005d22ac), the end-of-game record (`FUN_0052f853`) and the network
report (0xa6), and **scenario triggers**: player attribute `id + 30` for ids 1 to 30 is row
`id`'s last value (`GetPlayerAttribute_005aacc4`). The campaigns compare attributes 37 (row 7,
food gathered), 43 and 44 (rows 13 and 14). So the rows are simulation state.

**Rows and writers [sure for the call sites, likely for the owner each row is counted on].**

| Row | Meaning | Written by |
| --- | --- | --- |
| 1, 4 | buildings lost (kinds 2, 19, 24, 25, 29), other units lost | `EEComplexUnit::Kill` 005ed43f, animated deaths, the owner's |
| 2, 3 | buildings razed (kinds 2, 19, 24, 25), units killed | `EEUnit::TakeDamage` 006172bc, the attacker's player, when the victim's owner is neither the world nor the attacker's |
| 5 | units converted | `ChangeUnitOwner_00638670` |
| 6 | calamities cast | `EEUGCastCalamity::Cast_0060e411`, whether or not the calamity starts |
| 7 to 11 | food, wood, gold, stone, iron delivered (types 2, 3, 5, 4, 6) | `DeliverResources` 0062f4d3 |
| 12 | the epoch | set by `SetEpochsFromSettings` 005bc8f6 and `AdvanceToEpoch` 005bc893, raised by one when an epoch is researched (`EETechTree::ResearchTech` 005bc4b6) |
| 13, 14, 15 | units by kind: movers that fight, citizens and fishing boats, family 8 (`FUN_0055dd66`) | `EEPlayer::AddUnit` raises, Kill, garrisoning and conversion lower |
| 16 | wonders held | `RegisterGainedUnit_0055542d`, `UnregisterLostUnit_00559fb9` |
| 17, 18 | tribute sent, received | `EEPlayer::AddTributeStatistic_004c00d8` from `EEMPayTribute` |
| 19 | techs and epochs researched | `EETechTree::OnResearched_005bc3b1`, after the player's slot 41, from `EETechTreeEpoch::Research` 005bde0f and `EETechTreeNode::MarkResearched` 005bf335: every node researched, at the start and in play |
| 20, 21 | the person's clicks and selections | the unit-selection hot key 005d8bf0, `FUN_00403aa1`; their network report (0xa6, `FUN_004bb713`) sets a remote person's |
| 22 | techs made available | `EETechTreeNode::SatisfyPrerequisite` 005bf283, when the fifth prerequisite bit makes the node available (`+6`); the port: `game::tech_nodes` |
| 23, 25 to 30 | nothing | only the triggers' resource effect |
| 24 | tiles explored | `EEPlayer::SeeTile` 00559153 and `AddOwnSight` 00559241, raised by one when the player's own counter's low byte is 0 before the sight; the sharers `SeeTile` also stamps and the raw `RTSTile::See` of a building's footprint sharers are not counted |

Triggers can also write rows through the resource effect (`TriggerChangeResource_005ac7f5`, its
default case): resource `id` above 30 set reports row `id − 30`, but added or subtracted raises
row `id − 29`, one past the row the player attribute of the same id reads **[sure: read from the
disassembly at 005acaa1]**; the add of id 60 would write past the 31 rows.

**Whose histories are read [sure].** Only two: the epoch's pairs (the score below and the time
line, `FUN_005d3d70`) and how often row 15 rose (`EEPlayerStatistics::CountIncreases` 0055dd02:
the pairs above the pair before; the score and `ShowTimeLine` 005d22ac). The summary's bars read
the highest values (`FUN_0055dcc5`, `+0x28` of a row).

**The port** (`game::statistics`): each player's rows as the latest value and the highest, the
epoch's pairs (32 at most, past which the last is replaced **[port]**; a game reports the epoch
once a start and once an epoch) and each flagged row's rises, saved and checksummed. Kept: rows
1 to 19 and 23 to 30, from combat deaths (`World::count_death`), deletes, conversions, casts,
deliveries, the epoch, the units by kind, wonders, tributes, techs researched
(`World::complete_research_counted`), tiles explored and the triggers' resource effect; trigger
attributes for those rows read them. Tiles explored are the map's first sights
(`Map::first_sights`, a running count per player the game reads the change of around each of
the player's own stamps, `World::count_explored`). The recording rule is `Recording`:
`game::original::load` raises the loading flag around the file's load and then puts each
player's rows back from the file (`Statistics::restore_row`); a session sets
`World::set_network_game` (the app's `Sim::set_network_game`, before the set-up places a unit,
for a LAN game), and the game is under way from the first tick. Rows 20
and 21 take the 0xa6 reports (`Action::ReportStatistics`, `EEMReportStatistics::Execute`
004bb713): the interface raises its own player's rows as the person clicks and selects and
sends them every 2.5 to 5 s of wall time when they changed (`FUN_00547365`, the interval
`rand() % 2500 + 2500` seeded from the clock), so in the original a person's own rows run ahead
of what the other peers hold. The port keeps them only as reported, so every peer's world
agrees, and an original peer's reports reach the port's world. The app counts its person's
(`crate::interface_statistics` in the app, `Selection::statistics`) and reports them as the
original does: every frame it reads the wall clock (`FUN_00546c63` → `FUN_00547365`), the first
frame stamps it and draws the interval, and a frame more than the interval after the stamp
restamps and sends `Action::ReportStatistics` (0xa6 to NeoEE, `lockstep::original_encode`) when
either count differs from the last sent, 0 and 0 at first. So an idle person sends nothing, and a
busy one at most one report every 2.5 to 5 s. Row 20, which the original calls clicks, rises
only in the unit-selection hot key (`EEUIEHKUnitSelection::ProcessEvent` 005d8bf0, the only
caller of `FUN_0055dbcf(0x14, 1)`) once it has found matching units (the app's
`Selection::cycle`); row 21 as a selection message goes out (`FUN_00403aa1`, the app's
`Selection::tell`, once per change told) **[likely: the port tells a change as one Select or
Unselect per unit, counted once]**. Not kept **[gap]**: the other rows' pairs (nothing reads them) and losses by kills other
than combat and deletes (trigger kills).

**Row 22, techs made available [sure].** It counts the moment a node's five prerequisite bits
(`+0x1c`) are complete. A node's `Build` (`FUN_005bec77`) sets the bit of each prerequisite slot
holding 0 (bit 2 for `+0x5c` to 0x10 for `+0x68`) and never bit 1, the epoch's.
`SatisfyPrerequisite` (005bf283), on a node not yet available (`+6`), sets bit 1 for any id 0
to 13 and otherwise the bit of the first slot naming the id; the fifth bit sets `+6`, fires
event 0x7d1 (no event) and raises row 22 by one. `ResetState` (`FUN_005bf31e`) sets all five
and `+6` without counting. The satisfiers: an epoch's `Research` (005bde0f) passes its own id to
every node of its list before its event runs (so researching epoch e counts every node of
epoch e whose four slots were already met); the game start's last loop (`SetUpAtGameStart`
005bc173 → `RefreshAvailability` 005bdcfe) does the same for each epoch within the highest
whose advancement counter reached its requirement, which can open a later epoch's nodes before
the epoch is researched; and effect kind 8 (005baf56 → 005bc440 → 005bdc72) passes the
researched tech's id to the node it names. `ResetNodes` (005bdcaa) resets each node its slot 2
does not call obsolete, so a late start's replayed epochs count nothing, and a stored tree's
researched list sets `+6` (`FUN_005bb8c5`) before node slot 6. The port: `game::tech_nodes`
keeps the bits per player and position (save version 119), the epoch research and kind 8 in
`World::complete_research_counted` and `apply_effect`, the refresh at the end of
`World::start_epochs` and again after `World::restore_advance_counters` **[port: the original
refreshes once, after the stored counters; the earlier pass only differs for a file whose
counters fall below a replayed epoch's requirement, and a file's load records nothing]**.
Availability itself is still `World::available`, which tests the prerequisites as researched
and agrees with the bits on the shipped data (`notes/economy.md` 5).

**The unit list and deletion [sure].** A player's units are in one list with 128 id buckets
(`notes/units.md` 2.2), counted at `+0x460` (trigger attribute 9). A unit is queued for delete
when its Dead action begins (`RTSPlayer::QueueUnitForDelete` 0055fd76, which sets `+0x28`), and
`EEPlayer::DeleteQueuedUnits` (0055f947), at the end of every tick and player by player, takes
each queued unit out: its sight off when the player has line of sight (unit slot 9), the
player's slot 14 (the class's removal hooks and the path map's footprint, 00559db2), the list
heads and the bucket fixed, the unit's list node unlinked, slot 11, the count `+0x460` lowered,
the unit's slot 1 and its reference released. **The port**: `World::delete_queued` runs after
victory and marks every unit whose body is gone deleted; `World::player_unit_count` is the
count. A lookup by id still finds the unit **[gap]**.

**Cinematics and players [sure].** `StartCinematic` (005a1cda) unselects every player's units
but the world's (`EEPlayer::UnselectAll`, the empty selection copied to `+0x9bc`);
`EndCinematic` (005a18d0) moves every wonder's stamp (`+0x31c`, list `+0x900`) later by the
cinematic's length (`EEPlayer::ShiftUnitTimestamps_00554932`), so a cinematic does not count
toward a wonder victory **[likely: the amount is the length alone, without the three seconds
the delays get]**. The port: `World::unselect_all` and `World::shift_wonders`, from
`Triggers::start_cinematic` and `end_cinematic` (the latter also from Escape).

## 9. Shared sight, limited units, the population, and the player's other lists

Read from the `EEPlayer` rows of the sweep (`coverage/sweep.tsv`).

### 9.1 Shared sight between allies **[sure]**

Each player holds an ally list at `+0x888` and the shared line-of-sight flag `+0xb3f`
(`EEPlayer::InitializeState_00557182` sets it to 1; scenarios store it, step 14 of
`notes/scenario-players-format.md`, and the scenario editor's player panel sets it through
`FUN_0055bbed`, which withdraws the player's units' sight around the change). `EEPlayer::SeeTile`
(00559153) and `UnseeTile` (00555ef7) apply a tile's change to the player and, when its flag is
on, to each player in its list whose flag is on. `AddOwnSight` (00559241) does not share
**[likely: unit sight goes through `SeeTile`]**.

The list holds the players at peace with it both ways: `EEPPlayerHelper::Restore` (0053efc5)
fills it at load for every mutually non-hostile pair (`IsMutuallyNonHostile_00513b62`) whose
list owner has the flag, and `SetDiplomaticStanceToward` (0055b8e1) keeps it: making peace
when the other is at peace already withdraws both players' units' sight (unit slot 0x24),
appends each to the other's list, and restores it (slot 0xc); going to war from peace withdraws
both, erases each from the other's list (`RemoveFromList888_0055940d`) and restores. Stance 0 is
peace and 1 war (`notes/scenario-players-format.md` 11).

`AddSightSharer` (005545e3) and `RemoveSightSharer` (00559472) are not the ally sharing: called
on a player with another as the pushed argument (read from the disassembly), they withdraw the
sight of the player's buildings only (class slot 0x54), append the other to (or erase it from)
the player's list `+0x824`, and restore it. The sight stamp (`FUN_005ea210`) stamps a finished
living building's footprint, and only that, for each player in its owner's `+0x824` list, once
per entry (`RTSTile::See` 00519f4f from 005ea2fc to 005ea50e; its twin 005ef0e4 takes the same
back, 005ef1c7 on): the disk goes through `StampLineOfSight_005f8554` and `SeeTile`, which read
the allies' list and never this one. The callers: wonder power 5 (`FUN_005564fb`) calls it on every other present
player its owner's stance marks war (1), with the owner, and the loss (`FUN_005598d5`) removes
it from the same players; `SetDiplomaticStanceToward` (0055b8e1) on player `p` toward `o`,
both `+0x466`, calls `o.AddSightSharer(p)` per power-5 entry of `p` on going from peace to war
and `o.RemoveSightSharer(p)` on making peace. So the wonder's owner sees its enemies' buildings,
but nothing round them **[sure]** (the port lent the disk until battle 3 parted at tick 3953: a
gun was given an attack on a soldier beside his own tower, which the original refused as unseen,
`IsUnitVisibleToPlayer_00631b64` in 005de545).

**The port** (`game::sharing`): `World::sight_sharers` derives the list from the stances and
flags (the world's slot shares with nobody: it gives nothing, its units laying no sight with
its `+0x466` off, and what it might receive by `Restore`'s lists is read by nothing that
decides; see `game::sharing`), every sight stamp and restamp also
stamps the sharers, and `set_war` and `set_shared_sight` withdraw and restore the players
concerned (`World::resharing`) where the original does and nowhere else: a stance the other
player does not answer with peace moves no sight (0055b98f, 0055baab), or the other's buildings
alone when the one who sets it holds wonder power 5 (`World::relending`). It matters where nobody's
sharing changes, because a wonder is laid for every player and again for each one's allies of that
moment, so laying it again counts it anew. Until fleet 512 the port moved both players' whole
sight at every stance while anyone held power 5; from tick 11,771 its counters over their wonders
were too high, and at 28,784 a gun whose range passes its sight was ordered at a unit NeoEE's
player did not see. The port's flag setter also withdraws its sharers' units **[port]**. The flag is read from scenarios,
saved in the player's flags byte (bit 3, save version 64) and checksummed. The wonder power's
lending (`World::lent_sight`) is derived the same way from the stances and each player's count
of power-5 entries (`Powers::listed`, saved, version 97), and `relending` withdraws and restores
the lender's buildings around its changes. A stance change in play touching the world's slot, whose sight is off
(`+0x466`), takes none of these steps and restamps no wonder (`World::change_stance`,
`World::set_war_unseen`); a scenario's starting stances (`World::set_war`) still reshare.
The per-player object memory (`FUN_0040e41e`, `FUN_0040e85e`) is `game::remembered`'s and
`game::fog_images`'.

### 9.2 Limited units **[sure]**

A class of unit kind 27 (`dbobjects` 0x224, class `+0x4cc`) is limited. `EEPlayer` keeps the
living ones at `+0xb24` and those in production at `+0xb28`; `RecountLimitedUnits_0055cc03`
recounts both (a building's current item `+0x25c` and its queue `+0x4c`), and
`GetLimitedUnitCount` (00555e93, slot 20) returns either or both by two flags.
`StartTrainingOrResearch_005e8908` queues a limited unit only while both together are below
`+0xae8`, which `InitializeState_00557182` sets to 1 and nothing else was found to write, unless
the options flag `+0x409` (`DAT_00918819`) is set: the game was set up from a scenario's file,
over a network or in a campaign, or is a saved game of one (`EEGameStateLoader::SetUpGame`
0052599b sets it itself at 00525f8d and 00525faa, whatever the header holds) **[sure]**. The
port's `World::scenario_game` (`crates/game/src/scenario_game.rs`) lists everything that reads it.
`CanBuildTech` (0055574d) makes the same test by its mode argument: 3 both counts, 1 production,
2 the living (the start of production, `FUN_005ef9ff`). **The port**: `World::limited_units`
counts afresh, and `World::order_train` refuses a limited unit at the limit of 1; production's
start asks mode 2 (§9.8). The kept count and the fresh one agree: `SetCurrentProduction` (005f077c)
lowers `+0xb28` for the item it replaces, and a cancelled item in production is taken off twice
(`CancelCurrentProduction` 005ef6a7 lowers it too), but both stop at 0 and the limit is 1. Its
messages 0x40a and 0x40b (004ceea3, 004ceed9) only have the pre-loading thread
(`EEDataPreLoading::LoadTechnologyMedia` 004ceb47) fetch and drop the item's media **[sure]**. The flag is not ported.

### 9.3 The population's held units **[sure]**

`CountPopulationAndKeepAliveUnits` (005554fb) leaves out only a unit whose holder `+0x1d8` is
of unit class 29, a fortress (`dbobjects` `fits_fortress` passengers enter it). **The port**
(`World::population_used`): a held unit counts unless it is carried in a fortress, so
passengers and parked airplanes now count, as they do in the original.

### 9.4 A converted class's upgrade queue **[sure]**

The map at `+0x920` is the per-class upgrade queue (key class, `+0x10` the head's time, `+0x18`
the queued stats), read by `CanBuyUpgrade_00555575` and `CountUpgradeLevel_00556b41` and run by
`UpdateUpkeep` (0055c802); it is not a class redirect. `TechEffectConvertUnits` (005ba59d), when
the player has any unit of the old class in its list, calls `RedirectUnitClass_00555e0b`, which
copies the old class's entry over the new class's and erases the old (`FUN_00555c1a`, also
called by the max-out cheat `MaxOutAllUpgrades_00520e8a`). **The port**:
`World::redirect_upgrades` and `World::clear_upgrades`, from `convert_units`.

### 9.5 Corrections and what is left

- **0049e158 is the herd's update [sure].** Its `this` is an `EEHerd` (0xfc bytes, built by
  `EEHerd::EEHerd_0049c73c`), not a player: `UpdateUpkeep` walks the player's herd list `+0x7e0`
  back to front and calls it for each herd due (`+0xd4`) and active (`+0xf9`). It grows each
  young animal (`FUN_0049df8a`: the size factor `+0x240` toward 1, its next stamp `+0x314`, and
  past a threshold releases it from its mother `+0x1e4`), then runs the herd's mode
  (`+0xc4`: 0, 2, 3, 4, 7, 9, 10; `FUN_0049f5ef` and its siblings) and sets the next due time.
  A herd in mode 11 is killed (`KillHerdUnits`). **[gap]** Herds are not ported.
- **Stranded units [sure].** `AddStrandedUnit` (00554e1c) is
  called while a game loads: by `EEComplexUnit::ResolveReferences` (005e6024) for a held unit
  whose holder exists but cannot hold it (transport capacity `+0x54c` below 1, or
  `FUN_0044e4e0` false for both the unit and `+0x24`), or whose reference `+0x1e0` no longer
  exists; and by the computer player's slot 8 (0043d8ed) for on-map units whose tile (`+0x14`) is
  of class 9, a cliff, not of class 0xdf and with none of `+0x5d4 & 5` (flies, on
  water), `+0x620` (a projectile), `+0x5df` (passes cliffs). After every player is set up,
  `KillStrandedUnits` (00557585) kills each (unit slot 0x60) and queues it for delete.
  `FUN_0044e4e0` is a find over the holder's occupant list (`+0x70`), which is the third id list
  of `EEComplexUnit::Restore` step 1 (the disassembly at 005e511d loads it into `+0x6c`); `+0x24`
  is tested the same way **[gap: what it names]**. **The port** (`original::kill_stranded`): the
  scenario reader keeps each complex unit's holder (`+0x1d8`), its `+0x1e0` word and where its
  occupant list lies (`scenario::players::Links`); after the players are set up the loader kills,
  player by player and last first, every unit whose holder exists but has no transport room or
  does not list it, and every one whose `+0x1e0` names a missing unit, without a body or a
  statistic **[sure]**. In the user's campaigns 190 units name a holder, every holder lists its
  occupant, and none is stranded. The computer player's cliff strandings are ported since 2026-12-14
  (`original::strand_on_cliffs`, killed before the player's held strandings, since they are added
  last). The kill is the last act of the set-up in both (since 2026-12-23 in the port): in
  `EEWorld::SetUpGame` (0052e7c8) the paths that waited are asked again (004a3136), the computer
  players restart (slot 55) and the lost patrols find their towns (0055c631) before 00557585 runs,
  so a stranded unit still asks for its path, and the search it leaves waiting widens the next
  unit's bounded one. The computer players sit by then, so a stranded unit's attack goals lower their targets'
  crowding as it dies (`World::strand_loaded`; the port seats them later, and without it a NeoEE
  autosave parted 301 ticks after its load), and a stranded soldier leaves its computer player's pool,
  requests and groups, since `SetUpGame` raises `+0xba3` for these kills and the combat hook runs under it
  (`notes/computer_players.md` 1.6). The walk asks nothing of the hit points, so a body on a cliff
  is queued for delete too (`QueueUnitForDelete` 0055fd76): it takes its turn in the first tick and goes at
  its end, not once it has rotted **[sure: read; no save at hand has one]**. With the kill first, a NeoEE save (deathmatch 166, two horsemen and an
  elephant on cliffs) parted 23 ticks after its load. Settled from the code and the user's files: every term of 0043d8ed's test reads as
  above (`+0x5df` is the class-9 byte of the passability table `+0x5d6`, `dbobjects` 0x2e7;
  `+0x5d4 & 5` flies or sails; `+0x620` the projectile classes; 0xdf the path point), and `+0x14`
  is the tile at `+0x1c`/`+0x20`, the footprint's low corner, refreshed by `CreatePlayers`
  (`FUN_00628f47`) just before. The tile classes are not saved (`RTSTile::Save` writes the lowest
  corner and the visibility words; `FUN_00519ef5` prints the class as runtime state): every load
  derives them by `EEMap::Restore`'s repaint and the cliff painter, whose two passes the port
  follows (read again at 00512fb0..0051357b: pass two's class call is on the tile, `ECX` from
  0051338f), and whose painted terrain equals every campaign file's tile for tile. Of the units on
  class 9 in the user's original autosaves (80 of 2,561 land units in one), most stand on tiles
  that pass two makes cliffs (a corner relief of 0.44, under the 0.61 of a face), painted cliff
  terrain around real faces. A random map's play classified its tiles otherwise (the generator's
  own painter runs, `notes/random_maps.md`, stages 11 and 15), so its units stood there legally,
  and only a load turns those tiles to class 9; the original then strands a computer player's
  units on them as the port now does: 1,057 in the user's 89 files, walls and a few gates of
  computer players in thirteen campaign scenarios among them. The parity scenarios have no cliff.
  The port's own saves carry the units as they were and run no stranding. The
  survivors then go aboard (`game::carried_load`): each holder with room hands its listed units,
  in list order, to `Ferry::Carried` with their place (`Unit::boarded`) and its position, as
  `ResolveReferences` points `+0x1d8` at it; before, the port held them with no link, so a
  loaded transport carried nobody and an airport parked no airplane.
- **`+0xb18` counts Citizen producers [sure], not casters.** See 9.6, where it is ported.
- **The busy flag and the idle hook [sure for the code, gap in the port; rechecked].** `EEPlayer::virtual_19`
  (005553de) sets the unit's `+0x341`, which the computer player's managers read as "taken"
  (part-006 to part-014); `OnUnitCreated` (0055c567, slot 50, from Idle's entry) clears it and,
  when the unit's goal queue is short and it has no `+0x68`, tells its active group `+0x1c8`.
  The port's computer players keep their own assignment, so neither is ported.
- **The owned-unit list `+0x898` [gap].** `FUN_0055495e` appends an owned unit once (with a
  reference) for the idle patrol grouping of the unit upkeep; `FUN_00555c9f` empties it. The
  grouping is not ported, so neither is the list.
- **`AddUnit` and `OnUnitGained` (00555ce7) [gap]:** the node flag `+6`, the tech tree's notice
  of a finished object, the units-by-kind statistic (rows 13 to 15, which need the class family
  `+0x4c4` and the active list's state `FUN_00546478`), `+0xb0c` (class `+0x594`, derived, §16), the wonder
  notice to the other players (slot 0xd4; a computer's `EEComputerPlayer` slot 53, 0043ff5f, runs
  its combat manager's `RespondToWonder_00472bc1`, which defends its own or an ally's wonder
  and attacks an enemy's, `notes/computer_players.md` 5.1.1; ported, `computer::wonder_response`,
  the rest **[gap]**). The footprint
  displacement (`FUN_0055b4ad`) is ported (9.10). The
  wall list (`FUN_00559fa6`, the repair sites) is ported: `notes/citizens.md` 6.7,
  `game::repair_sites`.

### 9.6 Town centres, the units by kind, and what keeps a player in

**Citizen producers [sure].** `AddUnit` (005549d1) counts at `+0xb18` every unit whose class is
a producer of the Citizen tech (1074; `UnitMayCast_005befcb` is a find in the node's producer
list), foundations included, and `OnUnitKilled` (0055c397) uncounts it; a conversion and an
upgrade replace the unit (`ReplaceUnitForNewOwner_0062f2e5`, then a kill), so the count is the
living producers. In the user's data the producers are the Town Center (35), the Capitol (41)
and object 721; the Settlement (43) is not one. The first producer sets the Capitol's node
(1053) `+0x1d` to 0 and the Settlement's (1028) to 1; losing the last sets them back, and
`EEPlayer::Load` sets both from the count. A node starts with `+0x1d` = 1
(`EETechTreeNode_005be782`). Three readers: the command panel offers a tech only while `+0x1d`
is set (`notes/command_panel.md` 2.1); `EEMBuildUnit::Execute` (004b3d85) lays no building of a
producer class while `+0xb18` is not 0; and `EEMKillUnit::Execute` (004b7ed0, through
`FUN_005ec2c3`) does not delete a finished producer when `+0xb18` is 1 **[gap: the same test
first needs the unit's byte `+0x334`, not traced]**. **The port**: `World::citizen_producers`
counts afresh, `World::town_tech_open` gives the two flags from it (**[port]**: a fresh tree
with no producer yet has both open, as every node starts open, which the port does not keep
apart; it shows only in the panel), the player's Build command (`World::command_build`) and Delete follow the two rules, and
the panel hides a closed tech. The computer players lay foundations directly (`FUN_0062ef8a`),
so their builds skip the test.

**Units by kind [sure for the rule, likely for conversions].** `FUN_0055dd66` gives a unit's row:
none for unit classes 0 and 1, family 17 and object 0xdf; 14 for unit classes 6 and 22
(citizens, fishing boats); 15 for family 8; 13 for the rest that move (the owner's maximum
velocity, `stats+0xac`, above 0) unless of unit class 9, 11, 12 or 20. `AddUnit` raises it
unless the unit is the new half of a same-owner swap (`FUN_00546478` state 3, an upgrade).
Lowered by: a counted kill (`EEComplexUnit::Kill` 005ed43f with its first flag and the unit not
a part, `+0x1cc`; a delete is one), garrisoning (`GarrisonUnit_005e8830`), a sinking transport's
passengers (`KillOccupants_005eb000`), and conversion: `ChangeUnitOwner_00638670` lowers the old
owner's row and raises the new owner's (read from the disassembly at 00638883: the statistics
are `[old unit+0x18]+0x4a8` and the new owner's), while the new unit's `AddUnit` has raised it
already, so a conversion counts twice for the converter **[likely]**. **The port**
(`World::kind_row`, `count_kind`, `uncount_kind`): as read; upgrades in place change nothing.
Deletes now count as losses (rows 1 and 4).

**Keep-alive [sure].** `+0xb14` (005554fb) counts living units of a keeping class with
`+0x1cc` = 0 that are finished if built (class slot 0x54 and `+0x340`). A transported or parked
unit has its holder at `+0x1d8`, not `+0x1cc`, so it keeps its player in; a foundation does
not. That count is made only as a file loads (section 1); in play the word runs:
`AddUnit` (005549d1, at 00554aab..00554ad2) adds a keeping unit that is no building and no part
of another, `OnUnitGained` (00555ce7, at 00555d66..00555d87, reached through
`SetConstructionFinished_005eff65` as a site is finished or a unit made or rebuilt finished is
gained) adds a keeping building that is no part of another, and `OnUnitKilled` (0055c397, at
0055c3d6..0055c404) takes one off for a keeping unit no part of another, a building only when
finished. So a unit killed in the tick it was made (before its `AddUnit` at the tick's end) is
taken off at once, and added back at the tick's end, since `AddUnit` (00554aab..00554ad2) asks
nothing of its hit points: a dead unit still pending is added. **The port** (`game::keep_alive`, `World::keepers`) keeps the same
running count, counted afresh as a file loads (`game::original`) and kept in its own saves.

**Limited units at production start [sure].** `StartNextProduction` (005ef9ff) re-checks the
front item through `CanBuildTech` mode 2: a limited unit starts only while the living ones are
under the limit, else it waits unstarted (no refund). The population part of the same check is
§9.8's.

**A finished unit researches its tech [sure].** `AddUnit` also sets the node's byte `+6`
(`FUN_005bc927`), and when the unit is finished (`+0x340`) and players exist (`DAT_009183cc`)
calls the tree's slot 4 (`EETechTree::ResearchTech` 005bc4b6, at `player+0x9d4`, read from the
disassembly at 00554a5c) with the class's tech: the node is researched once, its research event
runs and a counting tech counts toward the next epoch. 354 of the 382 object techs have an event
or count. The timing is settled: `EEComplexUnit::Reset` (005ecd26), which `Initialize_005ed24b`
runs for every new complex unit, sets `+0x340` to 1, and `CreateUnit` (0061eb9d) only queues the
unit for the world (`QueueUnitForWorldAdd_0053b8e7`), so `AddUnit` runs later on a finished unit
unless the builder cleared the byte for a foundation first. Units trained, placed by a scenario
or a trigger, and converted all research their class's tech. A building raised from a
foundation researches it when it is finished, not through `AddUnit` (`SetConstructionFinished_005eff65`
calls `OnUnitGained`, which researches nothing) but in its builder's condition
`BuildingRepaired` (0060bd19), which calls the builder's owner's slot 4 with the site class's
tech just before (`notes/citizens.md` 5.4) **[sure]**. A unit built anew for an owner change, a
full garrison's upgrade or tech effect kind 19 (`ReplaceUnitForNewOwner_0062f2e5`) goes through
`AddUnit` too. **The port** (`World::research_added`, from `spawn_as`; foundations through
`World::spawn_foundation`, finished by `World::finish_construction`; `set_owner`,
`upgrade_garrison` and `convert_units` for the rebuilt units): as read. A unit made, rebuilt
or converted while a tick runs waits for the tick's end, where `AddPendingUnits` (0055f8bb)
runs each player's `AddUnit` in index order, listing the unit first (`FUN_0055f8fb`) and then
researching (`World::defer_added_research`, `World::list_pending`; 2026-12-03, before which the
port researched at once, ahead of that tick's computer players and triggers). The node byte `+6` is not kept: no reader was traced
**[gap]**.

**Readings corrected here.** The earlier sweep read `FUN_00546478` as the active list's state;
it is the physics' pending unit swaps (`+0xec`, `QueueUnitSwap` 0054770c): 1 or 2 for the old
unit of a pair, 3 or 4 for the new, plus one when the owners differ. And `+0xb18`'s toggles do
not gate placement through `+0x1d`: placement reads `+0xb18` itself.

### 9.7 The wonders' powers **[sure unless marked]**

A wonder's class names a power (`dbobjects+0x34c`, class `+0x5b4`) and, for two powers, a unit
set (`+0x350`, class `+0x5b8`, the field healers use for their healable set).
`EEPlayer::OnUnitGained` (00555ce7) calls `RegisterGainedUnit` (0055542d) for a unit whose class's
tech is of category 4 (a wonder); besides the stamp and statistic 16, it counts the player's
wonders by class (a map at `player+0x7fc`), and the first of a class calls `FUN_005564fb`, which
records the power in a list (`player+0x8ec`) and grants it. `UnregisterLostUnit` (00559fb9)
counts down, and at 0 calls `FUN_005598d5`, which erases the power from the list and undoes it.
In the user's data:

| Power | Wonder | Grant | Loss |
| --- | --- | --- | --- |
| 1 | Tower of Babylon | `+0xb3d` set: conversions spread (`notes/combat.md` 4.2) | cleared |
| 2 | Ishtar Gates (set 101) | each class of the set in the player's stats list (`+0x878`): `ApplyCivilizationHitPoints_00638c1b(stats, class, (f + 1) × row 50, player)`, `f` the variant's factor for the class (`FUN_0040f834`), row 50's float 2.0 | the same with the value negated |
| 3 | both Lighthouses | recorded only; the sight stamps read it (`FUN_005ea210`, `FUN_005ef0e4`: every water tile within `dbworld` row 74's radius, `game::sight`) | erased |
| 4 | Coliseum | `FUN_00530d4b` (withdraw the team bonus), 4 added to the list, then `ApplyTeamPopulationBonus` 0052d3fe (§10.4) | the same, 4 erased |
| 5 | Library of Alexandria, the radar wonder | `o.AddSightSharer(owner)` (005545e3) for every other present player `o` its owner is at war with (`+0x9e4 + 4·o`): the owner sees what `o`'s buildings see (§9.1) | `RemoveSightSharer` |
| 6 | Temple of Zeus (set 54) | `+0xb42` set, the countdown `+0xa40` 10 000.0 (`DAT_0082d128`), the set `+0x9c8` | `+0xb42` and the set cleared |

`ApplyCivilizationHitPoints` with a class base `b` above 0 and the current maximum `m`: the ratio
`(b × v + m) / m` stored as a float, the maximum `max(1, ROUND(float(b × v) + m))`, and, unless
`DAT_00918e98` is set, each of the player's living units of the class that is not a foundation
waiting to begin (unit slot 22) gets `max(1, ROUND(hp × ratio))` (00638cbf).

Healing (`EEPlayer::UpdateUpkeep` 0055c802, last, read from the disassembly at 0055ca8d): with
`+0xb42` set, `t = +0xa40 − elapsed`; above 0 it is stored; otherwise every unit in the player's
list (`+0x450`) of the set with hit points gets `min(max, hp + p)` (`FUN_00616f30`), where
`p = row 37 + floor((epoch / row 52) × row 51 × row 37)` (`fild`, `fmul`, `fimul`,
`FUN_0053ba92`; the epoch the tech tree's `+0x4e4`; rows 37, 52 integers 9 and 1, row 51's float
0.5), and the countdown restarts at 10 000. No draws.

The port (`game::wonders`): powers 1, 2, 4, 5 and 6, granted as the owner gains the
wonder (`World::register_wonder`: the stamp, statistic 16 and the notice too, before the
footprint is cleared) and taken back as it dies. A wonder given away is registered by its new
owner before the old one unregisters it, as `ChangeUnitOwner_00638670` gains the new unit and
then kills the old. **[gap]** a trigger that un-finishes a listed wonder and finishes it again
would register it twice in the original; power 3 is read by the
sight stamps (`FUN_005ea210`, `FUN_005ef0e4`; `World::lighthouse_sight` in `game::sight`). Power 4 withdraws
the team bonus, counts the entry and applies it again (`game::team_bonus`), and power 5 lends
the enemies' buildings' sight (§9.1). Each player's entries of powers 3 to 5 are counted
(`Powers::listed`, version 97); the count by class is derived from
the stamped wonders. Each player's spread flag, healing set and countdown are saved (version
89) and checksummed. Power 2's factor is the variant's (`FUN_0040f834`: the first of the ten
pairs whose set, a position above 0, holds the class, else 0): `fld f`, `fadd` 1.0
(`DAT_008254dc`), `fmul` row 50, stored as a float (00556772); the loss passes the same value
negated. The pairs are read into `Variant::unit_set_factors` and `unit_sets` (saved, version 97).
### 9.8 `CanBuildTech`, the population allowance and the finished unit's test **[sure]**

Read with the disassembly (0055574d to 00555954, 004a0230, 00431401, 00624f1b to 00624f54).
`EEPlayer::CanBuildTech(tech, producer, count, afford, mode, message)` (slot 21):

1. The node exists and is available (node slot 1).
2. A tech that makes a unit (`tech+0x7c`) of a class taking population (`+0x558`, through class
   slot 27): `+0xb10` plus the class's population must not exceed **slot 30**`(class)` plus
   **slot 31**`(0)`, else message 0x274b. When `+0xb10` is slot 31 less one the same three calls
   are made again and compared the same way, which changes nothing.
3. Reached only when step 2 passed or did not apply: a class of unit kind 27 (limited), unless
   `+0x409` (`DAT_00918819`), by mode (§9.2), against `+0xae8`; else 23000.
4. With `afford`: `CheckCanAfford` (slot 32, 00557115: `CanAfford` 00556faa, `count` times the
   node's price at the producer through slot 27, slots 2 to 6), else 0x274d, or 0x273a for a
   unit's tech.
5. The answer is then whether the tech's producer list (`tech+0x10`, `FUN_00487268`) is not
   empty. The loop that follows (over the producers' own nodes' byte `+4`) runs only while the
   answer is false (00555901: `seta bl` on the count; 0055590d: `jne` out on `bl`), and the
   count is then 0, so it never runs. The earlier reading of a "fallback scan" was this loop.

**Slot 30** is `EEPlayer`'s and `EEHumanPlayer`'s 004a0230 (`push 1; pop eax; ret 4`): every
class may take **one more than the cap**. `EEComputerPlayer`'s 00431401 gives 50 for classes 0x20
(Citizen) and 0x1e0 (Female Citizen) when its civilization manager's `+0x50` (the Settlement
held) or `+0x68` (the Capitol upgrade's timer, armed at its first update with the Build toggle)
is not 0, and 1 otherwise. **Slot 31** is `GetPopulationCap` (00556ebc) for both; a computer's
(004311b9) is its population target `+0xccc` unless Ignore (`+0xf02`) is on.

**Who asks.** `StartTrainingOrResearch_005e8908`, which every queueing command runs
(`EEMResearchTechnology::Execute` 004bbe02, the computer's `TrainRequest`), asks only the price
(slot 32), the node's `+0x1d` and the limited units, never the population. The interface asks
`CanBuildTech` before it sends (the panel's click, mode 3 with the price; `EEABuild::BuildGate`
004018c7: producer 0x20, count 1, price, mode 3). `StartNextProduction` (005ef9ff) asks it in
mode 2 without the price, for the front item, and waits when it answers no. The finished unit
(`FUN_00624df8`, for a class that is not a building) is placed only when
`CountPopulation(1, 0)` plus its population is within slot 30 plus slot 31, else it retries in
5000 ms. `CountPopulation(a, b)` (00556e11) is `+0xb10`, plus with `a` the units on the
player's pending vector (`+0x14`, made or rebuilt this tick and not yet added; a rebuilt unit's old
one is off `+0xb10` at once), plus with `b` the units
held in fortresses; `+0xb10` is recounted by slot 2 (005554fb, section 1; `EEPlayer::Update`
0055a091 is slot 8, the pass after a load), raised by `AddUnit` (005549d1) and lowered by `OnUnitKilled` (0055c397).

The recount asks for hit points and `AddUnit` does not **[sure]**: a unit that a change of owner left
standing with none (`game::unit_copy`) counts in play and is left out from a load on, for good, since
no kill touches it at 0 (005ed46b). One deleted at 0 (`KillStrandedUnits`, a herd gone off the map) tells
no `OnUnitKilled`, so it stays counted until a load. The port counts the living afresh and keeps the
difference (`World::recount_population`), in its own saves too.

`+0xb10` is a signed word that nothing holds at 0 **[sure]**. 0055c397 subtracts whatever is there, so
one left out at a load, given hit points and then killed leaves it below; and a unit rebuilt aboard a
Fortress takes its old self's place without the Fortress being told (`CopyFrom` 005e979b, 005f09bb),
whose kill then takes off what the Fortress had off already, until `AddUnit` adds the new one. Where the
two classes take different populations (one upgrade does, class 142 to 91) the word stays off by the
difference until a load (`World::fortress_passenger_rebuilt`). `CanBuildTech`
(0055574d), the finished unit's test, a Fortress letting one out (00601e40), the largest person's
population (0042f7a5) and the personnel's update (00482e8a) compare it signed; the unit manager's "fewer
citizens than others" (00490ad6) compares it unsigned; `AddChecksum` (005568b6) and `Save` (0055aaa8)
take the word as it is.

**The port** (`game::can_build`): `World::can_build_tech` and `build_terms` (from step 2),
`population_allowance` (slot 30; a computer's from its upgrades, `computer::Upgrades`),
`population_added` (`+0xb10`: the population counted afresh less the units waiting for the
tick's end, `crate::active`) and `finished_unit_fits`. `World::order_train` no longer asks the
population; `World::produce` asks `build_terms` in mode 2 as the front unit starts and
`finished_unit_fits` as it is finished; `World::may_send_gate` asks `can_build_tech`; the app's
panel refuses a unit the population or the limited units have no room for, with the message.
Trigger attribute 7 is `CountPopulation(0, 0)` (`GetPlayerAttribute_005aacc4`), now the added
units' population rather than their number. The options flag `+0x409` is not
the "Record Game" setting, which is the options' `+0x405` (`notes/recorded_games.md` 2), but a
scenario's game (§9.2); the lobby never sends it, since each peer's set-up sets it.
`StartNextProduction`'s other tests are ported (`game::production_start`): a front item whose
node is no longer available is dropped, refunded in full (slot 17 with 1.0) only while an item
is left behind it, so the last one dropped from the queue it empties is not refunded; and a
unit of an air traffic kind (`class+0x28`, not unit class 21) starts only while its population
fits its owner's control of that kind (`ATC+0x18 − ATC+0x1c`), else it waits. A dropped item
is refunded at the record's costs, as every price is (`Tech::costs_at`, `notes/economy.md` 4.4). The price
`CanBuildTech` asks is the one at its producer argument (`CheckCanAfford` 00557115 passes it to
`CanAfford` 00556faa, which asks node slot 3, `GetCost(slot, producer, 1.0)`): the panel's square
passes its building's object (`class+0x4b8`, stored at the button's `+0x130` by `FUN_006585bf`) in
its availability (`CopyData` 00657893, count 1, no message) and its click (`ButtonUp` 006573d3,
count 1, or 5 with Shift), and `FormatCost` (005be9f9) shows the square's price at the same
producer (`GetHelpString` 00657ba4); `BuildGate` passes the Citizen. The port's
`World::can_build_tech` takes the producer, and the app's panel, its refusal text and its help
string pass the panel unit's class. Short of the whole price, `CheckCanAfford` falls back on the
alternative payment (`CanAffordCostEntry` 00556ed1, ported as `World::affords_otherwise`): with
the record's `+0xc0` (node `+0x38`, a resource type, also `GetCost`'s type 7) and `+0xc8` (node
`+0x70`, a required value) both set, one resource covering its own price `count` times (the
alternative type first unless it is 1, then types 2 to 6, the first that covers ending the walk)
and the player's statistic row `+0xc4` (node `+0x3c`, `GetLastValue` 0055dcd3) at the required
value or above, unsigned, pay. Every shipped record leaves `+0xc8` at 0 (the epochs' `+0xc0` is
4), so it never pays with the shipped data. `PayCost` (0055be2c, slot 45, read with the
disassembly) asks the same test first, with a count of 1, even when the whole price is held:
when it allows, one resource is paid through the cost hook, for type 1 the first of types 2 to 6
whose stockpile is at or below its price (`jle` at 0055be95, so the stockpile can fall below 0;
with none, nothing), else the alternative type's, and the statistic row is lowered by the
required value (`Lower` 0055db8e); otherwise each of the five resources is paid. The port:
`World::pay_tech`, for production, research, foundations, farms, wall pieces and the computer's
shore builds.

### 9.9 `SelectUnit` in the interface **[sure]**

`EEPlayer::SelectUnit` (0055b2e2, `notes/network_messages.md` 3.3.3) decides between selecting a
unit and looking at it. Read again for the interface: another player's or the world's unit with
hit points passes the fog test (`HasEntryForPlayerAndId_0040e1b5` over the doppelgangers on its
tile `+0x14`) unless its click flag is clear, the player sees everything (`+0x465`, step 4 of
§12) or the unit is its own; `AddUnitToSelection` (00554e85) then makes another's unit the viewed
one; and when the unit is the player's or the world's (number `+0x45c` 0) and sound is on
(`DAT_00918e9e`), the class's selection sound plays, `sound_3` and `sound_4` in turn
(`FUN_006278dc(-1)`, the toggle `DAT_009424bc`), at the unit for the local player
(`FUN_0053bb1d`). A unit failing that path (no hit points, or imaged) is looked at only with a
resource left (`+0x40` at least 1), not object 0x2a and no fog image, and silently.

**The port** (the app's `select::viewable` with `Selection::remember`, and
`game_sounds::Live::person`): a click asks the memory of the person's fog images
(`game::remembered`) as the original asks its doppelgangers; a resource needs an amount and is
never object 0x2a; a look at the world's unit with hit points (an animal) plays its selection sound, a
look at another player's or at a resource is silent. The viewed unit is `Selection::inspected`,
which the app also tells the simulation (§19).

### 9.10 The units a gained building pushes off its footprint **[sure unless marked]**

`ClearUnitsFromBuildingFootprint_0055b4ad`, from `OnUnitGained` (00555ce7, player slot 26),
which `SetConstructionFinished_005eff65` calls for a unit newly finished: every building (its
`InitializeUnit`, 0060135e and 00601eec, makes it unfinished) as citizens finish it, and as a
trigger, the editor, a conversion, the storm, the volcano or the random map's start make it
finished. Read with the disassembly (0055b4ad to 0055b8b8):

1. Nothing for a class of unit set 76 ("Units that aren't evicted": 366, 42, 359).
2. The units on the footprint (`EEGetUnitsInRectangle` 0063617e from the corner `+0x1c, +0x20`
   to the corner plus `+0x58c` less one): tiles x outer, y inner, read from the last back, each
   tile's list newest first (`CollectUnitsOnTiles_00635861`), sorted by unit id, **highest
   first**, and made unique once a unit wider than a tile is among them
   (`VectorSortUniqueErase_Ptr4_0063964f`: `ja` on `+0x24` at 0063c871, `jbe` over the move at 0063c97b and 0063ca6a, where
   the region searches' 00411bd1 has `jb`). Corrected 2026-12-22: the port sorted lowest first,
   and with one free tile beside a finished site moved the older of two citizens, where the
   emulated NeoEE moved the newer.
3. Each complex unit but the building, with hit points, whose unit class may be moved
   (`CanBeMovedOffFootprint_0062a829`: 4 to 8, 13 to 18, 21 to 23, 26 to 28, 30 and up, and 1
   when the class's `+0x430` is not 0):
   - with a waypoint, drops the front one and then every front one whose point lies in the
     footprint's rectangle (`GERectangle::Contains`, inclusive, corner to corner plus size less
     one, so the last row's and column's centres are outside), and is put on the first outside
     (`GETransformation::SetPosition`, `CommitTransformation_005f043b`), walking on; on a new
     tile the commit takes a flier's cruise altitude afresh toward that waypoint. Corrected
     2026-12-22: the port did so for helicopters alone, and an eagle a finished building pushed
     off flew 0.027 lower than NeoEE's (mixed game 1103, tick 4831);
   - otherwise, or with none left, the ring round the footprint (`EEGetBlockRing` 00630c57,
     corners subject to the wall test) is sorted by the library sort on squared distance to the
     tile `(x + size − 1, y)`, and every tile in turn that is on the map, holds no object and
     that the unit may stand on (`IsTilePassableForUnit_0062c7c8`) takes it: put on the tile's
     centre at the ground's height, committed, stopped (`StopMoving` 005e9770) and set Idle
     (`SetAction(5000)`, class slot 29). The loop has no exit (0055b885), so the unit ends on
     the last such tile, the farthest from that corner.

**The port** (`game::eviction`, from `World::finish_construction` and each runway piece it
finishes). The other callers of `SetConstructionFinished(1, ..)` evict through
`World::gain_finished`, which walks the chain (`+0x1d0`) as the original's loop does: a
trigger's created units (`CreateObjectUnits_005acd49`, `triggers::effects::make`), the hurricane's
storm (`SpawnStormUnit_004aad83`), the editor's placement (`EESEAPlaceUnit::Execute` 005994ef)
and walls (`EEBuildWall_00629ddb`), the random map's start (`PlaceStartingUnitsAndWalls_0066b921`,
`PlaceWall_0066c8ea`; the app's skirmish and editor, `cargo randommap`), and a unit built anew
by `ReplaceUnitForNewOwner_0062f2e5` when the old one was finished (it calls `(0, 0, 1)` then
`(1, 0, 1)`): an owner change (`World::set_owner`), a priest's conversion (`World::convert`), tech
effect 19 (`convert_units`, the head alone: a gate's parts are linked after), a full garrison's
upgrade and each rebuilt gate part. Trigger attribute 16 (the finished byte) calls
`(value != 0, 1, 1)` with the raw value whatever the operation (`SetUnitAttribute_005b8823`, for
a complex unit): a site is finished as citizens finish one, its footprint cleared, and a value of
0 makes any part a site again, the byte alone (`game::construction_finished`). A flier
is put at the same heights: the ground's (`GetMeshZ`) when it stood, its waypoint's when it was on
its way, and climbs again only as it next flies (2026-12-22; the port kept its altitude, and in
the emulated NeoEE's game 98003 a balloon moved off a site was at 0.077 where the port's was at
2.96, its steps parting from tick 2,456).

### 9.11 The towns' list **[sure unless marked]**

Read in the decompilation and checked in the disassembly where marked: `AddBuildingToTowns_00554f11`,
`EETown` (004a67a5 to 004a7295), `RemoveBuildingFromTowns_00559eca`, `EEPlayer::AssignTowns`
(0055618a), `RestartTowns` (00559117), `EEPlayer::Update` (0055a091), `OnUnitGained` (00555ce7),
`OnUnitKilled` (0055c397), and `U2DSparseArrayPointContainer` (`Low-Level Engine.dll` 1005fb44
to 1006039d). Ported in `game::town_list`; `notes/computer_players.md` 5.4.2 has the first reading.

- **The keeper of a merge** **[sure, disassembled at 005550d4]**: the accepting towns are
  pushed while the player's towns are walked from the back, so the list's back
  (`FUN_0055ce7d`: `end − 4`) is the earliest accepting town; the scan then goes from the
  list's second last entry down, taking a town only with strictly more points (`+0x1c`, the
  sparse set's count, not the building count). So the most tiles win and a tie goes to the
  earliest town. (The earlier stand-ins gave the tie to the later town and counted buildings.)
- **A merged town** is merged into the keeper in the accepting list's order from its back
  (towns in list order), then taken off the continent manager (`RemoveArea`), the id map
  (`+0x808`, `FUN_0055d891`) and the vector; its group's points are killed and queued for
  delete, and once the keeper has taken the building (and so synced its group), every unit of
  the player (`+0x450`) whose current goal (`+0x1f0`, cast to `EEUGPatrol`) holds one of the
  deleted groups (`+0x20`) gets the keeper's (`AssignCountedReferenceAt20_0055d8e5`), when
  the keeper has one. The port's patrol goals hold a copy of a town's group in a slot of
  `patrol::Patrols`; every sync now carries each copy whose points stand on the town's tiles
  (with the tile dropped, or the merged towns' tiles) to the town's group as it stands
  (`World::follow_town_group`), each goal keeping its point by tile. A goal whose
  point is gone still holds it and walks to it (`+0x24`, a counted reference), through any more
  syncs; only when it asks for the next point (`EnterAction` 0061573b) does `IndexOfPoint`
  (005527ca → `FUN_005526e3`) start from the group's nearest to the lost one's tile
  (`Target::Patrol`'s `lost`; seen in NeoEE, hunt seed 84002: three syncs in tick 5108, the
  nearest asked for at 5167). The lost point keeps the height it was made at, as every point
  does (`patrol::LostPoint`). So a merged town's units
  patrol the keeper's group **[port: queued patrol goals follow too, where the original's keep
  the emptied group; a hull of more than 16 vertices, past a port group's room, keeps the
  copy]**.
- **The array of the set** **[sure]**: `Insert` grows the column array to the left or right
  (`ExpandArrayForPoint` 1005fe9c), but returns without inserting a point left of the array
  whose x is below 1; `Remove` frees an emptied column's list but keeps the array; `Create`
  (from `EEAIArea::AddPoint` 00411242, the town's slot 2, which `AddTile` calls whenever the
  hull changes) sizes it to the points exactly. `Merge` inserts the other town's points without
  `Create`, so after a merge the array, and the draw over it (`GetRandomPoint` 100601c4), spans
  the union, and the kept hull is the keeper's old one until a tile outside it or on a vertex
  is added.
- **The nearest point a town is measured by** **[sure]**: `AcceptsBuilding` calls the town's
  slot 6 (`EEAIArea::GetClosestHullPoint` 004113e2, read from the vtable 00827da8: slot 5 is
  00411423, 6 is 004113e2, 7 is `GetClosestPoints` 0041143b, 8 `GetRandomPoint` 004a6da1),
  which asks the hull's nearest boundary point (`U2DPolygon<>::virtual_5` 0041553f), not the
  nearest tile of the set. The port measures with `herds::closest_on_hull`, read from the
  disassembly (the foot on the edge's line, truncated by `_ftol`).
- **Near water** (`+0x98`, `UpdateNearAdjacentAreaFlag_004a6bca`) **[sure, read with the
  disassembly]**: cleared, then for a town with a continent (`+0x70`) and tiles, the areas the
  matrix marks beside the continent (`FUN_00425541`), from the last while the flag is clear; for
  each of kind 2 (`+0xd8`), the water area's slot 7 (`GetClosestPoints` 0041143b) with the
  town: the water area's points (`BuildPointList`), from the back, each against its nearest
  point on the town's kept hull (the polygon's slot 5, `U2DPolygon<>::virtual_5` 0041553f,
  even for a point inside it), the pair with the least squared distance (`FUN_00409914`, strictly
  less) kept; the flag is that distance under 0x65. So a hull edge between two buildings counts,
  where the buildings themselves may be further. Run by `AddTile` when the hull changes outside
  a load, by `RemoveHullTile`, and for every town by `RestartTowns`. The port:
  `World::town_near_water` with `computer::towns::water_near_hull`, asking the water tiles within
  ten of the hull's box, since only the least distance matters.
- **The centre** (`+0x44/+0x48`) is the hull's centroid (`U2DPolygon::ComputeCentroid`
  004161b8, disassembled): `fild` each vertex over `fild n`, summed from the last vertex (x on
  the stack, y through a stored single), then `_ftol` each. Not the set's centre.
- **The counters on a loss** **[sure, disassembled at 004a6f67..004a7036]**: each of `+0x7c`,
  `+0x88`/`+0x8c`, `+0x84`, `+0x90` and `+0x80` is read, and when positive its decrement is
  stored and then overwritten with the value read; so only `+0x78`, the size, ever falls. A
  wall's share is `_ftol(value · 0.1f)` (`DAT_008254f0`) on both ways.
- **When** **[sure for the calls]**: `EEPlayer::Update` (slot 8, 0055a091, the pass after a
  file loads) offers every unit of each player from 1 to `AddBuildingToTowns` in its list's
  order while the loading flag is up, so towns are made but no group; the set-up runs
  `RestartTowns` for every player; `RestartLoadedGame_0065f4c6` raises `DAT_00918e94`'s fourth
  byte, which `OnUnitGained` needs (with the loading flag down) to add a gained building, and
  runs `AssignTowns`; `EEClearGame`, `LeaveMap`, the editor and the loading screen lower it.
  `OnUnitKilled` removes a building whatever the byte, unless the game is being torn down
  (`DAT_00918e99`).
- **The dead join as a file loads** **[sure, disassembled and in NeoEE's own save]**: the load's
  walk (0055a14a to 0055a16f) offers every unit of the player's list and asks nothing about
  life, so a building destroyed just before the save, its remains still listed, is a tile of its
  town again, with a patrol point if it is a corner. It has died already, so nothing takes the
  tile out when the remains go.
- **A unit added** **[sure for the calls]**: `EEPlayer::AddUnit` (005549d1) calls slot 48,
  `OnBuildingCompleted` (0055c315, misnamed), for every unit it adds; outside a load with the
  joins on, a standing unit with a complex part goes to `AddBuildingToTowns` (00554f11) and its
  sectors to `FUN_004288a7`, unless its slot 22 (005f3487, `+0x345`) says it is a foundation
  still to begin. So a foundation joins no town as it is laid, makes no patrol point and draws
  nothing; finishing it (`OnUnitGained` 00555ce7) brings it in. An earlier reading missed the
  test (neoee-29, tick 644: 6 draws and two points too many). The port runs it at the
  tick's end (`crate::active`), where units made in a tick are added. A town point made there
  waits for the next flush to join its owner's list, and one deleted before then never joins
  (`crate::owner_lists`).
- **The class tech's node** **[sure]**: before the research through tree slot 4, `AddUnit`
  marks the node of the unit's class tech (class `+0x4e0`) in its owner's tree (`+0x9d4`,
  looked up by `FUN_004019a1`) available (`FUN_005bc927(tech, 1)`, node `+6`), for every unit
  added, foundations included; after the research it writes 0 back only where it reads 0, so
  the mark stands. A node so marked is never counted by statistic 22 (`SatisfyPrerequisite`
  005bf283 passes over an available node), and a research effect (`TechEffectResearchTech`
  005baedd) can take it. An id from 0 to 13 would name an epoch's own node; no class in the data
  names one (`users_classes`). Port: `World::mark_class_tech_node` (`game::tech_nodes`).
- **A unit changing hands** (`ChangeUnitOwner_00638670`, a priest's conversion and a trigger's
  hand-over) **[sure for the calls]**: the new unit is built and gained first
  (`ReplaceUnitForNewOwner_0062f2e5`, joining the new owner's towns), then the old one is
  killed with its slot 24 `(0, 0, 1)`; `EEUnit::Kill` (00616c31), the unit having hit points
  and `+0x30` clear, calls its owner's slot 49, `OnUnitKilled`, which takes it out of
  the old owner's towns. The port's conversion kills the old unit, so it leaves; a trigger's
  hand-over keeps the unit's slot (`World::set_owner`), which now takes it out of the old
  owner's towns after the gain (`World::town_lost_to`); a hand-over to its own owner so loses
  the tile, as the original's would.
- **A unit rebuilt as another class** (`ReplaceUnitWithClass_0062f192`: a tech's conversion,
  a gate's parts, a full garrison's upgrade) **[sure for the calls]**: likewise the new unit,
  finished, joins first (`SetConstructionFinished(1, 0, 1)` in
  `ReplaceUnitForNewOwner_0062f2e5`), then the old one's kill `(0, 1, 0)` reaches
  `OnUnitKilled` (`EEComplexUnit::Kill` 005ed43f calls slot 49 while it has hit points). A
  town's tiles are a set, so the tile the new unit stands on goes: its points resync and a lone
  building's town leaves the list, though the building stands **[sure]**. The port plays the
  loss on the unit as it was, its old class included, in play (`World::rebuilt_old_leaves_towns`,
  `crate::rebuilt`). At the tick's end the new unit's `AddUnit` (005549d1, from
  `AddPendingUnits` 0055f8bb) runs slot 48 for it as for any unit added, so it joins its owner's
  towns once more (`AddBuildingToTowns_00554f11`): the tile comes back and a lone building's
  town is founded again, with a new id; a herd animal is queued for a herd and a blocking unit's
  sectors with the upkeep's delay (`World::rebuilt_added`). The same holds for a unit given to
  another owner, whose tile is already in its new owner's towns from its gain. `AddUnit` runs once
  for each, so the class's tech is researched once and counts once toward the next epoch. Until
  then the new unit is in no list a search walks (the drop-off places, 005ff6f3), while the old
  one is still what a goal holds (0048b435; mixed game 5007, tick 4,148).
- **Which towns hold a group** (`+0x6c`): set when `BuildPatrolGroup` or `RefreshPatrolGroup`
  makes one, or found again by `FUN_004a6cb4` from a PathPoint of the owner on a hull vertex's
  tile (a patrol the player ordered counts, and its group becomes the town's, synced to its
  hull); `RemoveHullTile` only looks. The port keeps the flag (`town_list::Town::grouped`) and
  finds the start's groups (`crate::start`) by their points at the start.

### 9.12 `AssignTowns` and what the loaded game's start still needs **[sure for the steps]**

`EEPlayer::AssignTowns` (0055618a), from `RestartLoadedGame_0065f4c6` for each player from 1:

1. It walks the player's unit list (`+0x450`, through each node's `+0xc`) and collects each
   unit with a complex part (`+0x30`) that is a building (class slot 0x54) and not held
   (`+0x1d8` null) whose tile no town of the player holds, the towns asked from the last
   (`FUN_0040dd2e`, the town's point set). The tile is the unit's (`+0x1c/+0x20`), or for a unit
   whose tile x is −10000 (off the map) its position floored (`+0x124/+0x128`, the `ROUND` and
   step down of `_ftol`); a tile x still −10000 is passed over.
2. It offers the collected buildings to `AddBuildingToTowns_00554f11`, the last collected first.
3. It walks the towns (`+0x7d0`) from the last and has each one with no group (`+0x6c` null)
   make one (`EETown::RefreshPatrolGroup` 004a7054).

The port: steps 1 and 2 are `World::assign_town_list` (`game::town_list`). A random map's start
does not run it: its buildings join as they are made (9.13). It takes an off-map unit's kept tile
(`Unit::off_map`), the tile it stood on **[likely the floored position]**. Step 3 is
`World::refresh_town_groups` (`game::start`), the same walk as the set-up's `RefreshTownGroups`
(0055c7c0, `crate::set_up`). Since 2026-12-12 (port/start1) the loaded game's start runs all
three on the world's list, for every player from 1, where it used to rebuild towns of its own
from the buildings; a person's towns have their groups from the set-up, so only the computer
players' draw here. A point made before the start waits for its id until
`World::reserve_town_point_serials`, as the original's unit waits for the first tick's drain.

**Correction (2026-12-22): only the scenario editor's way into play runs `AssignTowns`** (the
port's `World::start_loaded_game` of a test play, since 2026-12-25: `AssignHerds` for player 0,
then each player's `AssignTowns` and towns' groups, then the waiting searches dropped). Its two
callers, `RestartLoadedGame_0065f4c6` and `LoadDefaultScenarioIntoWorld_0065f6cd`, answer the
interface thread's messages 0x415 and 0x40f, which the load thread posts for its own 0x405 and
0x404, which only `EEUIFScenarioEditor::ExitEditor` (0058f2b8) posts. Every other start goes
through `PostStartLoading` (00661c8e: 0x407, or 0x413), whose handlers do not call it. By kind:

- a network game from a scenario: not run **[sure, `cargo oracle` probes]**;
- a network game from a save: not run **[sure, `cargo oracle` probes]**;
- single player, a scenario or a save: not run **[likely: read in the machine code, not seen in a
  run]**.

The port loads all three through `game::original::load` and runs it in none. It matters for a
Dock, which stands on water and joined its town at a tile of the shore (`EETown` takes slot 20's
tile), so that no town holds the Dock's own tile and steps 1 and 2 would offer it again: its
town's size (`+0x78`) would count it twice, and a computer player compares those sizes as it
shares out an attack (00495033). The port ran the steps on every file load and no longer does.

**Correction (2026-12-14), from neoee-10's stacks.** The points are made earlier than step 3:
the post-load `EEPlayer::Update` (0055a091) ends with the same walk (at 0055a48b), so every
player's towns get their groups as the file loads, player by player in slot order, and the
set-up's slot 36 and this step 3 find them made (`World::refresh_loaded_town_groups`,
`crate::start`). The computer players' pools are sent off by the set-up's slot 55, not the
start's (`crate::computer_restart`).

**The pass's interleaving (checked 2026-12-14, audit9)** **[gap: order of draws]**. The
second pass of `CreatePlayers_0052f327` (52f653..52f6b8) runs, player by player from slot 0, the
player's slot 8 and then, for a seat a person took (`+0x9b4`'s `+0xf03`), its replacement
(`ReplaceComputerPlayerWithHuman_0052da13`). A computer player's slot 8
(`EEComputerPlayer::Update` 0043d8ed) runs `EEPlayer::Update` (0055a091) first, whose end makes
the town points (0055a48b), and then its own repair, which may pick favorites. So the original
draws: player 1's points, its repair, its replacement's catch-ups, then player 2's points, and so
on. The port makes every player's points first (`World::refresh_loaded_town_groups`), then every
computer player's repair (`World::load_computers`), then the replacements
(`World::replace_seated_computers`, after the load). The count of draws is the same; their order
differs only when a seat is replaced (or a repair picks) below a player whose towns make points,
at a file of time 0. The catch-ups' values are dropped, so only the points' draws could tell.

`FindUnitTown_005ecb95` measures a tile no town's area holds by each town's **hull** (`lea ecx,
[edi+0x20]; call [eax+0x14]` at 005ecbfc: the polygon's slot 5, 0041553f, the nearest point of
its edge even from inside), not by its point set **[sure, disassembled]**. The port had it by the
tiles in both places that ask, `computer::towns::find_unit_town` and the start's
`town_group_of`, which is now the same function.

### 9.13 A random map's start (2026-12-14) **[sure for the calls, read from the code and the disassembly; no trace]**

**Evidence.** No capture or draw log of the original starting a random map exists: every
recording (`game/parity/neoee-*`, `game/captures/neoee-6.pcapng`, neoee-10's cdb draw log) is
of `parity-basics-1x.scn`, a scenario. The user's saved random-map games pin the map seed
(`notes/random_maps.md` 6: about 700 draws from the seed to a tick-0 save, 211 to 252 of them
unplaced), not the order of the start's draws. So this order is read from the code. One trace
does pin the flag it turns on: neoee-10's draw log (`game/parity/cdb/neoee-10-draws.log`, a
scenario game hosted over the network) has the computer player's pool sent off (draws 53 to 79,
`FUN_00482425` ← `FUN_00482520` 0048259d ← AI slot 55 0043d7bc) inside `SetUpGame`, returning to
`SetUpGameFromFile` at 004ceca1 (draw 39's stack shows the same chain from the data-loading
thread, 004ceac1). `FUN_00482520` and `FUN_00482425` act only with `DAT_00918e94`'s fourth byte
set, so the byte was up while the file loaded, as the 0x407 handler below raises it.

**The flags.** A game starts loading through `EEUserInterface::PostStartLoading` (00661c8e,
called by `EEMStartLoading::Execute` 004bee57): thread message 0x407, or 0x413 in a test play
from the editor (the interface's `+0x13c`). The 0x407 handler
(`HandleUserInterfaceThreadMessage_00660c45`) raises the towns' joins switch
(`DAT_00918e94`'s fourth byte) under the world's lock, then posts 0x402 to the data-loading
thread (`PostThreadMessage402_004cee7a`, `ecx` = `[this+4]`), whose handler
(`EEDataPreLoading::HandleMessage` 004cea02) runs `SetUpGameFromFile_004ceb70`. That raises the
loading flag `DAT_00918e98` only for game kinds 1, 2 and 4 (`DAT_00918bf4`: files), so a random
map (kind 0) is generated and set up with the joins on and the loading flag down. 0x413's
handler (`ShowLoadingScreen_006601d9`) lowers the joins instead; nothing else touches the byte
before the game (`LeaveMap` 0065fa2f, `EnterScenarioEditor_0065fd21`, `EEClearGame` at exit
lower it; `RestartLoadedGame_0065f4c6`, `LoadDefaultScenarioIntoWorld_0065f6cd` and
`RestartGame` 006619c9 raise it). An earlier reading (`notes/random_maps.md` 6) took the byte
as down while a fresh game loads; the 0x407 handler is the correction.

**The order.** With both flags so, `EEPlayer::OnUnitGained` (00555ce7) and
`OnBuildingCompleted` (0055c315) both reach `AddBuildingToTowns_00554f11`, and the latter also
`JoinOrCreateHerd_00554bfd`. So:

1. The generator's units are made (each complex unit's facing and idle draws), and each building
   finished as made (`SetConstructionFinished(1, 0, 0)` → `OnUnitGained`). By the code it would
   join its owner's towns here; NeoEE's draws show it does not **[measured, `cargo oracle`,
   2026-12-22; why not is not read]**: with two capitols a person (`_Neo DuPlains`) no patrol
   point is drawn while the units are made. The points come in step 2, from slot 48 as the second
   capitol is added (three draws each, 00552947 ← 004a6956 ← 0055c35c ← 00554aab), at the end of
   the pending list, so they take their ids after the player's other units. The seven standard
   maps give one capitol and cannot show it.
2. `CreatePlayers_0052f327`, for each player from the world's slot: the tree's epochs from the
   settings (`SetEpochsFromSettings` 005bc8f6); every pending unit queued for the world
   (`QueueUnitForWorldAdd_0053b8e7`, and its area effects); slot 1, `AddPendingUnits(0, 1)`
   (00554584 → `RTSPlayer::AddPendingUnits` 0055f8bb): each pending unit, in the order made,
   through `EEPlayer::AddUnit` (005549d1, its id given now, `RTSPlayer::AddUnit` with 0), whose
   slot 48 (`OnBuildingCompleted`) offers a building to the towns again and an animal to the
   herds (new herd two draws, the member one, a rebuilt point set one more); then the tree's
   start (`SetUpAtGameStart` 005bc173, loading flag 0), whose replayed epochs reach slot 41: a
   computer player's (0043dcbf) research marks and `RefreshForNewEpoch` (0043d330: the
   favorites, two draws a pick that finds a class, and with the loading flag down the personnel
   refresh 00482b10 and the epoch-9 attack 00470e16, which a start never triggers), a person's
   (0055a569) a catch-up of every computer player in the slots below (one draw each).
   `AddUnit` also researches each finished unit's class tech through the tree's slot 4
   (`ResearchTech` 005bc4b6), but its count toward the next epoch (`CountTowardAdvance` 005bd9b8)
   needs the epoch node's `+0x50`, which a new tree holds at 0 (005bd54e) and only
   `SetUpAtGameStart` sets (005bc1da, after each node's refresh): the generated units count toward
   no epoch, and every counter is 0 when the start replays the epochs **[sure: disassembled]**.
   The other calls of the pass (each pending unit's area effects and world queue, the per-tech
   hit points 00638c1b, the class media 00627d0f and 00558c93, the unit list's slots 22 and 25)
   reach no draw by direct calls (a call graph of the named tree, 2026-12-14, audit9).
3. No sweep follows: `RestartLoadedGame_0065f4c6` (its `AssignTowns`, `AssignHerds` and the
   computer players' restart) is posted (0x415, by 00562f24 on 0x405) after a file's load only.

**The port** (since 2026-12-14; one path, `World::start_agreed`, since 2026-12-15, 9.14) makes the
units with the joins off (`World::finish_generated`; until 2026-12-22 a second building's points
were made there), raises the joins (`World::start_towns`), and runs `World::create_generated_players` (`game::start`): player by
player, the epochs, the units' town and herd joins (`add_generated_units`) and the tree's start,
under `Recording::creating_players`, which lets the start's hooks draw as a file's load does
(`computer::new_epoch`). The units' class techs the port researched as each was made, counting
toward epoch 1; the pass takes those counts back (`uncount_generated_units`, 2026-12-14). Before,
the port swept the towns after every unit (the last collected
first), started the trees with no hook, and gathered the herds with `AssignHerds`. Not ported
**[gap]**: the personnel's retirement at a start of epoch 9 or later; the scenarios' starts are
unchanged (the replays agree as before).

### 9.14 One agreed game, one start (2026-12-15) **[sure, read from the code; no trace]**

`game::agreed` describes a random-map game as its players agreed it (the options, the blocks, the
seed), reads its terms from the user's tables and starts its world; `world_builder` builds it from
the user's files for the app and every tool. Until then the app and the headless LAN tools each
had their own, and comparing both with the code found each wrong somewhere.

**The order** (`EEGameState::CreateGame` 0052599b, then `EEWorld::SetUpGame` 0052e7c8):

1. CreateGame's seats: a computer seat's constructor draws once (`game::create_game`); every seat
   takes the preset (`+0xaf8`), the block's citizens (`+0xa6c`) and, but for a spectator, row
   0x4c's points; then the stances by team.
2. The speed from rows 0x51 and 0x52; the world; the generator, handed the options **as sent**.
3. The options assigned checked (`AssignChecked_00524b8f`): a limit past 1200 becomes 50 (past
   4000, 200, with NeoEE's data), an
   ending epoch past 13 or before the start becomes the starting one, and so on. Only then is a
   random starting epoch (14) drawn, from a generator at the map's seed, up to the ending epoch
   as sent. So a map script reads `$StartEpoch` as 14 in such a game, equal to none of its
   epochs' names and less than none (`EERandomMap+0x40c` `+0x3e0`, 0066ae3b's third argument).
4. SetUpGame: the population limit (slot 8), `CreatePlayers_0052f327` (9.13) with the variant's
   hit points, the civilizations' held powers, the teams, the speed (`DAT_009183c0`), and last the
   revealed map. Its end rebuilds the active list (`FUN_00530989`) whatever the game's kind: by
   tile x, the units queued player by player from the world, later ones first in a column; the
   port did so for files alone until 2026-12-20. `CreatePlayers`' loop starts at slot 0, so the
   world's own tree starts at the settings' epochs too (a NeoEE save holds it at epoch 1). A
   population limit of 0 is a limit like any other: 0053b728 divides it and 00556ebc adds the
   bonuses, so nobody trains past them (the port took it for no limit). **[sure: with the
   computers' first plan, `notes/computer_players.md`, NeoEE's generator 10 s into `neoee-30`]**

**The units.** The starting units are made by slot 15 (`CreateUnitAtPoint` 0061e99b), whose last
argument is the entry's facing: a complex unit is turned to it, but for unit classes 2, 24, 25
and 29. The objects are made by slot 14 on their tiles and never finished.

**What was wrong.** In the headless tools: 200/200/100/100 for every preset, no teams, the last
epoch always, speed 1.0, no limit, variant, wonders or points, every citizen of the script, no
draw for the computer seats, no nations to pick, no cliff tiles in the map, no animal or power
marked in the classes, and no turrets for the graphics techs install. In the app: a LAN game's
players got every citizen of the script where the room says five, and the first premade
civilization's powers where the original gives nobody one; a room with no limit (0) got 200; a
script saw the drawn epoch; a starting unit's facing was dropped; and computers in a LAN room took
the block's colour (0) and not the first free one (CreateGame's second walk).

**A scenario's game** starts from its file the same way for the app and the tools since then
(`world_builder::scenario_game`): the header's limit, variant, victory, epochs and the players'
civilizations, which the app gave its worlds and the headless peers (`cargo lan`, `play`,
`parity`, `capture`, `campaigns`) left out, all but the limit and the victory of a campaign.
The four recordings agree on as many ticks as before. `cargo play` alone plays to conquest
whatever the file says, so that its games can end (`Peer::start_to_conquest`).

**Open [gap]**: the app's own skirmish setup lets a slot start with a civilization, which no
control of the original's form does (`notes/interface.md` 8). It is kept apart
(`world_builder::agreed_game::Extra`), and a computer player so given one still picks its nation.

## 10. Teams and the end of the game

Read from the code and the disassembly (`llvm-objdump` on the user's `Empire Earth.exe`).
This replaces the port's earlier stand-in (a team was the players at peace both ways) and
settles §3.

### 10.1 The team list **[sure]**

The world keeps a vector of `EETeam` at `+0x9b4` (0x18 bytes each: an allocator byte, the
member vector of player slots at `+8..+0xc`, the team's `EEVCWonder` at `+0x14`). Members:
`AddPlayer` (0052bca0) appends a slot unless present; `Contains` (0052bd63) tests two;
`RemovePlayer` (0052bcfb) copies the members out and erases one from the copy; `Merge`
(0052bc6c) adds the other's members in order. `GetTeamIndex_0055701a` is the first team
holding the player, else 0.

**Forming** (`FUN_0052df23`, from `SetUpGame_0052e7c8` when the game-state record lists no
teams; otherwise the record's teams are copied and every slot from the player count to 16
leaves them): one team per player in the game, then for each pair `i < j` with `i` at peace
toward `j` (one way), `FUN_0052d27f(i, j)`. It then sets the world player's stance toward each
player, and each player's toward the world, to 1 **[sure: the disassembly, and NeoEE's saves
of `neoee-29` and `neoee-31` hold stance 1 both ways]**. The port does the same before the first
commands (`World::form_teams`, test `a_lobby_game_is_at_war_with_the_world_from_its_first_tick`),
and `cargo capture replay --save` compares every player's stances over the slots in use: both
recordings agree. `EEPlayer::InitializeState` (00557182) starts each player at war with every
other slot, those past the players in use too, which the port leaves at peace; nothing is theirs.

**The pair's team** (`FUN_0052d27f(a, b)`): a team `{a, b}` takes in (merges, erases) every
team each of whose members `c` has `a`, `b` at peace toward `c` and `c` at peace toward both;
then it is appended.

**A remainder rebuilt** (`FUN_0052d075(rest)`): a team made from `rest` takes in every team
that is empty, or each of whose existing members `k` is at peace both ways with every member
of the growing team (the test `c → k` skipped when slot `c` holds no player); then appended.
The inner loop runs over the growing team's members (disassembly 0052d129: `FUN_0040dd91` on
the new team, `jbe` past the test), so an empty remainder takes in the first team in the list
untested, then only teams at peace with what it has become.

**Stances in play** (`FUN_0052d5d7(a, b, stance)`, from `EEMSetDiplomaticStance::Execute`
004bddcc, scenario triggers' diplomacy `EESMEffect::Execute` 005ad29b, and the editor):
`a`'s stance toward `b` is set (`SetDiplomaticStanceToward` 0055b8e1); peace from war, with
`b` at peace toward `a`, makes the pair's team; war from peace, with `b` at peace toward `a`,
splits (`FUN_00530f24`): every team holding both becomes the two remainders without `a` and
without `b`, each rebuilt. Peace made mutual also restamps both players' wonders to now
(`RestampUnitGainTimes_0055cba4`, inside 0055b8e1 when both players' `+0x466` and the world's
`+0xbc` are set **[likely: both mean "in play"]**), and puts each of the two at the back of the
other's list of allies (`+0x884`), which war takes it out of (`RemoveFromList888_0055940d`). The
start fills the lists in slot order (`EEGameState::CreateGame_0052599b`). A flare
(`EEMSendFlare::Execute` 004bd6db), a computer player's military aid (00474e85) and its idle air
transports (00444fbd) walk them, so an alliance made in play moves those allies behind the others
(`World::allies_of`) **[sure]**.

**Going out** (`FUN_00530c2f(p)`, from `MarkPlayerOut_0052e2b7` and `PlayerLeft_00530bf8`):
every team holding `p` becomes its remainder without `p`, each rebuilt. So a player alone on
its team leaves an empty remainder, which takes in the first team of the list: in a
free-for-all the teams stay one per player standing, reordered **[sure for the code]**.

### 10.2 The decision each tick **[sure]**

`FUN_00531913` (`notes/parity.md` 5.2's victory step):

1. With victory allowed (`+0xb96`), each team in order whose wonder condition holds names its
   members winners (result 1). The condition (`EEVCWonder::virtual_1` 0052c5cf over
   `FUN_0052c3f9`): wonders needed above 0, the members' wonder lists together at least that
   long (`HasEnoughWonders` 0052c3a0), and of each member's first N wonders, sorted by time
   then player (`SortTimedEntries_0052c65e`), the N-th has stood `dbworld` row 34 seconds:
   `1800 - (now - since) / 1000` below 1, the difference unsigned.
2. If none: for each player slot not out, with victory allowed and no keeping unit (`+0xb14`),
   it is taken out with defeat (`MarkPlayerOut`, `SetGameResult(2)`); each player not out
   (just conquered included) that is human counts. A player whose result is victory already
   (a trigger's) decides the end as defeat for the rest.
3. Otherwise: no human counted, or fewer than two slots, decides the end as victory for every
   player without a result (unless someone already has victory: then defeat). With humans,
   the game goes on unless victory is allowed and exactly one team is left; then its members
   win and the rest lose.
4. The named winners without a result take victory, then every player without a result takes
   the end's result, each also taken out (so out of its teams). The world then ends the game
   (`EndGame_00545d2a`).

A resigned player has no result until the end, so it shares the end's result.

### 10.3 The port

`game::teams` keeps the list (saved, version 88, and checksummed), forms it before the first
tick of a game whose file lists none, takes a scenario's world chunk teams otherwise
(`original::apply_settings`), and follows ordered and triggered stances (`World::change_stance`,
with the wonders' restamp) and players going out. `game::victory` decides as above; a player's
result is `won` or the new `lost` (flag 16). **[port]**: a game with no human player at all
(the tools' computer-only games) is played as if watched, so it ends by the last team, not at
once. The end of forming sets the world's stance toward every player, and every player's toward
the world, to war (`FUN_0052df23`, disassembly at 0052e03d; `World::declare_the_world_hostile`)
**[sure]**; a game whose file lists teams keeps the file's stances toward the world. The
check runs only outside a cinematic (`EEPhysics::Update` 00546c63 tests `DAT_00918ea0` first). A
player taken out some other way ends one (`MarkPlayerOut_0052e2b7` calls `EndCinematic`
005a18d0 unconditionally; it does nothing when none plays): the world notes it
(`World::take_cinematic_end`, saved, version 89) and the triggers end the cinematic as they next
run, before their clock moves, so its length and shifts are those of that moment. Not
ported: the end's chat lines and summary (§10.5).

### 10.4 The team population bonus **[sure]**

`ApplyTeamPopulationBonus_0052d3fe` and its mirror `FUN_00530d4b` (read with the disassembly at
0052d566 and 00530eb3) walk the player slots from 1. A player whose wonder power list
(`+0x8ec`) holds power 4 gains `trunc(f × share)`, `f` the first float of `dbworld` row 36
(`+0x3f0`, 0.2) and `share` the even share `DAT_009183d4`, unless another player it is at war
with also holds the power. Anyone else tallies the holders in slot order: at peace, the tally
becomes 1 unless it was -1 (then nothing changes); at war, -1 unless it was 1 (then 0 and the
walk stops). 1 gains as above; -1 loses `trunc(g × share)`, `g` the row's second float
(`+0x3f4`, 0.2). The mirror is the same with the signs turned round. The x87 product (`fld`,
`fimul`) goes through `FUN_0053ba92`, which truncates toward zero.

Callers: `FUN_005311af` and `FUN_005311f1` (the population limit and the player count) zero every
bonus `+0xb1c` and apply; wonder power 4 (`FUN_005564fb`) withdraws, adds 4 to the list and
applies; and `SetDiplomaticStanceToward` (0055b8e1) withdraws and applies **after storing the
new stance** (0055bb4c), so the two walks cancel and a stance change never moves the bonus.
**The port** (`game::team_bonus`): `World::apply_team_bonus` and `withdraw_team_bonus` over a
mask of holders. No wonder power is ported, so nobody holds 4 and nothing calls them yet.

### 10.5 The end's chat line and the summary **[sure]**

`SetGameResult_0055bcea` changes `+0xa30` and, when the result is new and the player is not
the local one, shows a chat line titled string 0x7c45 with 0x7c47 (victory) or 0x7c46 (defeat),
naming the player (`+0x28`; `"%s (%s)"` with `+0x48c` when the player is not human **[gap:
which string `+0x48c` holds]**), white, with twice `dbworld` row 25's integer (`+0x2cc`, 6500 in
the user's install) as its time. `EndGame_00545d2a` takes out and decides every player still
in, then does session work (the won record, the score screen). None of it is simulation state.
**The port**: the app logs these lines, and 0x7c40 for a resignation (`EEMResign::Execute`
004bb906), from the world's diplomacy lines. `World::result_line(player, before, viewer)` gives the line when the result
differs from the one the presentation last saw, `World::result_of` the result. The record and
the scores are §11.

### 10.6 Saved teams

`EETeam::Restore` (0052bda2) reads the members and then the team's wonder condition's `Load`
(`EEVCWonder::Load` 0052c559), which for a chunk below version 0.0xe1 reads a count and that
many words into a vector it destroys, and nothing for later versions **[sure]**. So no wonder
times are saved with a team; they come from the units. `scenario::world` skips the old list.

### 10.7 The players in use, and a game saved after its end **[sure]**

`FUN_00531913` and `EndGame_00545d2a` walk the players from 1 to `DAT_009183cc`, the players in
use (the world included), not the 17 slots a scenario or saved file has room for: the players
chunk's header holds both, the second word being the players in use
(`scenario::players::Summary::players_in_use`). The port's world keeps every slot of the file
present, so it keeps the count apart (`World::players_in_use`, from `original::load`, saved,
version 128) and judges only those players.

**What the original does with the records past the players in use [sure for the code, read from
the disassembly 2026-12-14].** Outside the editor (`+0x4fd`, which `EEGameState::Reset` 005258aa
clears and `LoadSavedGameFile_0053dfe7` raises under `EEUIManager+0x13c`), the players chunk's
handler (`GameStateTakePlayerHelper_0053e2a3`) resizes the game state's player vector (`+0x480`,
begin `+0x484`) to the chunk's `+0x1c` (`VectorResize_Stride4_004d0945` with ECX
`state+0x480`, at 0053e33d), stores each record below it at its index, and pushes each record
past it onto the vector at `state+0x490` (0053e3af), taking it out of every player's ally list
(`RemoveFromList888_0055940d`) and emptying its lobby block. `SetUpGame_0052e7c8` then sets the
world's player count (`+0xcc`) to that vector's size (slot 7, `RTSWorld::SetPlayerCount`) and
`CreatePlayers_0052f327` stores only those records in the world's player table (`+0x74`,
`DAT_00918374`, through `RTSWorld::SetPlayer` 0053ba03, which deletes an occupant only when it
replaces it). The table's slots past the count are not touched: they keep whatever player the
world held there before this game. The file's teams are copied (`FUN_00531e72` for each), and
then each slot from the player count to 16 leaves the teams **only when its table entry is
null** (`EEWorld::RemovePlayerFromTeams`); a file with no teams forms them over `1..+0xcc`
alone (`FUN_0052df23`).

So outside the editor the original's world counts only the players in use, its table keeps
stale entries past them, and both the decision (`1..DAT_009183cc`) and forming (`1..+0xcc`) walk
the players in use. The port does the same since 2026-12-20 (`World::form_teams`,
`game::teams`): the records past the players in use stay present, and no team is formed of them.
Two experiments of 2026-12-14 had seemed to forbid it: `parity-basics-1x.scn` holds 17 records
with 4 in use and lists no teams, its players 1 to 3 are at peace with one another, so they form
the only team, and the port then declared them the winners at tick 1 while the original went on.
The replay itself had decided that: the tools then turned victory on (the world's `+0xb96`)
whatever the file said. Since 2026-12-15 every start takes the file's own flag
(`world_builder::scenario_game`), and the recordings neoee-21, 22, 23 and 26 agree to their ends
with the one team. Since 2026-12-25 those records' units and projectiles stay out of the world
too (`game::original`'s `load_file`, counted in `Loaded::set_aside`), no ally list and no
out-of-sync dump goes past the players in use, and a save keeps the entries as the file had them;
the slots themselves stay, empty. One step is left out: `CreatePlayers_0052f327` runs slot 8 of
such a record before deleting it, and a computer player's (0043d8ed) draws when a saved
favourite's class is missing from the database, which a file's own database never lacks. Before that, a slot nobody plays, which has no unit
that keeps it in, was conquered in the first tick of every scenario or saved game (and its
conquest ended any cinematic playing).

A file saved after its game was decided holds the results (`+0xa30`) and out flags (`+0x467`)
the end gave (§12; `player_records`). Loading it, the next judgement finds a player whose result
is victory, decides the end as defeat for the rest (§10.2 step 2), and `EndGame_00545d2a` runs
again: it sets `EEPhysics + 0xe6`, after which the world's update (`FUN_00546c63`) returns
before the units, so the world stands still from then on **[sure]**. The user's largest saved
game, of a three against three on islands, is such a file: its players 1 to 3 hold victory and 4
to 6 defeat, and its teams are empty (every player is out), saved hours in; the original shows
it ended too. (Its name says the game "froze", which is how a game the end has stopped looks.)

The physics chunk holds the byte `+0xe6` too, last, so a game saved after its end is stopped
from its first tick, before any judgement. The port resumes it (`World::resume_end`), and a
world over runs a tick as its clock and its one draw, commands aside (`World::step_with`,
2026-12-12; before that it went on playing after the end wherever nothing paused it, over a
network or in the tools).

### 10.8 What the original shows at the end **[sure unless marked]**

For the interface: the original shows no separate game-over screen at the end.

- **The words.** Every update of the main game form (`EEUIFMainGame`, its update
  `FUN_0064fd4e`) checks the local player's result (`+0xa30` of `DAT_00918374[DAT_00918e84]`). When it
  is set, `EEUIFMainGame::SetPauseText` (`FUN_0064eb02`) puts `Language.dll` 0x76c1 ("You are
  Victorious!", result 1) or 0x76c2 ("You have been Defeated!") in the form's notice label (the
  control at `+0x34` of the form's control list, "SRMWin/Lose*", 246: flush right at the top
  right, the label that shows "GAME PAUSED", 0x7796, `notes/interface.md`), shows it, and sets
  `DAT_00919848 + 0x94`. With no result it hides the label. So the words are a line of label text
  at the top right, over the running game's interface, not a panel across the middle, and the
  scene is not dimmed.
- **The interface stays.** The main game form stays current: the panels, the minimap and the
  menu button work. The world stops (`+0xe6`, §10.7), so the units stand still.
- **What to click.** `EndGame_00545d2a`, when the local player has a result, stops the
  civilization builder button blinking (`SetCivBuilderButtonBlinking_00667a8a(0)`) and, when the
  current form is the main game form (`UIManager::GetCurrentForm`, `__RTDynamicCast` to
  `EEUIFMainGame`, RTTI 008ab840), sets a `UIBlinkingButton` blinking **[likely: the menu
  button, the way out]**. The person leaves through the menu (Quit), and the summary
  (`dbuiforms` 25, §11) follows as the world shuts down (`EEWorld::Shutdown` 0052d64b). A click on
  the scene does not leave.
- **Timing.** The words show from the update after the result is set, and stay until the game
  is left. A campaign win also records the scenario completed (`EECampaignProgress`
  `SaveCompletedScenario`, in `EndGame`). The other players' results show as chat lines (§10.5).
- **The port** shows it so (`notes/interface.md` 13.1): the label's words, the interface kept,
  the options button blinking (0.25 s fades, `UIBlinkingButton`), game time stopped, and the
  options form's Exit leading to the summary.

The port's game-over screen (`crates/app/src/stage.rs` `game_over`, `presentation::end`) dims
the scene, draws a panel across the middle and leaves on a click: not the original's.

## 11. The score and the end of the game's record **[sure, read with the disassembly]**

`FUN_0052f853` makes the record the post-game summary shows. `EEWorld::Shutdown` (0052d64b)
runs it as the game is left, when a game was played, so it comes after the end; it changes the
listed players' statistics and stockpiles and draws from the synchronized generator
(`FUN_005531a8`), but nothing plays after it.

1. **Who is listed.** The player slots in order, each still in (`+0x467` clear) or with a result
   (`+0xa30`); one out without a result is listed only with `+0xb44`, left before it was beaten
   (`PlayerLeft_00530bf8`, `Player::resigned`). When the local player is out without a result,
   the summary marks the first record; a listed one's own is marked as well **[port: its own
   alone]**. A listed computer still named string 0x7621 ("Computer Player") gets ` #1`, ` #2`
   in this order (`" #%d"` 008a9fb0; the app's `summary::names`).
2. **The computers' credit** (disassembly 0052fa79 to 0052fcb2), for each listed player whose
   slot 29 (`IsHuman`) answers no, the world's slot included, and each resource slot `c` 2 to 6
   with its gathered row (7, 8, 10, 9, 11) and `S` the starting preset's word `c − 1`
   (`FUN_00492969` on 008d1f90): the listed person with the greatest highest value of the row
   (the first on ties) gives `H` and `A = H − its stockpile[c] + S`; a draw `f` in 0.5 to 1.5 is
   stored as a float; with `H > 0`, `G = round(f32(H·f))` and `E = round(f32(A·f))` (`fistp`,
   ties to even), else both are the computer's own highest; when `E − S − G > 0`, `G` takes it;
   a draw `g` in 0.03 to 0.06, unstored, takes `round(f32(g·E))` from `E`; the computer's row is
   reported at `G` when `G` is above its highest (unsigned), else `G` becomes that highest; its
   stockpile[c] becomes `S − E + G`.
3. **The score** of each listed player, from its rows' highest values `h` (the switch over rows
   0 to 30, 0052fd02), in 32-bit arithmetic: military `−15 h1 + 50 h2 + 20 h3 − 5 h4 + 20 h5 +
   10 h13`; economy `h7/10 + h8/10 + h9/8 + h10/10 + h11/8` (unsigned) plus `max((h7 + … + h11
   + h18 − stockpile − start) / 4, floor)`, the sums over slots 2 to 6, the division signed,
   `floor` the stockpile when the world's `+0x10e` is set (a campaign's game) or its `+0x519` (a
   scenario's game, §9.2) and 0
   otherwise; the epochs `Σ trunc(end / (t + 1) × (max(v, b) − b) × 100 + 0.5)` over the pairs
   `(v, t)` of the compacted epoch row, `b` its second pair's value, on the x87 stack from
   unsigned 64-bit loads (0052ff5d); and the holdings `10 h14 + 100 × rises of row 15 + 500 h16 +
   2 h19`. The total sums the four. The world's slot (index 0) scores `0x7fffffff`.
4. **Compacting the epochs** (`CompactEpochHistory` 0055e022): starting from a cleared row, a
   pair is kept where the next pair's value differs, unless its value is 0, and the last pair
   unless it equals the last kept; a pair kept when it and the last kept both have time 0
   replaces that one. The player's row is replaced by the result before the score, for every
   listed player but the world's, so the records hold compacted pairs too.
5. **The order**: a multimap with `greater` (00440075), so descending score, ties in the order
   listed. Each record then re-reports rows 14 and 13 at their latest and copies the player's
   statistics, result, colour, stockpile and the time it went out (`+0x7a8`, else the end).
6. **Exploration**: every listed computer's record (its copy of the statistics, 0053058c, not
   the player's) reports row 24 as `trunc(draw × most + 0.5)` (`fadd` 00530581), `most` the
   listed persons' highest row 24, the draw 0.75 to 0.9 when it won, 0.6 to 0.75 when it lost,
   else 0.6 to 0.9 (00530495). This loop walks step 5's map again, so the draws go by
   descending score, not by slot (the port's since 2026-12-12).

**The port** (`game::score`): `World::summarize(viewer, starting, floor)` does all six and gives
`Summary`, whose `records()` the app's summary reads; `score` and `epochs_score` are the pure
parts. Not kept **[gap]**: rows 20 to 22 (§8), the time each player went out and the colour. A game no person plays
gives no credit **[port]**: the original reads a null person.

## 12. A file's player against the port, field by field

`EEPlayer::Load` (005575f3) reads the steps of `notes/scenario-players-format.md` 2, which
`scenario::players_fields` reads whole. What `game::original::load` does with each, as of this
pass (a saved game in play is where most of them matter; a scenario at time 0 holds them blank):

| Step | Field | The port |
| --- | --- | --- |
| 1 | `+0xa44`, the ten scenario variables | restored (`restore_records`) |
| 2, 3 | the unit-class upgrades, sixteen levels a class | restored before the units (`restore_upgrades`, `World::restore_upgrade_levels`) |
| 4 | `RTSPlayer::Load`: `+0x466`, `+0x465`, the serial, the number, colour, name, the units, `+0x467` | the units, the serials, `+0x465` (the whole map visible, `World::sees_all`) and `+0x467` (out, with step 22); the colour and name are the presentation's; `+0x466` (sight on) is on for every player in a game (`notes/world.md`) |
| 5 | the goal-id counter | the port keeps no goal ids |
| 6 | the tech tree | restored (`start_player`) |
| 7 | `+0xb0c`, the stockpile | the stockpile; `+0xb0c`, the tally, is derived from the units (§16): `OnUnitGained` adds and `OnUnitKilled` takes the class's `+0x594` (`dbobjects` 0x320: 50 for Town Centers and Houses, 5 for heroes), `Reset` zeroes it, and nothing but the save reads it (every `[reg + 0xb0c]` of `.text`); the port writes it as it saves |
| 8 | groups | the patrol groups, restored (`game::restore_goals::make_groups`, `notes/saved-games-format.md`) |
| 9 | the statistics | restored (§8) |
| 10 | `+0xb10`, `+0xb14` | recounted from the units |
| 11 | the stances | restored |
| 12 | air traffic | each listed airplane queued at its airport, landing (1) or taking off (0), in the file's order, with the clearance its record saved (`+0x336`, `game::traffic_load`); the two words are derived |
| 13, 16 | the selected and saved groups (`EEGroup::Load` 005f667d, `Save` 005f6fea: formation type, 8 for none, then the unit ids; the selection's tail the saved group it came from, -1 for none) | the formations in `game::formation_objects`; every player's units in `game::saved_selections`, the person's on the screen too (`crates/app/src/control_groups.rs`), which writes everyone's in a game over the network and the person's alone in one played alone |
| 14 | `+0xa28`, a word, shared sight `+0xb3f`, `+0x9e0` | `+0xa28`, the war state (`World::restore_wars`), and shared sight; `+0x9e0`, the chat type, is not kept, since the game's creation writes it again for every player (`CreateGame` 0052599b); the word (`+0xa2c`) is the unit-hack class, always 0x300 |
| 15, 17 | the civilization | by the session (`civilization_record`) |
| 18 | queued improvements | restored (`World::restore_upgrade_queue`) |
| 20 | the herds (`FUN_0049e277` is `EEHerd`'s load: `+0xa4`, the owner `+0xac`, leader `+0xb0`, threat `+0xb4`, the area, id `+0xf6`, `+0xb8`, breeds `+0xf8`, kind `+0xbc`, `+0xc0`, mode `+0xc4`, the timers `+0xcc`, `+0xd4`, `+0xd0`, `+0xdc`, `+0xe0`, the join and size bounds `+0xe8`, `+0xf0`, area `+0xf4`, the members `+0x78`) | restored as `EEHerd::RestoreAfterLoad_0049e6df` does (`game::herd_load`, `notes/herds.md` 7) |
| 21 | the tribute records `+0xab8` | restored (`World::restore_tributes`) |
| 22 | the result `+0xa30` | restored with `+0x467` (`World::restore_result`) |
| 23 | timed player events | the person's map points, for Space (`original::player_events`, the app's `camera_keys::Events::restore`); every player's attacks (kind 1), the shown ones seen again (`World::restore_events`, §13) |
| 24 | `+0xa3c` the elevation bonus, `+0xa40` the healing countdown, `+0xb44` (left before beaten), `+0xb45` to `+0xb47` | the two floats (`World::restore_step_24`); `+0xb44` is derived from out without a result; `+0xb47` is whether it bought; `+0xb45` and `+0xb46` are the local player's interface flags (only `DAT_00918374[DAT_00918e84]` reads them), written and restored for this machine's player (`crates/app/src/civ_in_game.rs State::restore`) |
| 25 | `+0x7c0`, the units off the map (`EEWUnitsOffMapInfo` 00553b31: the unit `+0xc`, its last tile `+4`, `+8`, the game time `+0x10`, a reason `+0x14`; `RestoreUnitPointEntry_00553b72`) | not needed: no decision reads it. `EEUnit::SetTile` (00616f9d) adds a record as a unit goes to tile -10000 (`AddOffMapUnit` 00554b86: the tile it leaves and the time) and drops it as the unit comes back (`RemoveOffMapUnit` 00559df7, also from 00616c31); the callers that lift a unit set the reason through `GetOffMapInfo` (005570af): 1, 5 or 6 a unit loaded into a holder (`LoadOccupant_005e8715`, 5 for object 0x42, 6 for 0x2a0), 7 a garrison (`GarrisonUnit_005e8830`), 2 a trigger (`ObjectToObject_005b32cb`), 3 a time warp (004ace89), 4 a teleport's caster (004ac57d). Every other use of `+0x7c0` is the player's constructor, destructor, `Reset`, `Save` (0055aaa8), this load and the restore after it (0055a091: each record's unit resolved, 00553bd8, and a record whose unit is gone erased; a file before 0xd7 makes a record for each unit off the map). The user's files hold records with tile -10000 and time 0 in the campaigns (the editor's units placed off the map) and real tiles and times in saved games; the port keeps none |
| 26 | `+0x90c`, the wonders the player holds (`LoadUnitIdList_0040fecc` with ECX `player+0x90c`, 00558bed): the restore after the load (0055a091, 0055a210 to 0055a272) resolves each id and pushes the unit onto `+0x8fc`, the wonder list `RegisterGainedUnit` (0055542d) fills, `UnregisterLostUnit` (00559fb9) empties, `EEPlayer::Save` writes (0055b1f3: each unit's id `+0x24`), the cinematic's end shifts (00554932) and the wonder victory and the computers' wonder attacks read | derived: the port's list is the finished wonders with a stamp (`Unit::wonder_since`, `+0x31c`, restored with the unit). In every user file the list is exactly the player's finished wonders (a foundation of a wonder's class is never listed), and a saved game's listed wonders carry their stamps; a campaign's listed wonders carry the stamp 0, which stands: `EEComplexUnit::ResolveReferences` (005e6024) calls `RegisterGainedUnit` (0055542d) for every finished living wonder with its second argument set for a file of version 0xe2 on, which counts it by class and grants the first one's power (`FUN_005564fb`, after step 24, so a healing wonder's countdown starts full again) but neither stamps it, lists it, raises statistic 16 nor tells the other players; the ticks never register a listed wonder again, so a campaign's wonders count their half hour from 0. The port: `Unit::wonder_listed` beside the stamp, set by `World::register_loaded_wonders` as the load links the units **[sure]** |

**The rest of a player's record [sure, read from `FUN_00627452`, `EEPlayer::Load` and
`TriggerChangeResource_005ac7f5`].** `crate::player_records` puts back:

- **Upgrades.** For the files' version (0xe7) `FUN_00627452` reads the sixteen levels and the
  points word, zeroes the points, and for each stat whose level is above 1 sets the level to 1
  and calls `FUN_00627078(level − 1)`, which adds that many levels and points and raises the
  stat by that many steps from the class's base (one at a time for a float stat, at once for a
  whole one: the same sums). No unit is rescaled, and a class whose upgrade record is null
  (`class+0x410`) takes nothing. The levels come before the units (step 2 before step 4), so the
  port restores them before placing any unit, whose sight is then the upgraded one. Levels are
  not bounded by the records' maxima: the editor changes them freely, and the campaigns give the
  world's class 370 its hit points at level 77 and player 1's class 32 its transport capacity
  at level 101. The port refuses a level above 65536 and counts the levels bought in a byte,
  held at 255 past it (such a stat is past any maximum, so nothing more is bought either way). Older versions take other branches **[not ported: no such
  file]**: below 0x18 the level is not reset before the levels are added, and below 0xd9 stat
  10 (morale) is forced to level 1 and never applied.
- **The queue** (step 18): each node's class id, the head's timer (a float) and the stats. The
  port rounds the timer up to a whole millisecond (the same tick ends it) and keeps four levels
  **[port: the original's queue is a vector]**.
- **Out and the result** (`+0x467`, `+0xa30`): 1 is victory, 2 defeat and out, and out with no
  result is a player who left.
- **Tribute records** (`+0xab8`, two rows of five words): `EEPlayer::AddTributeStatistic_004c00d8`
  adds each tribute to `+0xab0 + 4 × slot + 0x14 × row` (row 0 sent, 1 received, slots 2 to 6)
  and raises row 17 or 18. Player attributes and trigger resources 21 to 30 name them two by
  two, sent then received, from food (slot 2) to iron: setting one writes it and reports row
  17 or 18 at the value, adding or subtracting goes through `AddTributeStatistic`. The loader
  reads `rows × columns` words into `+0xab8 + 4 × (column + 5 × row)` with no bound; the port
  refuses more than two rows or five columns.
- **Events** (step 23): `FUN_0055f047` makes each event with its points at -10000 and loads it
  (`EEPPlayerEvent::virtual_1` 0055e9ee: `+4`, `+8`, `+0x14`, a float `+0x18`, a byte `+0x20`,
  `+0xc`, `+0x10`, `+0x1c`), pushing it at the back, so the list keeps the file's order, the
  newest first. Only the person's list is read (Space, `notes/interface.md` 9.1).

The statistics come with the rule of §8: the load records none, so the file's rows stand as
they were saved. Before this the port counted every loaded unit in rows 13 to 15 and the
start's epochs and techs on top of nothing it read from the file.

## 13. The players' attack events

Every player has an event list (`EEPPlayerEventList` at `player+0x928`, vtable 0082d2a4) of
`EEPPlayerEvent`s (0x24 bytes, vtable 0082d28c): a point (`+4`, `+8`), a seen point (`+0xc`,
`+0x10`), a kind (`+0x14`: 1 an attack, 2 an alert, 3 a flare), the time left in milliseconds
(`+0x18`, a float), a string (`+0x1c`) and whether it is shown (`+0x20`). `Reset` (0055e8e1)
puts both points at -10000, the time at 0, the string at -1 and the flag clear; the constructor
(0055e86a) then takes the points, the kind, the time and the string. The interface reads the
list (Space, the chat log, the minimap's flash: `notes/interface.md` 9.1); the simulation reads
only what an attack shows **[sure, read from the code and the disassembly]**:

- **Raising** (`RaiseAlert_0055edd2`, ECX the list). `EEUnit::TakeDamage` (006172bc) raises an
  attack for the hit unit's owner on every hit of a unit on the map (its tile not -10000), after
  the owner's hook (slot 0x84) and before the hit points fall, the lethal hit too: the point is
  the victim's tile, the seen point the attacker's (that of the unit the attacker's `+0x1e0`
  names, when it names one), or the victim's when there is no attacker or the attacker's tile is
  negative, off the map (the disassembly at 617513 to 617593). A launcher aboard another gives its
  holder's tile (`+0x1d8`, 006174b5); a unit aboard that strikes itself, with no shot, does not:
  its own tile is -10000, so the victim's is seen (mixed game 1120, tick 24,576). The projectile holds its launcher by a counted reference,
  so one that a tech rebuilt while the shot flew is seen at the tile the old unit stood on
  (`shots::Source::rebuilt_at`; powers 963, tick 5,631). The event lasts
  `AlertKindToIndex_0055e9c5(kind)`: 15000.0 for kinds 1 and 3 (`0x82c7cc`), 5000.0 for kind 2
  (`0x82d29c`). It is made and shown (`CreatePlayerEvent_0055ed51`, `ShowFresh_0055e9de`) and
  pushed at the front, so the list is newest first. Before that the list was searched, newest
  first, for an event of the same kind whose point is within `0x6f` squared tiles of the new one's
  (`FUN_00409914`, 32-bit words); if one is found and its time has run out (at or below 0) it is
  dropped (`RemoveEvent_0055f2eb` without its hide); otherwise, found and running, the new event
  is kept but not announced. The announcement and the minimap's flash are the local player's
  (`notes/interface.md` 7.4: an attack flashes the minimap for 10 s, a flare for 20 s).
- **Showing** (`Show_0055ea8b`). For an attack: its owner sees the seen tile
  (`SeeTileAtPoint_0055921b` → `EEPlayer::SeeTile` 00559153, so the allies sharing its sight see
  it too and a first sight is a tile explored), and the flag is set. For the local player, or an
  ally sharing sight with it, a counter of the minimap's grid (`DAT_009183bc + 0x17b598`) is
  raised and the tile redrawn (`MarkTileForRedraw_0051426e`): the interface's. Hiding
  (`Hide_0055e904`) undoes both for a shown attack (`UnseeTileAtPoint_00555f79`,
  `EEMiniMap::UnseeWorldPoint_005141e9`) and clears the flag. Other kinds show nothing.
- **Updating** (`UpdateAlerts_0055f4f7` from `EEPlayer::UpdateUpkeep` 0055c802, after the air
  traffic and before the upgrade queues, with the step's milliseconds `EEPhysics+0x98`; then
  `TrimExpired_0055ef00`). Each event, newest first (`Update_0055ec02`): an attack is hidden when
  `15000 − 5000 < t` and `t − step < 15000 − 5000` on the x87 stack; then, unless `t` is below 0,
  `t` loses the step; then an attack at or below 0 that is shown is hidden. The first test is
  strict on both sides, so at the standard 50 ms step (and any step dividing 5 s) `t` lands on
  10000 and the attack's sight lasts the whole 15 s; at 75 ms it goes after 5 s. The trim then
  drops the oldest while the list holds more than fifteen and the oldest has run out.
- **Sharing.** A peace made mutual (`SetDiplomaticStanceToward` 0055b8e1, 0055b9b3 to 0055ba4a)
  and the shared-sight setter (`FUN_0055bbed`)
  hide every shown event of the players concerned (`HideEvents_0055f342`) and then show every
  event they list (`ShowEvents_0055efae`), run out or not: a run-out attack is seen again until
  the next update hides it. A peace broken (0055bab1 to 0055bb1f) and wonder power 5's lending
  (005545e3, 00559472) withdraw and restore the units' sight alone: the events stay as they are,
  so a former ally keeps seeing the tile of an attack shown as they parted (its later hiding
  unsees it for the owner and the sharers of that moment). A loaded game shows again the events its file marks shown
  (`RepairEvents_0055f396` from the restore after the load, 0055a091; their slot 2,
  `ReturnZero_00628e89`, does nothing). `Clear` (0055ef60: hide and drop all) runs only from
  `InitializeState`, the destructor and `EEPlayer::Reset`, each a fresh world in the port.

**Alerts and flares [sure, read with the disassembly].** `MinimapFlare_0055eda6` (ECX the
list, `player+0x928`) raises an event of kind 2 or 3 with the seen point -10000. An alert lasts
5000.0 (`FUN_0055e9c5` loads `0x82d29c` for kind 2 and `0x82c7cc` for every other kind; the
decompiler shows the x87 return as an integer, which read as "no time" before), a flare 15000.0.
`Show_0055ea8b` acts on kind 1 only, so neither is ever shown, and the update only counts its
time down; but both count toward the fifteen the trim keeps. The raise's search looks only at
events of the new one's kind (`+0x14 == kind`), and its last argument skips it: the flares pass
1. Its result is the announcement (`Announce` 0055f14c, the local player's sound and chat
line): a new event finding a running one of its kind near it is listed but not announced, one
finding a run-out one removes it and is announced. The callers:

| Caller | Kind | Point, player, string | When |
| --- | --- | --- | --- |
| `EEMSendFlare::Execute` 004bd6db | 3 | the message's tile, the sender, then each player of its `+0x884` list (before that one's slot 38) | always |
| player effect 11 (`EESMEffect::Execute` 005ad29b, 005aea13) | 3 | object `+0x17c`'s first unit's tile (its holder's when aboard) or, with `+0x18f`, area `+0x178`'s centre, each player of the spec | the tile on the map |
| `EEUGBuildRepair::EnterInsufficientResources` 0060ca22 | 2 | the site's anchor, the goal's player `+0x38`, 0x273a or 0x7c42 | always |
| `EEMImmediateCargoUnload::Execute` 004b77fa | 2 | the holder's tile `+0x1c`/`+0x20`, its owner `+0x18`, slot 58 of its class when a transport kind (`EEUCTransport`, `EEUCLandTransport`, `EEUCNavalTransport`, `EEUCHelicopterTransport` 0x7c38 at 006264e7, `EEUCFortress` 0x7c39 at 00626670; else 0) | the holder lives with occupants including the passenger, and `TryUnloadOccupant_005eeeb8` fails |
| `EEMLoadGarrison::Execute` 004b8fef | 2 | the named unit's tile, the sender, 0x7c3a | the garrison goal (0x74 bytes, `FUN_00614120`) for the selected units refuses (`+0x70` clear) |
| `EEMUnloadTransport::Execute` 004bf756 | 2 | the message's point, the sender, 0x7c3b | no transport of the selection unloads (`local_5` clear) and the last one tested is a transport kind with occupants |
| `UnloadOccupants_005eeae8` | 2 | the holder's tile, its owner | an occupant finds no tile |
| `GarrisonModeMouse_00658fc2`, `UnloadModeMouse_006591fc` | 2 | the local player's (`DAT_00918374[DAT_00918e84]`), 0x7c41, 0x7c3b | a cursor's refusal: the local peer only |

**The port** (`game::player_events`): each player's events, newest first; `World::harm` raises
an attack after the owner's hook (`raise_attack_event`), `World::raise_alert` an alert
(`raise_alert_event`, for an unaffordable build and a passenger kept aboard,
`World::alert_kept_aboard`), `World::order_flare` the flares (`raise_flare_event`); the upkeep
updates and trims them (`update_events`), `World::resharing` hides and shows them around a
mutual peace or a flag's change, a file's step 23 restores every kind (`restore_events`), and the save (version 163: the
kind and string too; a two-byte count, version 251) and the checksum hold them. **[port]** The
list holds at most 512, dropping the oldest (unseen if shown) past them, where the original's
deque grows. Every hit is listed, near a running event or not, so a list is about its player's
hits of the last 15 s: the user's 52 saved games hold up to 314 for one player, eleven of them
more than the 128 the port held before (step 23, counted 2026-12-14). Since an attack hides 5 s
after it is raised, the bound changes sight only when more hits than it land within 5 s. The other raisers
(2026-11-28): the garrison order's refusal (`World::order_garrison`, 0x7c3a at the building,
once a message: the port's citizens each take the order, so a second identical alert in the
same tick is not listed again, `raise_message_alert`), the unload order's (0x7c3b at the point,
`game::group_unload`: the message runs on the whole selection as members, and a group whose
transport, its first loaded one or once any group found one its leader, refuses the point
alerts, so at most one a group), `UnloadOccupants`' passengers
left aboard (`World::unload`, slot 58's string at the holder, -1 for a holder of no transport
kind), and the trigger flare (`Triggers::trigger_flare`, `World::raise_trigger_flare`: flag
`+0x18f` set the area's centre, else the object resolved again for each player and its first
unit's tile, or its transport's; the scenario reader's name `flare_at_object` is the old,
inverted reading). The cursors' alerts are the local peer's in the original, so the peers'
lists differ there, and the port, one world for every peer, leaves them out.

## 14. The player's initial state, field by field

`EEPlayer::InitializeState_00557182` runs only from the two constructors (00553c81, 00553ee0),
so its clearing of the active groups (`+0x838`, slot 0x24) and its release of the viewed unit
(`+0x9d8`) act on empty state **[sure]**. What each default is and where the port holds it:

- **The port's own defaults** (`World::new`, `Player::starting`): the stockpile `+0xaf8..+0xb08`
  0, the stances `+0x9e4[17]` war toward every other slot, the conversion susceptibility `+0xa34`
  1.0 (read by 005fff1b), the elevation bonus `+0xa3c` 0, shared sight `+0xb3f` on, the
  population bonus `+0xb1c`/`+0xb20` 0, the healing power `+0xb42`/`+0x9c8`/`+0xa40` and spread
  `+0xb3d` off, the result `+0xa30` 0, the tributes `+0xab8[10]` and the scenario variables
  `+0xa44[10]` 0, the attack events emptied (`Clear` 0055ef60, §13), the statistics cleared
  (0055dde0), the tech tree copied from the base tree (005bb2ed, 005bc9b1), the per-class
  upgrade records over 0x300 classes (00627765), and two air traffic controllers (00542786).
- **Counted afresh**: the hero limit `+0xae8` 1 (`LIMITED_UNITS_MAX`), the limited units
  `+0xb24`/`+0xb28`, the population `+0xb10`, the units that keep the player in `+0xb14`, the
  Citizen producers `+0xb18`; the computer state `+0xa28`, `+0xab4`, `+0xa70[17]`.
- **Rewritten by the game's creation**: the chat type `+0x9e0` and the starting citizens
  `+0xa6c` (`CreateGame`).
- **Restored for every player** (since 2026-12-23): the selection `+0x9bc` and the twenty saved
  groups `+0x964`, which are lockstep state (`game::saved_selections`). `EEGroup::RepairPointers`
  (005f6f62) adds each listed unit it finds, whoever owns it, with no message to any peer. So
  the first order after a load can come with no selection before it: NeoEE's citizen, selected
  when the game was saved, was sent to gather by a bare 0x51, which the port ran on nothing.
- **Not needed**: the interface's copy of the selection `+0x9c0` and `+0x9c4`, the order sound timer
  `+0xae0`/`+0xae4`, the earthquake shake `+0xb48`, the interface bytes `+0xb45` and
  `+0xb46` of another machine's player,
  the unit-hack class `+0xa2c` 0x300, a string at 0055d817, the tribute tax `+0xa38` (0.4,
  section 5, found from the techs), and fields no code reads: `+0xb40` (tech attribute 39),
  `+0xb3e`, `+0xaec`, `+0xb0c`.
- **The custom chat recipients** `+0xb2c[17]` start at 1 (`lockstep::original_chat::Channels`,
  `CUSTOM_ALL`). `EEPlayer::Load` step 11 reads each player's from the byte after each stance
  (`scenario::players::Player::chat_custom`), and nothing else resets them; every campaign and
  multiplayer scenario of the user's files holds 1 for every slot, as the editor's new player
  saves it (the port's `scenario::blank` writes 1 too). They touch no checksum term directly,
  but the diplomacy form's OK (005c5995) sends an 0xa2 for each other player's box
  (1 below `DAT_009183cc`) that differs from its flag, and the boxes start ticked from the
  flags, so with flags at 0 a peer unticking a box would send nothing where the original sends
  a message, and the checksum counts every message addressed to everyone (`DAT_00919b68`). The
  LAN game (`app::won::playing`) starts each player's flags from the scenario (else 1), sends
  an 0xa2 only for a changed box of another player, and an 0xa1 only when the chat type changed
  (a radio button's click, 005c23b7, sends it; the diplomacy form's OK never does) **[likely:
  that the original's radio button sends nothing on a click of the button already set]**.
- **Gaps elsewhere, not here**: the shift mode `+0xb49` (0, as the port's implicit off) is read
  by `AirplaneAvailableToLaunch_00600a5c`, which the port lacks.

## 15. Cheat codes **[sure, read from the code; the phrases are the language library's]**

`EECheatCodes` (vtable 0082c744, built by `EECheatCodes_0051f98b`) holds two maps: each phrase,
lowered (`_mbslwr`), to its code, and each code to whether a network game refuses it
(`AddCheatCode` 0051fa0c; both inserts keep a key already there). `Init` (005205aa) registers
the language library's strings 0x779e to 0x77ce with codes 1 to 0x1b (code 10 and 0x13 have
none; string 0x77a2 is registered twice, for code 5); only codes 1 and 2 are refused online.
`LookUp` (005209b6) gives 0 for an unknown phrase, and 0 for a refused code when the
communications object says the game is networked (`DAT_0091984c + 0x2e`).

The chat's send button (`EEUIECESendMessage::ProcessEvent` 005c28d6) reads the line with
`FUN_00520a17` only when the world allows cheat codes (`+0xb9a`): a line starting `goto` with
three space-separated words centres the camera on that map point's tile; one starting `find`
with two or three words centres it on unit `P·2^24 + N` (or `N`); any other line is a cheat.
The line's last two characters are read with `atoi` as the argument; if that is not 0, or they
are " 0", they are cut off, with one more character when the number is above 9 (unsigned). The
rest, lowered, is looked up, and a code found is sent as `EEMCheatCode` (0x85: code at `+0x10`,
argument at `+0x14`, `EEMCheatCode_005c29fb`) before the line goes as `EEMInGameChat`.

`EEMCheatCode::Execute` (004b4e6a) calls `ApplyCheatCode_00520339(code, sender+0x45c, argument)`,
which returns at once unless the world allows cheat codes, then switches:

| Code | What |
| --- | --- |
| 1 | kill every unit of player `argument` (`CheatKillPlayerUnits_005208fc`); with `argument` 10 past a player, that player's units the local player has as `+0x9d8` or in `+0x9bc` are spared; a simple unit's `+0x40` is emptied, and a resource (unit class 1) queued for delete |
| 2, 0x1a | `EEPhysics::EndGame_00545d2a` with victory when the cheater is (2) or is not (0x1a) the local player (`CheatWinGame_00520fca`, `CheatLoseGame_00520f98`): every player still in marked out with that result |
| 3 | `MarkAllTilesExplored` for the sender (`RevealMapForPlayer_00520d0d`) |
| 4 | the local player, if it is the sender, sends `EEMMakeWorldVisible` (`CheatMakeWorldVisible_00520e33`), whose `Execute` (004b99db) turns the sender's `+0x465` over |
| 5..9 | 1000 more gold, food, wood, stone, iron (slots 5, 2, 3, 4, 6) through player slot 18 (`CheatAddResource_0051faaa`) |
| 0xb | 100,000 more of stone, gold, wood, food, iron |
| 0xc | `AdvanceToEpoch(argument − 1)` when that is 1..13 and above the tree's `+0x4e4` (`CheatAdvanceEpoch_00520f3e`) |
| 0xd | `+0xb41` (instant build) turned over (`CheatToggleInstantBuild_00520f75`) |
| 0xe..0x12 | gold, wood, food, stone, iron emptied (`CheatClearResource_00520ffc`) |
| 0x14 | each resource emptied |
| 0x15 | 100,000 of each, codes 3 and 4, instant build turned over, then code 0x16 |
| 0x16 | `MaxOutAllUpgrades_00520e8a`: for each class and stat that `CanStartUpgrade` allows (asked once), `ChangeUpgradeLevel(+1)` until the level is one past the record's maximum, points ignored; then the class's queue erased (`FUN_00555c1a`) |
| 0x17 | six chat log lines of phrases on every peer (`FUN_0051facd`; `game::cheats::LIST_LINES`) |
| 0x18 | mana (`+0x2d0`) refilled to stats `+0x148` for complex units whose `+0x2cc` runs (`FUN_00520de3`) |
| 0x19 | hit points to stats `+0x144` for every unit with any (`CheatHealPlayerUnits_00520da6`) |
| 0x1b | flight time `+0x28c` refilled to stats `+0x130`; a unit with none left has a `+0x335` outside 0 and 1 set to 1, which never happens in play (`FUN_00520d2e`) |

The instant-build flag sets an upgrade level's timer to 1 ms as it starts (`StartNextUpgrade`
0055a5cc) and holds it at 1 ms while it counts down (`UpdateUpkeep` 0055c802); it also makes
production 1 ms (`StartNextProduction` 005ef9ff, `UpdateProduction_00624df8`) and building
instant (`ComputeBuildProgress` 0060bf56, `RepairBuilding_0060cb04`, `DoWorkStep_0060d7a5`):
a production starts at 1 ms and, what is left taken to −1, finishes (or retries) on its next tick;
one build or repair action restores every hit point the site's root is missing (the builder's
owner's flag), before the minimum of 1, the cap and the second action's correction; the
builder's shown time is 1, the interface's. Ported in `World::produce` and
`World::instant_share` (`World::build_tick`, `World::repair_step`).
In a WON room the cheat byte is always cleared (0067d925 stores 0 at the options' `+0x404`,
`DAT_00918c20`), so a NeoEE lobby game neither parses nor applies a cheat; the port's
`cargo lan won-join` gives the world the lobby's byte.
`EEMIncrementEpic::Execute` (004b7c49, 0x6c) advances the sender's tree one epoch.

The port: `game::cheats` (the phrase table, the chat's reading, `World::apply_cheat` and its
helpers), `Action::Cheat`, `Action::IncrementEpoch` and `Action::ToggleWorldVisible`, decoded
from 0x85, 0x6c and 0x55 by `lockstep::original_diplomacy`; the app's chat sends the cheat
(`speak`), centres the camera for `goto` and `find` (`World::chat_camera_point`: the tile's
integer corner, `CenterOn` 0051ec85 then setting the height), and posts the phrase list's six
lines as game messages on each peer that ran code 0x17 (`list_cheats`, from
`World::take_cheats_listed`). The send button sends any line of one character or more, spaces
too (the edit box's length, `+0xc`), to every peer (0xff), and closes the form (UI event 0x419,
`FUN_00661db4`). Code 0x1b's `+0x335` branch changes only a byte outside 0 and 1, which no
writer of a unit's `+0x335` stores (the fuel crash 00620122 clears it to 0), so it is a no-op
in play.

## 16. The saved game's checksum and the tally **[sure, read with the disassembly]**

A scenario or saved game keeps a checksum chunk (kind 1, `notes/saved-games-format.md` 7) whose
word `FUN_0054020b` computes as the game is saved: `EEWorld::AddChecksum` (0052e5ac) into a new
`EEPChecksum(0)`. `ReportChecksumComparison_0053bb63` computes it again after a load to print
"Game state checksum = %u" and "wrong checksum ..." to the debug output; a mismatch stops
nothing, and the peers never exchange it (the lockstep sum is `notes/parity.md`).

- **One entry.** Out of verbose mode `ESChecksum::AddChecksum(name, value)` (`Low-Level
  Engine.dll` 1001cfb7) adds every value into the last entry (1001d008, which makes one when
  there is none), so the chunk holds one pair with an empty name, and the word is the wrapping
  32-bit sum of every term below. (Verbose mode, 1001d1a6, would keep one named entry each.)
- **The world** (`RTSWorld::AddChecksum` 0053b7e9): each player of the array `+0x74` below the
  count `+0xcc`, in slot order, through its slot 4; the map's slot 0 (`EEMap` 0054aa13 calls
  006048ab, a bare `ret 4`: nothing); "RTSWorld", the count `+0xcc`; then `EEWorld`'s
  "EEWorld", the map seed `DAT_0091977c + 0x54`, the generic chunk's word (kind 2).
- **A player** (slot 4 is `EEPlayer::AddChecksum` 005568b6 in both player vtables, the person's
  and the computers', 0082d13c and 00827b44): first `RTSPlayer::AddChecksum` (0055fa5c): the
  name `+0x24` by `UWideString::GetChecksum` (1008106c: each byte as a signed char times its
  place plus two, summed, times the length; "UWideString (%s)"), "RTSPlayer HashChecksum" 0,
  and "RTSPlayer" the unit count `+0x460` plus ten times the number `+0x45c` plus the next serial
  `+0x458` (`lea eax, [eax+4*eax]` then `lea esi, [edx+2*eax]`, disassembled). Then the tree's
  entry (`EETechTree::AddChecksum` 005bbb15, `notes/economy.md` 4.6.1), then "EEPlayer", the
  seven stockpile words `+0xaf0..+0xb08` plus the population `+0xb10`.
- **Against the files.** In the user's 52 saved games from the original, the word equals this
  sum over the loaded players with the file's names, unit counts and populations to the word,
  in every one. The few saves that once came out a few units under it were the port's error,
  not the original's **[sure, 2026-12-03]**: the
  port took a player's next serial (`+0x458`) as one past its highest unit's, where
  `RTSPlayer::Load` (0055fc01) restores the file's, which is past the units made and deleted
  before the save too (a player's diagnostic showed every difference to be its serial's, the
  stockpiles equal). The port now keeps the file's (`World::restore_next_serial`), so the
  units a resumed game makes take the original's ids. The port's own counts still differ in
  most: it recounts `+0xb10` afresh where the original's is the count of the player's last
  update, and its lists lack some units the file holds (path points). The campaigns' words are
  their editors' trees, which the start's set-up changes on loading, so they are not compared.

The port: `game::saved_checksum` (`name_checksum`, `World::player_saved_checksum`,
`World::saved_game_checksum`, `World::write_saved_checksum`), checked by `users_campaigns`'
`every_saved_game_keeps_the_checksum_of_its_players`. A save in the original's format
(`app::original_saves::save_over`) writes the chunk afresh, as `FUN_0054020b` does: the verbose
byte 0 and one entry with an empty name holding the word over the players the written players
chunk holds, with the seed the file's generic chunk keeps.

**The tally `+0xb0c`.** `OnUnitGained` (00555ce7) adds the gained unit's class word `+0x594`
(`dbobjects` 0x320, copied by `EEUnitClass::EEUnitClass` at 0061cb9c; `gained_tally`: 50 for
Town Centers and Houses, 5 for heroes) and `OnUnitKilled` (0055c397) takes it off, except for a
building not yet finished (slot 0x54 true and `+0x340` clear), which was never gained. `Reset`
zeroes it and only `EEPlayer::Save` reads it, so it is the sum over the player's living finished
units, and in every saved game it is (but for a player out of the frozen game). The port
derives it (`World::gained_tally`) and writes it as it saves a player
(`original::save_players`, `scenario::rewrite::PlayerState::tally`). It is not in the checksum.

## 17. A person on a file's computer seat **[sure for the calls, read 2026-12-03]**

`CreateGame_0052599b` seats each person in the next free slot; where the file's player there
is a computer player (slot 29, `IsHuman`, false) it marks the AI (`+0xf03 = 1`, at 00526612).
`CreatePlayers_0052f327` makes two passes over the players. The first puts each into its slot
(`RTSWorld::SetPlayer` 0053ba03), queues its units for the world (`QueueUnitForWorldAdd_0053b8e7`
with no hint) and starts its tree (`EETechTree::SetUpAtGameStart` 005bc173), whose replayed
epochs reach the player's hook: a computer player draws its favorites, a human catches up the
computer players already seated below it (`notes/world.md` 7). The second, only for a loaded
file (the world's `+0x4fc`), runs each player's slot 8 (`EEComputerPlayer::Update` 0043d8ed or
`EEPlayer::Update` 0055a091, the post-load pass) and, for a marked computer player,
`ReplaceComputerPlayerWithHuman_0052da13`; then the queue is flushed (0053b8ac).

The replacement, in order: the queue flushed, so every unit queued so far is placed on the world's
list; a new `EEHumanPlayer` (004a0141, no draw) loaded from the old player's `EEPlayer::Save`
through a memory file, its units restored with their ids, each made first with a bob phase drawn;
the old player's units taken off the map, killed (one draw for each that held a place on a
resource, 005f007a), queued for delete and unlinked (`DeleteQueuedUnits` 0055f947); every other player's sight list (`+0x888`) losing the old player
and appending the new; the seven classes' media references moved (display only); the new player
set into the slot and its tree's (005bc93e); its units, in the order the load restored them,
queued again with no hint; its tree started again under the loading flag, whose replay of the
starting and stored epochs reaches the human's hook (`EEPlayer::OnTechResearched` 0055a569,
ids 0 to 13): for each epoch, every computer player in slots 1 to the players in use is caught
up (`ScheduleEpochCatchUp` 00431533, one draw each), those above the seat included, since every
slot is filled by now; last, the new player's slot 8, which builds its towns from its units.

So after the pass the seat's units stand last on the world's list's walk of placements: each
placed before every unit of its key, the last restored first, and all before the other players'
units of their column. `SetUpGame` rebuilds the active list from that list (`FUN_00530989`), so
the tick visits them after the others of their column. The seat has no AI any more: the set-up
gives its towns their patrol points (slot 36, `RefreshTownGroups` 0055c7c0, three draws a
point), and the start restarts no computer player there and makes no points for it.

**The port** (`game::seated`): `World::seat_people`, before `game::original::load`, takes the
seats; the load, once the file is in, runs `World::replace_seated_computers`, which clears the
seat's computer kind and the favorites its first replay drew, makes the catch-up draws (for each
epoch the seat's tree holds researched, each computer player still seated, in slot order), and
takes the seat's units off the world's list and places them again in table order with no hint.
The seat's towns are built twice, as the computer player's `Update` and then the copy's build
them before the next player's (`World::build_towns_after_load`): the first towns' ids stay spent
on the world's counter (`+0xb6c`), so the seat's towns and every later player's take the ids the
original gives them (since 2026-12-14).
`World::order_start_list` puts a replaced seat's units first in their column, a later seat's
before an earlier one's, as the list holds them. The set-up and the restore ask
`World::loaded_with_ai`, the chunk's computer records less the replaced seats. The units keep
their slots, ids and fields, as the copy does; the towns are rebuilt from the same units in the
same order **[likely: the same towns]**; the sight lists are derived in slot order
(`crate::sharing`), where the original's now list the seat last, which changes no counter.
That list (`+0x884`, its items from `+0x888`) is also each player's list of allies, whose order
a computer ally's aid, flares and idle transports walk, so the seat goes to the back of each
other player's (`World::seat_goes_to_the_back`, since 2026-12-14). The replaced seats are saved (version 219).

**Reached**: the start (`start_loaded_game`) and the computer players' restart
(`restart_computers`) ask `World::loaded_with_ai` since 2026-12-12, so a seated person's towns keep
the points the set-up made and no pool restarts there. The app seats its people
(`Sim::seat_people`), and so do `cargo lan won-join` and `won-serve` (`Peer::seat`) and, since
2026-12-15, `cargo capture replay` with `--computers seated`, before the file loads. No recording or capture has a person on a file's computer seat yet (the four
replays seat the original on the human player 1; `game/captures/neoee-6.pcapng` likewise), so none
checks it.

## 18. A replaced unit in the player's lists (`ReplaceUnitsInGroups`) **[sure, read with the disassembly of 00558fa5]**

At a tick's end, when units were replaced in the tick (a tech's conversion, a full garrison's
upgrade, a gate's rebuilt parts, an owner change; `EEPhysics::ApplyUnitReplacements_00547025`,
`notes/calamities.md` 5.2), every player but the world's runs its slot 39,
`EEPlayer::ReplaceUnitsInGroups` (00558fa5), on the list of pairs:

1. Each unit on its list (`NextUnit_00558f13`) asks its goals to replace each pair
   (`FUN_005ee5b3`; `game::unit_swaps`). The same function then empties the unit's build queue
   (`PopBuildQueue_005ede39`, which keeps what is still in the world, the old units too) and
   fills it again: for each site, for each pair in order, the new unit where the site is the
   pair's old one, else the site itself, appended unless queued (`AppendToBuildQueue_005e8b19`).
   So a citizen still builds or repairs a building rebuilt while it waited in its queue; with
   more than one pair the old one is also put back, and the next pop passes over it.
2. Its two air traffic controls (`+0x9cc`, `+0x9d0`) each run
   `EEAirTrafficControl::ReplaceUnits_00543710`: for each pair, an old airplane's size
   (`class+0x558`, unit class 3) leaves the total `+0x1c` and a new airplane's joins; in each
   airport's two queues the old airplane is replaced in its place by the new one when that is an
   airplane, else erased with `AirportEntryRemoveAirplane_00542d4e`, which clears the erased
   unit's clearance `+0x336`. The old airplane is still queued: its kill leaves no queue.
3. For each pair with both units, in order:
   - the selection (`+0x9bc`): when it holds the old unit (slot 3, 0xc), the old unit leaves
     (slot 10) and, when the two units' owners (`+0x18`) agree, the new one joins (slot 1);
     then the interface's selection (`+0x9c0`) becomes a copy of it
     (`EESelectedGroup::CopySelection` 005f92ff: the members, the flag `+0x44`, the saved group
     it came from `+0x3c`, and the time);
   - each of the twenty saved groups (`+0x964`): the same test, erase and append
     (`EESavedGroup::RemoveUnit` 005f90dc, which tells the interface when the leader goes, and
     `EEGroup::AddUnit` 005f62fd, a plain append);
   - for the person's player, the interface's refresh (`PostThreadMessage424Once_00662165`);
   - a new unit whose class repairs as a site (`class+0x612`) and is not finished (`+0x340`)
     becomes a repair site (`AddRepairSite_005553f2`);
   - when the wonder set (`+0x8f8`) holds the old unit, the new one takes its place there
     (`FUN_0055cf1d`).

A list holds only its player's units, so the owners agree exactly when the new unit is the
list's player's.

**The port.** The goals are `game::unit_swaps` (`World::replace_in_goals`) and the selection
the world keeps is `World::replace_in_selections`. A rebuilt unit keeps its slot
(`game::rebuilt`), so an airplane keeps its place in the queues and the totals are derived;
`game::swap_log` takes a new unit that is no airplane out of the queues. The saved groups and
the decoder's copy of each selection live in `lockstep::original_orders::Selections`, and the
person's selection and groups in the app's `select::Selection`: both follow the world's log of
the swaps applied (`World::unit_swaps_logged`, each pair with its new unit's owner at the tick's
end) before the next inputs (`Selections::follow_swaps`, from `original_feed`) or the next frame (`Selection::follow_swaps`, which also makes the copy into the
interface's selection). Every player lists an unfinished wall's replacement as its own repair
site (`World::list_replacement`, `game::repair_sites`); the wonder set is derived from the
finished units, where the rebuilt unit keeps its slot.

## 19. The viewed unit **[sure, read from the code]**

`EEPlayer+0x9d8` is the one unit a player looks at without having it in the selected group
(`+0x9bc`). It is lockstep state: the selection messages set it on every peer, and the scenario
objects' selection test (`EESMObject::Resolve` 005b5cae) takes it as selected, so a trigger can
wait for a person to click another player's building. Ported in `game::viewed`.

- **`SetViewedUnit`** (0055bb9f, unit, flag): a unit given with the flag empties the group; the
  old unit's reference is let go and the new one's taken. No unit leaves the group alone.
- **`AddUnitToSelection`** (00554e85, unit, flag): with the flag, another player's unit is viewed
  only when the group has no leader, and the player's own simple unit does nothing; without it, a
  simple unit is viewed when the group is empty. Any other unit drops the view and joins the group.
- **`SelectUnits`** (0055b3fb), **`AddUnitsToSelection`** (00554887), `SelectUnitsByIds`
  (00554640) and **`UnselectAll`** (0055c618) drop the view first. The saved groups' messages and
  0x96 leave it.
- **`RemoveUnitFromSelection`** (00559e80, and by id 005598b4): the viewed unit, or any simple
  unit, drops the view; any other leaves both groups. `TakeUnitOffMap` (005ef8a8) calls it for
  every player, so a unit that boards, lands in an airport, garrisons or is lifted leaves every
  selection and view at once, not at the next upkeep. The upkeep's own sweep (`RemoveInvalidUnits`
  005f960d) spares held airplanes, which only matters for those a file restored in a selection.
- A cinematic's start unselects all for players 1 up (005a1cda), group, bits and view.

**The interface's copy.** A person's own click is run at once on a second group, `+0x9c0`
(`RunOnSecondarySelection_0055636c`): the two groups change places, the message runs with its
sound on, the groups change back, the unit it viewed becomes the panel unit (`+0x9dc`,
`SetPanelUnit` 0055bb7c) and the lockstep view is put back. The port's interface keeps its own
selection the same way: `select::Selection`'s `selected` is the second group and `inspected` the
panel unit, and `Selection::tell` sends both to the simulation. Over a game the original hosts,
the port sends a selection only with the orders that need it, so a mere look is not sent **[port]**.

## Implications for the port

`game::victory` ports the decision of §10.2 over the teams of `game::teams`. The wonders'
powers (§9.7) pass power 4's holders to `game::team_bonus`. The end's chat line (§10.5) and
summary (§11) are ported. There are no other game variants to port: `EEVictoryCondition` has one
subclass and `dbgamevariant` changes no victory rule (§4, §7).
