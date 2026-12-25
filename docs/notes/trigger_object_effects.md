# Trigger object effects 5, 7, 8 and 12

The four object effects (category 1) the port skips (`Effect::supported`,
`crates/game/src/triggers/effects.rs`). The dispatcher is `FUN_005ad29b`: it switches on the
object kind (effect `+0x104`) and calls `FUN_005b1f5b` for 5, `FUN_005b1826` for 7 and
`FUN_005b1b4c` for **both 8 and 12** **[sure]**. Field names are the scenario reader's
(`crates/scenario/src/triggers.rs`, `EffectWords`/`EffectFlags`). "Resolve" is `FUN_005b5cae`,
which the port already does (`Triggers::resolve`): it may shuffle with `URandom` and freeze the
membership (`notes/triggers.md` 5). Unit offsets follow `notes/units.md` and `notes/combat.md`.

Counts are effect records in the 37 campaign scenarios (a throwaway pass over
`game/campaigns/*/scenarios/*.scn`; records, not firings).

| Kind | Records | Files | Most used forms |
| --- | ---: | ---: | --- |
| 5 orders toward an object | 228 | 33 | attack 124, move 98, patrol 5, board 1 |
| 7 behaviour | 75 | 21 | aggressive 11, stop 11, lock 13 / unlock 8, town patrol 13 |
| 8 unit attribute | 259 | 34 | hit points (attr 0) 127, of which "set to N%" 110; attrs 17/18/19 85 |
| 12 class attribute | 233 | 32 | max HP (33) 72, attack (27) 41, range (36) 20, LOS (37) 24 |

## 1. Kinds 8 and 12: attributes (`FUN_005b1b4c`)

Fields **[sure]**: `attribute` (+0x148), `attribute_value` (+0x14c, signed), `attribute_operation`
(+0x108), `object` (+0x158), the **percent flag** `flags.snap_facing` (+0x190, the byte kind 11
reads as "snap"), and `field_11c` (player slot), `field_150` (class id), `field_154` (unit id),
which are -1/0/-1 in every campaign record. Kind 8 and 12 differ only in the editor: in the
campaigns kind 8 always carries ids 0..19 and kind 12 ids 20..41. The id decides the path:

- **Id < 20, per unit.** With a valid object, `field_154 == -1` and `field_150 == 0`: resolve, then
  for each listed unit apply `FUN_005b8823(id, percent, unit, value, 0, 0, op)` when the object is
  not frozen, or the unit has HP > 0, or its class byte `+0x619` is set **[sure]**. Otherwise
  (`field_154` a unit id) the one unit is changed; this is the replay form **[likely]**.
- **Id >= 20, per player and class** (`FUN_005b80ff`). An object with no tests beyond owner and
  type (not frozen; `+0x48`, `+0x68..+0x7c` all zero) takes each player of its owner spec and one
  class from `FUN_005b636a`: the object's unit type, or **one `URandom` draw** among the classes its
  type filter matches (projectiles, bombs, missiles, torpedoes excluded), or its parent's **[sure]**.
  Any other object is resolved, and each distinct (class object id `class+0x4b8`, owner slot)
  among living listed units is changed once **[sure]**. The stats record is
  `player+0x878[class]` (per player per class, `notes/economy.md` 2.1).
  So a class change belongs to the player, not to the units: a unit that changes owner later
  (`ChangeUnitOwner_00638670`, a new unit object for the new owner, `notes/combat.md`) takes the
  new owner's record and leaves the change behind **[likely]**. We Band of Brothers' trigger 57
  gives object 9's classes +25% line of sight (id 37, operation 0) while player 4 owns them and
  hands the units to player 2 two seconds later, so the French at Agincourt fight on player 2's
  sight, in the original as in the port (`World::change_class_attribute` keys the change by
  owner and class).

Value: if percent, `value = round(base × value × 0.01)` (x87 nearest; `_DAT_008265b4` = 0.01).
**Per-unit ops: 0 add, 1 subtract, anything else set** (campaigns use 2 for set) **[sure]**.
**Class ops: 0 add, nonzero subtract; there is no set** **[sure]**. Unless noted, the result is
floored at 0 and written. No upper clamps unless stated.

| Id | Per-unit attribute (`FUN_005b8823`) | Percent of | Notes |
| ---: | --- | --- | --- |
| 0 | hit points `+0x3c` | stats `+0x144` max HP | result < 1: a resource (kind 1) has its amount `+0x40` zeroed and is removed (owner slot `+0xc4`, `FUN_0055fd76`); anything else is killed through unit slot `+0x60(0,0,0)` as kind 3 does; else set through `FUN_00616f30`, **no cap at max HP** **[sure]** |
| 1..6 | resource amount `+0x40` and type `+0x38` | stats `+0x14c` (carry capacity) | type: 2 stone (4), 3 gold (5), 4 wood (3), 5 food (2), 6 iron (6) — the same ids as the player stockpiles. Skipped when the unit is gathering (action 4004) a different type. Id 1 spends **one draw** `FUN_005531c2(2,6)` into `+0x38`, then overwrites it with 4 (stone); a unit gathering draws nothing, and is skipped like the others when its type is not stone **[sure: disassembly 005b8c05..c66]**. A building's type is what it accepts, so this changes that too. Port: `World::change_load`, `World::resource_type_of` |
| 7 | flight time left `+0x28c` | stats `+0x130` | non-percent value is seconds: `_ftol(v × 999.99994 + 0.5)` ms (`DAT_008307c4` = 0x4479ffff, `_ftol` 0053ba92 truncates); a percentage is `fild` base × `fimul` v × 0.01f, stored as an `f32`, then `fistp` (nearest); a body only (005b8b0d) **[sure: disassembly 005b8b15..005b8b88]**; port: `World::change_timer` |
| 8 | nothing **[sure]** | | |
| 9 | garrison count `+0x284` | class `+0x550` capacity | only if capacity > 0; change clamped to [0, capacity] and added through `FUN_005e88c6`; at capacity a load-garrison goal (`FUN_00614120`) is pushed, action 12008, re-entered (class slot 29) — `notes/garrisons.md` 4 **[sure]** |
| 10 | ammunition `+0x2e4` | class `+0x5a0` | **[sure]** |
| 11 | animation hold: `FUN_005efd6d(anim +0x260, frame +0x178, value != 0)` | | sets `+0x337` (no shot released); the animation goes on from the frame it is on with nothing carried (`+0x2fc`), and one that walks (2, 13) is left alone **[sure: 005efd6d]**; port: `World::restart_animation` |
| 12 | reload countdown `+0x2a0` | stats `+0x138` | a body only (005b8d0e) **[sure]**; port: `World::change_timer` |
| 13 | model scale `+0x174` (f32) | class `+0x42c` | float add/sub/set, all on the x87 (the percentage `class+0x42c × value × 0.01`); result <= 0 becomes 0.001 **[sure]**; the body's scale is 1.0 from `EEComplexUnit::Reset` and a scenario unit's stored float, the class's `+0x42c` when it stores 0 (`EEComplexUnit::Restore`); port: `World::change_scale`, `Unit::scale` |
| 14 | mana `+0x2d0` | stats `+0x148` max mana | no upper cap **[sure]** |
| 15 | rot timer `+0x2a8` | class `+0x548` | the percentage as 7's; a body only **[sure: disassembly 005b8df5..005b8ea9]**; port: `World::change_timer` |
| 16 | construction finished `+0x340`: `FUN_005eff65(value != 0, 1, 1)` on a complex unit, the raw value whatever the operation | | **[sure]**: newly finished parts are finished as a built site is (sight, eviction, `OnUnitGained`); 0 clears the byte on every part, nothing else; port: `World::set_construction_finished` (`game::construction_finished`) |
| 17..19 | int slot `id - 17` of the array at the body's `+0xd0` ("marks") | none | no percent; 0 add, 1 subtract, else set, in `int`, a negative result becomes 0 (`SetUnitAttribute_005b8823`) **[sure]**; 85 campaign records, all "set"; object attribute tests read the same slots (`FUN_005b6fa0` cases 0x11..0x13) **[sure]**; no other reader found, so they act as scenario variables kept per unit; their starting value (0 assumed) and whether the scenario's unit records store them **[gap]** |

| Id | Class attribute (`FUN_005b80ff`, stats record `S`, class `C = S+0x60`) | Percent of | Notes |
| ---: | --- | --- | --- |
| 20..25 | armour `S+0xe0+4i`, i = 0..5 (shock, arrow, pierce, gun, laser, missile) | `C+0x4ec+4i` | **writes `current − base + delta`**, floored at 0 (`fsubrs` at 005b8240) **[sure]**; looks like an original bug; mirror it |
| 26 | reload ms `S+0x138` | `C+0x50c` | |
| 27 | attack `S+0xd8` (f32) | `C+0x510` | |
| 28 | build work period `S+0x134` | `C+0x514` | |
| 29 | flight time `S+0x130` | `C+0x534` | non-percent value is seconds → ms as id 7 |
| 30 | hero morale `S+0xdc` (f32) | `C+0x538` | |
| 31 | `S+0x13c` | `C+0x53c` | **[gap]** |
| 32 | repair rate `S+0x140` | `C+0x554` | |
| 33 | max HP `S+0x144` | `C+0x55c` | floored at **1**; living units' HP untouched **[sure]** |
| 34 | carry capacity `S+0x14c` | `C+0x570` | |
| 35 | healing points `S+0x150` | `C+0x574` | |
| 36 | range `S+0x9c` (f32), through `FUN_0062814d` | `C+0x420` (f32) | also refreshes derived `+0xc0` |
| 37 | line of sight `S+0xa4` (f32) | `C+0x460` (f32) | then each of the player's units of the class re-runs its sight (slots `+0x24`, `+0xc`) **[likely]** |
| 38 | max speed `S+0xac` via `FUN_00628051` | `C+0x430` | non-percent delta is `v × 0.05`; the product and the sum stay on the stack and are stored once (005b8635 to 005b869d); floor 0.0001 **[sure]** |
| 39 | max mana `S+0x148` | `C+0x580` | |
| 40 | whether the class's animals roam, `S+0x160` (1 from `EEUnitClassUpgrade::InitializeFromClass` 00627942) = (flag + ±value) > 0; then `FUN_00556ae2` (ECX the player, 005b8714) lists the player's herds (`+0x7e0`) whose kind `+0xbc` is the record's `+0x3c` (`EEAnimal::Find` 004cfad2 by the class's object), and each takes the flag as active `+0xf9` | percent means `value > 0` | **[sure]**: a herd joined takes `+0xf9` from the new member's stats (`FUN_0049c882`), and the calm state wanders a member only while its stats' flag is set (`FUN_0049f5ef`); port: `World::change_class_flag`, `Class::herds_still` |
| 41 | `S+0xf8` (f32, 0.5 from 00627942): `fld × 100.0f`, `_ftol` (truncates), `± v`, held at 0, `fild × 0.01f` | ignored | **[sure: disassembly 005b876e..005b8793]**; read only by the view (`FUN_0051d890`: a point at that share of the model's height times the body's scale); port: `Class::marker_height` |

Every class change is then logged (`FUN_0059fe04`) as a copy of itself: kind 8 with the final
amount, no percent, `field_11c` the player, `field_150` the class, object 0, unless the manager's
`+0x234` is set. A saved game holds the copies after its pools and runs them again as it starts
(`ApplyPendingEffects` 005a2659, which sets `+0x234` aside after, and makes a trigger pass due
at once: `+0x214` = 500 ms). Besides class changes the original records a technology (the
effect itself, once a player), the population bonus (005ac7f5, resource 8, as a set to what it
came to) and the AI building variables 30 to 42 (005b0581), the last two for the one player
(spec slot + 6) **[sure]**. The amount is a whole number, so a speed changed by a percentage
comes back rounded from the copy (the class itself takes the unrounded share when it changes), and a flight time's milliseconds are read again as seconds **[sure:
disassembly 005b8650..005b865d]**. Port: `game::triggers::extra`,
`app::original_triggers`.

## 2. Kind 7: behaviours (`FUN_005b1826`)

Fields: `object` (+0x158), `behaviour_kind` (+0x15c). Resolve; for each listed unit with a body
(`+0x30`) and HP > 0 **[sure]**:

| Value | Effect | Recs |
| ---: | --- | ---: |
| 0 | explore: a new one-unit active group (`EEActiveGroup`) with an `EEUGExplore` goal, group action 11002 **[sure]** | 2 |
| 1 | stop: clear goal queue 0 (`FUN_005e9664(0)`), action 1008 for airplanes (kind 3) else Idle 5000, re-enter via class slot 29 **[likely]** | 11 |
| 2 / 3 | set / clear `+0x33c` on the unit and its two linked parts (`FUN_006030fc`, `FUN_00603123`), whoever owns it: lock / unlock a gate (`notes/world.md`) **[sure]**; port: `World::set_locked`, which the lock order shares | 13 / 8 |
| 4 | patrol its town: the town it stands in (`FUN_005ecb95`), the town's patrol group `+0x6c`, the point nearest the unit (`FUN_005526e3`); a one-unit group gets `EEUGPatrol(point, 1)`, action 8013; nothing without a town or group **[sure]** | 13 |
| 5..10 | stance `+0x208` = stance row `value − 5`: scout, stand ground, guard, harass, cautious, aggressive **[likely: row order]** | 8,5,3,1,0,11 |

No draws here beyond resolving. The port runs every value: `Unit::stance` and `World::order_*`,
the lock flag (`World::set_locked`), and for 4 `World::patrol_town` (`port/campaigns4`):
`FindUnitTown_005ecb95` walks the owner's towns (`player+0x7d0`) and returns the first whose
tiles hold the unit's tile (`FUN_0040dd2e`), else the one whose closest tile is nearest; the town's
group is a port group marked `town` over the town points the set-up or start made
(`World::town_group_of`, shared with `CreatePatrolGroupsForUnits_0055c631`), and the patrol
starts from its point nearest the unit. The effect tests no freeze, so a frozen unit takes the
goal and patrols once freed **[sure]**; the port's unscripted units keep no goal and get none
**[port]**. The town's points follow its hull as buildings come and go, as the original's do
(`SyncToTiles_00552c98`, `game::town_patrols`).

## 3. Kind 5: orders toward an object (`FUN_005b1f5b`)

Not "to an area": the target is **object `toward_object` (+0x168)**, not `+0x164`, which is kind
6's **area** (`EESETSETObjectToArea` edits `+0x164` and `+0x160`; `notes/triggers.md` 4.1). The order is **`field_160` (+0x160)**. Both objects are resolved, movers first.

1. **Movers** **[sure]**: listed units with a body, HP > 0, not in actions 6001..6004 (dying,
   rotting), placed (`+0x14`) or inside an object-66 container (airport), and either frozen
   (`+0x33b`) or accepting commands (`+0x335`). Each is **unfrozen** (`FUN_005f01cf(0)`), set to
   accept commands, has its deletable byte `+0x334` reset to the class default `+0x613` (`notes/calamities.md`
   5.1; it is not the stance, `+0x208`), and owner
   slot `+0x4c` is called on it **[gap: what that slot does]**.
2. **Targets**: every listed unit of the second object. `n = min(movers, targets)`; mover `i`
   goes with target `i mod n`; targets past `n` are ignored **[sure]**. A target off the map
   (tile −10000) is skipped. Movers are split by owner (players 0..15), one active group each.
3. Per group, airplanes idling refill fuel (`+0x28c = S+0x130`) and ammo (`+0x2e4 = C+0x5a0`).
   Then, by order (leader = the group's lead unit, `FUN_004039d7`) **[likely]**:
   - **2 move** and **1 patrol** go straight to step 4.
   - **0..6**: if the group has gatherers (`FUN_005f65b7(1)` or `(0x40)`) and the target is
     gatherable (`FUN_00616255`): `EEUGGather`, action 4004. Else if the target is the group's
     own, not at war (`player+0x9e4`), or the leader is a naval citizen: heal it if healers can
     (`EEUGHealUnit`, 16001); own target with order 5 and garrison room → `EEUGLoadGarrison`
     (8000); order 3 onto a transport → `EEUGLoadTransport`, the rest walk to it; damaged and
     repairable → repair; unfinished site or object 36/65 → `EEUGGather` drop-off (4011);
     a patrol point (object 223) → join its patrol (8013); else step 4. At war: order **0 attack**
     → `EEUGAttackUnit` (2001); any other → step 4.
   - **7..28** **[sure]** (005b26a0..005b276d): the owner's techs granting calamity
     `order − 6` that it may research now are collected in tree order before the group is made
     (`CollectAllEpochTechIds_005bbad8`, node slot 1). Only a class cast on a unit (slot 5
     answering 3) is cast: each member the class's slot 19 lets cast on the target
     (`CanCastOnUnit_004afd31`'s second half) takes `EEUGCastCalamity(member, target, −10000,
     −10000, tech, 1)` for the first collected tech it may cast (`UnitMayCast_005befcb`), its
     queue advanced (the head goes, the next valid goal is entered), the cast replacing what came
     up (`World::advance_and_push`), PrepareToMove (8000). The goal keeps the tile (−10000,
     −10000) (0060e2ff), which CalamityTargetStillValid (0060e793) refuses once the caster is in
     reach: it walks there, faces the target and goes Idle without casting. A place class casts
     nothing here. Ported in
     `game::triggers::cast_toward` (2026-12-03), with the groups.
4. **Walk** to the target's tile (only if placed): order 1 makes `EEUGPatrol` between the leader
   and the target (8013); orders 0, 2..5 give a location goal (`FUN_00614ce6`, its engage flag
   set only for order 0), group action 8000; idle airplanes get 1000 per unit, launching from
   carriers. Order 6 does nothing here.

No `URandom` draw in the handler or `FUN_005dd463` beyond resolving and the two splits below
**[likely]**. The movers'
object resolves first and the targets' second **[sure: `Resolve` with `ecx` the `+0x158` object at
005b2054, then the `+0x168` one at 005b205d]**; an earlier port had them the other way round,
which moves every shuffle's draws.

The port (`game::triggers::toward`, since 2026-12-20 the whole handler) deals the movers to the
targets and orders each owner's as a group, as above, through the same splits and goals as the
messages (`game::selection_orders`). Until then it ordered each unit alone, and a group sent to a
resource, a damaged building, a drop site or a path point only walked there (about
twenty campaign missions send citizens to farms, trees and mines so). A group of more than 120 is
ordered as several **[port]**. Two draws belong to
it: the members split off to walk draw once for an acknowledgement, after their move, in the
gather, attack, garrison, repair and drop-off branches (005deb70, 005de545). When a transport
takes none of the group, the group walks to it twice, once as the rest of the load and once as
step 4 **[sure: `local_9` stays 0]**. When it takes some and leaves others, nobody boards: the
handler gives the passengers their goals, calls `Finish` (005dd2aa), which only lists the group
to be cleared at the tick's end, adds the rest to it again and walks all of it to the meeting
tile **[sure]**. The rest list is never emptied between the effect's groups, so a later group's
walk takes the earlier ones' rest along. A garrison's new goal sorts the citizens by unit id
(00613080), makes the building enter 8000, and asks neither their class nor whether the
building is finished; a resource is gathered whether or not its tile is explored (00616255's
fourth argument is 1).

Not ported: the acknowledgement sound; the finished group's clearing at the tick's end
(00559515), which ends its shared speed and drops its pending routes, where the port's group
lasts until its members leave it **[gap]**; a worker in a gathering group that cannot gather the
target itself (a fishing boat sent to a tree), which the original gives the gather goal all the
same (0xfa4) **[gap]**.

## 4. What to port first

Kind 8 attribute 0 "set HP to N% of max" (110 records, 27 files): resolve, apply
`round(max_hp × v × 0.01)` with op 2 = set, kill at < 1, no cap. Then kind 12 (attrs 33, 27, 36,
37, 38: per-player class stats), which needs per-player class stat records in the world and
the armour quirk. Kind 5 orders 0 and 2 map onto `order_attack`/`order_move` once the
mover rules (unfreeze, pairing `i mod n`) are in.
