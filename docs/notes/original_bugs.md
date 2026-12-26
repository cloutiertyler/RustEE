# The original's own bugs, kept on purpose

A list of the places where *Empire Earth* itself (base 1.13, and NeoEE, which patches the same
executable) does something its authors almost certainly did not mean, and the port does the same.
The port keeps them because in a network game every machine must compute the same thing: put one
right on our side and a game against NeoEE splits at the first moment it matters.

**How to read a row.** "Meant" is our guess from the code around the slip, never something the
original says. "Kept in" is the file under `crates/` and the function to put the label in. "Sure"
is about the behaviour: *sure* where the source comment or note cited says it was read in the
disassembly or marks it **[sure]**, *as read* where it was read but nothing says how closely, and
*likely* where the note says so. Whether it was a mistake is a judgement every time; the rows where
that is really open are in section 7.

**Most labels are not in the code yet** (rows 55 to 63 are). Each row carries the one line to add above the statement or
function that keeps the bug, so that `grep -rn "ORIGINAL BUG" crates` lists them all.
Wrap one that passes 100 columns where it is put.

This list was gathered on 2026-12-22 from the comments in `crates/`, the notes, and the commits of
the night before. Nothing was disassembled again for it, so a row is as good as the comment or note
it came from, and a bug nobody remarked on when porting is not here.

## 1. Fighting and moving

| # | What the original does | Meant | Address | Kept in | Sure | Label |
| ---: | --- | --- | --- | --- | --- | --- |
| 1 | A unit looking for an enemy in its line of sight tests whether its owner can see the *first neighbour* on each side of the unit list, and uses that answer for every candidate on that side. | Ask it of each candidate. | EnemyUnitInLOS (its `local_18`, `local_24`) | `game/src/behavior/attack_conditions.rs` `enemy_unit_in_sight` | sure | `// ORIGINAL BUG: visibility is asked of the walk's first neighbour, not of each candidate.` |
| 2 | Aiming ahead of a moving target, the cosine adds `2·dz` where a length needs `dz²`, and `dz + dz'` where a dot product needs `dz·dz'`. The lead is wrong wherever heights differ, and can be not a number. | The usual three-term length and dot product. | 0062c963 | `game/src/behavior/ranged.rs` `lead_cosine` | sure | `// ORIGINAL BUG: the height terms are added where they should be multiplied (0062c963).` |
| 3 | The trim meant to cut a path that passes back over the unit's own tile never cuts: it compares a tile centre's y (a half) with a whole tile's y, then floors the answer to 0. The unit walks the loop. | Compare tiles with tiles. | 004a2214 (004a230d..004a2318) | `game/src/paths.rs` `append_and_push` | sure | `// ORIGINAL BUG: TrimPath (004a2214) compares a tile's centre with a whole tile: never cuts.` |
| 4 | Smoothing a ship's path, a waypoint kept without the water test leaves "the last kept point" at the last one that *was* tested, which is the map's corner (0, 0) before any was. | Remember the point just kept. | 006291a0 | `game/src/smoothing.rs` `smooth_ship_path` | as read | `// ORIGINAL BUG: a point kept untested does not become the last kept point (006291a0).` |
| 5 | A ship refused a step remembers the last object looked at on *any* of its tries, so one from an earlier try can be named as what blocks it. | Forget it before each try. | 00550300, 005521a8 (`local_30`) | `game/src/physics.rs` `naval_step_along` | likely | `// ORIGINAL BUG: the object looked at is not reset between tries (local_30).` |
| 6 | Ordering several kinds of transport to unload together, the "found one with passengers" flag is not cleared between kinds, so every later kind takes its leader without looking for a loaded one. | Clear it for each kind. | 004bf756 (`ebp-1`) | `game/src/group_unload.rs` `unload_group` | as read | `// ORIGINAL BUG: the found flag is never cleared between kinds (004bf756).` |
| 7 | Airplanes launched together copy the airport's queued commands, but each is tested, and given its fallback point, by the command copied *before* it. | Use the command being copied. | 0060179c, 006017b1 (`local_c`) | `game/src/behavior/launch_copies.rs` `copy_tails` | as read | `// ORIGINAL BUG: each command is judged by the one copied before it (0060179c, 006017b1).` |
| 8 | In the first 5.5 seconds of a game the cutoff for old path requests is the time itself, so a scan then counts none of them as repeats. | Count them all. | 004a3a54 | `game/src/paths.rs` `scan` | as read | `// ORIGINAL BUG: under 5.5 s the cutoff is now, so no request is counted (004a3a54).` |
| 9 | A tile seen by 255 sources reads as unexplored: the counter goes to 256 and every reader takes its low byte. | Stop at the top, or read all 16 bits. | 00519f4f, 00519e26 | `rts_engine/src/map.rs` `visibility` | sure | `// ORIGINAL BUG: only the counter's low byte is read, so 255 sources read as unexplored.` |
| 61 | A loaded transport ordered to unload where another ship already lies finds no way round it, gives up its order when it meets that ship head-on, and idles short of the shore with everybody aboard. | Wait, or land beside it. | 0054fcfc to 0054fd8a | `game/src/head_on.rs` `give_up` | likely | `// ORIGINAL BUG: a ship on its way to unload gives its order up here too (0054fd0d).` |
| 67 | A unit Time Warp lifts comes back level, facing where its transformation's *first* column headed. One that leaned both ways is turned by about the product of its pitch and roll, a degree for a tank on a steep corner. | Read the heading of the forward column, which holds the facing whatever the lean. | 004acf82, 004ace62, `lle` 10046adc | `game/src/displace.rs` `warp` | sure | `// ORIGINAL BUG: the first column's heading, which a lean both ways turns (004acf82).` |

## 2. Citizens, buildings, techs and herds

| # | What the original does | Meant | Address | Kept in | Sure | Label |
| ---: | --- | --- | --- | --- | --- | --- |
| 10 | When a town loses a building its counters are not lowered: each decrement writes back the value it read. | Lower them. | 004a6eef (from 004a6f7c) | `game/src/town_list.rs` `town_remove_building` | sure | `// ORIGINAL BUG: the counts are written back undiminished (004a6f7c).` |
| 11 | A negative repair or build step is priced as a huge positive one, so the citizen is told it cannot be afforded and the correction is skipped. | Read the step signed. | 00556854 (00556881, 00556888) | `game/src/behavior/citizens.rs` `affords_repair` | sure | `// ORIGINAL BUG: a negative step is read unsigned, thousands of times the price (00556881).` |
| 12 | A citizen looking for its next farm round several granaries carries the step counter from one granary to the next, so later ones are searched only in part. | Start again at each granary. | 0060c52e | `game/src/behavior/farms.rs` `tend_next_farm` | as read | `// ORIGINAL BUG: the step counter is not reset between granaries (0060c52e).` |
| 13 | Choosing which animal bears a calf, each candidate is stored *before* its calves are compared with the fewest, so the front-most wins. | The one with the fewest calves. | 0049da90 (0049dd35) | `game/src/births.rs` `choose_mother` | sure | `// ORIGINAL BUG: the candidate is stored before the compare (0049dd35): the front-most wins.` |
| 14 | A unit won by conversion is counted twice in its new owner's statistics: once as it is added, once as it changes hands. | Count it once. | 00638670 (00638883) | `game/src/transfer.rs` `count_converted` | likely | `// ORIGINAL BUG: AddUnit has counted it already, so a converted unit counts twice (00638883).` |
| 15 | The wonder countdown subtracts unsigned, so a wonder whose stamp the end of a cinematic moved past the present wins at once. | Treat a stamp in the future as no time held. | 005a18d0, 00554932 (the stamps) | `game/src/victory.rs` `team_holds_its_wonders` | as read | `// ORIGINAL BUG: the difference is unsigned: a stamp past now wraps and wins at once.` |
| 62 | Joining a new wall to an old one, a piece with walls on two sides becomes a post when a new piece is laid on its east or south, but not on its west or north: the difference in tiles loses its sign, so −1 counts as four billion. | Count all four sides. | 0062e73b | `game/src/wall_lines.rs` `mark_junctions` | sure | `// ORIGINAL BUG: a tile just laid west or north of the piece is not counted.` |
| 63 | Counting the walls round an old piece, each tile's newest unit is asked over and over for every unit on the tile, so a soldier or a patrol point come after a wall hides it, and a unit there before it counts as another wall. | Ask each unit on the tile. | 0062e73b (0062e7c1) | `game/src/wall_lines.rs` `walls_around` | sure | `// ORIGINAL BUG: the newest unit answers for every unit on the tile (0062e7c1).` |
| 66 | In a saved game, two references that name the world's first unit (id 0) are read as none: the unit that launched a projectile, and a healer's patient. | Test for -1, as the other references do. | 005e6024 (`+0x1e0`), 00612d52 | `scenario/src/players.rs` `Links::refers`, `game/src/restore_goals.rs` `target_of` | as read | `// ORIGINAL BUG: this one word is none when it is 0 too (005e6024, `+0x1e0`), so what the` |
| 69 | A unit saved in stance Harass or Cautious (positions 3 and 4) is loaded in its class's own stance, though the save writes the one it held. A hard computer player's explorers hold Harass. | Give back every stance the save writes. | 005e6024 | `game/src/restore.rs` `stance_of` | as read | `// ORIGINAL BUG: positions 3 and 4 are cleared as a word that names no stance (005e6024).` |
| 68 | A runway piece deleted while its Airport is a site is given hit points by the site's builders, who raise every part of the chain without asking whether it lives. Nothing stands there, yet it sees its tiles once the Airport is finished, and enemies attack it. | Skip the dead parts in the builders' walk. | 0060d980, 005ea2aa, 005ef17b, 0060b5cb | `game/src/units.rs` `Unit::standing` | sure | `// ORIGINAL BUG: a dead piece that builders raise sees and is shot at (0060d980).` |

## 3. Calamities, triggers and scenarios

| # | What the original does | Meant | Address | Kept in | Sure | Label |
| ---: | --- | --- | --- | --- | --- | --- |
| 16 | A plague first lists the tiles under a calamity immunity, then never reads the list. | Spare what stands on them. | 004ab5df, 004ab91b | `game/src/calamity.rs` `infect` | sure | `// ORIGINAL BUG: the tiles listed first (004ab5df) are never read.` |
| 17 | A battle cry (and the Resonator) does the same, so units under an immunity are taken too. | Spare them. | 004a9aa2 | `game/src/calamity.rs` `shake_morale` | sure | `// ORIGINAL BUG: the immune tiles listed (004a9aa2) are never read: the immune are taken.` |
| 18 | A trigger that changes a class's armour writes `current - base + change`, so a second change loses the class's own armour. | `current + change`. | 005b80ff (005b8240, `fsubrs`) | `game/src/attributes.rs`, the armour case (`stats.armor[slot]`) | sure | `// ORIGINAL BUG: writes current - base + change, so the base is lost (005b8240).` |
| 19 | A trigger condition on armour attribute 22 reads attribute 21's armour, and 44 reads 43's: the jump table sends both to one case. The third armour can never be tested. | Read the third armour. | 005b7348, 005b75d5 | `game/src/triggers/stats.rs` and `game/src/triggers/x87_stats.rs`, `armour_slot` in each | sure | `// ORIGINAL BUG: the jump table sends this to the case before it: slot 2 is never read.` |
| 20 | A trigger area's tile list is not emptied before it is built again after 3000 ticks, so its tiles are listed twice, then three times, and random picks draw from a longer list. | Empty it first. | 005aa1e1 | `game/src/triggers/placement.rs` `area_tiles` | sure | `// ORIGINAL BUG: the list is not cleared before a rebuild, so tiles repeat (005aa1e1).` |
| 21 | A calamity cast on the units of an area tests each unit at the area's *first* tile, not at the unit's own. | Test it where it stands. | 005adad1 | `game/src/triggers/game_effects.rs` `calamity_on_units` | as read | `// ORIGINAL BUG: tested at the area's first tile, not the unit's (005adad1).` |
| 22 | Set AI Variable 12 writes both its weights to one field, so the first is lost. | Two fields. | 005b0581..005b133d | `game/src/computer/variables.rs` `set`, case 12 | sure | `// ORIGINAL BUG: both weights go to the one field +0xc64, so the second wins.` |
| 23 | Set AI Variable 54 writes the field of variable 110, so 54 cannot be set. | 54's own field (`+0xbd4`). | 005b0581..005b133d | `game/src/computer/variables.rs` `set`, cases 54 and 110 | sure | `// ORIGINAL BUG: 54 writes 110's field (+0xbd0), so 54 cannot be set.` |
| 24 | Once a building variable (30 to 42) is set for one player, a flag stays up and a copy of the effect is recorded for every later player of the loop. | Clear it for each player. | 0059fe04 (its caller) | `game/src/triggers/extra.rs` `record` (the caller decides) | as read | `// ORIGINAL BUG: the caller's flag is never cleared, so later players add a copy too.` |
| 65 | A scenario's Create AI Military Group aimed at the world's first unit (id 0) reads the 0 as no target when it looks up where to go and against whom, so the group is sent to the map's corner, against the world's player. | Test for -1, as Modify AI Military Target does. | 005ab8be (005abc54, 005abcfb) | `game/src/triggers/ai.rs` `create_group` | as read | `// ORIGINAL BUG: the id 0 is read as no target (005abc54), so an order aimed at the` |
| 70 | A scenario's trigger that creates an aircraft or a bird turns it toward the middle of the map, but takes the point's x less its y for the way north, so it faces somewhere else unless its x is the middle's. | The middle less its y. | 005acd49 (005ad0fd) | `game/src/triggers/effects.rs` `launch` | sure | `// ORIGINAL BUG: the point's x less its y, where the middle less its y was meant (005ad0fd).` |

## 4. Computer players

| # | What the original does | Meant | Address | Kept in | Sure | Label |
| ---: | --- | --- | --- | --- | --- | --- |
| 25 | Looking for its nearest town, a computer player that finds a nearer one takes that town's *point* but keeps the first *town*. | Take both. | 0055691a | `game/src/computer/towns.rs` `nearest_own_town` | sure | `// ORIGINAL BUG: a nearer town replaces the point but not the town (0055691a).` |
| 26 | In the same search the distance is then measured from the new point to itself, 0, so no later town can ever be nearer. | Measure it from the place asked about. | 0055691a | `game/src/computer/towns.rs` `nearest_own_town` | sure | `// ORIGINAL BUG: the new distance is the point's to itself, 0: nothing replaces it again.` |
| 27 | Retreating, the loop over allies searches the player's *own* towns again each time, so an army never falls back to an ally's town. | Search the ally's. | 00459de3 (00459f06..00459f1e) | `game/src/computer/groups.rs` `retreat` | sure | `// ORIGINAL BUG: the ally loop asks our own towns again (ECX unchanged, 00459f06).` |
| 28 | Loaded ships in danger, over land's own area, make for the free tile nearest the *map's corner*, because the point given for the sort is still empty. | The one nearest the ships. | 0044b11b | `game/src/computer/landing.rs` `reland` | sure | `// ORIGINAL BUG: the list is sorted from a point not yet set, the map's corner (0044b11b).` |
| 29 | A unit backing away from an enemy that could infect it steps a quarter turn aside. | Straight away from it. | 00462981, 005ec141 | `game/src/computer/afflicted.rs` `shelter` | as read | `// ORIGINAL BUG: the way to flee is a quarter turn off (005ec141).` |
| 30 | A sick unit goes to a temple only if the *last* temple of the list is within 16 tiles, though it then goes to the nearest. | Test the nearest one. | 00462981 | `game/src/computer/afflicted.rs` `temple_spot` | as read | `// ORIGINAL BUG: the distance tested is the last temple's, not the nearest's (00462981).` |
| 31 | Listing the classes to buy improvements for, "is it listed already?" is asked of the wrong, empty list, so twenty units of a class are listed twenty times. | List each class once. | 0045720d (004572c1, 00457390) | `game/src/computer/improvements.rs` `improve_selected` | sure | `// ORIGINAL BUG: looked up in the wrong list, so a class is listed once a unit (004572c1).` |
| 32 | The cap on miners is six a site, but the count of sites is not reset between stone, gold and iron, so gold's cap counts stone's sites and iron's counts both. | Count each resource's own. | 0048d0a2 | `game/src/computer/economy.rs` `gather_targets` | sure | `// ORIGINAL BUG: the sites are not reset between stone, gold and iron (0048d0a2).` |
| 33 | Taking a unit request back, a larger request shrinks by the count first *asked*, not the count still left. The count left can wrap below 0, and later requests and queues are then stripped too. | Use the count left. | 0048eb80 | `game/src/computer/cancel.rs` `take_off_requests` | sure | `// ORIGINAL BUG: shrinks by the count asked, not the count left, which can wrap (0048eb80).` |
| 34 | A favourite airplane or ship that can be trained is ordered, and its number is also added to the land units, so the force is larger than planned. | Move the number to land only when none can be trained. | 00492faa (0049317b) | `game/src/computer/selector.rs` `favorites` | as read | `// ORIGINAL BUG: a favourite taken also adds its count to land (0049317b).` |
| 35 | Choosing whom to attack, a draw between 0 and 1 is compared with 71 and 91 as whole numbers, so "enemy" always wins: claiming a resource and taking revenge never happen by default. | Compare percentages with percentages. | 0046fbf4..0046fc96 | `game/src/computer/attack_choice.rs` `choose` | sure | `// ORIGINAL BUG: a draw below 1 is compared with 71 and 91: the enemy always wins (0046fbf4).` |
| 36 | An air group on defence draws a number that cannot matter: its mode makes it stay whatever is drawn. | Give its mode an end, or not draw. | 0045f4f5, 0045f1a3 | `game/src/computer/groups.rs` `defence_holds` | as read; whether a mistake, in doubt | `// ORIGINAL BUG: in mode 2 the draw decides nothing: an air defence never ends.` |
| 37 | A strategy's first requirement uses up the whole size, so a scenario's later ones get nothing. | Give each its own count. | 004929ab, 00497401 | `game/src/computer/selector.rs` `allocate_named` | sure | `// ORIGINAL BUG: the first requirement takes the whole size, the later ones nothing.` |
| 38 | A lone archer in a group is copied to the ranged units and also left where it was, so it is given a place twice and the second stands. | Move it. | 00452361 (the layout) | `game/src/computer/formation.rs` `analyze` | as read | `// ORIGINAL BUG: a lone archer is copied, not moved, so it is placed twice.` |
| 55 | A fishing boat that sinks is never taken off its computer player's list of gatherers, so it counts among the food gatherers for the rest of the game and one fewer is sent. | Take it off, as a dead citizen is. | 0048b2d5 (its caller 0046e246 asks for citizens alone) | `game/src/computer/gatherers.rs` `citizen_unlisted` | sure | `// ORIGINAL BUG: a sunk fishing boat is never taken off its gatherer list (0048b662's callers), so it fills a food gatherer's place for good.` |
| 64 | A computer player's citizen converted away while it gathers stays on the old owner's list of gatherers, so it counts among that resource's gatherers for the rest of the game, one fewer is sent, and the old owner sends it to work whenever it stands idle. | Ask the new unit's player, not the old one's. | 0048c760 (0048c7ca), 0048a74f, 0048c81c | `game/src/computer/gatherers.rs` `replace_gatherers` | sure | `// ORIGINAL BUG: a citizen converted away stays on its old owner's gatherer list (0048c7ca asks the old unit's player), so it fills a gatherer's place for good and is sent to the old owner's sites whenever it stands idle.` |
| 56 | A computer player looking for enemy ships to go after counts the enemy's shells flying over the water, and may send its fleet after one. | Skip projectiles. | 0047d11c (the list `+0x450` holds projectiles) | `game/src/computer/sea_post.rs` `ships_in` | sure | `// ORIGINAL BUG: a projectile over the water counts as a ship to go after (0047d11c).` |
| 57 | On an island map, a computer player's citizens set aside to settle an island for one mineral are set aside again for the next one, so it asks for a transport again or sends two for the same people. | Empty the list between minerals. | 0048a554 (at 0048aa96) | `game/src/computer/assign.rs` `assign_mineral` | sure | `// ORIGINAL BUG: the list is never emptied between the minerals (0048aa96), so those taken for one are handed over for the next.` |
| 58 | A unit that changes hands while it attacks leaves its old owner counted as attacking for good, and takes one off its new owner's count, which can stand down while another of its units still fights. | Make and end the copied goal for the same owner. | 0060b017, 0060ae77 (from 00638670) | `game/src/crowding.rs` `cloned_goals_end` | sure | `// ORIGINAL BUG: the clone is made as the old owner's and destroyed as the new one's.` |
| 59 | When a computer player gets a builder from another player, it sends one of its own citizens to that player's unfinished building, or removes the building and takes the price back itself. | Ask only about its own sites. | 0060cace, 00468218 (from 00638670) | `game/src/computer/abandoned.rs` `site_left` | sure | `// ORIGINAL BUG: the site is still the old owner's.` |
| 60 | When one blow kills several builders of a site nobody else can take, the first death removes the site and each later one still orders it built again on the same tile. | Ask whether the site still stands. | 0046569c | `game/src/computer/site_handoff.rs` `hand_over_site` | sure | `// ORIGINAL BUG: a site taken away this tick is filed again.` |

## 5. Random maps

These are in the map generator's own DLL, and every machine makes the map for itself, so they matter
as much as the rest.

| # | What the original does | Meant | Address | Kept in | Sure | Label |
| ---: | --- | --- | --- | --- | --- | --- |
| 40 | A script's walls widen a start's box only along x: the y extent is compared with the x bounds too. | Widen y by y. | 1000c268 | `random_map/src/catalog.rs` `walls` | sure | `// ORIGINAL BUG: the y extent is folded into the x bounds (1000c268).` |
| 41 | When no try places a resource in its ring, the best failure is picked by comparing a *squared* distance with the ring's plain radius. | Square both. | 1001568e | `random_map/src/placing.rs` `in_rings` | sure | `// ORIGINAL BUG: a squared distance is scored against the unsquared radius (1001568e).` |

## 6. The interface

These change nothing another machine sees.

| # | What the original does | Meant | Address | Kept in | Sure | Label |
| ---: | --- | --- | --- | --- | --- | --- |
| 42 | The editor's elevation brush skips a square already at the wanted level, but compares the *level* with the *height* it stands for, so only level 0 is ever skipped. | Compare heights. | 00598362 | `app/src/editor/ground.rs` `paints` | as read | `// ORIGINAL BUG: the level is compared as a height, so only level 0 is skipped (00598362).` |
| 43 | One button's record (1162) names a picture cell past the texture's edge, so it shows one flat colour. A slip in the data. | Cell (0, 0), as every other record. | 004cff8b, 004d016b | `app/src/panel.rs` `icon_cell` | as read | `// ORIGINAL BUG: record 1162's cell (5, 5) lies past its texture, which clamps to one texel.` |

## 7. In doubt

The port keeps all of these. What the original does is known as well as in the rows above; what is
open is whether anyone would have called it a mistake. The label says so, and can be left out.

| # | What the original does | Why it is in doubt | Address | Kept in | Label |
| ---: | --- | --- | --- | --- | --- |
| 44 | NoUnexploredAreasLeft is never true, so an explorer's script never takes that way out. | It may have been switched off on purpose. | 0060f568 | `game/src/behavior/explore.rs` (module notes) | `// ORIGINAL BUG (in doubt): NoUnexploredAreasLeft (8009) is never true.` |
| 45 | The tiles of a line include some beside it: two above on steep lines, some twice. | It may only be a loose drawing of the line. | 0063379d | `rts_engine/src/tile_line.rs` (module notes) | `// ORIGINAL BUG (in doubt): steep lines list a tile two above, and some tiles twice.` |
| 46 | A rally point clicked past the map's edge is kept, and units walk to the last tile towards it. | A missing test, but the result is sensible. | 004be00d | `game/src/rally.rs` (the order's execute; commit 578832734) | `// ORIGINAL BUG (in doubt): the point is not tested against the map's edge (004be00d).` |
| 47 | A unit or airplane goes on turning toward a target that is dead or deleted. | It may be meant to finish its turn. | 0054da82, 0054ae53 | the turns toward a target (commits c14a256c4, 2886ee94e) | `// ORIGINAL BUG (in doubt): nothing asks whether the target still lives (0054da82).` |
| 48 | A sinking ship goes on costing other ships the steps onto its tile until it is gone. | A wreck in the way may be meant. | 004136b9 | the move costs, `game/src/move_costs.rs` | `// ORIGINAL BUG (in doubt): the walk asks no unit's life, so a wreck counts (004136b9).` |
| 49 | A technology that two branches of a prerequisite tree need is added twice to the cost. | It may be a rough estimate. | none noted | `game/src/tech_costs.rs` `sum_costs` | `// ORIGINAL BUG (in doubt): a tech two branches need is added twice.` |
| 50 | A technology a trigger grants twice counts twice toward the epoch. | Only a scenario that grants it twice shows it. | 005ad29b | `game/src/tech_triggers.rs` | `// ORIGINAL BUG (in doubt): granted twice, counted twice toward the epoch (005ad29b).` |
| 51 | A computer player's seat that a person takes builds its towns twice, using up unit ids. | Wasteful, and only the ids show it. | 0052f327 | `game/src/town_list.rs` `build_player_towns` | `// ORIGINAL BUG (in doubt): a seat a person takes builds its towns twice (0052f327).` |
| 52 | After its first gate, a computer player plans no new wall while that gate or a wall on its tile stands. | It may be a way to stop at one wall. | `+0x44` of the wall planner | `game/src/computer/walls.rs` (the field for `+0x44`) | `// ORIGINAL BUG (in doubt): never cleared, so no line is planned while that gate stands.` |
| 53 | Growing land on a random map, cells hemmed in are never dropped from the growing edge, because the owner is written after the test. | The flat areas write first, which suggests a slip; growth tries drop them later. | 10008084, 10009265 | `random_map/src/clumps.rs` `marks_first` | `// ORIGINAL BUG (in doubt): the owner is written after the pruning test, so none is pruned.` |
| 54 | An explorer with a very short sight searches a ring of radius 0, which lists its own tile twice and draws a number. | Harmless but for the draw. | 00633338 | `game/src/behavior/explore.rs` `round` | `// ORIGINAL BUG (in doubt): a ring of radius 0 lists the centre twice (00633338).` |

## 8. Known, with nothing to label

**Bugs the port does not reproduce.** The original crashes, stops or reads past the end of
something, and the port takes a safe way instead, marked **[port]** at the place:

- a rally ordered with nothing selected stops every machine in the game (004be00d, 004be5fc);
- **a computer player's Farm can close the game on every machine at once**, with no order behind it.
  A Farm whose builder dies before starting it, with no free citizen of that player to take over
  (0046569c), is filed again with its tile, and then the site itself is taken away (00468218) if
  nobody else builds it; a blocked site is filed so too (00465c9f). When a citizen is free again and
  the Farm can be paid for, `PlaceBuilding` (0046580a) looks on the tile for a Farm, of any player's,
  finds none, files the class without a tile and still makes the citizen a goal on no site: a read
  of address 0x30 at 0060bb19. Watched in the emulator (game 1120): computer 6 had converted player
  3's farm builder at tick 16,498, one of its own citizens on that Farm died at 21,061, and
  21,151 crashed. The port leaves the citizen idle and plays on (`game/src/computer/build.rs`);
- **a computer player with an old wall still waiting to be built would close the game as it meets its
  next epoch**, as read and not seen. The clean-up of the queues below that epoch (00468386) reads the
  last epoch of each entry's technology without asking whether it has one, and the old wall types
  that some campaign files still ask for (the Trojan War's: class 45) have none: a read of address
  0x18. The port leaves the entry where it is
  (`game/src/computer/build.rs` `drop_obsolete_requests`);
- **a ship's unload can close the game on every machine at once**, a person's or a computer
  player's. The goal's constructor asks the ship's approach (slot 57, 00607410) for a water point:
  00609869 starts from (0, 0) and leaves it when the shore tiles it lists give none, though slot 61
  accepted the point. `PickShoreTileNear` 00609523 finds no tile at (0, 0) and leaves the shore
  tile there too, and `GetTileBlockers_00629759` is asked about the line's first tile, which is
  none: a read through null at 0062976b. Watched in the emulator (air game 9218, after tick 12,019):
  a computer player's ship at (40, 28), sent to (7, 35). The port's approach stops at the missing
  tile and plays on (`game/src/unload_approach.rs`), and a person's click there is not sent
  (`notes/command_panel.md` 3);
- **an order to a Naval Mine can close the game on every machine at once** (dbobjects 386).
  `BuildFromSelection_005dd18b` has each selected unit take a counted reference to the order's new
  group (005dd223) before it adds it (slot 1), and `MoveUnitIntoGroup_005db455` refuses class 0x182
  (005db46a). So a mine keeps a reference to a group it is not in. When the group's real members
  have arrived or died, `Finish` 005dd2aa and `FinishActiveGroups_00559515` give up the list's
  references and the mine's is the last. The next order that selects the mine calls that group's
  `RemoveUnit` 005df0fc, which drops it, so the group is freed, and then erases the unit's claim from
  the freed group: a read of address 4 at 005dfad6. A mine ordered alone needs only two orders, as
  the first leaves its empty group with the mine's reference alone (004b3aee) **[read, not run]**.
  Watched in emulated fleet 9 (attack order, 004b3958): mine 01000021 took its reference at 450 ms,
  the group finished at 750 ms, and a later attack order crashed. Fleet 7 stops at the same address
  under a patrol order (004ba255); its map holds mines too, but it was not watched. No computer
  player is needed. The port's groups hold no such reference (`game/src/active_groups.rs`
  `NEVER_GROUPED`), so it plays on;
- **rallying an Airport on one's own building with garrison room closes the game on every machine
  at once**, at its next launch, with ordinary clicks: select the Airport, and right click (or
  press Rally and click) a whole Town Center, Capitol, Settlement or Granary of one's own with
  room. `EEMSetRallyGoal::Execute` (004be00d) puts an `EEUGLoadGarrison` goal in the Airport's
  queues 1 to 3. `LaunchNextAirplane_0060147b` copies it to the airplane, since that goal's slot 28
  (006159d7) says yes to any unit. The take-off then plans its flight:
  `PlanFlightToGoalTarget_005fb8e7` knows a location, an attack, an exploration, a patrol and an
  attack on the ground, and reads address 0x30 through the last failed cast at 005fba34.
  **Seen**, four times on one recording in the emulator (rich 2124, branch 12000.5): Airport
  0200001b rallied on Granary 02000037 at tick 13,501, the crash in the tick after 13,544 on
  airplane 02000051, whose goal's vtable was 00831d20, `EEUGLoadGarrison`'s. **Read, not run**: an
  airplane's own Rally button puts the same goal in its queues 0 and 1 (004be00d's class-3
  branch), so its next take-off from an Airport should crash too. **Read, and safe**: a carrier's
  rally (0060697e launches nobody for a garrison goal at its queue's front), a helicopter (it never
  plans a flight there), an ally's building (the goal is a location), a damaged building or a Farm
  (the repair goal's slot 28 refuses an airplane, which gets a location). The port sends the
  airplane to the building's tile (`game/src/rally.rs` `rally_target`);
- **Stop on an airplane that is taking off closes the game on every machine at once**.
  `EEMStopActiveGroup::Execute` (004bf2d7) empties the airplane's goals and, for the actions of a
  take-off, runs the action's entry again and lets it go on. The take-off then plans its flight to
  the goal at the queue's front with none there (`PlanFlightToGoalTarget_005fb8e7`), the same read
  of address 0x30 at 005fba34 as after such a rally. An airport's airplane plans it as it enters
  Takeoff (1000; 005fbba0, 005fdfb4 and its three like it), so only a Stop that runs in the one
  tick it spends there does it. A carrier's plans it as it enters ContinueToTaxi (1003) at the
  deck's end (`005fcec6`), so a Stop at any time in its run along the deck does, unless another
  order reaches it before the deck's end or it loses its clearance and goes back aboard. A
  helicopter plans no such flight. **Seen** in the emulator (air 9701): airplane 02000076 was let
  out of its Airport at tick 8,317, and the Stop at 8,352 crashed. Seen again in battles made for
  it, each state stopped by itself: an airport's airplane in Takeoff crashes on that tick, and one
  stopped in its Taxi goes on past the runway's end with no goal and no harm; a carrier's crashes
  on that tick in ContinueToTaxi, and for one Stop in Takeoff or Taxi at the deck's end, up to 84
  ticks later (four seconds). A carrier airplane's own **Rally clicked on itself** during that run
  does the same (its class-3 branch in 004be00d empties the queues; seen for one in Taxi), and the
  app still sends that one; twelve on an airport's in Takeoff did nothing. The port plays on
  (`game/src/units.rs` `stop_airplane`), and a person's Stop leaves such an airplane out
  (`notes/command_panel.md`, the commands' table);
- an order that sends one unit aboard a carrier crashes when that unit is no longer in the table of
  ids: `EEMLoadTransport::Execute` (004b9446) looks up the unit it names (`+0x14`) and reads what it
  found at `+0x30` with no test for nothing, at 004b9536. A unit stays in the table while it lies
  dead, so a person would have to click just before it leaves for good or takes a new id. That a
  person can do so is **[read, not played]**; the crash itself was seen in the emulator, under stale
  orders the state comparison made (rich 1203, epochs 1203). The port ignores the order;
- saving while a unit still refers to a building site that is gone crashes (005e62c4,
  `game/src/save_record.rs`);
- a sort whose comparison contradicts itself can run off its list (`game/src/stl_sort.rs`
  `sort_any_order`);
- a bomb's flight can divide by zero (`game/src/bombing.rs`);
- the host counts each out-of-sync removal twice, which weakens its later votes (`lle:1005499e`,
  `notes/neoee_host.md`); clients cannot tell the difference;
- a host voted out of sync goes on sending ticks that split the players left; the port stops at the
  tick that removes it (`notes/neoee_host.md`).

**Crashes that only an impossible order sets off.** Found by playing orders the port chose into the
original's own code (NeoEE's program in the emulator, 2026-12-22). In each the original trusts the
order and tests nothing; every step is its own code. Neither game's interface sends such an order
while the two worlds agree. A machine that has gone out of sync can, because one id then names
different units on the two sides, and that is how the first two (and probably the third) were met.
The port runs all four orders without harm.

- An order that moves something with no script for it, such as a gather order naming a shell in
  flight: its action becomes null, and the next goal pushed onto it reads the action's number
  through null (`PushUnitGoal_005f05bd` at 005f063a, after `SetAction` 005efcf0 with 8000 from
  `DispatchGoal`). Certain to crash.
- A rally given to a unit that is no building, airplane, airport or carrier: `EEMSetRallyGoal`
  (004be00d, the call at 004be62e) clears goal queue 1 without asking how many queues the unit has
  (`ClearGoalQueue_005e9664`). Buildings and airplanes have two and the Airport four (00620eed);
  everything else has one, so it clears and frees whatever lies in memory past the queue. What
  that does depends on the heap. Every class whose panel has the Rally button has two or more.
- A repair ordered on a patrol point (object 223) gives the citizen a goal with no technology
  behind it. Play went on in the one game seen, but writing an out-of-sync dump then reads through
  null (`EEUGBuildRepair::DumpOOSInformation` 0060c25b at 0060c2eb). A right click on such a point
  walks there instead.
- Airport command 15 (all three kinds of airplane) on a target the airport may attack: the attack
  goal is copied once and the one copy is put in queues 3, 2 and 1 (`EEMSetAirportCommand::Execute`
  004bd8c9, 004bdaee to 004bdb37), where a location goal is copied for each. Cancel
  (`EEMClearAirportCommands::Execute` 004b5518, 004b55a1 then 004b55b1) then deletes it twice. No
  class in the data has a button that sends 15, so only another program's order does this.
- An attack ordered to a group is counted for good. The goal the order makes for the group
  (`EEMAttackUnit::Execute` 004b3aa9; the trigger order 005b1f5b) raises its player's count of
  attack goals (`+0xab4`) and, for a computer's unit, its target's crowding count (`+0x318`); each
  member takes a copy, and `EEActiveGroup::DispatchGoal` then writes null over the goal's attacker
  (005ddd9d). The destructor, run when the group finishes (005dd2aa), finds no attacker and lowers
  neither (0060ae85). So a person who has once ordered an attack stays at war (`+0xa28` 2), which
  nothing reads for a person (only 0042f912 and 0043f91a read it, a computer player its own);
  a computer player whose units a trigger ordered to attack never cools down, and its target stays
  crowded. Seen in the emulator (game 97006, the orders of ticks 6,036 and 6,513, both goals
  destroyed with a null attacker). The port copies it: `game::crowding`, `game::war`.


**Slips with no effect.** Dead code and values worked out and thrown away, which the port leaves out
or mentions where it matters: the last loop of the build test never runs (00555901,
`game/src/can_build.rs`); the strength summed to answer an attack is overwritten (0047111d,
`game/src/computer/respond.rs`); Time Warp's duration 0xb8 is copied, then overwritten (004aca28,
`notes/calamities.md`); the list of epoch techs behind a trigger's cast is never cleared, so later
owners see the same ids again (005bbad8, `notes/triggers.md`).
