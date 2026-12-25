# The synchronized generator's callers

Every call of `EEPhysics`' generator (`[0x919774] + 0x18`) in base 1.13, found in the
disassembly by what `ECX` holds at each call of `URandom::Generate` and its wrappers, against the
port's draws (2026-12-21). The wrappers on it are 004446a5 (a quotient), 005531a8 (a float range),
005531c2 and 0063323f (an integer range, both ends in), and 0042f2cc and 004605b6 (an index,
`U(0, n − 1)`, drawn for one element too). `parity.md` 5.4 has the arithmetic, 7.10 the start of a
game.

"same" means the range, the condition for drawing and the place in its function were compared
with the machine code or the decompilation on that date.

## In play, for any player

| Original | Port | Verdict | Evidence |
| --- | --- | --- | --- |
| 00546ce9 the tick, 00547c09 the wind | `World::step_with`, `World::turn_wind` | same | `parity.md` 5 |
| 00524652, 0052466a, 005246f2 environment | `World::storm_roll`, `World::drift_environment` | same | the second draw at 0.2 or less; a drift drawn only at its rest |
| 005ece5a, 0061b0b7, 0061b116 a unit made | `World::reset_drawn`, `World::idle_animation` | same | phase, idle pick, hold; a building with no attack draws no idle |
| 0062472b `AdvanceAnimation` | `World::idle_pick` | same | drawn before the high shooter's test |
| 0061b4bd, 0061bd65 | `World::enter`, `obstacle_detected` | same | the script's entries and conditions |
| 005efba2 production | `World::produce` | same | |
| 0054c008, 0054c025 a falling building | `World::collapse` | same | x then y, unstored |
| 0061789a to 006178df, 0042c9b0, 0042c9c3 a tree gathered | `World::tree_gathered` | same | margin and count drawn only for unit classes 6 and 22; y before x, eleven tries |
| 00611a1e, 00630efa waiting gatherers | `wait_for_position`, `wake_waiter` | same | |
| 005fef27, 0060c634, 005ed8c3 shuffles | `find_nearest_resource_excluding`, `find_resource_near_drop_site`, `step_off` | same | an index for each element after the first |
| 0060f254, 0060f270 explore | `World::explore_fallback` | same | the width's draw first |
| 006206f6, 00623799, 00632ffc flee | `flee_danger`, `run_from` | same | |
| 005fab13, 005fbccc, 005fbea8 circling | `air_animal_entry`, `flight_entry`, `holding_pattern` | same | below a half one way, else the other |
| 006083b2 swimming heights | `World::swimming_heights` | same | order and conditions; the constants were not compared |
| 006137ee loading | `container_wait_animation` | same | unless 7 or 8 plays already |
| 00600039 conversion | `World::conversion_tick` | same | one each full second past the delay; the frozen flag tested after the draw |
| 0049c73c to 0049ffdf herds | `herds`, `births`, `stalking`, `sea_hunts` | same | |
| 00554de0 an animal's herd | `World::join_added_animal` | corrected | drawn inside `AddUnit` (0055c361), before a later player's units are added; the port drew it after all of them |
| 004aa138, 004aa15e, 004aa568 earthquake | `lay_cracks`, `quake_shake` | same | the shake's draw is made whoever looks |
| 004adb3c, 004adb59 lava | `pick_lava_target` | same | |
| 004ab884, 004ab8a9 famine | `lay_famine` | same | two for each tile, used by the picture alone |
| 004af086 contagion | `World::spread` | same | drawn before the distance is asked |

## Orders

The acknowledgement's `U(0, n − 1)` (the member handed to the player's slot 35) is drawn on every
machine, whoever gave the order. Its place was compared for attack unit (004b3a60) and attack
ground (004b36c8), before the goals, and for add patrol point (004b30d5), drop off (004b5985),
explore (004b62d8), gather (004b6e09), heal (004b75d3), repair (004bb42b), patrol (004ba427) and
smart farmers (004bec17), after them, with the table at the top of `game::selection_orders`: same.
Build draws a farm for each worker past the last (004b4032), then its acknowledgement (004b40c0),
and a wall its acknowledgement after its pieces are laid and before they are shared (004b42ff):
same. The split-off movers (005de7ac to 005df0dd) draw after their goals, when any is left; a move
(004ba057): same.

## Computer players, triggers and the start

Compared the same way on the same date, all the same but the one corrected: the triggers' sites
(005a2489 to 005b9508), the summary's (0052fbb9 to 00530569), the start's (004b0e36), 0066890b
(`game::civilization_request`) and the computer players' (004072cd to 00496113). 004c41a2 is the
server's own draw of a game's seed and was not read again.

| Original | Port | Verdict | Evidence |
| --- | --- | --- | --- |
| 0049352a counter picks, 0049400d casters, 004929ab criteria | `selector::picks`, `casters::join_one`, `ask_transport` | corrected | the group's pool at hand (`+0x64`), filled from the personnel by 00496748, is asked before each draw (0049392e, 00493bf8, 00493f61); the port always drew |
| 00492faa favorites, 00496002, 00496056, 00495033 shares, 00495569 size | `selector::favorites`, `Buildable::pick`, `pick_class`, `sea_share`, `reuse` | same | a class with none passing draws nothing |
| 00430367, 00430492, 004305bd favorites of an epoch | `military::draw_favorite` | same | a kind, then a class of it |
| 0043d3ab nation, 0043dd2f next attack, 0046de8c next epoch, 00474556 defence | `nations`, `next_attack_ms`, `epoch_delay`, `create_game` | same | |
| 0046f4ff launcher, 00470e16 epoch 9, 00472427 and 0047283e wonders | `military`, `epoch_attack`, `wonder_response` | same | a share is drawn only for four sub-groups or more |
| 00474cc8, 004769f7, 00474e85 defence and aid | `defense`, `guard_post`, `aid` | same | 00474e85 draws with no ally too; 00474e12 is never reached for a player's own towns |
| 00470160, 0045462a sea posts | `tasks::choose_in_area`, `sea_post::choose` | same | the second fraction, against 1.0, is drawn and never fails |
| 00455d09, 00443952 air | `air_strike::region`, `air_orders::refresh` | same | the results change nothing but the generator |
| 00447342, 0044b30d, 0044b87d, 00426168 land routes and landings | `land_route::weights`, `landing` | same | |
| 00444fbd, 0044f807, 0044fe53, 00445457 transports | `transport_group` | same | y before x; the coin for allies by air alone |
| 0045a11d, 0045e672, 0045ec4e, 0045f4f5, 0044f23e, 00443d6c, 00463688 waits | `groups` | same | 00463688 draws 2 to 4 s for kind 10, else 4 to 8 s |
| 0045af8c, 0045a2da, 0045b064, 0045ccc3, 0045bfc9, 00452361 | `groups`, `formation` | same | the formation's coin is drawn whatever the members |
| 00461ec5, 00462981, 0040c34c, 0040c390, 0040a0c0 | `afflicted`, `prophets`, `analyzers` | same | |
| 0046e0b9 rally, 00483d97 idle transport, 004605b6 | `rally_to_held`, `idle_placement`, `upgrades` | same | the rally draws only with both buildings held |

## Never made, or not on this generator

- Unreachable: 00523211, 00523739 and 00523cf6 (no storm is ever made), 004520b2, 0045218f,
  0045227d, 0045dc1c and 004260bb. `PickEffectGraphic` (004d1516) draws from this generator for an
  effect whose record names no graphic (one of the graphics whose effect type is its own, listed
  at start-up by 004d1559). `EEE2DExplosion::Initialize` (004d90d0) asks it once a tag, but the
  only records that draw and name none, 6 and 10 to 12, are named by no class, calamity, area
  effect or other record, and are not offered to triggers
  (`crates/app/src/effects.rs` `no_effect_in_play_lacks_its_graphic`).
- The effects (004d84f1 to 004f6a30), the ambient sounds (0051a7ea to 0051c7bd) and the music
  (004d42fa, 005272be, 005274a4) draw from generators of their own. What is only seen moves this
  one at two places, the earthquake's shake and the famine's graphics above, and the port makes
  both in the simulation.

## Draws the oracle's log leaves out

The oracle notes NeoEE's draws in `Generate` (10002117), so its lists of draws leave out those
made through the import `URandom::NextInSeries` (0x823300). The game calls that at 0040a11d (the
volcano's target), 004450ef and 00445157 (the air transports' waiting town, 00444fbd), 0044f893
(the sea transports' waiting point, 0044f807), 00474ebc (the aid), 004f69d4, 0066bc02 and 0066bc44
(the idle placement) and 0066f3a4. The state still moves: where one listed draw's state is not the
last one's successor, `s * 214013 + 2531011` modulo 2^31, an unlisted draw lies between them, and a
probe at these addresses names it. Deathmatch 1121's parting after tick 6,476 was one of them, with
draw lists of the same length on both sides.

## Open

- `transport_group::record` lists living units; the original's list keeps a body until the unit
  is deleted **[gap]**.
- A victory or defeat effect whose drawn player is the world's marks it out in the original,
  after which the trigger passes need another human still in; the port does not **[gap]**.
