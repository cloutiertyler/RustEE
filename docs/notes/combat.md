# Empire Earth combat: design notes from the decompilation

Scope: how `Empire Earth.exe` (base game) decides that one object damages another, how much,
how often, and what happens next, as input for the `combat` milestone. Addresses are in the
base-game EXE; `FUN_x` and `EEUnitClass_cpp_x` names are in `named/src/empire-earth/`.
Constants were read from `binaries/Empire Earth.exe` (.rdata), database values with
`cargo db show`. Everything below describes behavior; it is not code.

Confidence tags: **[sure]** read directly and consistent across several functions;
**[likely]** one clear reading; **[guess]** plausible, not confirmed; **[gap]** not found.

---

## 0. Objects and records the combat code touches

| Thing | What it is | Evidence |
| --- | --- | --- |
| unit (`EEUnit`) | `+0x18` owner player, `+0x1c/+0x20` tile, `+0x2c` unit class (`EEUnitClass`, one per dbobjects record), `+0x30` the unit's `EEComplexUnit` body (null for static objects), `+0x34` its **stats record**, `+0x3c` hit points (int), `+0x40` a per-unit amount (resources on a carcass, see §4.6) | layouts.tsv `EEUnit`; OOS dump `EEComplexUnit::virtual_17` 005eb579 labels Hit Points = `+0x3c`, LOS = `stats+0xa4` |
| body (`EEComplexUnit`) | `+0x130` 4×4 transformation, so position is `x = +0x13c`, `y = +0x14c`, `z = +0x15c`; `+0x1c0` the class that launched it (projectiles only); `+0x210` cruise altitude / launch height; `+0x2a0` attack timer (ms); `+0x2d0` priest mana; `+0x332` kill counter | OOS dump labels "Model Location", "Trans", "Cruise Altitude"; §2 |
| stats record (`EEUnitClassUpgrade`, one per player per object type) | the upgraded numbers combat reads: `+0x9c` range, `+0xa0` area-effect radius, `+0xa4` LOS, `+0xc0` projectile launch speed, `+0xd8` attack (f32), `+0xdc` morale given (heroes), `+0xe0..+0xf4` armor per combat type (f32), `+0x138` reload ms, `+0x144` max HP, `+0x148` max mana, `+0x12c` mana regen, `+0x88` conversion resistance, `+0x8c` conversion chance, `+0x15c` "shoots high" flag | builder `FUN_00627942`; range setter `FUN_0062814d` |
| unit class | `+0x4b4` unit kind (below), `+0x4b8` object id, `+0x4c0` combat type, `+0x4c4` family, `+0x4c8` ammo type, `+0x3fc` projectile class, `+0x41c` min range, `+0x420` base range, `+0x45c` firing arc (rad), `+0x474` inner collision radius, `+0x494` friendly splash factor | `EEUnitClass::EEUnitClass` 0061c35b; schemas/dbobjects.tsv |
| player | `+0x45c` slot index, `+0x9e4 + 4·slot` stance toward that slot (0 = ally/neutral, nonzero = enemy), `+0xa34` conversion susceptibility (init 1.0), `+0xa3c` elevation-bonus addend (init 0) | `FUN_0055...` init at part-031 8535–8537; uses below |

Unit kinds (`class+0x4b4` = dbobjects `unit_class`), from the factory `EEUnitClass_cpp_0062188d`
and RTTI of each vtable **[sure]**: 0 ambient, 1 resource, 2 building, 3 airplane, 4 naval,
5 land, 6 land citizen, 7 helicopter, 8 land, 9 projectile, 10 submerged naval, 11 bomb,
12 missile, 13 land priest, 14 naval priest, 15 land, 16 land transport, 17 helicopter
transport, 18 naval transport, 19 building, 20 torpedo, 21 naval building, 22 naval citizen,
23 land military hero, 24 mining building, 25 gate, 26 helicopter priest, 27 sea animal,
28 air animal, 29 fortress.

Game constants live in **dbworld**: the global `DAT_00917bb8` is the row array (28 bytes per
row, float at `+0`, int at `+0x10`). Every offset the code uses from it is `28·row + 0` or
`28·row + 0x10` (rows 21–83), so this is **[sure]**. Rows used by combat: 46 (int 50,
conversion mana cost), 53 (2.0), 54 (1.0), 55 (1.5), 56 (0.8).

---

## 1. The damage calculation

### 1.1 Where it happens **[sure]**

`EEUnitClass_cpp_0061e11c(unit)` is "fire once": it is called by the attack action when its
animation event arrives (`EEUGAttackUnit::virtual_16` 0060b26f) and by a projectile or missile
when it lands (`EEUCProjectile::virtual_29` 00607b11, `EEUCMissile::virtual_29` 00605e9b).
It either launches a projectile (§2.5) or applies damage now through
`EEUnitClass_cpp_0061de61(attacker, target)` (direct hit plus splash). Splash on everything
else nearby is `EEUnitClass_cpp_0061dae6` (§1.4).

### 1.2 Inputs

When the attacker is a projectile, its `+0x1c0` names the launcher's class, and **all weapon
numbers come from the launcher's class and its owner's stats record** (attack, radius, combat
type, ammo type, friendly-splash factor) **[sure]** (0061de61 picks `iVar8 = +0x1c0 or this`).

| Symbol | Source | Notes |
| --- | --- | --- |
| `A` | attacker stats `+0xd8` (f32) | dbobjects `attack` (int) as float, plus upgrades |
| `W` | `weapon_to_hit[defender combat type][attacker combat type]` | dbweapontohit, `percent × 0.01f` (`DAT_0082780c`), 6×6 table at `DAT_008d2050`, loader `FUN_004d6b8b` |
| `F` | `family[defender family][attacker ammo type]` | dbfamily, `percent × 0.01f`, 68 columns; lookup `FUN_004d5f2c` picks one of three copies of the table (§1.3) |
| `R` | defender stats `+0xe0 + 4·(attacker combat type)` (f32) | dbobjects `armor_combat_type_N` plus upgrades |
| `E` | elevation factor, `EEUnitClass_cpp_0061e500` | §1.5 |

The family column is the attacker's **ammo type** (dbobjects `0xe0`, class `+0x4c8`), not its
family **[sure]** (OOS dump prints class `+0x4c8` as "Ammo Type").

`F` is 0 when the target's class says it cannot be damaged (class vtable `+0x68` false) and
when either player record is missing **[sure]** (`FUN_004d5f2c`).

That slot (26, 00605664, the same for every class) answers no only for the scenario flares,
dbunitset 138 (`class+0x626`): objects 359 (the hidden camera object, a building with 10 hit
points and a combat type), 476, 477, 719 and 721. So nothing targets, tramples, splashes or hurts
one: besides `FUN_004d5f2c`, the slot is asked by `CanAttackTarget_004c02a3`, the attack goal's
test (0060b9ac), the retaliation conditions (0061b7ae, 0061c081), the herds (0049cad0, 0049df2e)
and the computer player's members (00463b37, 00407105, 00407780, 0040c8bb). The port asks
`World::damageable`. Until 2026-12-22 it asked only for a combat type, and its explorer attacked
a camera object that NeoEE's passed (emulated battle 50 of theme 5, tick 6926).

### 1.3 Difficulty copies of the family table **[sure]** (values) / **[likely]** (meaning)

The dbfamily loader `FUN_004d5ff9` builds three copies: `DAT_008d200c` (as read),
`DAT_008d2008` (× `0.714f`, `DAT_0082aafc`) and `DAT_008d2010` (× `1.4f`, `DAT_008278d0`).
`FUN_004d5f2c` chooses by the global `DAT_00918808` and by whether each side is human
(player vtable `+0x74` returns true only in `EEHumanPlayer`, vtable 00827b44; `EEPlayer` and
`EEComputerPlayer` return false; slot 0 never counts as human):

| `DAT_00918808` | human attacks computer | computer attacks human | otherwise |
| --- | --- | --- | --- |
| 0 | ×1.4 | ×0.714 | ×1 |
| 1 | ×1 | ×1 | ×1 |
| 2 | ×0.714 | ×1.4 | ×1 |

So 0/1/2 read as easy/moderate/hard **[sure]**: the level is the game options' difficulty
(`+0x3f8` of the world's copy at `0x918410`), written as the game starts by the options'
assignment `FUN_00524b8f` (00524cdd, called at 0052e857; a level of 3 or more becomes 0,
00524ce5). Human against human and computer against computer are always ×1.

**Which difficulty [sure].** `CreateGame_0052599b` fills the game record's options by the map's
source (`+0x3d8`): a random map (0) takes the setup's or the room's whole (00526904); a scenario
(1) and a saved game (2) keep the file header's word 9 (00525fa3 copies only the players'
blocks), whatever the room or the menus say; a campaign (4) keeps the header's but for the
difficulty, which is the one chosen (00525f92). A saved game's header holds the level it was
played at (005405ff). Both players are asked as the hit lands: a seat whose person left keeps its
`EEHumanPlayer`, and a file's computer seat a person takes holds one from the load on
(`notes/players.md` 17). The level has no other reader: the computer players' own difficulty is
`DAT_00918c14` (0043169c) or their file record's, and the triggers' is `DAT_009193f0` (005aac26),
the last one chosen in this machine's menus. It is the option Computer Player Difficulty Level: the
loader sets it as the program starts, from the registry (00529e40) or to 1, medium, when nothing is
there (00529e56), writing through its `this`, which a search for the address misses; NeoEE's
executable has the same code. (Until 2026-12-25 we read it as starting at 0, easy.) After that only
the single-player setup screen's Difficulty list (005cf60a) and the campaign screen's Start
(005c1ecc) write it, and the options' saver keeps it **[sure]**. No saved game or message carries it. A room's difficulty, the lobby's option messages'
(004b6496, 004b68f4) and a WON room's (0067da8a), goes to `DAT_00918c14` alone. So in a LAN
scenario every machine compares the level its own person chose last, in that run or an earlier one,
medium if none did, and the original goes out of sync with the others where a trigger tests it and
those differ.

The port: `World::set_handicap_level`, which both starts of a game call
(`World::start_agreed`; `world_builder::scenario_game::world`, with
`Choices::campaign_difficulty` from the app's `--difficulty`), and `World::handicap`, which asks
`World::is_human`; used by `game::shots` for direct hits and splash. A scenario started from the
menus compares the menus' difficulty in its triggers, kept from run to run; over the network, and
with no menus, they compare medium whatever this machine keeps **[port: so that its peers agree]**
(`main::trigger_level`). The level is saved and checksummed.

### 1.4 Order of operations, direct hit **[sure]**

All of this is x87 code; "ext" means a value kept in an 80-bit register, "f32" means it was
stored to a float. The physics thread sets the FPU to round-to-nearest (notes/world.md §6.1),
so `round` below is ties-to-even.

1. Volcano special case: if the attacker's object id is 367 ("Volcano - Projectile") and the
   target stands under calamity immunity (`FUN_005ec289(3, &graphic)`, notes/calamities.md 6),
   it only shows the immunity graphic on the target and stops, splash included **[sure]**. The
   splash (§1.6) makes the same test per victim.
2. If the area-effect radius `stats+0xa0 ≠ 0`, run splash first (§1.6), excluding the target.
   The port struck the target first until 2026-12-12, so a blast's deaths drew in another order
   and a garrison put out of the target was splashed.
3. No target: stop.
4. `m = 0` if `A ≤ 0`, else `m = F · W` (ext). If `m ≤ 0`, stop: immune targets take nothing,
   not even the minimum.
5. `raw = m · A − R`, stored f32.
6. `E` from §1.5 (f32). If `E > 1`: `d = max(raw + 1, E·raw)`. If `E < 1`:
   `d = min(raw − 1, E·raw)`. If `E = 1`: `d = raw`. (So elevation always moves damage by at
   least one point.)
7. `n = round(d)`; if `n < 1`, `n = 1`. **Minimum damage is 1** once `m > 0`, even when armor
   exceeds the attack.
8. Friendly fire: if the target belongs to the attacker's player, or the attacker's stance
   toward the target's player is 0: if the attacker's `+0x200` is 0 the damage is 0; otherwise
   `n = ceil(n · 0.1f)` (`DAT_00832090`). `+0x200` is also what the `CeaseFire` condition
   (0x7f4) checks: it is the attacker's herd (`notes/herds.md`), so only a herd animal hurts a
   friend and any other unit's hit, and every projectile's, does 0 through `TakeDamage` **[sure]**
   (the port dealt a tenth always until 2026-12-20). A factor `m` at or below 0 skips
   `TakeDamage` altogether (0061dfae).
9. `target->TakeDamage(attacker, n, attacker's player slot, 1)` (unit vtable `+0x70`,
   `EEUnit::virtual_28` 006172bc; §4.1).
10. If the target's HP is now below 1, the attacker's body `+0x332` (u16) is incremented
    **[likely: kill count]** (the port's `Unit::kills`, read by the computer players' target
    score, `notes/computer_players.md` 5.3).
11. Carcass rule: if `n > 0`, the attacker is not a land citizen (kind ≠ 6), the target was
    alive before the hit, its body is a land unit (kind 5) in state `+0x38 == 2`, and its body
    HP is now 0, then the body's `+0x40` becomes `round(+0x40 · 0.25)` (`DAT_00825450`)
    **[sure: an animal a soldier fells keeps a quarter of its food]**; the splash
    version rounds up instead (ported 2026-12-20, `World::spoil_carcass`).

There is **no randomness** in damage: no hit roll, no damage spread **[sure]** for
0061de61/0061dae6 (no `URandom` call in either).

### 1.5 Elevation factor `E` **[sure]** (`EEUnitClass_cpp_0061e500`)

`E = 1` unless all hold:

- the attacker is a land unit or land citizen (kinds 5, 6). For a projectile, bomb, missile or
  torpedo (kinds 9, 11, 12, 20) the launcher's class is tested instead;
- the target is ground-standing: kinds 2, 5, 6, 13, 15, 16, 19, 23, 24, 25, 29.

Then `h = attacker z − target z`, where attacker z is the body's `+0x15c`, or for a projectile
its `+0x210`, which launch sets to the launcher's z (`EEUnitClass_cpp_0062028b`). With
`s = 0.40824828` (`DAT_00832088`, the map's elevation scale, notes/world.md §2):

| Condition | `E` |
| --- | --- |
| `h ≥ dbworld[53] · s` = 2.0 · s = 0.8165 | `dbworld[55] + player+0xa3c` = 1.5 + bonus |
| `h ≤ −dbworld[54] · s` = −0.4082 | `dbworld[56]` = 0.8 |
| otherwise | 1 |

`player+0xa3c` starts at 0 and is saved with the player; civilization slot 20 and techs raise
it (`game::civilization`, `game::research`).

`h` stays on the stack and is compared unrounded (0061e5b7..0061e5fa).

The port tests the kinds above (`combat::elevation_applies`), the launcher's for a shot, so
ships, aircraft, heroes and priests neither gain nor lose by height, and nothing gains on a
ship or an airplane. Heights are the bodies' own (`Unit::z`) **[sure]**: a unit takes the
ground's height (`GetMeshZ`) when placed and on every move of its own, but a collision push
(`ApplyPush` → `MoveToPoint_005f0252`) moves it without writing z, so a pushed unit keeps its
old height until it next moves itself; one taken off the map (`TakeUnitOffMap_005ef8a8`: aboard a
transport, inside a building, lifted by a calamity) keeps the height it left with until it is set
down, so a shot that still reaches a passenger measures from there (NeoEE, sea game 858 at tick
18,869; the port gave it the sea bed under its ship until 2026-12-23, and `E` was 1.5); a shot
carries its launcher's z from launch (`+0x210`, `Source::z`). **[port]** A class change refreshes z from the ground too (`World::moved`).

### 1.6 Splash **[sure]** (`EEUnitClass_cpp_0061dae6`)

- Radius `r = stats+0xa0` of the attacker (launcher for projectiles). Candidates: every object
  on the tiles from `tile − ceil(r)` to `tile + ceil(r)` on both axes, around the attacker's
  (projectile's) tile.
- Kept when: 2D squared distance between the attacker's position and the unit's position
  (`FUN_00406d5e`: `(Δx)² + (Δy)²`, centers, no z) is `≤ r²`; the class can be targeted
  (`IsTargetableClass_00631a09`, section 2.1's list: so no blast hurts a volcano, 0x16e, its own
  lava's neither; the port asked only for a combat type until 2026-12-22, late game 92044); not
  already hit by this blast (a set seeded with the primary target);
  and either it belongs to another player or the launcher's class `+0x494 > 0`. An extra
  equality test on a per-unit value (`*piVar6 == local_4c`) also has to pass
  **[guess: same layer, e.g. ground vs air]**.
- Damage per unit: same formula as §1.4 steps 4–7 (`W`, `F`, `R` for that unit, `E` for that
  unit), with two differences: other players' units, **allies included**, take full damage
  (no 10% rule), and the attacker's own units take `n · (+0x494)` before rounding. Minimum 1.
- No falloff with distance **[sure]**.
- The own-player share, read again in `0061dae6` **[sure]**: the test that lets an own unit in
  is `owner differs or class+0x494 > 0.0` (`DAT_00824e64`, 0.0), with the class being the
  launcher's for a projectile. The share multiplies the damage after the elevation step and
  before rounding, then the minimum of 1 applies, so a tiny factor still costs one point.
  Nothing excludes the attacker itself: a direct weapon's blast centres on the attacker, so
  with a positive factor it would hurt itself, and a launcher standing in its own shot's blast
  does, by its share. The port does the same since 2026-12-12 (it left the attacker out).
- The port (`game::shots`) applies the share; a launcher with no factor spares its own units.
- The walk's order **[sure]**: tiles x outer and y inner, each tile's list from its head, the
  newest listed first. The port follows it (`World::blast_list`); before 2026-12-12 it struck by
  unit slot, so two units felled by one blast drew their deaths in another order.

### 1.7 Damage adjustments inside `TakeDamage` **[likely]** (`EEUnit::virtual_28`)

Applied in this order to `n` (unless the 4th argument is 2, which skips them):

1. Area effects on the victim get a "damaged" event (`FUN_00664ea1`, event 1).
   `EEAEMorale::virtual_12` 006640ba handles it: with morale `M` clamped to 0..10,
   `n ← n − round(M · 0.1f · n)` (`DAT_00827810`). Morale sources are
   `EEAEMoraleFromBuildings` (amount + dbgamevariant `building_morale_bonus`) and
   `EEAEMoraleFromMilitaryHeroes` (the hero's stats `+0xdc`, rounded).
2. Morale calamity counters on the body (`FUN_005edca4`; written by `EECCMorale` 004abba1
   ff.): if `+0x2c4 > 0`, `n ← n − round(n · 0.8f)`; if `+0x2c8 > 0`, `n ← n + round(n · 0.6f)`.
   Both are computed from the same input `n`. `+0x2c4` is written by `EECCMorale` (the Shield
   Battery). `+0x2c8` is written by the extra damage functor of the battle cries and the Ion
   Pulse Cannon (004a73b3 and 004a7418, notes/calamities.md 4.8). The port applies both
   (`shots::under_calamities`, `Unit::heartened` and `Unit::shaken`).
3. No minimum is re-applied after these, so heavy morale can reduce a hit to 0.

Global `DAT_00918ea0` (a cinematic plays: `World::cinematic`) and the body's `+0x33b` (a trigger's freeze) make a unit invulnerable:
`TakeDamage` (006172bc) tests them after the chain's forwarding and, with hit points left, only
plays the class's hit effect (`+0x398`, else `+0x39c`) and returns, so no damage, no owner's hook
and no retaliation notice **[sure]**. Nothing before it skips a frozen unit: the projectiles'
search for a unit crossed (0061f6a4) has no test of the byte, a shot landing on a frozen target
is a direct hit on it (`UnitFireWeaponOnce_0061e11c`), and the splash (0061dae6) calls
`TakeDamage` on every unit in reach. So a frozen unit stops a projectile and takes the blow at
its place, unharmed; the splash around it still lands. Only target acquisition passes over it
(`FUN_00639993`, `notes/actions.md` 2.1). The port strikes and lands on frozen units and lets
`World::harm` take nothing (2026-11-28; before, it let projectiles pass and dropped the shot as a
ground blast where it was aimed).

---

## 2. Attacks over time

### 2.1 The attack action and its conditions **[sure]** (names)

Unit behavior runs as goal state machines whose conditions and actions are registered by
name (`FUN_00617c34(name, id)` for conditions, `FUN_00618e11(name, id)` for actions, part-045
~1000–1600). Attack-related ids, evaluated by `EEUGAttackUnit::virtual_25` 0060b5cb:

| Id | Name | Meaning found |
| --- | --- | --- |
| 0x7d1 (action) | AttackEnemyUnit | on its animation event, fire (§2.3) |
| 0x7dc (action) | FaceEnemyUnit | turn toward the target |
| 0x7e5 (action) | WaitForReload | |
| 0x7d3 | EnemyUnitDestroyed | target HP < 1 or off map (tile x = −10000) |
| 0x7dd | UnitInWeaponRange | `FUN_005f0ce8`, §2.2 |
| 0x7e7 | EnemyUnitLeftLOS | if LOS < range, "not visible to my player" (`FUN_00631b64`); else squared distance to target > LOS² |
| 0x7ea | EnemyUnitNoLongerVisible | for humans, or units whose LOS < range: not visible to the player |
| 0x7eb / 0x7ec | FacingEnemyUnit / EnemyUnitInsideFiringArch | `EEUnitClass_cpp_0061fcaf`, §2.2 |
| 0x7ef | ReadyToFireAgain | `stats+0x138 ≤ body+0x2a0` (attack timer) |
| 0x7f1 | AttackerIsRangedUnit | range `> 1.0` |
| 0x7f4 | CeaseFire | target is own/ally and `+0x200 == 0` |
| 0x7f6 | EnemyIsBuilding | target family 3 |
| 0x7fa | BlockedByWall | `FUN_00637f5a` line of fire, §2.4 |

The state tables that connect these (which transition fires on which condition) were not
located **[gap]**; they decide the exact cycle (face → in range → fire → wait for reload).

#### 2.1.1 Open gates (TargetIsSpecialEnemy 2055, ChangeTargetForSpecialEnemy 2031) **[sure]**

`generic attack.tai`'s CheckRange tries `allof(TargetIsSpecialEnemy, Reloaded,
EnemyUnitInsideFiringArch)` before AttackEnemyUnit, and ChangeTargetForSpecialEnemy goes
straight to ReacquireGoal. The condition (`EEUGAttackUnit::TargetIsOpenGate_0060b175`) holds
when the target is a gate (kind 25), not a side part (`EEUCGate::IsSidePart` 00414bea: the
last part of the chain, `+0x1d0` empty and `+0x1cc` set, or a middle part), and its outermost
part (up `+0x1cc`) is not in action 15001 Closed. The action's entry
(`EEUGAttackUnit::EnterAction` 0060b26f, case 0x7ef) calls `RetargetGate_0060af6f`, which sets
the goal's target to `PickGateChainPart_006311a8`: from the outermost part along `+0x1d0`, the
part nearest the attacker (`UnitSquaredDistance2D`) among those whose class slot 22 answers
false. The gate class's slot 22 (vtable 00832518, 00602d37, read from the binary's bytes:
`IsSidePart`, then the outermost part's action compared with 0x3a99) is the same test as the
condition: true for an open part that is not a side part. So an attacker of an open gate turns
on the nearest side part or closed part, and keeps attacking the gate as a whole.

Not ported: the port's gate is one unit (`game::behavior::gates`), with no side parts. On it the
condition would hold for every open gate and the pick would find no part, a null target, so the
attacker would loop through ReacquireGoal and never fire. Both wait for the gate's chain
**[gap]**; until then the condition is false and an open gate is attacked as a closed one.

#### 2.1.2 A melee target with no room: the near-old-target retarget **[likely]**

The attack goal's destination helper (`FUN_0062cf6a`, the attack goal's GetDestination) asks,
for a melee class (`class+0x61a`), whether the unit already reaches its target
(`FUN_00631935`: `FUN_00631501` on the distance to the aim point, `SquaredDistanceToAimPoint_00633541`,
and the two classes' inner collision spheres, a wall's taken as 1.0) and, if not, for a free spot
beside it (`FUN_00632cf4`). With neither it calls `HandleUnreachableTarget_0062cd76`:

1. The target is marked unreachable for 30 seconds (`MarkTargetUnreachable_005e8651`,
   `game::behavior::unreachable`).
2. A target in no chain (`+0x1cc` and `+0x1d0` both null) has the search below run around its
   tile with a box of 2 tiles. A chain's part (a wall's) first walks the chain from its head
   and retargets to the first part that is not marked unreachable and answers false to its slot
   `+0x58` (`GiveUpOnUnreachableTarget_0062cd12`); failing that, the search runs with a box of
   1 around the chain's last part (for a unit of class 25, the nearer of the chain's two ends).
   No find only writes the log line `>>> SHAWN %d could not find a target`.
3. The search (`FUN_00630013`) collects the units in the tile box that the filter accepts
   (`FUN_0063a1ac`), the filter being `EEFOFindNewTargetNearOldTarget::Accept` (0063db46): hit
   points above 0 and the squared 2D distance to the old target (`FUN_00406d5e`, unrounded)
   below the limit, 25.0 (`0x41c80000`), so within 5 tiles. It takes the first that is another
   player's at war with the unit's owner (`player+0x9e4`), not flagged `+0x33b`, a world unit
   (slot 0) only while it attacks the unit (`IsUnitTargetOfOthersGoal_0062d611`), of a class the
   unit may attack (`FUN_006319bc`), answering false to slot `+0x58` and to its class's slot
   `+0x58`, seen by the owner (`IsUnitVisibleToPlayer_00631b64` with 1), attackable
   (`CanAttackTarget_004c02a3`), and, when the unit's `+0xb0` is set, not marked unreachable.
4. `GiveUpOnUnreachableTarget_0062cd12` sets the goal's target to it (slot `+0x6c`, 0060b931,
   which leaves the goal's recorded tile `+0x34/+0x38` the old target's, unlike
   `SetTarget_0060b544`) when it
   differs, clears `+0x248` and the swing counter `+0x330`, stops (`FUN_005eff37(0)`,
   `FUN_005e9770`) and sets the action to 2013, entering it through the class (slot `+0x74`). The goal is
   the unit's order (`+0x1ec`, 0062cdb6 and 00622635), not the head: auto waypoints heading the
   queue stay, and as the attack behind them still names the old target's tile, EnemyUnitMoved
   holds at the next one, and the unit drops them and attacks in that turn (a ram at a wall,
   a saved game's autosave 44, tick 2,736; both sides' goals at 2,735).
   The goal is changed where it stands, so another attack on that unit further down the queue is
   still a goal of its own, and the auto waypoints behind that one stay behind it. The port, which
   knows the attack its waypoints wait behind by the target, lays them down first
   (`World::take_new_target`; sea game 851, tick 34,766).
5. The give-up writes nothing to the destination, but the search before it did: for a target whose
   stats move, `FUN_0063234d` that finds none of its eight points free writes the target's
   position, all three floats (00632829 to 0063283a); for any other, `FUN_0062bfca` writes each
   point it tries to `param_9` before testing it, so the last one tried stays, the height as it
   came. PrepareToMove (006222a8) zeroed its point before it asked, so only when no tile round
   the target reached the room test does it go on toward (0, 0, 0). It goes on in the same entry:
   it records the contact, counts an attempt and asks for a path to the point. With another
   target found the unit is in CheckRange by then **[sure for the code]**. The port steered for
   (0, 0, 0) in every case until 2026-12-21 (`World::melee_destination`).

Read further **[sure]**: the reach is `4·d² < ((1.42·0.05 + r + r')·1.42)²` on the x87 stack
(`FUN_00631501`, `DAT_00833ae0` 1.42, `DAT_00825508` 0.05, `DAT_00825988` 4.0, strict), `r` and
`r'` the attacker's and target's `class+0x474`; `FUN_00631935` passes −1 as its distance, so it
always measures, and `d²` is stored to `f32` as it is pushed. For a melee attacker,
`SquaredDistanceToAimPoint_00633541` reads the target's position (slot `+0x5c`), not its aim
point, both heights set to 0. The free spot (`FUN_00632cf4`) is not part of the free-spot search
`FUN_0062e201`/`0062bfca`: for a target whose stats move (`+0xac` above 0) it is `FUN_0063234d`'s
eight points; otherwise the standing tiles of `FUN_0062c315` (its fifth argument clear, so the
ring of `FUN_00620a1c` rather than class slot 17), less the tiles beyond a wall's line
(`FUN_00632a8b`, walls and unit class 25 only), and the first with room
(`HasUsableApproachTile_0062c697`, which asks `FUN_0062bfca`). In range, the destination is the
attacker's own position (`+0x13c`, `+0x14c`, `+0x15c`). The search is `FUN_0063a1ac` over the
region table (`notes/world.md` 3.3.2) with the box `tile ± size`, and `+0xb0` is the size of the
unreachable deque at `+0xa0`, so a marked target (the old one, just marked) is passed over.
`FUN_006319bc` is `IsTargetableClass_00631a09` (not unit classes 9, 11, 12, 20, nor objects
0xb6, 0x104, 0x148, 0x16e, 0x1dc, 0x1dd, 0x294), and objects 0x5a and 0x1ff only for a building
attacker or a player with `+0x9b4` set.

**The wall side filter** (`FUN_00632a8b`, read from the disassembly, 2026-12-03) **[sure]**.
For a gate's part (unit class 25) the line runs from the position (slot `+0x5c`, `+0x13c` to
`+0x15c`) of the gate's part 0 (`FUN_006030ea`: the container of the chain's last) to that of the
chain's last (`FUN_0060310e`), both from the chain's head. For a wall piece (`class+0x612`) the
target's tile alone is joined to its owner's wall of its class (`FUN_00631d51`); with more than
three tiles the line runs from the first to the last, as floats (`fild`) at height 0; a shorter
wall, and any other class, filters nothing. A third point lies 10 (`DAT_00825ad0`) above the
second, so `GE3DPlane::Define` (`lle` 10025ce0: the normal `(b − c) × (a − b)`, normalized) makes
a vertical plane. The attacker's position decides its side (`IsPointOnOrAbovePlane`, `lle`
10025ec8: `0 <= (p − a)·n` on the stack), and each listed tile, its corner at height 0, not on
that side is erased in order. The free spot's list itself is `FUN_0062c315(…, 1, 0, 0)`: the plain
ring of `GetSurroundingTiles` (00620a1c) whatever the class (an Airport's runway ring and a
gate's slot 17 are not used), with the target's own tile in front when it may be shared.

**Slot 22 (`+0x58`)** **[sure]**: the unit's is `EEComplexUnit`'s 005f3487 (the byte `+0x345`,
a foundation not yet begun; `EEUnit`'s answers false), the class's is false for every class
(0060565f) but `EEUCGate`'s (00602d37: a door, not a post, of a gate whose head is not Closed).
The chain walk passes over a part whose class answers true, and the search over a candidate
whose unit or class does.

The port (`game::behavior::melee`, reached from `World::goal_destination`): the reach, the free
spot (`World::melee_standing_point`: the plain ring, the wall side filter of
`game::behavior::wall_side`, the room test), the moving target's points (`FUN_0063234d`,
`game::behavior::moving_spot`, below), and, from PrepareToMove only, the give-up with its chain
walk, search and retarget, slot 22 asked as above. Deviations: the port's own waypoint replanning (and a helicopter's flight) lead to
the target's tile where the original would give it up **[port]**.
RepathAroundObstacle (006225e7) asks the head goal's destination (slot 2, 00622cd4) with the
goal's own point (slot 10, read at 00622687) in the buffer, so a give-up there leaves the
buffer as the search left it (5 above): 0060af05 stores it back (slot 31), records the target's tile and claims it,
and the repath steers for that point, after the give-up's CheckRange entry; the rest of the
repath reads the unit afresh (`+0x8c` at 00622d82, `+0x20c` at 00622de0), as the give-up
stopped it and let its blocker go (`game::behavior::ranged::Asker`, 2026-12-03) **[sure]**.

**The moving target's points** (`FUN_0063234d`, read from the disassembly) **[sure]**. The
centre is the target's position, or at no hit points with a model its dead aim point
(`graphic+0x164`: the `attack` tag at animation 5's end frame `graphic+0x39c`, dbgraphics
`0x138`, met last over the animations' hierarchies; x and y times the target's own scale (`+0x174`:
less than its class's for a herd's young, probed in NeoEE, game 50002, tick 6,411), z not,
through its transformation). With `a` and `b` half the unit's and the target's inner spheres
(each stored) and `s = b + a` stored, eight points in this order: `(x, (b+a)+y)`, `(s+x, y)`,
`(x, (y−b)−a)`, `((x−b)−a, y)` (the sums on the stack), `(s+x, s+y)`, `(s+x, y−s)`,
`(x−s, y−s)`, `(x−s, s+y)` (the corners not drawn in). They are sorted by
`DistanceSquaredToPoint_005ffec0` from the unit (stored) with the library's sort, which for
eight points is the insertion sort (`FUN_0063bb08`, strictly less, so ties keep their order).
The units round the centre are those listed on the tiles of the disk of radius `s + 2` (stored,
`DAT_00825784`, `FUN_00635288`) whose position is within it (`FUN_0063603b`). The first point
whose truncated tile the unit may stand on (`IsTilePassableForUnit_0062c7c8`) and that no such
unit takes wins: a tree (`class+0x619`) on the point's floored tile takes it; a unit with hit
points that blocks (`+0x600`) or is a path obstacle (`+0x606`) takes it when
`((r' + r)·0.5)² > 0.1·r + d²` on the stack. None: false, the centre written out, and the
caller gives the target up. The group query `FUN_005df185` (`+0x1c8`) is called per point and
its answer dropped. The gather goal's resource branch (`FindResourceApproachPoint_0063286b`
for a resource whose stats move) uses the same function. Ported (`game::behavior::moving_spot`)
from both callers; `IsTilePassableForUnit_0062c7c8` keeps its port's gaps. A target moving
now (speed above 0) takes the lead point instead (2.1.3), so these points serve one that can
move but stands still.

#### 2.1.3 Where a ranged attacker goes, and the lead on a moving target (2026-11-28) **[sure]**

Read in the disassembly of 0060af05, 0062cf6a, 0062c963, 0062c443, 0062c697 and `lle`
1007dfd0. `EEUGAttackUnit::GetDestination` (0060af05) picks by the goal's target (`+0x30`):
when its body (`+0x30`, a complex unit's) is moving (speed `+0x238` above 0) the lead point
`FUN_0062c963`, else `FUN_0062cf6a`; the point goes through slot 31 (`0060b9e8`) into the goal's
`+0x20` (what slot 10 answers, so the last waypoint snaps to it), the target's tile is recorded
(`RecordTargetTile_0060b9d8`) and, in a group, the point claimed (`ClaimPoint_005df33d`). So a
melee attacker of a moving target also takes the lead point; the melee branch (2.1.2) is only
for a target standing still.

None of it asks whether the target lives. A target killed after an attacker's script chose to
follow it, but before the attacker enters PrepareToMove in the same or the next tick, is walked to
like any other: by its speed, which `EEComplexUnit::Kill` (005ed43f, through `StopMoving` 005e9770)
leaves and the body's first own update zeroes (a land body's physics action 2, `EEPMLand`'s slot
12, 0054ddff: `SetSpeed(0)` and the velocity `+0x17c` cleared). A body whose death has one frame
is never stopped: its Dying ends before that first update, and ResourcesRotting's entry sets physics
action 6 (0061ad41), for which 00549f82 runs no step, so it counts as moving while it lies there
(deathmatch game 1100: a tank killed in tick 9136, still at speed 0.6 in NeoEE's dump, and two
attackers that asked their way to it in 9137). The script's EnemyUnitDestroyed ends
the goal at a later test. Until 2026-12-21 the port went Idle at once, whose entry draws twice for
its animation, and disagreed with neoee-31 after tick 10115 (33554456, its target dead in 10110).

**`FUN_0062cf6a` outside the melee branch.** In reach, the attacker's own position: a class
whose projectile (`class+0x3fc`) is of unit class 9 or 11 when the squared flat distance to the
aim point (`SquaredDistanceToAimPoint_00633541`, unrounded) is at most `(r + range)·(r + range)`
on the stack, `r` the attacker's `class+0x474` (not the collision radius `+0x244` that
UnitInWeaponRange uses), and `ProjectileWeaponCanHit_0063189c` at the current mount; any other
class by `DirectWeaponInRange_00631444`. Out of reach: `n = _ftol(range) − class+0x58c` held at
0, then `EEGetSortedRingTiles` at `n/2` (signed shift, `n ≥ 0`) into one list and at `n/2 + 1`
into another; the first list is inserted at the end of the second, the whole sorted by the
attacker's float squared distance to each tile's corner (`SortByDistance_00639427` with
`FUN_00628fea`/`0060a845`, the same key as the standing tiles), and
`HasUsableApproachTile_0062c697(list, attacker, target, 0, out)`. With none, the target's
position (its body's slot `+0x5c`), or for a target with no body the centre of its tile
`+0x1c, +0x20` (x and y only).

`EEGetSortedRingTiles(point, x, y, size, r, flag, out)`: for `r < 1` the tile `(x, y)` alone;
else the square ring of side `size − 2 + 2r` from `(x − r + 1, y − r + 1)` (`EEGetSquareRing`
00630b90) and its corners (`EEGetRingCorners` 00631236, the flag 0 so a corner between two
walls is left out), the corners after the sides, sorted by `LessByTileDistance_006290d7`: the
integer squared distance from the point truncated (`FUN_006393d3`, `_ftol` of x and y). No
off-map filter.

`HasUsableApproachTile_0062c697` is called with its fourth argument 0 everywhere (six callers),
so after the room test (`FUN_0062bfca`) every caller also rejects a tile from which a wall
stands in the way to the target's tile (`IsLineOfFireClearToLocation_00637d65`, nonzero when
blocked).

**The lead point (`FUN_0062c963`).** Only for a body with more than one waypoint (`+0x8c`);
else, and whenever it fails, the target's position. `A` the attacker's transformation's
translation, `T` the body's position, `P` its waypoint deque's front (`GetPathStart` 005ec49b:
the waypoint it walks to, read from the start index `+0x88`; an earlier reading took it for the
path's end, `notes/movement.md` 1.7), `d = A.DistanceTo(T)` stored, `s_a` and `s_t` the two
`GetMaxSpeed_0046123f`. `V = P − T` and `W = A − T`, each component stored; `|W|` is the
`sqrt` of `(Wy² + Wx²) + (Wz + Wz)` with `Wx` the unrounded difference still on the stack (the
original adds `2·Wz`, not `Wz²`), stored; the dot `(Vy·Wy + (Vz + Wz)) + Vx·Wx` (again `+`
for the heights), stored; `|V|` the `sqrt` of `(Vz² + Vy²) + Vx²`, and `cos = dot / (|V|·|W|)`
on the stack. `UMQuadraticEquation(a, b, c)` with `a = s_a² − s_t²` (0 when the speeds are
equal), `b = 2·((cos·s_t)·d)` and `c = −d²`, each stored: with `a = 0`, false for `b = 0`,
else `−c/b` for both roots; otherwise `disc = b² − (a·c)·4` as a double, `(√disc − b)/(a + a)`
and `(−b − √disc)/(a + a)` with `a + a` stored (a negative `disc` gives NaN roots, and true).
The first root that is not below 0 (NaN is) gives `t`; the body's transformation applied to
the point `(0, t·s_t, 0)` (`GETransformation::Apply` 10004ab4) is the point, kept when
`_ftol` of its x and y names a tile (`MapGetTileAtPoint_0040dd00`).

The port: `game::behavior::ranged` (`World::attack_point`, from `World::goal_destination`),
the goal's point kept as `Unit::approach` for the snap and PrepareToMove (x and y only).
The weapon tests take the line of fire as `game::weapon_range` does (`game::line_of_fire`).
**[gap]**: the group claim. A lead point that is not finite (an infinite cosine) is the target's position in the
port; the original would go on with it **[port]**.

### 2.2 Range, facing and distance

- **Reload** **[sure]**: dbobjects `reload_time_seconds` × 1000 → class `+0x50c` (int ms) →
  stats `+0x138`. Firing (0061e11c) sets the attack timer `+0x2a0` to the reload when it is 0,
  ×1.5 (`DAT_00827584`) and rounded when firing in "high" mode (stats `+0x15c` and body
  `+0x342`). Per-update code (`FUN_005fe95c`, called from the `UpdateUnit` slots) subtracts the
  elapsed game ms (`DAT_00919774+0xa4`) and clamps at 0. `EEUGAttackGround` treats timer 0 as
  ready. `EEUGAttackUnit`'s ReadyToFireAgain test (`reload ≤ timer`) does not obviously fit a
  countdown; I could not reconcile them **[gap]**. New units start with the timer at the
  reload value (`FUN_005ecd26`), and conversion rescales it proportionally. The port keeps the
  timer in milliseconds as the original does (§2.9).
- **Direct weapons** (no projectile, or a projectile that is not kind 9/11) **[sure; ported,
  `game::weapon_range` and `game::line_of_fire`]** (`FUN_00631444`): `d² = ` 2D squared distance from the attacker's position to the target's
  aim point (`FUN_00633541` → `GE3DPoint::DistanceToSquared` with both z set to 0). If the
  target's class answers vtable `+0x54` (it appears to mean "is a building"), subtract
  `(inner_collision_radius · 0.5)²` from `d²` (stored) on the stack. In range when that,
  unrounded, is `≤ range²` (stored; the port rounded it until 2026-12-21). Then, unless
  class `+0x5e9` or stats `+0x15c` is set, line of fire must be clear (§2.4).
- **Arrow-, shell- and bomb-type weapons** (projectile class kind 9 or 11) **[sure]**
  (`UnitInWeaponRange_005f0ce8`): in range when `d²` (unrounded) `≤ (c + range)²` on the
  stack, `c` the unit's collision radius `+0x244`, then a per-mount test
  (`ProjectileWeaponCanHit_0063189c`) for each weapon mount of the current animation in turn,
  from the one `+0x2e8` names: a trajectory (`SolveProjectileTrajectory_0062cbb3`) from that
  mount's muzzle (`FUN_00630a9e`: the mount at the frame, `(0, 0, 0.5)` without, times the
  stats' scale, through the unit) to the aim point, then the line of fire unless the class
  shoots over obstacles or the unit is in high mode. The walk stops at the first mount that
  passes, or when the next would be the first again; each mount tried is written to `+0x2e8`
  first, so the next shot leaves from the mount that passed, or from the one before the first
  tried when none did. With range 0, or a target at no hit points, nothing is in range; a
  melee class takes the reach test (2.1.2). Ported (`game::weapon_range`, the line of fire
  `game::line_of_fire`) with the models; without the models the port keeps its
  centre-to-centre test with both outer spheres **[port]**.
- **Aim point** **[sure]** (`FUN_00633413`): a model-defined hit point
  (class `+0x158..+0x160` × body scale `+0x174`, transformed; its height scaled by HP fraction
  unless `+0x340`), or the target tile's center (`tile + 0.5`) and that tile's base height.
  The tile serves a target with no graphic model (`+0x26c` 0, 006334fa): a simple object, or a
  deleted unit whose class's last unit went with it, since the last deletion releases the graphic
  (`notes/rendering.md`, "When such a file is freed"). The unit keeps its tile (`+0x1c`, `+0x20`)
  and its tile's record (`+0x14`) as it is deleted **[likely: no write in 0055f947, 00559db2,
  005e91c3 or 0061637d; no recorded game asked]**. The same release empties a sunk carrier's deck
  (`+0x114`, the mounts): 005fb29a, 005fe1ee and 0054ba1e then take the carrier's position at
  height 1. Ported (`World::graphic_of`).
  So distances are **center/aim-point to position, 2D**, with a building allowance, not
  edge-to-edge.
- **Minimum range**: class `+0x41c` (dbobjects `minimum_range`); condition 0x7f3
  EnemyWithinMinimumRange exists but its body was not read **[gap]**.
- **Facing** **[sure]** (`EEUnitClass_cpp_0061fcaf`): when the firing arc `class+0x45c` is
  not 2π, the angle between the unit's forward vector and the direction to the target is
  `acos(clamp(dot, −1, 1))` (`UMArcCos`); facing when it is within 2.5° (`0.04363323`,
  `DAT_0083208c`), "inside arc" when within half the arc. Class `+0x5f5` adds a
  rear-facing variant (`|θ − π|`). See §2.7 for the whole test and the turn.

### 2.3 When damage lands **[sure]** / **[likely]**

`EEUGAttackUnit::virtual_16` runs on an event for the current action. For AttackEnemyUnit it
fires only if the body's current animation (`+0x178`) is the class's attack animation for the
weapon index (`class+0x3f8 + 4·i`, `i = 8` in "high" mode); otherwise it just marks the unit
reloaded. So **direct damage lands on an animation event**, whose time comes from the model
animation data, not from the databases **[likely]**.

### 2.4 Line of fire ("BlockedByWall") **[likely]** (`FUN_00637f5a`)

Skipped for adjacent tiles (|dx|+|dy| ≤ 1), dead targets and classes with `+0x625`. Otherwise
the tiles from the attacker's tile to the target's tile are rasterized (`FUN_0063379d`), the
ray's height runs linearly from the weapon's muzzle point (from the model) to the target's aim
height, and each tile is tested (`FUN_00637c09`); diagonal steps require both corner tiles to
block. The first blocking tile is returned. At fire time (0061e11c, only for direct weapons
with range > 1): a blocked shot with no object in the way spawns a ground effect at that tile;
a friendly blocker plays its hit effect; **an enemy blocker takes the hit instead of the
target**.

The tile test, read further (`TileBlocksLineOfFire_00637c09`) **[sure]** unless marked:

- A tile's height is its base height (tile `+0x10`) plus, for each object on the tile whose
  class has `+0x612` (walls, unit set 9, notes/world.md) and whose slot `+0x48(0)` answers
  false **[gap: that slot]**, the wall's height: 1.2 for a gate (kind 25), else the z of a
  tag point of its model, times its stats `+0x98` scale, times its HP fraction unless body
  `+0x340`. The tile blocks when that height is above the ray's height there.
- Two modes, chosen by the attacker's class `+0x61a` (dbobjects `melee`): a ranged attacker's
  ray runs from its muzzle height (a model tag point, or its z) down or up to the target's aim
  height in equal steps per rasterized tile, and **bare terrain can block it**; a melee
  attacker's ray stays at its own z, a wall adds 1.0 instead of its model height, and only a
  tile holding a wall can block.
- The ground version (`IsLineOfFireClearToLocation_00637d65`, for LocationInWeaponRange) always
  uses the melee mode at the attacker's tile height: only walls block a ground shot.
- `+0x625` exempts a class **[gap: which dbobjects byte]**.

**Read again from the disassembly (2026-11-28)** **[sure]**, correcting the above: the heights
are not tag points but the **model boxes** (`GEModel+0x110`, a 0x24-byte `GEBoundingBox` per
frame: the least corner, the greatest at `+0xc`, the dimensions at `+0x18`):

- A wall's height (ranged mode, the wall a complex unit on the world's list, `+0x8`): 1.2 for a
  gate (`0x3f99999a`); otherwise the greatest corner of its animation's model box at its frame,
  put through its transformation (`+0x130`, `GETransformation::Apply`), its z; then, on the
  stack, times its stats' scale, times `hit points / maximum` while unfinished, plus the
  tile's lowest corner, stored. Only the first wall on the tile's list counts.
- The end of the ray: the target's model box top z times its scale (and share), plus its
  height (`+0x15c`); the step is that less the start over the listed tile count plus one, on
  the stack then stored, 0 for no listed tile; the `i`th tile's height is `(i + 1)·step +
  start` (`fild` of a 64-bit count), stored; a diagonal's corner tiles are tested at that
  less `step·0.5`, the last diagonal onto the target's tile at the last height.
- The start: the unit's transformation with its three rotation rows times its scale
  (`+0x174`, `FUN_004daa16`, each stored), applied to the weapon mount `+0x2e8` of its animation
  at its frame (`FUN_004d4ec4`); when the graphic has turrets (`graphic+0x8`), through
  `FUN_004d4f4b` with the tag first turned by `SetOrientationYPR(turret angle, 0, 0)` of the
  turret whose model the mount sits in (`FUN_004d2979`), the identity otherwise. Without a
  mount at that index, the greatest corner of its model box at its frame with z halved
  (`DAT_00824ad0`), put through the unscaled transformation **in place** (one point as source
  and target, so each row reads what the rows before wrote, `lle` 10004ab4). The result's z
  starts the ray only when the animation's mount vector exists (any mount, `graphic+0x114 +
  4·animation`); otherwise the unit's own height does.
- The exemption `+0x625` is unit set 0x86 (`FUN_0062188d`).
- The walk's outputs: the tile it reached (the last tile tested's column for a blocked
  diagonal) and the wall the **last** tile test met (each test writes it), null for bare
  ground.

**The port** (`game::line_of_fire`): the three functions as above. `World::tile_blocks` is
`00637c09`, `World::walls_between` `00637d65` (the free-spot search's wall test,
`game::free_spot`, and the ground range test, 2.6), `World::line_of_fire` `00637f5a`, asked by
both range tests (2.2) and by a direct weapon's hit (`UnitFireWeaponOnce_0061e11c`, a class
with no projectile, a range above 1, not a high shooter): blocked by an enemy's wall, the hit
lands on that wall; blocked by a friend's wall or bare ground, on no one (the original shows a
hit effect or a ground effect there). A model file with no box (a legacy model before
subversion 3) is taken with the default box's top, `(1, 1, 1)` **[likely]**. Asked too by
`HasValidAttacker_005f1214` (`World::attacks_still`), `0060b5cb` and `00611420` (the attack and
gather conditions), `006399ca` (`World::weapon_factor`), and the walls alone by `0062c697` (the
free spot), `006090ed`, `00609523` and `00613666` (the loads). (`FindBestTarget` 004620df asks
both, `game::computer::reach`.)

What the class records alone could give, read further:

- **The ranged mode needs the models** **[sure]**. `FindLineOfFireBlocker_00637f5a` takes the
  start height from the attacker's model (`class` slot `+0x54`'s model, its tag table at
  `+0x234 + 4·animation`, entry `+0x110`, the point for the current frame `+0x178`, 0x24 bytes
  apart, its z halved), the end from the target's model (entry z at `+0x14`, times the
  target's stats `+0x98` scale, times its HP fraction unless `+0x340`), and a wall's height from
  its model the same way (gates excepted, 1.2). No dbobjects field holds these heights. So the
  test for an archer or a gunner cannot be ported without the simulation reading model tag
  points, which `AGENTS.md`'s layering keeps out of it **[gap]**.
- **The walls-only mode needs no model** **[sure]**. With `TileBlocksLineOfFire_00637c09`'s
  last argument set (melee attackers, and every ground shot), a tile blocks only when it holds
  a wall (`class+0x612`, unit set 9) whose slot `+0x48(0)` answers false **[likely: the "lets a
  mover through" slot, notes/world.md 3.3.1, so an open gate does not block]**, and the tile's
  lowest corner (`+0x10`) plus 1.0 (`DAT_008254dc`) is above the ray, which stays at the
  attacker's own height. `IsLineOfFireClearToLocation_00637d65` runs it from the attacker's
  tile to the ground tile at the attacker tile's lowest corner, a diagonal step blocked only
  when both corner tiles block, and `IsLocationInWeaponRange` (005f0e42) asks it of arrow- and
  shell-type launchers that are not high shooters after the ballistic test.
- **The tile walk** **[sure; ported, `rts_engine::tile_line`]**. Both modes walk the tiles that
  `RasterizeTileLine_0063379d(x0, y0, x1, y1, out, ends, thin)` produces. Along the major axis
  (y when `|dy| > |dx|`), the end with the lower coordinate is the front; the line is drawn
  from both ends at once, a double step from each per round, `(length − 1) / 4` rounds and
  `(length − 1) mod 4` steps left over (the front's, the third the back's). The front's tiles
  go to one list (`ebp−0x48`) and the back's to another (`ebp−0x74`); the result is the front
  list then the back list reversed, or the whole reversed when the line was given from its
  higher end, so it runs from `(x0, y0)` to `(x1, y1)`. With `rise` the minor difference and
  `s` its sign toward the back: below half a slope `d = 4·rise − length` picks a level round
  (`d < 0`, `d += 4·rise`) or one rise on the second tile (`d < 2·rise`) or the first (`d +=
  4·rise − 2·length`); from half a slope `c = 2·(rise − length)`, `d = 4·rise − 3·length`, and
  `d < 1` rises once (second tile below `c`), adding `4·rise − 2·length`, else on both tiles,
  adding `4·(rise − length)`. `ends` lists both ends first; without `thin` each rise lists a
  corner tile too, so consecutive tiles share an edge, with the original's quirks (the steep
  rise lists `(x+1, y+2s)`, some corners repeat a tile, the meeting tile may be listed twice).
  Read from the disassembly, then checked by running the function's instructions on every line
  of up to 40 tiles each way and on random lines across a map; the port matches all of them.
  The line-of-fire tests are ported (`game::line_of_fire`, above).

### 2.5 Projectiles

- Launch **[sure]** (`EEUnitClass_cpp_0062028b`): spawn the projectile object at the weapon's
  muzzle point, set its `+0x1c0` to the launcher's class, give it an `EEUGAttackUnit` goal on
  the target (or a location goal), copy the launcher's z into `+0x210`, then initialize its
  flight (projectile class slot `+0xa8`, `EEUCProjectile::virtual_42` 00607e2b).
- Speed **[sure]** (`FUN_0062814d`): when range is set, `stats+0xc0 = sqrt(g · range /
  (2·cos²θ))` in double precision, `g` = the projectile object's dbobjects `acceleration`
  (class `+0x438`, e.g. Arrow 1.8). θ is an angle passed on the FPU stack **[likely: 45°,
  making `range` the flat maximum]**. Bombs (kind 11) use the projectile's maximum velocity.
- Which classes throw **[sure]** (`UnitFireWeaponOnce_0061e11c`, 0061e1e2): every one with a
  projectile (`class+0x3fc`), however short its range. The range above 1 (0061e1f1) is asked only
  of a class without one, before its line of fire. Until 2026-12-22 the port struck at once, and
  passed the range test without solving the arc, at a range of 1 or less (emulated town battle
  26, tick 5319: a diplomat whose range had fallen to about 0.5).
- Trajectory **[sure]** (`SolveProjectileTrajectory_0062cbb3`): ballistic. Horizontal
  distance `d` by `sqrt` (double); with `v` the launch speed (`stats+0xc0`), `g` the
  projectile class's acceleration and `h` the target point's z minus the launch point's,
  `k = −g·d²/(2v²)` and the discriminant `d² − 4·k·(k − h)` (`DAT_00825988` is 4.0). Below 0
  (`DAT_00824e64`) there is no arc: the angle is 45° (`DAT_0082b668`, π/4) and the function
  answers false, which LocationInWeaponRange reads as out of range. Otherwise the two roots of
  `k·tan²θ + d·tanθ + (k − h) = 0` go through `UMArcTan` **[likely: the arguments are on the
  FPU stack]**; the lower angle is used unless the class ignores the line of fire
  (`class+0x5e9`) or fires high (stats `+0x15c`, body `+0x342` and animation `+0x260 == 8`),
  which take the higher. Horizontal speed `v·cos θ` (`UMCos`). The arc is solved once at
  launch **[likely]**; no homing correction was found.
- The port solves the same arc at launch, from its stand-in muzzle to its stand-in aim point
  (2.5.2), in the original's x87 order (`game::shots::launch_angle`, `atan2(t, 1)` for
  `UMArcTan`); at `d = 0` it takes 45° where the original divides by zero.
- Flight time: body `+0x28c` counts elapsed ms up each update (`EEUCProjectile::UpdateUnit`).
- Impact **[likely]**: conditions ProjectileHitGround / ProjectileHitWater (0x36b1/0x36b2)
  end the flight; the impact handler (`EEUCProjectile::virtual_29`, goal 6000) places
  effects and sound, then calls fire (0061e11c) with the projectile as attacker. Damage
  goes to **the unit named in the projectile's goal**, wherever it now stands, plus splash
  around the projectile. **There is no miss roll**; whether a target that walked away is
  still hit was not settled **[gap]**.
- A target that is no longer valid **[sure]** (`EEUCProjectile::EvaluateCondition` 00607f80
  and `EEUCMissile`'s 0060619b, condition 0x36b3 UnitTargetNoLongerValid): under an attack-unit
  goal, true when the target's hit points are below 1 or its body is inside a container
  (`body+0x1d8`); a frozen target is still valid. Projectile.tai then enters SelectNewTarget
  (14000):
  - a projectile (`EEUCProjectile::EnterAction` 00607b11) with a dead target pushes an
    attack-ground goal on the target's tile (its integer tile as the point, the tile's height as
    z); with a living target inside a container it retargets to the container
    (`EEUGAttackUnit::SetTarget_0060b544`);
  - a missile (`EEUCMissile::EnterAction` 00605e9b) retargets to the container the same way,
    but with a dead target enters Dying (6000) at once: it impacts where it flies.
  - **But a target carried off is off the map first [sure]** (2026-12-03): `LoadOccupant_005e8715`
    takes an occupant off the map (`TakeUnitOffMap_005ef8a8` moves it to −10000), and Advance
    asks UnitNotOnMap (2022) before UnitTargetNoLongerValid. 2022 is below 6000, so the
    projectile's and the missile's evaluators send it to the base (0061b677), which asks the
    goal's hook first and has no case of its own: the attack goal answers it (0060b5cb case
    0x7e6, its target's tile x is −10000), a ground goal does not. So a projectile or a
    Projectile-script missile whose target boards dies where it is (Dying), striking its target
    aboard (below), a Nuke Missile is
    removed (Dead), and the container branch of SelectNewTarget is left for a target with a
    container still on the map, which no load makes (`World::target_off_map`). UnitNotOnMap
    never asks where the projectile itself is: one past the map's edge lands there in the port
    **[port]**.
  - NewTargetSelected (14000) then asks `FindReplacementTargetNearOldTarget_0061f6a4` for a unit
    whose physical model the projectile's next step crosses, in its grid cell: targetable, not
    the launcher, hostile, alive, not a building unless the projectile is a bomb; with one, an
    attack-unit goal on it goes in front (through the constructor, 0060ad45, so it counts toward
    the owner's war, below). The arc is not solved again, so a projectile with a
    ground goal falls where it was aimed, and its blast hurts by splash only.
- A target made anew in the tick (upgraded, converted by a tech or given away) is the old unit,
  dead where it stood, until the tick's end repoints the goals: a Nuke Missile in flight at it is
  removed (0060619b asks for hit points alone), and a projectile that has reached it ends on it
  and wounds nobody (`World::strikes_replaced`; 0061f6a4 asks its goal's target neither whether
  it lives nor, once finished, for hit points). The old unit's model is met at the animation frame
  it was on, since the kill (00616c31) changes none, not at the new unit's, which starts again:
  `UnitSwaps::stood_as`. The projectile's part is **[sure]**: in a battle made for it (a Town Center
  that became a Capitol upgrades its garrison under fire) one of three arrows ends on the old unit in
  NeoEE and two fly on, and the port agrees for 4,000 ticks; with the new unit's frame all three
  ended. The missile's was read in the code; no game shows it.
- Hitting a unit **[sure]**: ProjectileHitUnit (14000) asks `FindReplacementTargetNearOldTarget_0061f6a4`
  for a unit whose physical model the projectile's last step crosses (`GEPhysicalModel::Intersects`
  in the engine: a bounding sphere, then boxes, then the model's triangles, at the unit's
  animation frame), first the goal's target, then the units of its grid cell. A ballistic
  projectile's HasHitGround (006078f9) pushes a ground goal where it meets the terrain (after
  its first second, or below 3.0 high, `DAT_00831948`), except over a building target's
  footprint, so a projectile that misses its target's model hurts by splash only. The yaw of
  the flight is the spawn transformation's facing (`EEUCProjectile::InitializeFlight` 00607e2b:
  `UMArcTan2` of its forward axis), not the direction to the target, and the arc
  (`EEPMProjectile::UpdateMovement` 00550695) is the launch point plus, turned by that yaw,
  `(0, v·cosθ·t, v·sinθ·t − ½·g·t²)`, `t` the flight's milliseconds times 0.001. Porting it needs
  the physical models in the simulation **[gap]**.
- The port flies the arc turn by turn (`game::ballistic`, 2.5.2).

### 2.5.2 The ballistic flight, as the port flies it

The flight follows the original's functions above: the launch (`LaunchProjectile_0062028b`:
the muzzle through the launcher's transformation; a building's shot set level facing the aim
point, 00620418; a bomb keeping the launcher's orientation; every other launcher's turned by the
yaw between them about its own tilted axis, 006204e6, so a launcher on a slope or a bobbing ship
sends its shot slightly off the aim point's bearing; `InitializeFlight` 00607e2b: the yaw read back
from the forward axis that leaves with `UMArcTan2`, the angle solved; a bomb's `EEUCBomb::InitializeFlight` 00600888 solves nothing:
its heading and pitch are its dropper's forward axis's, `UMArcTan2(−x, y)` and `UMArcCos(−z) −
π/2`, a pitch above 0 taken as 0, and its speed the whole launch speed (stats `+0xc0`), which the
movement multiplies by the cosine itself; `SetSpeed`'s product, kept at `+0x238`, is what its
sinking reads, `World::bomb_release`), each update's place (`EEPMProjectile::UpdateMovement`
00550695: `t` stored as milliseconds times 0.001 (`DAT_00826808`), `v·cosθ` and `v·sinθ` each
stored, the rise `v·sinθ·t − t·t·g·0.5` on the stack, the offset turned by
`SetOrientationYPR(yaw, 0, 0)` and added to the launch point; the previous place kept at
`+0x118`), and the order of a turn **[sure]**: `TickUnit_00547e0e` runs the script's transitions
(`RunGoalAcquisition_005f0f7e`) first, then the class's update (`EEUCProjectile::UpdateUnit`
0060811b: the move, then the milliseconds grow by the tick's; the missile's 00606302 the same;
its slot 46, 006062c4, is the effect timer and no script). So a landing is found the turn after
the move that reached it, where the projectile then stands. The first turn's script finds the
projectile where it was made, the centre of the muzzle's tile on the ground (`CreateUnitAtTile`
0061ed60, which `InitializeUnit` 00607dae and 00606093 also keep as the previous place), and its
move takes it to its muzzle. A projectile from a turret (00623a53, arrow or missile) is made with
its transformation instead (slot 13, `CreateUnit` 0061eb9d), so its previous place is the muzzle
and its first search has no line; until 2026-12-22 the port gave it the tile's centre too, and it
struck a unit beside its launcher that NeoEE's passed (the lab's battle 6, tick 1883:
`+0x118` equal to `+0x13c` at 0061fbd8). Until 2026-12-20 the port moved first, and every shot landed a tick
early (the recording neoee-31, tick 1071). Advance's transitions are taken in the script's order: ProjectileHitUnit
(14000), ProjectileHitGround (14001, 006078f9), ProjectileHitWater (14002, 00607a5c: past the
first second or for a bomb, at height 0 or below over a tile class the projectile's class may
not enter, its `passes` table standing for `class+0x5d6` **[likely]**), UnitNotOnMap, then
UnitTargetNoLongerValid (14003), which sends the script to SelectNewTarget for one update,
during which nothing lands (NewTargetSelected, 14004, is always true, 00607f80). The pitch the
movement sets (`UMArcCos` of the falling velocity) turns the model, and the remains' sinking
starts from it (2.5.5), so it is worked out where the flight ends (`ballistic::struck`).

`FindReplacementTargetNearOldTarget_0061f6a4` tests the goal's target first, then the units of
the projectile's grid cell: targetable (`IsTargetableClass_00631a09`), not the launcher
(`+0x1e0`), another player's whom the projectile's owner is at war with (`player+0x9e4`), alive,
not a projectile's class (`class+0x620`), not of the unit classes 2, 19, 24 or 29 unless the
projectile is a bomb (the building class 25 is not in the list), and not object 315
(`class+0x4b8 != 0x13b`). Walls go another way (their slot `+0x48` and their chains) **[gap]**.
Each candidate in the grid cell is not tested by distance: only the goal's target is (its
position within the sum of the two stats' scales of the projectile's, `DistanceSquaredTo`
against the sum squared on the stack); then `GEPhysicalModel::Intersects` on its model at its
animation frame, its height scaled by its HP fraction while it is unfinished (`+0x340` clear).
2.5.3 has the whole test.

Without the models (a world given no `game::models::Table`), the port keeps stand-ins
**[port]**: the muzzle is the default offset `(0, 0, 0.5)` the launch takes when the model has
no muzzle tag point, times the model scale; the aim point is the unit's position raised by half
its model scale; `Intersects` is the step passing within half the model scale of that aim
point; and the grid cell is the port's lookup within 4 tiles, in slot order. With them, the
three are the original's (2.5.3). A flight still going after a minute lands where it is
**[port]**. A projectile thus misses a unit that walked off its arc, as in the original, and its
blast centres on where it lands, not on its target.

### 2.5.3 The model data the simulation reads **[sure]** unless marked

The simulation reads model geometry in three places, all through the unit's graphic
(`dbgraphics`, the unit's slot `+0x54`, `stats+0x68`) as `EEGraphicObject::LoadGraphics`
(004d29bc) loads it: the base model (`graphic+0x26c`, from `graphic_model`) and fourteen
animation models (`graphic+0x234 + 4·i`, from the `i`th `graphic_animation_model`, the base
model where it is empty; string order is animation order, `FUN_004d1c66`). For each animation's
model, `FUN_004d2f81` walks the hierarchy (the model, then its children with the transformation
so far) and reads the tag points by name prefix:

- **The aim point** (`graphic+0x158`): a tag whose name starts `attack`, at frame 0, through the
  hierarchy's frame-0 transformations (`GETransformation::Apply` 008236ec of the parent and the
  model's `+0xf0` frame 0, from the identity). The last one met wins: animations 0 to 13, each
  hierarchy root first. (`+0x164` holds the same point at the frame `graphic+0x39c`, and
  `+0x170` the `status_bar` point, which the simulation does not read.)
  `GetAimPoint_00633413` takes it times the unit's scale (`+0x174`), each product stored, the
  height times `hit points / maximum` (`fild`, `fidiv`, stored) while the unit is unfinished
  (`+0x340` clear), and puts it through the unit's transformation (`+0x130`). With no body or no
  base model it falls back to the tile's centre (`tile + 0.5`) at the tile's lowest corner
  (`RTSTile+0x10`). Firing aims there (`UnitFireWeaponOnce_0061e11c`), and so do the range tests
  (`SquaredDistanceToAimPoint_00633541`, both z set to 0).
- **The weapon mounts** (`graphic+0x114 + 4·i`): per animation, a vector of (model, tag index)
  for the tags whose names start `weapon_mount`, in the walk's order (`FUN_004d3c73`). The launch
  (`LaunchProjectile_0062028b`) takes the mount the unit's `+0x2e8` names for its current
  animation (`+0x260`) at its current frame (`+0x178`): the tag's position in that frame put
  through the frame's transformation of its model and of every parent up to the root
  (`FUN_004d4d8e`, each model's `+0xf0 + 64·frame`); `(0, 0, 0.5)` when the animation has none.
  The point is multiplied by the stats' scale (`stats+0x98`), each product stored, and put
  through the unit's transformation. Firing then moves `+0x2e8` to the next mount,
  `(mount + 1) % count`, or 0 with none (0061e11c's end); `LocationInWeaponRange` (005f0ce8)
  tries each mount in turn for a per-weapon test (`FUN_0063189c`, 2.2; ported), and a
  restore holds it under the count (005e6024).
- **The physical model** (`+0x130`, `GEPhysicalModel`: a transformation, the model `+0x170`
  set from `graphic+0x234 + 4·animation` by `StartAnimation`, the scale `+0x174`, the frame
  `+0x178`): `FindReplacementTargetNearOldTarget_0061f6a4` tests a projectile's physical model
  against units'. **The scale `+0x174`** **[sure]** is the body's own (`Unit::scale`):
  `EEComplexUnit::Reset` (005ecd26) stores 1.0, and `EEComplexUnit::Initialize_005ed24b`, which
  runs Reset for every unit the class factory makes, then stores the class's model scale
  (`class+0x42c`, `piVar3[0x10b]`), so a unit made in play starts at its class's scale, not 1.0
  (the port had 1.0 until 2026-11-28); a scenario's unit takes its stored value (`Restore`).
  `GetAimPoint_00633413` multiplies the attack tag by it (`param_4[0xc] + 0x174`), and 0061f6a4
  passes it as the target's three scales (`piVar8[0x5d]`) and reads the projectile's own for
  its step's length, while its proximity test and its detail take the stats' (`stats+0x98`).
  Its other writers: trigger attribute 13 (`SetUnitAttribute_005b8823`), `SetModel_005f010d`
  and `FUN_005f0133` (a share of the stats' scale, from `FUN_0049df8a` and `FUN_0049eb14`: a
  calf at birth and as it grows, `World::set_size_factor`, which also sets the unit's collision
  radius `+0x244` to the class's inner sphere times the factor, at least 0.05, and back to the
  class's at 1; `Unit::collision_radius`, read by the collisions, the head-on resolution, the
  push's rate reset and the lobbed weapons' reach). **`SetModel`** **[sure]** has one caller, the
  3D farm effect's update (`EEE3DFarm::Update` 004e76be, effect kind 0x29): at every update of
  a Farm, finished or not, it gives the Farm's physical model the effect's own mesh, and for a
  finished one (`+0x340`) it first sways the stalks of its procedural mesh by the frame's time
  (`DAT_00919774+0x98`) (`GEPhysicalModel::SetModel` on the effect's `+0x94`), with the scale `+0x174` set to the class's tile size
  (`class+0x58c`) as a float. So a Farm is struck and aimed at as that mesh at that
  scale. The effect's update is the game's (it advances by the step's milliseconds, and
  effects are saved with the game, `EEEffect::Save` 004f97bc), so this is simulation state.
  The port aims at a Farm at its tile size (`World::farm_body_scale`, derived where
  the aim point reads it) **[likely: every Farm's effect runs the update]**.
  A site has the effect from the moment it is laid (the class's creation effect, `CreateUnitAtTile`
  0061ed60), and its mesh is the ground with no stalks: the child holds one tiny triangle at the
  middle until the Farm is finished (`CreateMeshes` 004e6bcd, 004e7761). Shown on the emulator's
  game 40002: a shell passed 0.07 tiles over a Farm being built at tick 2195, and the port, which
  tested the graphic's plate, stopped it there.
  **The mesh** **[sure]** (`game::farm_mesh`, since 2026-12-22; the graphic's flat plate stood in
  before): the ground (`BuildGroundMesh` 004e4f4a), a vertex a tile corner in shares of the
  footprint about its middle, its height the corner's less that at the footprint's low x and last
  row of tiles, plus 0.001; its child the stalks (`BuildStalksMesh` 004e5ce1), 0.3 tiles high.
  Their bounds are `ComputeBoundingVolumes`' (`lle` 1003136e), taken again at every step of the
  wind, which moves the cards' tops round 64 places (004e68aa, 004e76be): even columns forward,
  odd ones back, a step whenever the share under way passes 1 (at 50 ms a tick the third update,
  then every other). The effects run after the units, so a shot meets the farm as the tick before
  left it. A saved game holds none of the swing: a load starts it afresh (004e7328, 004e75a1).
  Shown on the emulator's seed 50004: a catapult's shell struck a farm's stalks at tick 2027 that
  the port's flew through; with the mesh the two agree to tick 3000. The ground is built as
  the Farm is made and the stalks at the first update with it finished, each on the heights of
  that moment. Only the editor's elevation brush has them built again (`ElevationChanged`
  004e78ea, called by 00598165 alone), so a building or a runway that levels the ground beside a
  Farm in play leaves its mesh as it was, corners it shares and all (`game::farm_ground`,
  2026-12-22). Shown on game 92077, tick 4,157: a shell met the Farm's old corner 0.43 tiles above
  the levelled ground, and the port's flew on for two ticks.
  **A dead Farm** **[sure]**: the start of its death animation gives its body the graphic's
  model back (`FUN_005efd6d`), and the effect's update gives a Farm at no hit points the mesh
  again only while a player's fog image of it lies on its tile (`HasEntryWithId_0040e218` at
  004e7726, any player's); otherwise it returns 7 and the effect ends. The Farm's record keeps
  that model after its deletion, so a shot aimed at it is tested against the graphic's model.
  Shown on the mixed game 313: a Farm died at tick 8701 (its `+0x170` changed), and at 8702 an
  arrow over it flew on and struck the unit behind, where the port's stopped at the stalks
  (`Sway::taken`). The mesh comes back with the effects' update and not at the death, so in the
  tick a remembered Farm dies a shot that follows meets the graphic's model too: deathmatch 1135,
  tick 5,499, where an arrow's target Farm died, the arrow flew on over it and chose the ground
  (14000), and the port's struck the stalks. A foundation not yet begun (`+0x345`) keeps its
  model as it dies, and a remembered dead Farm's stalks go on swaying. The update asks for no
  body: a Farm killed before its own turn in the tick is Dead (6003) and queued for delete when
  the effects run, and its effect goes on past the deletion while the image lies there. Shown on
  the emulator's powers seed 905: Farm 0200006d died at tick 21,050 (005efd6d), 004e76be at no hit
  points called 005f010d the same tick and at each to 21,056, and two shells of 21,051 met the
  stalks (0061f6a4), where the port had passed over a Farm without a body and one shell missed. An
  image is made only of a building with hit points left (0040e41e), so the port settles a
  building's images as it is killed (`World::fog_before_kill`): one lost from sight earlier in the
  tick is remembered, one lost after its death is not **[read, not yet seen in a game]**.
  **[port]** The port gives every Farm of a loaded file the mesh. NeoEE makes it from the file's
  effects chunk, so there a Farm whose effect the file lacks keeps the graphic's plate; only a
  scenario this project's tools wrote does (175 campaign files, scenarios and saves of the
  original hold an effect for each Farm, counted 2026-12-22; the emulator's battle seed 13,
  tick 10,279, is the tool's file).
  An airplane whose class `+0x28` is 2 has it reduced while low: the stats' scale times
  `z/flight height · 0.5 + 0.5` (on the stack, stored once) below the flight height
  (`class+0x418`), times 0.5 below 0, whole at or above it, `z` its height before the step
  (`EEPMAirplane::UpdateMovement` 0054aa2b, `TurnTowardTarget` 0054ae53, the crash 0054b540,
  `UpdateStop` 0054bc24; `EEPMAirAnimal::UpdateMovement` 0054a5ae without the branch below 0,
  and the carrier take-off 005fcec6 without it or the test of `+0x28`). Helicopters do not.
  **Class `+0x28`** **[sure]** is dbobjects `0x344`
  (`EEUnitClass::EEUnitClass` 0061c35b), the air traffic kind: an airport or carrier joins,
  and an airplane asks, the owner's air traffic control of that kind (`player+0x9c8 +
  4·kind`, `notes/actions.md` 11.1); 2 is the carriers' kind (`AirtrafficControllerMoved` is
  asked only of an airport of kind 2), so the airplanes scaled down while low are the
  carrier-based ones; the crash (0054b540) also tests it. The user's data (`cargo db show
  dbobjects`): 2 for the carrier fighters (objects 80 F-14, 85 Corsair, 680 Avenger) and the two
  carriers (126, 127); 1 for every other airplane, the Airport (66) and the Eagle (327); 0 for
  the rest. The port (`crate::airplane::low_scale`, `World::shrink_while_low`) sets it at the
  start of the airplane's two flight steps (`World::fly_step`, `World::free_flight`), of the
  crash and of the stop (`game::airplane_crash`, `notes/movement.md` 6.2), and the carrier's
  launch and take-off set it with their own formulas (`game::behavior::carriers`, `notes/actions.md` 11.1).
- **The projectile's animation** **[sure]**: every projectile is a unit its class's slot 12
  makes (`LaunchProjectile_0062028b`; an explosion's `FUN_006238f3`), through
  `NewComplexUnit_005ea105` (Reset's bob phase draw) and then `InitializeUnit`
  (`EEUCProjectile` 00607dae, `EEUCMissile` 00606093): the base `InitializeUnit` (0062113b)
  enters Idle, whose entry (0061ad41) finds the attack animation Reset left and picks an idle
  with its two draws; then the projectile starts animation 13 (`FUN_005efd6d(0xd, -1, 0)`) and
  enters Advance (10003). So **making a projectile draws three times** from the synchronized
  generator. Advance's entry (`EEUCProjectile::EnterAction` 00607b11, 14000) starts no
  animation, Dying's (6000) starts 4 and 6002's 5; and the projectile's `UpdateUnit`
  (0060811b, the missile's 00606302) runs the physics and the script but never the class's
  AdvanceAnimation (slot 47, which the base `UpdateUnit` 006256fb calls), so in flight it holds
  animation 13's first frame, the frame the physical model test reads. The model is the one
  the class's graphic had then: a tech that replaces the graphic (005ba3d6) gives the new model
  to the player's list, which a projectile joins as its tick ends, so one launched earlier in the
  tick of an epoch keeps the old model until it lands (rich 3004, tick 3,721). A unit made in that
  tick keeps its own too, and its frame, until its animation starts (005efd6d) or steps (005e7c72);
  that is read from the code and not yet seen to part a game (`Unit::made_graphic`). The port makes the
  draws at each launch and explosion (`World::projectile_made`) and tests that frame
  (`crate::factory::PROJECTILE_ANIMATION`).
  With the draws and the body scale, `cargo battle` (300 a player, 4 players, 600 ticks) moved
  from `7539c9888bdd67bd` to `ec78e19fafdfe3ec` (2026-11-28); the parity replays of neoee-21,
  -22, -23 and -26 keep their 112, 189, 204 and 204 ticks (no shot is fired in them). With
  the computers' crowding factor (`game::crowding`) it moved to `2acc88f62e2132e4`
  (2026-11-28), the replays unchanged. With every player's war state and attack-goal count (`game::war`) it
  moved to `6ae991adc78c120f`, and with the missiles flown in three dimensions
  (`game::missiles`) to `b9f6dc36c122da4a`, `3a521d78c6708508` on main after it (2026-11-28), the replays unchanged.
- **The graphic** is the stats' (`stats+0x68`, unit slot 21) except while a foundation is
  still to begin (`+0x345`): `SetFoundation` (005ecd26) then gives the physical model the base
  model (`+0x26c`) of the construction graphic `FUN_0062c5c3` picks, the owner's stats of the
  construction object for the footprint (`class+0x58c`): 310 (Foundation 1x1), 306 (2x2), 307
  (3x3 and 4x4), 360 (6x6), and 717 for the Airport (0x42). Its aim point is that graphic's,
  its height times the hit points' share as for any unfinished unit. Ported
  (`World::graphic_of`, `construction_object`); the model's frame is not reset there, the port
  takes 0 **[likely]**.
- **Terrain tilt**: a class with `class+0x5f3` (pitch) or `+0x5f4` (roll) is placed pitched by
  `TerrainTiltAngleAlongY_0051216a` and rolled by `FUN_00512257` (the heights 0.65 tiles right
  and left along its own x axis, `UMArcCos((right − left)·(−1/1.3)) − π/2`), each stored, with
  its yaw (`AlignToGround_005ee7d7`, `SetOrientationYPR`), and is drawn so
  (`FillRenderRecord_00502622` copies `+0x130` whole). Read again 2026-12-20:
  - Moving, turning and stopping on land (0054d7ae, 0054da82, 0054de35, 0054e0f1) sample along a
    fresh *level* matrix of the new yaw, which the port derives where it is read
    (`World::land_tilt`, `World::ground_tilt`). At rest nothing is written, so what differs from
    that stays until the next step, and the port keeps it as `Unit::held_tilt`:
  - a push (`ApplyPush` 00549a08, the land model's) calls `AlignToGround`, which takes the
    ground's height at the new point, reads the yaw back from the matrix and samples along the
    matrix *as it is, tilted* (`World::aligned`); the ship's, submarine's and helicopter's
    pushes keep their rotation;
  - `CompletedUnitFacing` (00614f52) commits the facing with no pitch or roll;
  - ground levelled by a new building (0061d80b, 0061f0de) is written to the mesh alone, so a
    unit standing by keeps its tilt and height (`World::hold_tilts`). Nature's first
    unit, whose id is 0, too: the port left it out until 2026-12-22, and an arrow that hit such
    a walrus in NeoEE missed it in the port. Only the editor's elevation tools (00518090,
    00518cb8) send the units on a changed tile to `AlignToGround`.
  - A unit moved off a footprint (0055b4ad, 004ad368) has its position alone rewritten, so it
    keeps its tilt. One set down by the free-spot search (`FUN_0062e201`: a transport's unload
    005eeeb8 and 005eeae8, Teleport's caster 004ac2d8) faces π with a fresh tilt; one a trigger
    brings back (005b32cb) keeps its yaw with a fresh tilt; one Time Warp puts back (004acc75)
    keeps its yaw and stands level; a trigger's facing at once (005aee9a) aligns it.
  - A sample off the map takes its own point's height (`PointWithTerrainHeight_004c0201`), so
    the half of the slope past the edge counts as flat.
  - A missile on the ground (00605c01) is aligned along its own steep matrix.
  - A building (unit classes 2, 0x18, 0x19, 0x1d) is made level whatever its flags (0061e99b,
    0061ed60); records 145 and 147, two anti-aircraft buildings, have them (`models::leans`).
    One a trigger makes is aligned after (its one call of the map's slot 8) **[gap]**.
  - Aircraft end every step and turn in `SetOrientationYPR(yaw, shown pitch, shown roll)`
    (0054aa2b, 0054ae53, 0054c19d), never the ground's slope, though 35 airplane classes have the
    flags. An airplane's stop (0054bc24) commits the matrix it loaded, so its bank stays while
    its yaw rate decays. A helicopter pushed keeps its roll for a tick where the port, deriving
    it from the yaw rate the push clears, levels it at once **[port]**.

From the files (`model::Model`): the centre point (`LoadMiscellaneousChunk`, `GEModel+0xc8`), each
frame's bounding radius (`+0x124`), transformation (`+0xf0`) and bounding box (`+0x110`), the tag
points (`+0x120` names, `+0x10c` positions per frame), the levels of detail (`+0x154`), the
materials (`+0x108`: per level a first triangle and a count, `+0x2c` and `+0x30`, and the
first vertex `+0x34`), the triangles per level (`+0x100`), the vertex positions per frame
(`+0x104`), and the children (`+0xfc`, `+0x13c`; the parent `+0xf8`). `model` is a deterministic
crate for it; the edge lends the world a `game::models::Table` (`World::set_models`).

**The hit test** (0061f6a4, `GEPhysicalModel::Intersects` in `Low-Level Engine.dll`):

- The projectile's physical model: its transformation (`SetOrientationYPR(yaw, pitch, 0)` at its
  place, the pitch `UMArcCos(−z) − π/2` of its normalized velocity, `EEPMProjectile::
  UpdateMovement` 00550695), its model and frame, its scale. Its step is a line from where it is
  (`+0x13c`, `+0x14c`, `+0x15c`) along `previous − now` (`+0x118`), each stored; the line is
  used only when the step's squared length (`GetMagnitudeSquared`) is above the scale squared.
- First the attack goal's target, with a model, when `DistanceSquaredTo` between the two
  transformations is at most `(s₁ + s₂)²` on the stack (the stats' scales); then the units of
  the projectile's region cell (`map+0x181724`, `game::regions`) from the first entered, the
  first that is struck ending the walk (the back edge 0061fbec goes to 0061f93b, which leaves
  once a unit is held; the port kept the last until 2026-12-20),
  tested as 2.5.2 lists (walls: `class+0x612`, tested unless their slot `+0x48` lets the
  projectile through, when in the chain of the goal's target or the launcher is not in high
  mode; no hostility test for them). A struck unit whose object is in unit set 42
  puts the launcher in high mode (`+0x342`), unless it is the goal's target: 0061fc10 leaves out
  the unit at `goal+0x30`, which is the unit itself (a complex unit's own `+0x30` is itself; the
  port took it for a record of the unit, never equal, from 2026-12-20 to 2026-12-22, and guns
  that hit the wall or tower they aimed at then reloaded half as long again: seed 9 of the two
  armies, tick 5654). Every goal pushed to the head of the queue ends high mode
  (`PushUnitGoal_005f05bd`, 005f071e..005f072d), the first auto waypoint of a route
  (004a26e3) or of a group's path (005edf6b) included; goals appended (004412d4) or inserted
  behind an attack (`InsertGoal_005f5b65`) leave it **[sure: mixed game 104, tick 3753, an
  archer sent round a wall]**. The test's detail is 2 for a target
  scale of 1.5 or more (`DAT_008320a0`), else 1; its scales are the target's, the height times
  its HP fraction (held at 0.1, `DAT_008320a4`, and skipped at 0) while unfinished.
- `Intersects` (10032efd): with the projectile's and every target scale outside ±1e-4, the
  target's model and each child (recursively, a child placed under its parent and not scaled)
  is placed — the target's transformation times the frame's (`Apply` 100468a9), for a root
  scaled by `(x, y, z)` (`Scale` 10046e66: the scale matrix in front) and given the target's
  translation back — and its inverse built (the transpose, each row divided by its factor
  squared, `1/(s·s)` with the second and third factors stored part way, and the negated
  translation put through it); the models meet (10033297) when, for the projectile's model or a
  child of it: the spheres (each centre placed, radius the frame's times the scale, the target's
  times the largest of its scales; the sum stored and squared on the stack) are not apart; from
  detail 1 the target's box at its frame overlaps the projectile's box at its frame taken into
  the target's space (`GEBoundingBox::Transform`, the eight corners; `Intersects` 10026b67,
  strict on one side); from detail 2 some triangle box of the projectile's (its corners into the
  target's space) overlaps some triangle box of the target's, each model at the level of detail
  `round((1 − 0.2)·levels)` (one less when that is every level, then down while a level above
  the first has under 50 triangles). Failing that, with the line, the target placed with its
  least scale is tested against the line (1003297d): the sphere (`GE3DLine::Intersects`
  1002568d), from detail 1 the box (10026bc0: the six faces in order, a meeting point inside the
  box grown by 1e-5, the parameter nearest 0), from detail 2 the first level's triangles (the
  plane through the first corner with the edges' cross product as normal, 10025b07; the meeting
  point on the triangle when it is the first corner or the line from it through the point meets
  the opposite edge at `s ≥ 1`, `0 ≤ t ≤ 1`, 10025815), each meeting at a parameter in `[0, 1]`.

**The port** (`game::models`, `game::physical`, `game::struck`; ledger rows under each address).
The arithmetic follows the disassembly: the sphere and line tests, the composition, the box
and the inverse were read instruction by instruction; the rest keeps Ghidra's expressions with
stores at each memory local **[likely]**. Deviations **[port]**: the unit's transformation is
tilted from the level facing (above). A legacy model's triangles are its converted ones
(`notes/rendering.md` 8.1.2). A wall is tested when its
chain's head is the goal's target's (gates are chains, `game::chains`), and lets a projectile
through as `RefusesPassage_005ec317` lets the projectile pass (a gate part as it lets a mover
by, with the projectile's owner and class; another wall when its class does not block, it is
a foundation still to begin, or it has no hit points). The cell's walk keeps the **last**
unit struck, not the first: 0061f6a4 goes on to the end of the cell.

The model table (`world_builder::model_table`) describes every graphic of
`dbgraphics`, not only those the present classes start with, so graphics a tech installs and
the construction objects' have their models; a graphic no present class starts with that fails
to load or describe is left without models.

`cargo battle` (300 units a player, 4 players, 600 ticks): checksum `6368731ae58c5f71` with the
stand-ins, `b99606c7cc639465` with the models; combat 0.26 ms a tick before, 0.45 after
(`ac8ebd02b53bbf8d` after the merge of main that followed; the battle's soldiers attack by
order, not by script, so the scripts' range test, the tilt and the construction graphic leave
it as it was). The
parity harness and `cargo capture replay` take the models through `Peer::start`
(`World::set_models`), as every other world does.

### 2.5.1 Missiles and torpedoes **[sure]** unless marked

Missiles (`EEUCMissile`, kind 12) and torpedoes (`EEUCTorpedo`, kind 20, fired by the
submarines) are not ballistic:

- **Launch** (`EEUCMissile::InitializeFlight` 00606109): the spawn transformation turned up by
  the launcher's pitch (`class+0x478`, dbobjects `0x210` degrees times π/180, 0061cb09), the
  boost time `+0x28c` from the launcher's `class+0x588` (dbobjects `0x20c` seconds times 1000,
  `_ftol`, 0061caf2; 0.75 s for the submarines), speed 0.
- **Moving** (`EEPMMissile::UpdateMovement` 0054e67d): while the boost is at least 1,
  `Accelerate` (0054e6ce): speed ← `acceleration · dt + speed` (stored), held to the top speed,
  and a step of `speed · dt` along the orientation. After it, `FUN_0054e790` steers: the
  wanted orientation toward the target's aim point (`UMArcTan2`, `UMArcCos`), slerped
  (`GEQuaternion::Slerp`) by `min(1, turn rate · dt / the largest quaternion difference)`; the
  wanted speed is `max(1 − (θ · 1/π)², 0.25)` times the top speed (`DAT_0082d0a0`,
  `DAT_0082d09c`), `θ` the angle between the new course and the target, and the speed moves
  toward it by `acceleration · dt`; then it steps. `EEUCMissile::UpdateUnit` (00606302) counts
  the boost down after the move by the tick's milliseconds (at least 1), floored at 0.
- **Landing** (Missile Base and Torpedo scripts, Advance): ProjectileHitUnit (physical models,
  section 2.5); a missile's HasHitGround (00605c01) is false within 1.5 tiles of its goal's
  destination (`DAT_00831860` = 2.25, squared, 3D) unless the goal is a ground goal: 00605c73
  sets only the flag by which 00605c86 skips the rest, and the answer, `[ebp+0xb]`, stays 0, so
  it flies on until it strikes a unit (the port landed it on its target there until
  2026-12-20). Farther off, after the boost, it follows the terrain 0.3 above it
  (`DAT_0083185c`) away from its target's footprint, landing there only under a ground goal; HasHitWater (00605e0c) at height 0 or
  below over terrain its class may not enter (`class+0x5d6`). A torpedo's HasHitGround
  (00608c1a) is true only where the ground at its point is at or above its height and at or
  above the water (it runs aground), and its UpdateUnit (00608ce9) puts it back on the water
  whenever it rises above it.
- **Targets**: a missile whose target dies enters Dying at once; one whose target boards a
  transport follows the transport (00605e9b). The torpedo's script goes to Dying on
  UnitTargetNoLongerValid in both cases.

The port (`game::missiles`, on `rts_engine::transformation`) flies them as the original does,
read from the disassembly of the game and of `Low-Level Engine.dll` **[sure]**:

- The transformations and quaternions: `SetOrientationYPR` (100472d3: `f1 = (−sp)(−sy)` kept,
  `f5 = (−sp)·cy` stored), `Apply` of a transformation (100468a9: each entry
  `(b2c·a_r2 + b1c·a_r1) + b0c·a_r0`) and of a vector (10004b0e), `Translate` (10004e7a),
  `GETransformation::Normalize` (10046d43, by columns), `GEVector::Normalize` (10001a71),
  `GEQuaternion::ConvertFrom` (10034bf8: the trace `(m00 + m22) + m11`, else the largest
  diagonal, the first of a tie; x, y and z negated, then normalized), `ConvertTo` (10034d96:
  `x2`, `y2` stored, `z2` and `wz` kept on the stack, the columns normalized after) and
  `Slerp` (10034f05: the cosine `((b.z·a.z + b.y·a.y) + b.x·a.x) + a.w·b.w`; the far end
  negated below 0; linear when `1 − cos ≤ 0.001` (a double holding `f32` 0.001); else θ kept as
  a double and each sine `UMCos(π/2 − angle)` stored).
- The launch: the spawn transformation as the ballistic projectiles' (a building's level toward
  the aim point, any other launcher's revolved by the facing less its yaw, wrapped into
  `[−π, π]` with `DAT_0082ace0`, `DAT_00828020`, `DAT_00828018`), then the pitch composed after.
  The attack goal's point is the target's tile centre at height 0 (0060ad45 `+0x20..+0x28`);
  `SetTarget_0060b544` does not move it.
- The steering (0054e790): the step `t` is 1 when the largest component difference of the two
  quaternions is at most `turn rate · dt` (stored), else that over it. The first difference
  stays unrounded; each later one is compared unrounded and kept stored when larger
  (`fst`, `fcomp`, `fld`). So the turn a tick is not the rate: from straight ahead to a right
  angle, the largest difference is `√½`, and the slerp turns `t · π/2 ≈ 1.41 ×` the rate. The
  slowing is `a = UMArcCos(cos) · (1/π)` and `1 − a·a`.
- The landing (`nuke missile.tai` and `torpedo.tai` Advance): the units crossed (14000, the
  projectiles' search with the missile's own transformation), HasHitGround (00605c01: the
  ground following 0.3 up beyond 1.5 of the goal's point, landing only under a ground
  goal), HasHitWater (00605e0c; never for a torpedo, whose evaluator 00608cae answers 0x36b2
  with no **[sure]**: until 2026-12-22 the port ended one over a coast's tile, which its class
  may not enter). A torpedo has its own HasHitGround (00608c1a: at or below
  ground not under the water) and no reach, and its update keeps it on the water
  (00608ce9), by a second commit (005f043b) that gives it the floors of its place even past the
  map's edge, where the move's own (0063854f) gives the map's nearest tile.

The launch starts from the launcher's transformation (`+0x130`), tilted by the ground for a
class that takes the tilt (`World::placement`, as the muzzle is placed); the footprint test
(`IsTileUnderUnitFootprint_00605d3c`) walks the target's chain from its head along its parts
(`+0x1cc` up, `+0x1d0` along), each part's tile for a one-tile class (`class+0x58c`), else its
footprint's tiles from its corner (`+0x1c`, `+0x20`), until one holds the missile's tile.

**Which script each missile runs** **[sure]** (dbobjects `behavior_group_name`, the user's data):
the missiles (unit class 12) "Missile - With trail ED1" (95) and "ED2" (94), "Flame Projectile
Missile" (681) and "Missile - Cyclops - With trail ED2" (720) run **Projectile**
(`projectile.tai`); the **ICBM** (225) and "Missile - Nuclear Sub" (231) run **Nuke Missile**;
the Torpedo (288, unit class 20) runs **Torpedo**. Their Advance differs:

- Projectile: `anyof(ProjectileHitUnit, ProjectileHitGround, ProjectileHitWater, UnitNotOnMap)
  true(Dying)`, `UnitTargetNoLongerValid true(SelectNewTarget)`; SelectNewTarget (14000) is
  left on NewTargetSelected (0x36b4, always true) for Advance. Its entry
  (`EEUCMissile::EnterAction` 00605e9b) takes a living target's transport as the target
  (`FUN_0060b544` on `+0x1d8`), and enters Dying for a dead one. So off the map or with its target
  dead it impacts where it is (Dying's entry fires, `UnitFireWeaponOnce_0061e11c`).
- Nuke Missile: the three hits to Dying, then `anyof(UnitNotOnMap, UnitTargetNoLongerValid)
  true(Dead)`. Dead (6003) removes the unit with no entry of its own and no impact: **an ICBM or a
  submarine's missile whose target dies, or boards a transport, before it lands is lost**.
- Torpedo: the three hits and UnitTargetNoLongerValid to Dying; no UnitNotOnMap, so it flies on
  after a target off the map in no container (one a calamity lifted).

**The impact on a target off the map strikes it** **[sure]**, a projectile's (2.5.2) as a
missile's: UnitNotOnMap pushes no ground goal (as the ground and the water do), so Dying's
`UnitFireWeaponOnce_0061e11c` reads the attack goal, `GetAimPoint_00633413` answers its target
(it has a body and a base model, 00633463..006334f8; only a unit with neither is asked for its
tile), and `UnitApplyHitAndSplash_0061de61` splashes round the projectile, then hits the target
for full damage aboard its transport. `TakeDamage` (006172bc) forwards along the chain
(`+0x1cc`), not the container, and at tile x −10000 skips only the alert; the transport takes no
hit but the splash, and a passenger killed leaves it (`DropOccupant_005ee9e3`). A missile past
its boost makes its last move toward the target's place off the map, (−10000, −10000), before
its script runs.

**A dead target is fired at** **[sure]**: AttackEnemyUnit's entry (0060b330 to 0060b33c) fires at
once when the swing starts on its release frame, and neither it nor `UnitFireWeaponOnce_0061e11c`
asks whether the target lives. A missile base, whose script comes back to AttackEnemyUnit as its
reload ends, launches at the body where it lies (battle 8, 0x0100001d, tick 4095: the missile and
its three draws) and, its 30 s reload outlasting the body, at where a deleted one lay (battle 1 of
theme 9, 0x020000ee at 0x0100002d, dead at 969 and fired at in 1274: the goal still holds the
object).

UnitTargetNoLongerValid (0x36b3 in `EEUCMissile::EvaluateCondition` 0060619b) holds under an
attack goal whose target has under 1 hit point, or whose target's `+0x30` names a container
(`+0x1d8`). The port reads each class's Advance (`World::on_advance`) and impacts, removes or
retargets as it says.

Since a target that boards is off the map, UnitNotOnMap takes it first (2.5.1, 2026-12-03): the
container branch below is left for a target with a container still on the map, which no load
makes. A Projectile missile that follows its target onto a transport spends the next update in
SelectNewTarget: it moves and steers toward the transport, but none of Advance's tests are made
(no hit, no ground, no water, no UnitNotOnMap), and NewTargetSelected (0x36b4, always true)
returns it to Advance for the update after (`Missile::selecting`, saved since version 175). A
ship launches from its transformation as its hull bob rebuilt it (`SetOrientationYPR(yaw,
pitch, 0)` after every naval physics action, 0054ecf5; `World::placement`), so its missiles'
spawn, its muzzle and its aim point take the bob's pitch.

Deviations **[port]**: a flight past a minute, or a torpedo off the map, lands where it is.

### 2.5.5 Projectiles as units: ids, the checksum and the remains (2026-11-28) **[sure]** unless marked

Every projectile, an explosion's included, is a complex unit (`NewComplexUnit_005ea105`), so
it is numbered from its owner's serials by the tick's end drain (`RTSPlayer::AddPendingUnits`
0055f8bb) and sits on the world's complex-unit list from its making to its deletion, adding its
hit points and its tile to the lockstep checksum (`EEComplexUnit::GetChecksum` 005ec507,
`notes/parity.md` 2.1). The projectile classes the data's launchers and explosions name all
have 1 hit point, a one-frame death animation (graphic 4) and a rot time of 0, 1000 or 10,000
ms (`dbobjects`, `dbgraphics`).

**An explosion's flight** (`FUN_006238f3`, from `EEComplexUnit::Kill`): the one class the data
names (`explosion_object`), the Mech Fury's bomb (object 662: unit class 11, acceleration 0.25,
no projectile of its own), is made at the dying unit's point, its height raised to 0.3 when at
or below 0, with `SetSpeed(0)`, an attack-ground goal there, the launcher `+0x1c0` set to its own
class and Advance; its `InitializeFlight` (slot 42) is never called, so its yaw and angle stay
`Reset`'s 0 (005ecd26) and its milliseconds 0. `EEPMProjectile::UpdateMovement` (00550695) takes
the launch speed from the launcher's stats `+0xc0`, or below 0.001 (`DAT_00827ac4`) the
projectile class's own, both 0 for a class with no projectile, so the bomb only falls:
`z − t²·0.25/2`. It lands by Advance's transitions as any thrown projectile: on a unit its point
strikes, at or under the ground (`HasHitGround` 006078f9, which a bomb asks from the first
update), in water, or off the map. Only its launch point (`+0x10c`, 006009e7) is the dying unit's:
its transformation stays where `CreateUnitAtTile` (0061ed60, slot 12, called with the unit's
`+0x1c`, `+0x20`) made it, at the tile's centre on the ground, and its first turn's script, which
comes before its first move, finds it there: it lands on its first turn (`World::explode`).
Nor does it get a launcher (`+0x1e0` stays 0), so `TakeDamage` (006172bc) asks
`IsTargetableClass_00631a09` of the bomb's own class, 11, which is never a target: whoever it hurts
blames nobody, enters no UnderAttack and only looks round at its next chance
(`World::wound_from`).

The impact is Dying's entry (6000; `EEUCProjectile::EnterAction` 00607b11, the missile's
00605e9b): the ground point under the projectile, its effect, physics action 2, the death
animation, StopMoving, the weapon fired with the projectile as attacker
(`UnitFireWeaponOnce_0061e11c`), and for a ballistic projectile `SetHitPoints_00616f30(0)`
(the missile has no such call, so it keeps its hit point). Then, **under an attack goal** (goal
type 2 at `+0x1f0`, byte `+5`), the entry enters Dead (6003): the projectile is queued for
delete and leaves at the tick's end, before the checksum. A ballistic projectile whose target
died has a ground goal by then (14000's entry pushes one, `FUN_004c203d`), and a crossed unit
gives it a new attack goal (`FUN_0060ad45`). So has one that missed a target still alive: where it
meets the ground or the water, `HasHitGround` (006078f9) and `HasHitWater` (00607a5c) push a ground
goal before they answer, except on the footprint of a building it was aimed at. A spear that fell
short of its bird was still counted at ticks 8078 and 8085 in NeoEE (neoee-31); the port
dropped it as it landed until 2026-12-20. Two of the missiles' landings push a ground goal the
same way: one that comes down to the water (`EEUCMissile::HasHitWater` 00605e0c), and a torpedo
that runs aground (`EEUCTorpedo::HasHitGround` 00608c1a), which then lie there with their hit
points. A missile near the ground under an attack goal does not land at all (00605c01), and one
whose target died dies under its attack goal, at once Dead (00605e9b).

**Past the map's edge** **[sure]** (2026-12-20) a projectile goes on. Its movement's commit
(`FUN_0063854f`) keeps the position and sets its tile to the map's nearest
(`RTSMap::TileAtPosition_005185ca`), which the checksum counts, the terrain test of the water
reads and the search's cell comes from (0061f8dc). The ground a thrown one then meets is that
tile's lowest corner (`RTSTile+0x10`, 006078f9), so an arrow over the edge falls until it is that
low and lies there as any other. A missile's ground off the mesh is its own height
(`PointWithTerrainHeight_004c0201`): it steers on toward its target, and a torpedo, at height 0,
runs aground. No condition asks whether the projectile itself is on the map: UnitNotOnMap is
about the attack goal's target. The port landed all of them at the edge until then.

**Under a ground goal** the projectile stays, in Generic Death: `EEUCProjectile::
EvaluateCondition` (00607f80) answers 6000 to 6002 as true for goal type 2 and by the base
evaluator (0061b677) otherwise, and the missile's (0060619b) does the same for 6000, 6001 and
6002 one by one. So the remains leave Dying on the next update (the one-frame death; the update
never advances an animation, so a longer one would keep it there), ResourcesRotting on the
update after (the base entry zeroes the rot timer `u+0x2a8`; a projectile holds no resource),
and UnitRotting once the timer, set to the class's rot time by the 6002 entry (00607b11's
branch, `class+0x548`), has been counted down by the updates (`EEUCProjectile::UpdateUnit`
0060811b, `EEUCMissile::UpdateUnit` 00606302: after the script, by the tick's milliseconds,
floored at 0, only in action 6002); then Dead. A ground shot whose class rots in 0 ms is in
three checksums after its impact tick; one of 1000 ms in 22.

A projectile that struck a unit, or whose remains reached Dead, is only queued for delete: it keeps
its tile until `DeleteQueuedUnits` (0055f947) at the tick's end, so the players, who step after the
units, still meet it there: a torpedo aground, with its hit point, holds a computer player's tower
off its tile (0062e5d2 answers "stays") **[sure: probed, party game 7077, tick 39,521]**. The port
keeps such projectiles for the rest of the tick (`remains::Leaving`).

The original has no limit on projectiles or remains (`LaunchProjectile_0062028b`, the pool behind
`CreateUnit` and the pending vectors all grow). The port holds 2048 shots and 2048 remains
**[port]**, far more than a large battle has; before 2026-12-20 it held 256 of each, and an arrow
whose target died stays 10 s, so an archers' battle could fill the second.

The port (`game::remains`) gives each shot the id at its making (in the order made, as the
drain numbers them), adds every shot's term (its class's hit points and the tile under its
flight) and every remains' to `World::original_checksum`, and keeps a ground shot's remains in
a table of their own, updated at the start of the units' turns **[port: no remains reads what
another unit does]**. They count in the active list's length, which scales the pushes (one
per 2000 units, `World::update_units`). Not kept **[gap]**: the projectiles on their owners' unit
lists.

**Remains in water sink one step** **[sure]** (2026-12-12, corrected 2026-12-22). A ground shot
that came down in water is not below the ground it lies over, and an update in physics action 2
(`+0x264`, set by Dying's entry) runs the movement's other branch (`UpdateFalling_005508bc`): it
goes on along its own forward axis at a tenth of its speed, and noses down towards the vertical.
The entry of ResourcesRotting (6001, 0061ad41) sets physics action 6, which moves nothing
(`RunPhysicsAction` 00549f82), and UnitRotting's (00607b11, 6002) does not set another. The
projectiles' death is one frame long, so only the impact's own turn sinks them. Seen in the
emulator's game 40006: an arrow in water stood one tenth of a step past its impact with physics
action 6 from the next tick on, where the port, sinking it every turn, took it to another tile
and so to another checksum. The port sinks remains only while they are Dying
(`World::remains_turn`, `World::sink_remains`, `remains::sink`), from the transformation the
flight ended with (`ballistic::struck`). Remains that struck land stay where they are.

### 2.6 Attacking the ground

Only classes with `class+0x5f6` (dbobjects `can_attack_ground`) take the order
(`notes/actions.md` 5.1) **[sure]**. The goal (`EEUGAttackGround`, type 3) holds a point;
LocationInWeaponRange (`FUN_005f0e42`) asks for a ballistic arc for arrow- and shell-type
projectiles (kinds 9, 11) and the squared tile distance against the range otherwise; the
attack (AttackLocation, goal hook 0060ab08) fires through `0061e11c` with no target, so only
the splash hurts (§1.4 step 3) **[likely]**. The order never ends by itself **[likely]**.

The port (`Action::AttackGround`, `Target::Ground` for scripted units, `Order::AttackGround`
otherwise) walks into range, fires at the goal's point on each reload and splashes there; a
direct weapon's blast is centred on the attacker. **The point's height** **[sure]** is the
goal's own (`GetAimPoint_00633413` through goal slot 10, 0060aaf0): the ground's raised to 0 for
a player's order (`EEMAttackGround::Execute` 004b35b1), so a shot at the sea is aimed at the
water and not at the bed, and the tile's lowest corner for a volcano's lava
(`PickLavaTarget_004adb20`). Until 2026-12-21 the port aimed both at the ground's height there.
FaceLocation and AttackLocation turn the unit toward the point, and LocationInsideFiringArch
tests it against half the arc (§2.7). An arrow or shell launcher that may not shoot high
needs the walls-only line of fire to the tile (`IsLineOfFireClearToLocation_00637d65`, §2.4).

### 2.7 Turning to face before firing **[sure]** unless marked

The attack goal's FaceEnemyUnit, AttackEnemyUnit, FaceLocation and AttackLocation entries set
physics action 1 (notes/actions.md 3.2), which `FUN_00549f82` sends to the physics model's
slot 4 (`EEPMLand::TurnTowardTarget` 0054da82). Each tick it:

1. Takes the point to face: the attack goal's target body position (its tile centre when it
   has no body), the attack-ground goal's point, or an area effect's centre.
   A target deleted while the goal still holds it is aimed at all the same: the goal's pointer is
   read with no test, and the goal's count (`+4`, 0060ad45) keeps the unit in memory where it
   stood (`turn_in_place::turn_aim`; oracle seed 50004, tick 3000). So is one its upgrade
   replaced earlier in the tick: the goal names the old unit until the tick's end repoints it
   (`World::unit_or_replaced`; 005515ac, deathmatch 1124, tick 15,212).
2. Unless the unit has turrets (the turret list of its graphic, unit slot `+0x54`, non-empty;
   then `DecayAngularVelocity_00548920` instead, section 2.8), asks `UpdateYaw` (005484d9) to
   turn toward it with the facing flag set. `EEPhysicsModel::Turn_00548266` then adds the class's yaw offset (`class+0x458`,
   dbobjects `facing_yaw_offset`) to the current yaw, wraps it into [−π, π], and takes the
   error to the wanted heading; a class with `+0x5f5` (`can_face_backward`) also tries the
   facing rotated by π and keeps whichever error is smaller in size. The turn controller
   (notes/movement.md 1.5) steps the yaw rate, the step never passes the error, and the step is
   added to the unit's own yaw (not the offset one).
3. Brakes: speed ← `speed − 1.0 · dt · acceleration` (`DAT_0082d098` is 1.0), floored at 0,
   and moves the unit that far along its facing, testing the point as a walk does, then sets
   the ground's height and tilt and commits the transformation.

The facing test (`IsPointInsideFiringArc_0061fcaf`, mode 0 FacingEnemyUnit, mode 1
EnemyUnitInsideFiringArch and LocationInsideFiringArch) is true when the unit stands exactly on
the point, or when the firing arc (`class+0x45c`) equals 2π (`DAT_00828018`, `0x40c90fdb`).
Otherwise the forward vector is the unit's facing rotated by the yaw offset, the angle to the
point is `acos` of the clamped dot product, and the test holds when the angle is at most 2.5°
(`DAT_0083208c`, `0x3d32b8c3`) in mode 0 or half the arc in mode 1, or, with `+0x5f5`, when
`|angle − π|` is. A unit with turrets is tested on its turrets before any of this
(`IsPointInsideTurretFiringArc_0061fee0`, section 2.8). The class build replaces an arc of 0
by `0x3eb2b8c3` (20°, `0061c646`).

So the script's FaceEnemyUnit fires (AttackEnemyUnit) only once the unit is reloaded and the
target is inside half the arc, and after a shot WaitForReload keeps turning when its entry
leaves physics action 1 in place (the attack animation is already playing) **[likely]**.

The port (`game::facing`): scripted units in FaceEnemyUnit, AttackEnemyUnit, FaceLocation,
AttackLocation and WaitForReload turn toward their goal's target each tick before their
transitions, through the turn controller with the offset and backward facing; the three facing
conditions test the arc as above, from the heading difference rather than `acos` (the same
angle up to rounding). Ordered (unscripted) attackers turn the same way and fire only inside
the arc. Deviations **[port]**: a class without an angular speed or angular acceleration turns
at once, as it walks; the braking does not move the unit; WaitForReload always turns. Turrets
are section 2.8. An airplane is tested like any unit **[sure]**: its evaluator (005fe2d8) has no
case for the three conditions, so the goals' hooks answer. Of the data's 35 airplane classes 18
fire within 30° in all and 8 within 100°, and circle back for a target outside it; the other 9
fire all round. (Until 2026-12-20 the port let every airplane fire in any direction.)

### 2.8 Turrets **[sure]** unless marked

**Where they come from.** When a graphic loads (`LoadGraphicModels_004d29bc`), its base model
(`graphic+0x26c`, dbgraphics' `graphic_model`) is walked by `EEGraphicObject::CollectParts`
(004d1ad4): from the identity, each part's transformation is the parent's times its own
(`GEModel+0xf0`, frame 0's **[likely]**; `GETransformation::Apply` 100468a9, `this · other`), and
a part whose name starts `turret_` (`strncmp` with 008298e8) is recorded in the graphic's
turret list (`graphic+4`, records of 0x50 bytes, `FUN_004d3cca`): the origin through that
transformation (+0), the transformation (+0xc) and the part (+0x4c). Children follow, depth first.
In the user's install 35 base models have turrets, 52 in all, at most 5 (`nav_aagunboat_08`):
the tanks and anti-aircraft guns have one, warships two to five, some mounted backward
(rotated by π), and the pillbox two (rotated by a quarter turn).

**The angles.** A complex unit keeps an angle per turret (`+0x204`, the count saved at `+0x2f4`).
Setting its model (`EEComplexUnit::virtual_25` 005ed737) sizes them to its graphic's turret count,
all 0 (`ResizeTurretAngles` 005ea12d); a new animation's model keeps them (`FUN_005f1463`).
`CopyFrom` (005e979b) carries them to a new unit of the same object alone (005e9954), so an
upgraded unit's turrets start at rest. The
graphic is the stats' (`stats+0x68`, unit slot 21 `005ec8cb`), or the construction graphic
while the site's foundation flag `+0x345` is set. The angle is about the turret's own axes:
`SetOrientationYPR(angle, 0, 0)`, then the turret's transformation, then the body's.

An armed building's site does none of this until its first builder begins it: 00601c74 returns
at once while the site has hit points and slot 22 (`+0x345`) holds, so no turret turns, the
attack timer and the target scan stay whole and no animation steps (`tick::armed_site_waits`).

**Turning** (`FUN_0060086a` → `FUN_0062428c`). Every update of `EEUCLand` (00605347),
`EEUCNaval`, `EEUCBasicPriest` (00600664) and an armed building (`FUN_00601c74`, from
`EEUCBuilding::UpdateUnit` when `class+0x510` is set) runs it right after the physics action,
before the countdowns, when the class has a physics model and the unit is on the map. The
step is the stats' turret speed (`stats+0xb8`, dbobjects `turret_maximum_angular_velocity`
`+0xa4`, radians a second, rescaled by `SetSpeed` like the other speeds) times the tick,
stored. The goal (`+0x1f0`) gives the aim: an attack (type 2) its target's position, or for a
simple unit the corner of its tile (006243b1: `fild`, with no half-tile added, unlike the body's
turn); a ground, cast or heal goal (types 3, 11, 15) its point (slot 10). Nothing asks whether the
target lives or is on the map (00624396..006243da): one deleted stays where it was, and one that has
boarded a transport stands at (-10000, -10000), so the turrets turn toward that far corner while the
goal keeps it (hunt game 40009, ticks 7,429 and 7,430; the port rested its turrets there until
2026-12-22).
A patient that boarded one is aimed at in the same way (recorded game 516, tick 22,944; the port
aimed at the place it left until 2026-12-23).
For each turret, in the original's x87 order:

The body's transformation is the unit's whole one (`+0x130`, copied at 006242a9; the arc test
passes it at 0061ffd1): a ship's is pitched by its hull's bob, so its turrets stand and point
through the pitch (the port took the yaw alone until 2026-12-20).

1. Its origin times the stats' model scale (`stats+0x98`, dbobjects `model_scale`, 0 at or below
   1e-4), each product stored, through the body's transformation as a point.
2. The wanted heading: `UMArcTan2(−dx, dy)` of the normalized level direction to the aim
   (`GEVector::Normalize`: a zero vector within 1e-4), stored.
3. The heading now: the forward axis `(0, 1, 0)` through `SetOrientationYPR(angle)`, the
   turret's transformation and the body's, each as a vector, its height dropped, normalized,
   `UMArcTan2` unrounded.
4. The error (wanted − now) wrapped by one turn; the angle moves by the error or the step,
   whichever is smaller, is wrapped again and stored.

With no such goal, `FUN_00622050` brings each angle back toward 0 by the step, and to exactly 0
when the step would pass it, while the unit has hit points.

**Facing.** `IsPointInsideFiringArc_0061fcaf` hands a unit with turrets to
`IsPointInsideTurretFiringArc_0061fee0` before its own exceptions, so neither standing on the
point, a whole-turn arc, the yaw offset nor backward facing applies: for every turret, the
normalized level direction from its scaled origin to the point and its facing (step 3, stored);
their dot product on the stack, held to [−1, 1] and stored; `UMArcCos` at most half the class's
arc (`class+0x45c` times 0.5, mode 1) or 2.5° (mode 0). The first turret that fails ends the
test, so every turret must hold the point. (`FUN_0062636d`, which fetches the record's part, is
called there and its result dropped.)

**The body.** `TurnTowardTarget` gives a unit with turrets `DecayAngularVelocity_00548920`
instead of `UpdateYaw`: the yaw rate (`+0x17c`) comes back toward 0 by the angular acceleration
(`stats+0xb0`) times the tick, stored and made 0 once its unrounded value passes 0, held to the
maximum angular velocity (`stats+0xb4`); the yaw is the heading of the body's forward axis
(`UMArcTan2` of the transformation's, through the tables) plus the rate times the tick, stored.
So the body stops turning and the turrets aim; it still brakes.

**The port** (`game::turrets`). The edge reads each graphic's base model (`model::turret_parts`,
`game::turret_models::add`) into a plain table it hands the world (`World::set_turrets`,
ARCHITECTURE.md 7); the units keep `Unit::turret_angles`, saved (version 80) and hashed once one
has turned. The aim, the rest, the arc test and the decay are as above. Deviations **[port]**:
the body's transformation is taken level (yaw and position, `SetOrientationYPR(yaw, 0, 0)`), so
the ground's pitch and roll of terrain-following classes are left out; signed zeros in that
matrix are taken as `+0`. **[likely]**: a heal goal aims at its patient's body; an ordered
(unscripted) attack aims as an attack goal. A projectile from a mount in
a turret leaves the turned barrel (`LaunchProjectileUnitFromTurret_00623a53`, `FindTurretPart`
004d2979, the mount `+0x2e8`): the tag's point goes through the turret's turning, then the
models' frames (004d4e19), and the projectile's transformation is the unit's after those same
turnings (004d4ff2), so it faces where the barrel does rather than its target
(`World::turret_rows`) **[sure]**. The range tests' launch point (`GetWeaponLaunchPoint_00630a9e`)
takes no turret and reads the mount at the attack's release frame (graphic `+0x3f8`), not the
frame the unit shows (`World::weapon_launch_point`) **[sure, disassembled]**. **[gap]**: the drawn turret
is not yet turned by its angle; the original's saved games carry the angles (step 4 of the
complex unit's record, `notes/scenario-players-format.md`), which the scenario reader skips.

### 2.9 The attack timer and a bomber's rounds (2026-12-03) **[sure]** unless marked

Ported in `game::ammunition`, read from the decompilation and, where Ghidra folds the x87
stores, the machine code (`ee.asm`).

- **The timer** `u+0x2a0` is a signed count of milliseconds. `EEComplexUnit::Reset` (005ecd26)
  sets it to the owner's stats reload (`+0x138`) for every unit it builds, a file's units then
  taking their record's (step 5 word 15, `EEComplexUnit::Restore`). `CountDownAttackTimer_005fe95c`
  takes the step's whole milliseconds (`DAT_00919774+0xa4`) off a positive timer and holds it at
  0; one at 0 or below is left alone. `UnitFireWeaponOnce_0061e11c` sets it to the reload when it
  is 0 and the reload is not, then in high mode (stats `+0x15c` and `u+0x342`) `fild` it, `fmul`
  `DAT_00827584` (1.5), `fstp` an `f32`, `fistp` (0061e1a7): ties to even, so 25 ms left grow to
  38 and 15 to 22. The port counted whole ticks before, rounding up, which made a high shot's
  half tick a whole one. `EEUGAttackUnit::EnterAction` (0060b26f) sets the full reload when the
  swing does not release at once. A class with no reload never starts it, so such a unit may fire
  every update.
- **Carried to a rebuilt unit.** `EEComplexUnit::CopyFrom` (005e979b, the new unit's slot 2 from
  `ReplaceUnitForNewOwner_0062f2e5`, for a conversion, a change of owner, a class conversion and
  a full garrison's upgrade) takes `fild` the old timer, `fidiv` the old owner's reload for the
  old class, `fstp` an `f32`, then `fild` the new owner's reload for the new class, `fmul` that,
  `fstp`, `fistp` (005e9cb9). A reload of 0 gives the integer indefinite (`0x80000000`), which
  never counts down **[sure for the arithmetic; no class that fights has none]**. The port's
  loads and set-ups, which the original restores rather than rebuilds, keep the timer.
- **The rounds** `u+0x2e4`, unsigned: `Reset` clears them and `EEUnitClass::InitializeUnit`
  (0062113b) copies the class's (`class+0x5a0`, `dbobjects` 0x214). Only the bombers have both
  rounds and `class+0x5e8` (`dbobjects` 0x218, `spends_ammunition`): 4 for the Gotha, Heinkel,
  B-17, ME110, C-47 (5), B-2 and Wyvern, 1 for the atomic bombers (B-29, B-52, Titan). At the end
  of `UnitFireWeaponOnce` such a class takes one round; from one or none, the rounds become 0 and
  the flight time `u+0x28c` too, so FlightTimeAlarm brings the bomber home.
- **Refills.** With the flight time: `EEUCAirplane::EnterAction` (005fbba0) case 1000 once the
  airplane has an airport (a runway's run, a carrier's deck or its own facing);
  `CreateObjectUnits_005acd49` for a flier it makes; `OrderObjectToObject_005b1f5b` for each
  flier a trigger orders while it idles (action 5000). `EEUCAirAnimal::EnterAction` (005fa9f2)
  case 1000 does the same for its own class (`behavior::air_animals`).
- **Other readers.** `EEUCAirplane::EvaluateCondition` (005fe2d8) answers UnitInWeaponRange
  (2013) for a bomber whose projectile is a bomb (unit class 11) as true while its rounds are
  fewer than its class's; with all of them it asks `BombWouldHitTarget` (005fc749), read from the
  disassembly 2026-12-12 and ported (`game::bombing`): only under an attack goal on a unit; the
  bomb leaves the weapon mount's muzzle along the airplane's forward axis (a climb taken as 0) at
  the stats' launch speed, falls by `½·g·t²` of its class's acceleration to the aim point's height
  (the later root), and must land within the stats' splash radius (`+0xa0`) of the aim point. The
  radius is halved on the last round against a target moving faster than 0.0001 when it is above
  0.5, and is 0.25 for any other last round and for a class with no splash. So a bomber starts
  dropping when its first bomb would land on the target, not when the target comes in range.
  `TakeDamage` (006172bc) ends the
  flight of an airplane (unit class 3) holding rounds that damage leaves exactly 1 hit point.
  Trigger unit attribute 10 reads the rounds against the class's and attribute 12 the timer
  against the owner's reload (`FUN_005b6fa0` cases 0xa and 0xc); object effect 8 sets attribute
  10 (005b89cb: the percentage `fild`, `fimul`, `fmul` 0.01, `fstp`, `fistp`), and has nothing for
  12.

---

## 3. Target selection

- **Idle scan frequency** **[sure]** (`FUN_005f0f7e`): a unit whose goal is 5000 (idle)
  re-runs goal acquisition (`FUN_00619ff5`, which asks each of the behavior's goal
  generators in order) only when the game clock (`DAT_00919774+0xd0`) has reached `+0x254`,
  then sets `+0x254 = now + 350 ms`.
- **EnemyUnitInLOS** (0x1397) **[sure]** (`FUN_0062f730`): walks the unit's neighbors in an
  x-sorted list (sweep in both directions until `|Δtile x|² > (LOS + 4)²`). A candidate
  qualifies when it is another player's, the stance is enemy, the owner is not slot 0, its
  class is targetable, it has at least 2 HP, it is visible to the player (`FUN_00631b64`),
  and integer tile distance² ≤ LOS². The first one found wins (order = list order, which is
  position order) **[likely]**.
- **Retaliation** **[sure]**: `TakeDamage` notifies the victim about an enemy attacker
  (`FUN_00617917`), using the projectile's launcher when a projectile hit; an idle victim
  switches to goal 0x7e2 UnderAttack. Only another player's unit is remembered, one whose player
  the victim's is at war with (`owner+0x9e4`) and whose class, the launcher's when there is one,
  is targetable (0061738e to 006173ef): a friend's splash is never avenged (`World::blames`).
  `EEUnitClass::virtual_54` 00623450 makes nearby units of
  the same player whose behavior has `assists_attacked_allies` attack the attacker
  (schemas/dbunitbehavior.tsv).
- **dbaiunittargeting** is used by every unit's automatic target scan (`FUN_006399ca` via
  `FUN_0062e99d`, `notes/actions.md` 2.2), not only by computer players' attack groups
  (`EECPAttackSubGroupUnit::virtual_9`, `FUN_006399ca`): record by attacker range (Melee,
  Short, Long), additive scores, commit at the threshold. The schema already describes each
  word **[sure]**.
- **The attack-goal count** (`game::crowding`; `EEUGAttackUnit` 0060ad45 raises the
  target's, 0060ae77 lowers it) counts an airport's commands as the airport's own goals
  **[sure]**: its goal queues 1 to 3 (`Unit::sorties`, one for each kind of airplane) hold goals
  the airport made (`EEMSetAirportCommand::Execute` 004bd8c9, the rally, the group move's
  airport and carrier branches), so a computer's airport sending all three kinds against one
  unit raises its count three times, a command replaced lowers its old target after the new one
  is made, a command cleared (`EEMClearAirportCommands::Execute` 004b5518) lowers it, and the
  airport's death (`EEComplexUnit::Kill` 005ed43f clears every queue) lowers the rest; each
  airplane's copy is a goal of its own (`World::set_sortie`).

---

## 4. Death, conversion, healing, morale

### 4.1 `TakeDamage` (`EEUnit::virtual_28` 006172bc) **[sure]** unless marked

1. If the body has a redirect (`+0x1cc`, a container), forward the call to it: a gate's part
   to its chain's head (`notes/actions.md` 7.1; ported, `World::wound`).
2. Invulnerable (§1.7) or HP < 1: nothing.
3. Adjust `n` (§1.7), notify retaliation (§3).
4. Crossing 10% of max HP downward (`DAT_008254f0`) calls class slot `+0x8c` **[likely:
   heavy-damage state]**; crossing a class threshold (`+0x37c`, fraction at `+0x28`) spawns
   the damage graphic (gates spawn on both halves).
5. `HP ← max(0, HP − n)`; the attacker's player is told (`+0x84`, score); a minimap attack
   alert is raised for the victim's owner.
6. HP 0: resources and ambient objects just drop to 0. Others record a kill statistic for
   the attacker's player (2 for buildings, 3 for units, `FUN_0055dbcf`) unless the victim is
   the local player's or the attacker's own, then die (vtable `+0x60`).
7. Otherwise store HP and play the hit effect (`class+0x398` or `+0x39c`).
   Whoever struck it, a complex unit's target-scan countdown (`+0x2ac`) is then set to 0
   (006176c6), so it looks for an enemy at its next chance (ported 2026-12-20).

### 4.2 Conversion (`EEUCBasicPriest`, `FUN_005fff1b`) **[sure unless marked]**

Read with an agent; the fields were checked in the user's data.

- **Who converts.** `unit_class` 13 builds `EEUCLandPriest`, 14 `EEUCNavalPriest`, 26 an
  `EEUCBasicPriest` variant (`EEUnitClass_cpp_0062188d`). Only classes with a conversion
  chance can convert: in the user's data the Priest (75%) and Mech Poseidon (50%); prophets,
  popes and healing heroes carry mana but no chance.
- **The fields** (dbobjects, through the class and the stats record `FUN_00627942`): chance
  `+0x23c` (a whole percentage, times 0.01 into `stats+0x8c`), resistance `+0x240`
  (`stats+0x88`; 1.0 is immune: heroes and air units), maximum mana `+0x388` (`stats+0x148`),
  regeneration `+0x38c` (`stats+0x12c`, every 5000 ms), start delay `+0x394` ms (class
  `+0x5bc`).
- **Eligibility** (`EEUCBasicPriest::virtual_55` 00600381, read again for the port, `World::convertible`):
  in order, the target's owner is not the priest's and the priest's player is at war with it
  (`player+0x9e4`), the priest's chance is above 0, the target is not frozen (`+0x33b`), its
  resistance is below 1, it has hit points (`+0x3c`); then the target's class says it may be
  targeted (slot 26, 00605664: class `+0x626` clear, which is membership of dbunitset 138, the
  scenario flares), the family table's entry `DAT_008d200c[target family +0x4c4][priest ammo
  +0x4c8]` is not 0, a target of the priest's own unit class needs stats `+0x15f`, the priest has
  mana for the cost, and a building (slot 21) needs stats `+0x15e`. Last, the conversion immunity:
  a priest whose class is a cyber (`+0x622`, dbunitset 56 "Cybers") ignores it, and so does a
  cyber target; otherwise a target that received a conversion-immunity effect
  (`FUN_005ec271(4)`, the unit's list of effects at `+0x100`, kind 4) is refused, its out byte
  set. A target of the priest's own player, or of a player the priest's player is at peace
  with, ends the goal: `AdvanceGoalQueue(0)`, `SetAction(5000)` when no goal is left, then the
  action now set is entered again (class slot 29), so a goal queued behind resumes.
- **The conditions** (`EvaluateCondition` 006004f4): HasEnoughManaForConversion (15008) caps the
  cost at the **attacker's** maximum mana (`FUN_005ffeea(u+0x1dc)`), not the priest's;
  AttackerIsLegalConversionTarget (15009) is slot 55 on the attacker.
- **Mana.** At unit `+0x2d0`; the cost is dbworld row 46 (50), capped at the maximum, 0 when the
  maximum is under 1 (`FUN_005ffeea`). `EEComplexUnit::Reset` (005ecd26) sets the mana to 0 and
  its countdown `+0x2cc` to the stats' regeneration (`+0x12c`); so a trained priest starts with
  none. The priests' update (`EEUCBasicPriest::UpdateUnit` 00600664, reached through 00604e69 by
  unit classes 13, 14 and 26) takes the tick's milliseconds off the countdown when the class's
  regeneration (`class+0x57c`) is above 0 and `DAT_00918ea0` is clear; below 1, the mana becomes
  `min(maximum, mana + regeneration)` and the countdown 5000. This comes after the hit points'
  regeneration and just before the action switch that makes the attempt. Heroes (unit class 23,
  `EEUCLand::UpdateUnit` 00605347) carry a regeneration in the data but never regenerate mana.
  A unit placed in the scenario editor gets its full mana (`EESEAPlaceUnit::Execute` 005994ef),
  and a loaded unit's mana is stored as a ratio: `EEComplexUnit::Restore` reads it at byte 39
  of step 12 (`notes/scenario-players-format.md`), the countdown `+0x2cc` right after it, and
  `ConvertLoadedRatios` (005e5e7a, read from the disassembly) turns it back on the x87 stack as
  `floor(maximum × ratio + 1e-5)` (`fild` stats `+0x148`, `fmul` the ratio, `fadd`
  `_DAT_00825f50`, `FUN_0053ba92`), raised to 1 when that is 0 but the ratio was not; the same
  is done for `+0x29c`, `+0x28c` and `+0x284`. In the user's saves every ratio lies in 0..1.
  A scenario's `+0x29c`, the hit points last seen, can be above 1 (111 of 65 in The Peloponnesian
  War, probed in NeoEE's own code): the editor never updates a unit, so one whose class has fewer
  hit points by the save keeps its old ones there, and TakingLightDamage holds at its first
  update. A citizen then enters FleeDanger, finds no threat and goes idle again.
  Ported (`World::restore_mana`, from `game::original`).
- **The attempt.** Skipped while `DAT_00918ea0` is set or until the start delay has passed
  since `+0x300`. Each update adds the elapsed milliseconds to an accumulator (`+0x2b8`); below
  1000 nothing is drawn; otherwise exactly one `URandom::Generate` draw on the game's
  generator, and the target converts when `u ≤ (1 − resistance) · m · chance`, where `m` is
  the **target owner's** conversion multiplier (`player+0xa34`, 1.0 from `FUN_00557182`,
  scaled by civilization bonus 16, `FUN_00669b64`). A guard on the target (`+0x30` object's
  byte `+0x33b`) is tested after the draw, so the draw is spent either way. On failure the
  accumulator drops by 1000: one attempt per update at most.
- **On success** (`FUN_006000c6`): the owner changes (`FUN_00638670` → `FUN_0062f2e5`, a new
  unit object built for the new player from the old **[likely: hit points copied, goals
  reset]**); the converted unit idles (action 5000, or 0x3f0 for aircraft); with the player's
  byte `+0xb3d` set (the Tower of Babylon's power, `notes/players.md` 9.7), the units within
  `dbworld` row 35's float (0.78 tiles) of the converted unit (`FindUnitsInCircle_00635f39`,
  walked backwards) whose tile the priest's player sees (`FUN_0044e46e`: counted 2 or more, or
  the whole map seen) and that the priest may convert (slot 55, judged with the mana before the
  cost) change owner too, with no draw; then the priest's mana drops by the cost, once, and its
  start time resets. Ported (`game::wonders`), the circle walked backwards too
  (`World::units_in_circle`).
- **What the new unit copies** (`EEComplexUnit::CopyFrom` 005e979b, `crate::transfer`): nearly
  everything, with the mana as its share of the new maximum. The waypoints and goal queue 0 come
  too, but `ChangeUnitOwner_00638670` empties the queue and Idle's entry stops the unit, so it
  never walks on. The work countdown `+0x2b8` comes too; the port starts it at 0, which nothing
  sees, as every entry that uses it sets it first (0061029e, 0060cb04, a conversion's).

### 4.3 Healing **[sure]** (`EEAEHealing::virtual_18`)

Per update with elapsed `t` ms: `HP ← min(max HP, HP + max(1, round(t · 0.001 · rate)))`,
`rate` = dbareaeffect `healing_rate`; not applied to dead units or under `DAT_00918ea0`.
Read from the disassembly (2026-11-28, `game::areas`): `ApplyToUnit` (006636ad) `fild`s the
rate (template `+0x40`), multiplies the elapsed time (the beat's 2000.0, `DAT_0082cb50`) by
0.001f (`DAT_00826808`) and then by the rate, stores the product as a float and rounds it with
`fistp` (ties to even); a result of at most 1 becomes 1 (a signed compare), and the sum is held
to stats `+0x144` (`SetHitPoints` 00616f30). It runs in the beat's sixth pass
(`EEUnitAreaEffectList::Tick` 00664f83, slot 18) on the effects a unit *kept*: the offering
pass (`006637b3`) adds every covering effect, but never a healing effect to its own source,
and the third pass (`KeepStrongest` 00664edb through `AddAreaEffect` 00664e0b) keeps one
effect per kind group, the strongest by slot 6 (healing's `006636a6`: the rate) compared
unsigned, the first on a tie. So a unit under two healers is healed once a beat, at the higher
rate. `Covers` (00663677) takes only units with hit points above 0 and below the maximum, and
finished (`FUN_005edc82`), before the template's own test.

The reach of every area effect is the template radius times `GetRadiusScale_0066409a`, the
source's stats `+0x84` read on each call (1 with no source). That stat starts at the class's
`+0x428`, 1.0 at load, and civilization stat 0x13 adds the class's `+0x428` times the value,
**at least 1.0** (`fcom DAT_008254dc`, 00669ee6), so any bonus under 1 doubles the reach.
Healers' healing (`EEUGHealUnit`: healing points once a second to one unit) is in
`notes/actions.md` §10.

### 4.4 Morale **[likely]**

See §1.7: damage taken drops 10% per morale point (clamped at 10).

### 4.5 Area effects in general

dbareaeffect templates (`effect_kind`: healing, morale, calamity immunity, conversion
immunity, morale from buildings, morale from military heroes, cloaking) cover units in a square
or circle of `radius`, filtered by unit set and player relation (schema). They modify, they do
not deal damage.

**What a template covers** **[sure]** (disassembled 2026-11-28, `World::covers`):
`EEAreaEffectTemplate::CoversUnit_00664b52` asks, in order, the unit's object in the unit set
(`+0x38`, `FUN_004a7618`), `AffectsPlayer_00664a89` with the unit's player, the unit finished
(`+0x340`: a foundation is never covered, by morale, healing, immunity or cloaking), and its
point inside the shape (`AreaEffectCoversPoint_00664be9`): the radius is the radius scale it
is given times the template's (`+0x2c`), stored; a square (shape 1) takes `|dx|` stored and
`|dy|` unrounded, each at most the radius; a circle (2) takes `GE2DPoint::DistanceTo` (`lle`
10001bd4: the squares' sum on the stack, its root left unrounded) at most the radius.
AffectsPlayer: 4 everyone; 1 the source's player; 2 `IsMutuallyNonHostile_00513b62` (the same
player, or neither stance table `+0x9e4` holding the other: a player at war with the source one
way only is not covered); 3 another player the source's table holds hostile. Calamities' damage paths were
not traced **[gap]**.

**Which effects a unit carries** **[sure]** (read with an agent; checked in the user's
data): four `dbobjects` slots, `area_effect_1..4` at `+0x2f0..+0x2fc`, each a `dbareaeffect`
id (0 or -1 for none), copied through the class (`+0x5c0..`) into the stats record
(`+0xfc..+0x108`, `FUN_00627942`); a unit's setup and its restore (`FUN_005f17af`) make an
effect from each positive one (`FUN_00663a5f`, attached by `FUN_00664def`). Which effects a
class carries is fixed: upgrades change only a hero's morale strength, `hero_morale`
(`+0x1c0`, stats `+0xdc`, upgrade stat 10). In the user's data the morale heroes carry
effect 6 with a strength of 5 (some 2 or 3); `area_effect_3` and `_4` are never used. The
template kinds are 1 healing, 2 morale, 3 calamity immunity, 4 conversion immunity, 5 morale
from buildings, 6 morale from military heroes, 7 an unnamed kind used by economy bonuses, 8
cloaking; the template's `+0x8c` is its general strength (the healing rate, or a morale
effect's morale), not only a healing rate.

**How effects apply** **[sure unless marked]**: every 2000 ms (`FUN_00547742`,
`FUN_00663dbd`) six passes run over all units: clear what each unit received; each living
source in the world offers its effects to the units within its reach (the template radius
times stats `+0x84`, 1.0) that have hit points, pass `affected_unit_set` and
`affected_players` against the source's player, stand inside `area_shape` (1 a square,
|dx|, |dy| at most r; 2 a circle) and, for healing, are hurt; a source covers itself except
for healing; each unit keeps one effect per group (kinds 2, 5 and 6 are one group, every
other kind its own), the strongest (slot 6, through slot 19) winning, the first on a tie
**[likely]**, so heroes' morale does not stack; then the effects are applied for 2000 ms.
Healing adds `round(2000 × 0.001 × rate)`, at least 1, up to the maximum. Morale acts on
damage: `TakeDamage` passes it through the received effects, and a morale of `m` (clamped
0..10) takes away `round(m × 0.1 × damage)`. A military hero's morale is its stats `+0xdc`
rounded, while it lives. No random draws.

A source's units are gathered once for all its effects (005ec018, 006637b3): those whose kept
tile (`+0x1c`, `+0x20`, a building's low corner) lies from the floor of the centre less the widest
of its effects' radii to the floor of the centre plus it, so a large building whose centre is
covered but whose corner is not is never asked. A source still being built (`+0x340` clear)
offers nothing. The fifth pass (00663cff) lists every finished source's effects at the point the
fourth pass gave each (`MoveAndUpdate` 00664f3d), and the questions about a point
(`AnyAreaEffectCoversPoint_00663bc8`: calamities' immunity, the computer players' civic spots)
read that list until the next beat: a temple finished a moment ago does not yet protect, and one
taken by another player is judged by its owner now. The port keeps the point on the source
(`Unit::area_point`, save version 239) and asks `World::region_covers`. The list holds the effects and
not their sources, so one killed or taken since the beat still covers until the next
(`Unit::area_source`, save version 276).

A unit, too, keeps the effect and not its number: a blow asks slot 19 anew (006640ba). Morale from
buildings is then the count the same beat's fourth pass made (00664202), and a hero's is its
stats as they stand, nothing once it has no hit points (006647db), so a hero's fall takes its morale
away at once, even where another hero of the same strength stands by: the kept effect is the first
offered, sources in their players' lists' order, each player's from slot 1 (00630913)
(`World::morale_received`).

The port (`game::areas`) applies healing (kind 1) and morale (kinds 2, 5, 6) on the 2000 ms
beat, with the templates in the rules' catalog (`effects::load_areas`), and cuts damage by
morale; units keep their received morale in the checksum and in saves; the live game loads
the unit sets and templates into its catalog (in Waterloo, 74 units hold morale after the
first beat). Immunities are recorded on the same beat (a unit's `shielded` bits: calamities,
conversion), and priests do not convert a shielded unit; calamities themselves are not ported.
Cloaking is ported (4.5.1), and morale from buildings counts Houses (4.5.2). The economy kind
is never reached in the original (4.5.2).

#### 4.5.1 Cloaking **[sure unless marked]**

A unit's `+0x339` is *cloaked* and `+0x33a` *hidden*; `SetCloaked` (006635b6) stores the first
and clears the second when uncloaking. `EEComplexUnit::Reset` (005ecd26) starts a unit cloaked
when its class is (`dbobjects+0x37d`, `class+0x60e`: Viking (reveal radius 3), Sharpshooter,
Sniper, Shock Trooper and two unused classes), hidden clear.

The cloaking area effect (kind 8; "Cloaking Rng 2", carried by the Mech Poseidon over its own
and allied units of set 82 within 3 tiles) has its own vtable (008359f0) whose live slots are
missing from the export and were read from the binary: slot 1 (0066353e) cloaks the unit;
slot 12 (0066354c) answers event 3 with slot 6 (006635e6), the template's `+0x3c`
(`dbareaeffect` 0x88, the schema's `building_morale_max`: 2 here), its *range*; slot 14
(00663565) sets the unit back to its class's cloak (and tells the local player's view when it
was hidden from it, `FUN_00515d68`, presentation). The six passes (`ApplyAreaEffects_00663dbd`)
use them so: pass 1 (`ClearAreaEffects_005e948a` on every unit) calls slot 14 on each effect
the unit received, then clears its list; pass 2 (`FUN_005ec018`, `FUN_006637b3`) offers each
source's effects and, for a unit covered, adds the effect and at once calls slot 1, so a
covered unit is cloaked whether or not this effect is the one kept; pass 3 (`KeepStrongest`)
keeps one per group, the greater slot 6 (the range) and the first on a tie. Slot 0x38 is empty
(006048ab) for every other kind.

A kill (`EEComplexUnit::Kill` 005ed43f) empties the received list itself (005ed6b4 to 005ed6cb:
`KeepStrongest`, every reference dropped, the vector cleared) and calls no slot 14, so nothing
gives the cloak back: a unit that falls while cloaked by an effect stays cloaked and, as
`FUN_006240d8` decides nothing for one without hit points, hidden until its body is deleted. An
enemy struck by a shot of its then answers one it cannot see: it goes to where the body lies
(00623488) instead of attacking it (theme 11, battle 16: the shooter fell at tick 4842, its shot
landed at 4883).

Every update of a unit with an owner other than the world (`FUN_00625842`, from each class's
`UpdateUnit` after the reload and target-scan countdowns, before the animation) tests a
cloaked unit with hit points (`FUN_006240d8`): it is hidden, unless another unit with hit points
stands on the map within the class's reveal radius (`dbobjects+0x330`, `class+0x590`: 4 for the
three, 14 for submarines, which are never cloaked; with a cloaking effect received, the larger of
that and the effect's range) plus half a tile (`FindUnitsInCircle_00635f39`: the radius squared
and stored, against the squared distance unrounded; and the unit's object tile in the circle's
square of tiles, so a building whose low corner lies outside it reveals nothing though its middle
be in reach: fleet 513, 18,242), whose owner is not the world, whose unit
class detects (`class+0x620` is set for unit classes 9, 11, 12 and 20, which never reveal), of
another player the cloaked unit's owner is at war with. No draws. Then (presentation) the
opacity `+0x218` fades toward 1 or 0.6 and the local player's view is told of a change.
A unit taken off the map in or before its own turn still has that turn (it leaves the active list
as the next tick starts), and the test runs at -10000, where nobody is near: a revealed one goes
aboard hidden, one step faded (NeoEE's save in rich 962 at 10,000: hidden, 0.96), and comes down
hidden until its next turn.

A hidden unit is invisible to a viewer at war with its owner: `IsUnitVisibleToPlayer_00631b64`
fails at once for it, so target scans (`EnemyUnitInLOS_0062f730`), AttackUnit's out-of-sight
conditions (0x7e7, 0x7ea, `0060b5cb`), retaliation (`00623450`, which then walks to the
attacker's point: `World::retaliate`), the targeting weights (`GetTargetWeight_006399ca`), the
computer players' enemy lists (`DropStaleEnemies` 0045ef78 tests the two bytes first, even on
hard), the right click and the trigger "seen" conditions pass it over. `FUN_00631a70` is the same
test with the owner's stance toward the viewer, used for the local player's notices.

The port (`game::cloak`) keeps both bytes and the received range on the unit (saved, hashed),
runs the beat's restore and the offer in `game::areas`, the hidden test in each unit's turn,
and asks `World::hidden_from` in the two target scans, condition 2026 and the computer players'
sight test. Retaliation walks to an attacker its owner does not see (`World::retaliate`). Not
ported: the targeting weights (the port scans for the nearest), and the trigger conditions (`crate::triggers`, which can now read
`Unit::cloaked` and `Unit::hidden`).

#### 4.5.2 Morale from buildings and the economy kind **[sure]** (disassembled)

`EEAEMoraleFromBuildings` (vtable 00835ca8) gives the number of its owner's finished Houses in
its reach as morale, not a fixed strength. Its constructor (006641ca) sets the most, `+0x20`,
to the template's `+0x3c` (dbareaeffect `0x88`, the port's `Area::range`) plus the game
variant's `+0x74` (Standard 2), the count `+0x24` to 0 and the dirty flag `+0x1c`. Slot 19
(00664202, which slot 6 and so `KeepStrongest` read) returns `min(count, most)`; the damage
event (006640ba) clamps it to 0..10 as for any morale.

- **When it counts.** Slot 17, `RecountBuildings` (00664214), works only when dirty and clears
  the flag. Slot 15 (0066420f) sets it; `EEUnitAreaEffectList::MarkDirty` (00664f22) calls it
  on every effect of a unit, and `EEPlayer::SuggestRecomputeAllAreaEffects` (0055c00e, slot
  0xbc, functor 0082d26c calling 00664f22 on `unit+0xe4`) on all of a player's units. That is
  called by `OnUnitGained` (00555ce7) and `OnUnitKilled` (0055c397) for a unit of object 0x25,
  and by upgrade stat 0x13 (`stats+0x84`, the reach). `SetConstructionFinished_005eff65` calls
  `OnUnitGained`, so a House that is finished marks it too; `OnBuildingCompleted` (0055c315)
  does not. The beat's fourth pass (`FUN_00663dfc`, functor 00835c30 at 00663e54) calls
  `EEComplexUnit::UpdateAreaEffects` (005f133d), whose `MoveAndUpdate` (00664f3d) copies the
  unit's position (`+0x13c`, `+0x14c`) into each effect and calls slot 17. So a dirty effect is
  counted on the next beat. The sources (Town Centers, the Capitol) do not move and every change
  to what is counted marks the effect, so counting afresh on every beat gives the same number.
  But the beat's second pass (`005ec018`, the offers, through slot 6 = slot 19 `00664202`)
  runs before its fourth, so the morale offered is the count the *previous* beat kept: a new
  House reaches the soldiers one beat late, and a new Town Center offers 0 on its first beat
  (2026-11-28; the port keeps the count on the source, `Unit::houses`, saved).
- **What it counts.** `t` is the source's position truncated (`_ftol`), and `R` is
  `GetRadius_0066497b` (the template's `+0x2c` times `stats+0x84`, on the stack) stored as
  `f32` and rounded with `fistp`. The searched tiles are `t - R ..= t + R` on each axis when
  `0.25 < x - tx < 0.75` and the same for `y` (`DAT_00825450` 0.25, `DAT_008257b0` 0.75,
  strict, the `x` fraction stored as `f32`), and `t - R ..= t + R - 1` otherwise. A square
  (template `+0x24` = 1) uses `CollectBuildingsInRect_006643a1` with `FUN_0066453f`, a circle
  `CollectBuildingsInRadius_006645b5` with `FUN_00664753`. Both scan the map cells for units
  whose tile (`+0x1c`, `+0x20`, the footprint's low corner) lies in the tiles and that belong to
  the effect's player (`+0x18`), are object 0x25, have hit points, are finished (`+0x340`) and,
  for the square, overlap the tiles (`FUN_0066457a`, implied by the corner); for the circle,
  have `dx² + dy²` (integers, `FUN_0041210d`) at most the unrounded reach squared stored as
  `f32`. Duplicates of units wider than a tile are removed (`FUN_00411bd1`), and the count is
  held to `0..=most`.

The port (`game::building_morale`, called from `game::areas` on the beat) does this. Before,
it gave every covered unit the template's `+0x8c` strength plus the bonus.

**The economy kind (7) is never applied.** `EEAEEconomy::ModifyEventValue` (006635ed) scales an
event 2 value by its strength clamped to `DAT_00825ad0`. But the effect-list dispatcher
`FUN_00664ea1` has only two callers: 0061736c, with event 1 (damage, in `TakeDamage`), and
00624188, with event 3. No pointer to the dispatcher is stored, so event 2 never runs.

### 4.6 Carcasses **[likely]**

`EEUCAirAnimal::UpdateUnit` decreases `+0x40` by one per 4000 ms while the goal is
ResourcesRotting (0x1771); together with §1.4 step 11, `+0x40` is the food left on a body.

### 4.7 Hit-point regeneration and losses with a building

**Regeneration** (`EEUnitClass::RegenerateHitPoints_00625b47`) **[sure]**. Near the end of
`EEUCLand::UpdateUnit` (00605347), `EEUCHelicopter::UpdateUnit` (006048ae) and
`EEUCBasicPriest::UpdateUnit` (00600664), a class whose `+0x578` is nonzero (`dbobjects` 0x1e4,
`hit_point_regeneration`, copied by the class constructor 0061c35b and never upgraded) runs:

```
if DAT_00918ea0 clear:
    c = u+0x290 - tick ms
    if c < 1:
        n = min(stats max HP, u.hp + class+0x578)
        if u.hp > 0 and n > 0: SetHitPoints(n)      (and a UI notice for the local player)
        c = 1000
    u+0x290 = c
```

So a unit regains its first share on its first update (the countdown starts at 0,
`EEComplexUnit::Reset` 005ecd26), then once a second; a unit raised above its maximum (a trigger
sets hit points uncapped, `notes/trigger_object_effects.md`) falls back to the maximum at its
next share. The three updates are the class factory's (`CreateUnitClassesFromDatabase`
0062188d) for unit classes 5, 8, 15, 23 (`EEUCLand`, 23 through the thunk 006055d9), 7
(`EEUCHelicopter`) and 13, 14, 26 (priests, through 00604e69): read from slot 45 of their
vtables in the binary **[sure]**. Citizens, buildings, ships, airplanes and transports do not
regenerate. In the user's data 42 classes have a rate, all heroes (2 to 4 a second) and the Mech
Ares (10), all on those updates **[sure for the data]**. The port: `World::regenerate_hit_points`
(`units.rs`), `Class::hit_point_regeneration` (0 for other unit classes), the countdown
`Unit::regeneration_milliseconds` (saved from version 65 and checksummed when nonzero). A
cinematic stops it (`DAT_00918ea0`, §1.7). The top-of-update gates of `EEUCLand::UpdateUnit`
(`u+0x200`, `player+0x45c`, `FUN_0049e237`) are `World::gaia_update`. Which classes
regenerate is `World::regenerates`.

Buildings use the same countdown `u+0x290` for `HealGarrisonedUnits_00625a31` (from
`UpdateProduction_00624df8`): every second, each unit held inside gains the stats' healing
points (`+0x150`) up to its maximum **[sure]**. The countdown starts at 1000
(`EEUCBuilding::InitializeUnit` 0060135e, the Fortress's 00601eec) and stands while nobody is
inside. Only the Airport and the two aircraft carriers have the points (10 a second), so it is how
a hurt airplane becomes whole and may be launched again (00600a5c, 0060697e ask full hit points);
an armed building's update (00601c74) does not reach it. The port: `World::heal_occupants`.

**A building's queue at death** (`ClearProductionQueue` 005e94c1, from `EEComplexUnit::Kill`
005ed43f) **[sure]**: every item waiting in the queue (`+0x4c`) is refunded at full price
through the player's slot `+0x44` (factor 1.0) and its tech's `+0x1d` flag is set again; the
item in production (`+0x25c`) only has its flag set again, so its price is lost. A limited unit
(kind 0x1b) lowers `player+0xb28` (not ported). The item itself is only read, never emptied, and
neither is its timer (`+0x27c`): both stand on the body, whose update counts nothing down (00624e1a
asks for hit points), until its deletion sets `+0x25c` to none (`Invalidate` 005e91c3), and
`GatherUnits` counts it all that time (`notes/computer_players.md` 5.4). The port:
`World::ruin_keeps_production`. `FUN_005eec61`, which Kill calls afterwards
unless its second flag is set, walks the same `+0x4c` vector with the same refund, but finds it
already empty: on the kill path it refunds nothing **[sure]** (the sweep read it as the death
refund; corrected). The port: `World::clear_production_queue` from `World::kill`.

---

## 5. Upgrades **[likely]**

dbupgrade gives, per stat, `increase_fraction` (schema). `FUN_00626fb0` makes the per-level
step `base × fraction` (default 0.1 when 0), raised to a floor (1.0 for attack and armor, 0.1
for area effect, `FUN_0062695f`), and `FUN_00627030` adds it once per level (f32
accumulation). Attack and armor are floats in the stats record, so no rounding is applied to
them before damage; displayed deltas are rounded. Range upgrades go through `FUN_0062814d`, so
projectile speed is recomputed with the new range **[sure]**.

---

## 6. Floating point in combat

| Function | Where | Notes |
| --- | --- | --- |
| x87 `fistp` round | damage, splash, morale, upgrades | round-to-nearest-even (thread FPU mode) |
| products in 80-bit | `m = F·W`, `m·A − R`, `E·raw` | stored to f32 at the points in §1.4 |
| CRT `sqrt` (double) | `FUN_0062814d`, `FUN_0062cbb3` | projectile speed and trajectory |
| `UMArcTan`, `UMArcTan2`, `UMCos`, `UMArcCos` | trajectory, launch heading, facing test | engine (`Low-Level Engine.dll`) |
| `GEVector::Normalize`, `GE3DPoint::DistanceToSquared` | facing, range | sqrt inside Normalize |
| `URandom::Generate` | conversion roll; also one draw per physics tick | the engine's synchronized generator |

Damage itself needs only multiply, subtract, compare and round.

---

## 7. Worked example

Simple Bowman (dbobjects 10: attack 9, combat type 1 Arrow, ammo type 21, family 29 Human
Archer, HP 95, armor 0/1/3/0/0/0, range 4, reload 2 s, projectile 98 Arrow with acceleration
1.8) against Clubman (dbobjects 20: attack 8, combat type 0 Shock, ammo type 48, family 13
Human Sword, HP 135, armor 0/1/0/0/0/0, range 0.5, reload 2 s). Same height, no upgrades,
morale 0, human against human (or moderate).

Bowman hits Clubman (on arrow impact):

| Step | Value |
| --- | --- |
| `W` = to-hit[Shock][Arrow] | 100 × 0.01f → 1.0 (f32) |
| `F` = family[13][21] | 100 × 0.01f → 1.0 |
| `m · A − R` | 1.0 · 9 − armor[Arrow] 1 = 8.0 |
| `E` | 1 → 8.0 |
| `round` | **8** per arrow; 135 HP → 17 arrows, about 34 s at one shot per 2 s reload |

Clubman hits Bowman (on the swing's animation event):

| Step | Value |
| --- | --- |
| `W` = to-hit[Arrow][Shock] | 150 × 0.01f → 1.5 |
| `F` = family[29][48] | 100 → 1.0 |
| `m · A − R` | 1.5 · 8 − armor[Shock] 0 = 12.0 |
| result | **12** per hit; 95 HP → 8 hits |

Variations:

- Bowman at least 0.8165 higher: `E = 1.5`, `max(8 + 1, 12) = 12`. Bowman at least 0.4082
  lower: `E = 0.8`, `min(8 − 1, 6.4) = 6.4` → **6**.
- Easy (`DAT_00918808 = 0`), human bowman vs computer clubman: `F = 1.0 × 1.4f = 1.3999999762`
  → `12.6 − 1 = 11.6` → **12**. Hard, computer clubman vs human bowman:
  `1.5 × 1.4 × 8 = 16.8` → **17**.
- Bowman with one "Archer - footman" attack level (dbupgrade 16, fraction 0.15):
  step `max(9 × 0.15, 1.0) = 1.35`, attack 10.35, so `10.35 − 1 = 9.35` → **9**.

Against Clubman armor 1 the bowman never does less than 1 even with a 1-attack weapon; against
a family entry of 0 (for example a target family immune to that ammo) it does 0.

---

## Implications for the port

- **Damage is deterministic and cheap.** Port §1.4 exactly: compute `F·W` and `m·A − R` in
  f32 (our `f32` rule), apply the elevation rule with its "at least ±1" clamp, round half to
  even, floor at 1, then the 10% ceil for ordered friendly fire. Doing the products in f32
  instead of x87 80-bit can change a result only when a value lands within an ulp of .5; we
  only need our own peers to agree.
- **Tables:** load dbweapontohit (6×6) and dbfamily (55×68) as `percent × 0.01`, and keep the
  three family copies (×1, ×0.714, ×1.4) keyed by difficulty and human/computer. Column is
  the attacker's **ammo type**. Weapon numbers of a projectile come from its launcher.
- **Stats are per player per object type**, upgraded in place (f32 accumulation). Attack and
  armor stay floats; HP is an integer.
- **Splash** is a tile-square scan plus a 2D center distance test, no falloff, hits allies at
  full damage, own units only via the class's friendly factor. Keep a per-blast "already hit"
  set; iterate tiles in a fixed order (x then y as the original does).
- **Timing:** reload is milliseconds; with 50 ms ticks, convert once at load, rounding up
  (PORT.md), and remember "high" mode multiplies by 1.5. Direct damage lands on an animation
  event, so until `.cem` animations are read the port needs a stand-in impact delay per
  class; flag it as an assumption.
- **Projectiles** are ballistic objects with their own movement: speed from range and the
  projectile's gravity, launch angle from the closed-form solution. This needs `sqrt`,
  `atan`, `cos` in our deterministic math (`crates/rts_engine` has `sqrt`; trigonometry must follow).
  No miss roll; damage goes to the goal's unit on landing.
- **Distances** in combat are 2D squared distances to an aim point (tile center for static
  objects), with half the inner collision radius allowed for buildings. Idle acquisition uses
  integer tile distance against LOS and rescans every 350 ms.
- **Randomness** appears only in conversion; it must draw from the simulation's `URandom` in
  a fixed order (unit iteration order), once per priest per second of conversion.
- **Open questions** before parity: the attack goal's state tables (cycle and the
  ReadyToFireAgain/timer mismatch), minimum range, the `*piVar6 == local_4c` splash test,
  `DAT_00918808`'s writer, `player+0xa3c` and `+0xa34` writers, what a projectile does if its
  target moved, calamity damage, hero healing.

## Sweep of 2026-12-21: what was compared with the original's code

`port/sweep-fight`, combat and animals. "Same" means the port was read beside the disassembly or, where
marked (d), the decompilation, and no difference was found; it is not a run of the original.

| Address | Port | Verdict | Evidence |
| --- | --- | --- | --- |
| path delivery | `paths::forget_avoided` | different, fixed | a delivered path empties `+0x194`; neoee-31 tick 9989 |
| 00631444 | `weapon_range::direct_reaches` | different, fixed | the building's allowance stays on the stack |
| 0060af05, 0062c963, 0062cf6a, 006222a8 | `behavior::ranged::attack_point` | different, fixed | no test of the target's life; neoee-31 tick 10115 |
| 00604bbe, 005fbba0, 005fb8e7, 005fd12f | `World::target_body` in `hover`, `flight_path`, `flight_order` | different, fixed | the fliers' aims ask no life either, nor whether the target is still in the game or on the map (one aboard stands at −10,000) |
| 0054ddff, 006256fb | `death::body_update` | different, fixed | a land body's first physics turn stores speed 0 |
| 0061ac11, 0062ebee, 0062ea64, 0062e99d, 006399ca, 0063969a, 00639d7d, 00639993 | target scan | same (d) | equal distances keep the order met: 004647b4 goes right unless the key is less (004647d2 `jae`) and tests no equal key |
| 0061de61, 0061dae6, 0061e500, 0061e11c, 006172bc, 005edca4, 00664ea1 | damage and armour | same | 0061dae6 asks no attack above 0, but the only two rows with a splash and none, the ICBM and the nuclear bomb, are projectiles and the blow is their launcher's |
| 0062cbb3, 0062028b, 00607e2b, 00607b11, 00607f80, 0060811b, 00550695, 006078f9, 00607a5c | projectiles | same | flight, ground, water |
| 0061f6a4 | `struck::struck_unit` | same | target first, then the cell; the walk stops at the first unit struck |
| 0061fc51, 0061fcaf, 0061fee0 | firing arcs, `turrets::turrets_within` | same | constants 0.5 and 2.5 degrees |
| 005f0ce8, 00633541, 00631935, 00631501, 0063189c, 00637f5a, 0062f730, 005f1089 | ranges and sight | same | 0060b5cb read whole (d, 2026-12-22), its switch table from the binary: cases 2003, 2013, 2022, 2023, 2025 to 2028, 2031 to 2034, 2036, 2038, 2042, 2046, 2054 to 2056, 5005, 5015. The port answers AttackerIsRangedUnit (2033) under any goal where the hook does only under an attack's; both scripts that ask it ask UnitInWeaponRange with it, so nothing sees it |
| 00637c09, 00637f5a, 00637d65 | `line_of_fire` | same (d for 00637c09 and the ray) | scale by height, then the share of hit points, then the ground, all on the stack |
| 00623450, 005f1214, cases 20001 and 0x7f9 of 0061b677 | retaliation, `assist`, `should_retaliate` | same (d) | allies walked last to first |
| 00620a68, 00630e07, 00600822, 00612ef8, 00612c2f, 00612ca3, 00621019 | `behavior::healers` | same | one heal past each second |
| 006636ad, 00663677, 006637b3, 00664b52, 00664a89, 00664af7, 0066497b, 0066409a | `areas` | same (d) | the 2000 ms beat |
| 005fff1b, 006000c6, 00638670, 0062f2e5, 00600664, 00625b47 | conversion, regeneration | same | |
| 005ed43f, 00616c31, 0055c397, 006238f3, 005eb000 | death | same (d) | |
| 0049c882, 0049d502, 0049d43e, 0049f5ef, 0049d5f7, 0049cbb1, 0049eb14, 0049df8a, 0049e158, 0049efdb, 0049e57f, 00554bfd, 005560c3, 0049de9d, 0049f83d | `herds` | same | the area 0049d5f7 may draw from (`+0xc0`) is 0 but for a file that holds one: only `Reset` and `Load` write it (d) |
| 0049e022, 0049fc11, 0049f4fb, 0049cb32, 0049eea6, 0049f0c3, 0049da90 | `stalking`, `births` | same (d) | draws in the same order |
| 0062371e, 00620687, 00632ffc, 00632f73, 0062f451 | `behavior::flee` | same | |
| 005fa9f2, 005faefd, 005fae5a, 005fb0fd | `behavior::air_animals`, `flight_order` | same (d) | Circle's coin is one draw |
| 004aa0af, 004aa638, 004aa52e, 004ab812, 004adb20, 004ab020 | calamities' draws, the hurricane | same (d) | a crack's effect answers 0, so every crack draws twice; effects draw from 008d2638 |
| 0049cc37, 0049d216, 0049cfbb, 0049f333, 0049f405, 0049ff5f | `sea_hunts` | same (d) | but for the waypoint one past a ship's path, which the original reads beyond the deque |
| 0054e6ce, 0054e790, 00605c01 | `missiles` | same (d) | the boost, the steering and the ground, each store where the original stores |
| 005ec317, 006035fc, 00603790 | `behavior::gates`, `world::gate_lets_through` | different, fixed | the opening is a float: six updates to close, not five |
| 005fc749, 005fd12f, 005fe6aa, 005fd338 | `bombing`, `flight_order` | same | a bomber's drop, each store in place |
| 004af994, 004af208, 004aef93, 004af915, 004af8e4, 004ab91b, 004a9db7, 004a7578, 004afae7 | fire, plague, famine, cries, the Resonator | different, fixed (two roundings, neither reached by the game's data) | one draw a candidate, before the distance |
| 004ac171, 004ac2d8, 004ac60d | Teleport | same (d) | |
| 004ace89, 004ac93d, 004acc75, 004ad00d | Time Warp | different, fixed | a second warp ends at the first's lift; an airplane's end enters Circle alone |
| 004ad368, 004ad79f, 004ad9c5, 004ade18 | the volcano, `eviction` | same (d) | 004ad368 asks no hit points, but 0062a829, which it calls, does first (`+0x3c`, `jle`): a body on the footprint stays |
| 005fff1b, 006000c6, 00638670, 0062f2e5, 005e979b | the priest's attempt, `conversion`, `transfer` | same (d) for the attempt, the rest in the decompilation | the bound includes equality; a success leaves the accumulator as it was |
| 005fcaa8, 005fe2d8, 005fe1ee | `behavior::{carriers, aircraft}` landing and conditions | same (d for 005fcaa8) | |
| 004b35b1, 0060aaf0, 0060ab08, 0060a8eb, 0060ac49, 005f0e42 | `shots::strike_ground`, `ground_range`, the ground goal | different, fixed | the aim's height is the goal's: 0 over the sea, the lowest corner for lava |
| 0062405b, 00605347 | `animation::release_due` | same | |
| 004d6b5b, 0061c251, cases 0x7ed to 0x804 of 0061b677 | the stance rules, the attacker's conditions | same (d for 004d6b5b) | stance bytes +4 to +10, each with its attack-move override |
| 006172bc | `shots::{wound_by, harm_by}`, `unload_all::shed_at_tenth` | same | the chain's head, the frozen, morale, the attacker, the tenth's unloading, the owner's hook, the hit points, a bomber at 1; a building or a wall has no hook of its own |
| 005513bf, 006089fc | `submerged::submarine_step`, `swimming::swim_arrival` | same | the ship's step without the bob; the arrival's tile is the one before the step |
| 0042c935, 00617841 | `forest_areas` | same | y then x, eleven tries an eagle |
| ambient objects (unit class 0) | `factory` | same | simple units: no update, no draws, not in the checksum |
| 0054a5ae, 00550f41, 0054a8f6 | `physics::{fly_step, free_flight, flight_turn, bank_turn, flight_throttle}` for unit class 28 | same (d for 0054a8f6) | the bird turns away at its class's full rate and has no floor under its descent |
