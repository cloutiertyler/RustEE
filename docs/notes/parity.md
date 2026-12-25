# Parity: the original's lockstep checksum

What the original's peers compare to decide they are in sync, read so that the port can compute
the same number from its own state (`World::original_checksum`, `crates/game/src/parity.rs`).
Addresses are in `Empire Earth.exe` unless marked `lle:` (`Low-Level Engine.dll`). Tags:
**[sure]** read directly from the code, **[likely]** inferred with good support, **[gap]** not
known.

The game has two checksum mechanisms, and only one of them is the lockstep check:

- **The lockstep sum** (this note): a 32-bit sum computed in `WriteOutOfSyncDump_00545ebf`,
  carried by `NEMWorldDatabaseChecksumResponse` (0x32) and compared by the host.
- **`ESChecksum`** (engine class, game subclass `EEPChecksum`): a list of named entries
  (`RTSWorld`, `RTSPlayer HashChecksum`, `EETechTree`, ...) filled through the world's slot 3,
  `EEWorld::AddChecksum` 0052e5ac → `RTSWorld::AddChecksum` 0053b7e9, and compared entry by entry
  in `ReportChecksumComparison_0053bb63` ("Game state checksum = %u", "wrong checksum"). Its
  callers are the saved-game and persistent-object paths (`FUN_0054020b`,
  `RegisterPersistentObjects_00534b1f`, the `EEGameState` member), not the communications tick
  **[sure]**. It is not what the peers exchange, and it is not read here (the tech tree's
  entry, `EETechTree::AddChecksum` 005bbb15, is read in `notes/economy.md` 4.6.1 and computed by
  `World::tech_tree_checksum`, outside the lockstep sum).

## 1. Where the lockstep checksum is computed **[sure]**

`EEPhysics::ProcessCommunicationsTick_005470b0` pulls the next communications tick (CT) from the
incoming queue once every granted physics tick (PT) has run (`notes/world.md` §6.2). Before it
counts the CT, adds its PTs or executes its commands, it tests the CT's generate flag (`+0x12`).
When the flag is set, and the communications object says the game is synchronous (its slot 4
returns true, or its slot 3 returns true and its byte `+0xe0` is clear) **[gap: what those two
slots mean exactly]**, it calls

    checksum = WriteOutOfSyncDump_00545ebf(dump = CT+0x13, flags = 1)

on the physics object. The name is a misnomer the reading kept: the function writes the
out-of-sync dump when `dump` is true and **always returns the checksum**.

What happens to the value:

- **Without the dump flag**, it builds a 0x32 message (`NEMessage(0x32, 0xff, 0xff, 0)`, origin
  byte `+0x0a` = the local player's slot, player `+0x464`) whose two words are
  **`+0x0c` = the CT counter** (the communications object's `+0x10`, which the same function
  increments right after) and **`+0x10` = the checksum**. So of the response's two `u32` words
  the **second** is the checksum and the first names the CT it belongs to. On the host (slot 3
  false) the message goes straight to `NESynchronousServer::LogChecksumResponse` (lle:10054154);
  on a client it is sent to the host (slot 6, address 0xff).
- **With the dump flag**, the dump file is written and the checksum is computed but **no 0x32 is
  sent** for that CT.
- The value is also stored in a global, `DAT_00919b6c` (the last checksum), and the function
  brackets its work with `TMGetTime` calls (timing only, nothing enters the value).

The CT response (0x27, `NEMCommunicationsTickResponse`, built by
`NESynchronousClient::ProcessCommunicationsTickMessage` lle:10052a16) does **not** carry the
checksum: its `+0x1c` is the client's `+0x10` (the same CT counter), `+0x20` the CT number it
answers, and `+0x24` a 16-bit copy of the client's `+0x14`, which the game sets from
`EEPhysics+0xd8`, the average wall-clock milliseconds per PT over the last second or more
(`EEPhysics::virtual_8`, after the victory checks) **[sure]**. This closes the **[gap]** in
`notes/network_transport.md` §5 about which field of 0x27 is a checksum: none is.

## 2. The combination rule **[sure]**

The checksum is a **plain sum of 32-bit integers with wraparound** (the x86 `add`): no hash, no
rotation, no multiplier. Every term is an integer field or the integer bit pattern of a float.
Because addition commutes, the order in which units are visited does not change the value, but
it does mean that compensating differences cancel (one unit one tile east and another one tile
west sum the same).

The function takes a bit set of what to include; the CT path passes **1**. The full set of terms,
with what bit 1 keeps:

| Order | Term | Bit | In the CT checksum |
| --- | --- | --- | --- |
| 1 | every complex unit's slot 19 (`GetChecksum(flags)`), over the world's complex-unit list (`DAT_00918318`, `world+0x18`) | always | yes |
| 2 | per player: each unit of the selected group (`player+0x9bc`): unit id × player index (`+0x45c`) | 0x200 | no |
| 3 | per player: two calls of `FUN_005432d3`, its two air traffic controls: room plus airplane size, plus each airport's id, plus each queued airplane's id and request kind (`notes/actions.md` 11.1; `World::air_traffic_checksum`) **[sure]** | 0x40 | no |
| 4 | `EEPhysics+0x80`, the current PT | always | yes |
| 5 | `EEPhysics+0x18`, the synchronized generator's state | always | yes |
| 6 | `DAT_00919b68`, player-input messages executed | always | yes |
| 7 | `FUN_00511de6`, the map's checksum (tiles: terrain plus per-player visibility counts, `RTSTile::GetChecksum` 00519e7b) | 4 | no |
| 8 | `DAT_00917cd8`, the continent manager's checksum | 0x100 | no |
| 9 | the calamity manager's slot 2 (`EECalamityManager::GetChecksum` 004a9085) | 0x10 | no |

So the **value the peers compare is**

    sum over complex units u of (hp(u) + tile_y(u) + tile_x(u))
      + current PT + generator state + input messages executed      (mod 2^32)

The richer terms (map, visibility, continent ids, calamities, selections, positions as floats)
exist behind flags that the shipped CT path never sets **[sure: the call passes the constant
1, and the function has no other caller]**. This answers the **[gap]** in `notes/calamities.md`
§7: the calamity and contagion managers are not in the lockstep checksum.

### 2.1 Per unit: `EEComplexUnit::GetChecksum` 005ec507 (slot 19) **[sure]**

Only complex units are on the world's list (`notes/units.md` §2.3); simple units (ambient
objects and resources, plain `EEUnit`) never contribute, and `EEUnit::GetChecksum` 00616808, the
base the complex override adds at the end, returns 0. By flag:

| Bit | Adds |
| --- | --- |
| 1 | hit points (`+0x3c`, `i32`) + tile y (`+0x20`) + tile x (`+0x1c`) |
| 2 | times updated (`+0x304`), 1 if in an active group (`+0x1c8`), the current action's id, the translation's x, y, z (`+0x13c`, `+0x14c`, `+0x15c`) and the cruise altitude (`+0x210`), the four floats as raw bits |
| 0x20 | slot 6 (`GetChecksum`) of every goal in the unit's queues (the walk with `FUN_005f3473`/`FUN_005f1861`; the sum is at 005ec5d5, which Ghidra dropped) **[sure, disassembled]** |
| 8 | slot 5 of every area effect in the unit's two area-effect lists (`+0xec..+0xf0`, `+0x100..+0x104`) |

The trailing call Ghidra shows as `EEComplexUnit::ClearWaypoints` 005f3651 does not touch the
value **[likely: the destructor of a local container from the 0x20 branch]**.

Under the CT's flags, then, a unit contributes `hp + tile_y + tile_x`. The tile is the unit's
`RTSUnit` tile (`+0x1c/+0x20`), which is `-10000` on both axes while the unit is off the map
(garrisoned, carried, parked), so a held unit adds `hp - 20000` **[sure]**.

Which units are on the list: every complex unit from its creation until it is deleted, so dying
and rotting units count, with whatever hit points they keep **[likely]**; the exact hit points of
a dying unit (0, or negative after overkill) are a **[gap]**.

### 2.2 The physics counters **[sure]**

The physics object is the `this` of the function: Ghidra typed it without one, so the decompiled
code reads it from an unassigned local; the dump's labels pin the fields
(`"this->mRandomNumberGenerator.GetSeed()"`, `"Current PT"`, `"Dumped on PT"`).

- **Current PT** (`+0x80`): the CT handler adds each CT's PT count to it when the CT is taken.
  The checksum runs before the current CT's PTs are added, and a CT is taken only once the
  previous CT's PTs have all run, so it equals the PTs run so far **[likely: the handler's
  early-out has a second condition, `+0x2c`, not read]**. It resets to 0 with the physics object
  (`FUN_0054650e`).
- **Generator state** (`+0x18`): the `URandom` the whole simulation draws from (`DAT_00919774 +
  0x18`, `notes/computer_players.md`). `URandom::GetSeed` is folded into the engine's generic
  "return the first word" getter (lle:100017b3), and the first word is the generator's state, so
  this is the **current state**, not the starting seed: `state' = (214013·state + 2531011) mod
  2^31` per draw (lle:10002117), ported as `rts_engine::random::Random` (section 5.4).
- **Input messages executed** (`DAT_00919b68`): after each message of a CT executes, the counter
  increments when the message's addressee byte (`+0x09`) is 0xff, i.e. it was addressed to every
  peer **[sure]**; that this counts exactly the players' commands, selection messages included
  (`notes/network_messages.md` §3.3), is **[likely]**. It resets with the physics object.

## 3. The out-of-sync dump **[sure]**

When the CT's dump flag is set (the host sets it on the CT after a mismatch,
`notes/network_messages.md` §4.5), each peer writes `OOS YYYY.MM.DD - HHh.MMm.SSs.log` (from
`TMGetTimeOfDay`) in the working directory. With the CT's flags (1) it holds, in order:

1. Per player in index order: the player number; the selected group's size and each member's
   index and unit id (decimal and hex); the active groups, each with its members; then
   `EEAirTrafficControl::DumpOOSInformation` 00542fdb, called twice.
2. `EEPathManager::DumpOutOfSync_004a1065`.
3. (Bit 4, not set: the map's dump, `EEMap::DumpOOSInformation` 00512928. Bit 0x10, not set:
   the calamity and contagion managers' dumps.)
4. Every complex unit's slot 17 dump (`EEComplexUnit::virtual_17` 005eb579, the labelled
   fields of `notes/units.md` §1.4), passed the flags.
5. The trailer: dumped on PT (`+0xb4`, PTs run counted per tick), current PT (`+0x80`), the
   continent manager checksum (`DAT_00917cd8`), an "Overall Checksum" printed as the constant 0
   (the dump is written before the sum is taken), the generator state, the input messages
   executed, the messages in the server queue (`+0x14`), and the CT PTs still to process
   (`+0xb8`).

It then calls `ESEndRecording` (lle), closing the engine's debug recording. The dump is for
people: nothing reads it back.

The port writes the same file when a tick it plays asks for it (`game::oos_dump`, from
`app::won::playing`, where the screenshots go): every player's section with its selection and
active groups and its two controls (their room and airplanes, each airport and its landing
and takeoff requests), each complex unit's id, owner, object, tile, hit points and action,
and the trailer, in the original's words and spacing, the towns' patrol points among the units **[port: the path manager's section and a
unit's other lines are left out, and the units come in the port's order]**. The neoee dumps
under `game/parity/` read "Dumped on PT 111", "Current PT 156" for a scenario that restored
45: the first is the ticks run (`+0xb4`), the second counts on from the file's (`+0x80`)
**[likely]**.

## 4. What the port holds of it

`World::original_checksum` sums the same terms from the port's state:

| Term | Port's source | Exact? |
| --- | --- | --- |
| which units | every unit whose class makes complex units (`unit_class` not 0 or 1, or object 0xdf), alive or still a corpse | **[likely]**: the original deletes a unit when its body is gone; the port's `corpse` timer stands in |
| projectiles | every shot in flight (its class's hit points, the tile under it) and every ground shot's remains after its impact (`game::remains`, `notes/combat.md` 2.5.5), each with the id its owner's serials gave it | **[sure]** for which and when; the tile in flight is the port's flight's |
| hit points | `Unit::hit_points` | the integer the original keeps, when combat matches; a corpse's is 0 **[gap]** |
| tile | the footprint's low tile (as saves write it), `-10000` when held | **[likely]**: the original moves a unit's tile on crossing, from `f32` positions computed in x87 extended precision, so a unit on a tile edge can differ |
| current PT | `World::tick` | ticks run; equal when both ran the same number of PTs (the port's tick is a fixed 50 ms, the original's PT is not, but only the count enters) |
| generator state | `World::random_state`: the port's synchronized generator is the original's `URandom`, seeded as section 5.4 says | the state is exact when the port has made the same draws as the original: the two per tick are in place, the rest follow the ported rules (section 5.3, difference 4) |
| input messages | **not held**: the port's commands are not the original's messages (no selection messages) | supplied by the caller (`OriginalCounters::messages`), which can count the original's messages as they are decoded |

So the combination rule is ported exactly; the unit terms are as exact as the port's hit points
and tiles; the generator's term is as exact as the port's sequence of draws; the message count
waits on the original's message stream.

## 5. The order of a physics tick

For the peers' checksums to agree with the original's, the port must also do things in the
original's order: every draw from the shared generator, and every read of state another step
has just changed, happens at a fixed place. This section reads that order from the top
(`EEPhysics::Update` 00546c63, the physics object's slot 8, run by the physics thread at most
twice per timer wake, `notes/world.md` 6.1) down to what each step updates. It extends
`notes/world.md` 6.2 and 6.3 and `notes/units.md` 3.1.

### 5.1 Before the tick: the communications tick and its messages **[sure]**

`EEPhysics::Update` first sends a statistics report on a wall-clock timer (`FUN_00547365`, a
network message, nothing in the simulation). Then, **only when no granted physics tick is
left** (`+0xb8` is 0), it takes the next communications tick (`ProcessCommunicationsTick`
005470b0). That handler loops while the incoming queue (`+0x14`) holds something and stops as
soon as a CT has granted ticks (the second condition, `+0x2c`, lets it keep draining only when
that flag is clear: it is the physics thread's running flag, which `RTSPhysics::Main` 005532fb
tests before it ever calls the tick, so inside a tick it is set and a grant always stops the
loop; a CT that grants nothing is run and the next one taken). For one CT, in order:

1. the checksum, when the CT asks for one (section 1), so it covers the state **after** the
   previous CT's last physics tick and **before** this CT's messages;
2. the CT counter, the two timing averages copied to the communications object, the current PT
   (`+0x80`) raised by the CT's PT count, the grant (`+0xb8`) set to it, and the timer rate set
   from the CT's rate;
3. **every message the CT carries, in queue order, executed at once** (slot 10, `Execute`, or
   the selection handlers `FUN_004b18c5` / `FUN_004b1a29`, which run the same slot after
   checking selection sequence numbers), each one counted in `DAT_00919b68` when it was
   addressed to everyone (section 2.2). Message 0x2b goes to the communications object instead.

So the commands of a CT run **before its first physics tick**, and between two ticks of the
same CT nothing executes. A command's own draws (the acknowledging unit, `notes/units.md` 4.1)
therefore come before the tick's draws. Then `FUN_005478bb` (with the grant still 0) answers
pending queries with a 0x9a message, and `FUN_0051ee75` runs on the physics object's `+0x50`
**[gap: what it is; it takes no simulation state that was traced]**. If there is still no grant
the call returns: the lockstep stall.

### 5.2 One physics tick **[sure unless marked]**

With a grant, one tick runs, in this order:

1. **The clock.** Game time `+0x94 += +0x98` (float milliseconds per tick) and the integer clock
   `+0xd0 = trunc(+0x94)`. Everything after this reads the **advanced** clock: in the tick
   numbered `k` from 0 the clock already reads `(k + 1)` ticks of milliseconds.
2. **The tick's draw.** One `URandom::Generate` on the simulation's generator, rounded into
   `+0xb0`, unconditionally. The grant is decremented. If `+0xe6` is
   set, the tick ends here, after its draw: the game has ended (`EndGame_00545d2a` sets it, a
   reset clears it, a save carries it). The next CTs' messages still run.
3. **Pending units** (`FlushPendingUnitQueues_0053066a`, world): units queued for activation
   during the previous tick join the active list (`+0xaf0` deque) and the ones queued for
   deactivation leave it.
4. **The civilization timer** (`FUN_0054778a`, only while `+0xe3`): compares the clock with
   timer thresholds and sends `EEMCivTimerExpired` (0xa7) **as a message**, so its effect comes
   in a later CT. Only the host's runs on; it makes no draw and changes nothing hashed
   (`game::civilization_timer`, `notes/network_messages.md` 8.1).
5. **Wind and sun** (`UpdateWindAndSun_00547b6b`): the sun's angle advances on its own
   accumulator when `+0xe0`; then **the second draw**, unconditional, a random walk of the
   global yaw `DAT_00918e78`; then `FUN_00547f25`, which, while the weather is on, runs the
   environment's update (`FUN_005241c8`, with its draws) every 5 s of game time
   (`notes/weather.md`, `game::environment`).
6. **The path manager** (`EEPathManager::Update_004a396b`): at most 32 expansions of the graph
   queue, then the path queue, then `FUN_004a3641` when `+0xd8`.
7. **The area effects' beat** (`UpdateAreaEffectBeat_00547742`): `+0x9c` accumulates the
   tick's milliseconds from 0 (reset in `FUN_0054650e`); when it reaches 2000 the area
   effects apply (`ApplyAreaEffects_00663dbd`) and 2000 is subtracted. At 50 ms a tick the
   beat falls in ticks 39, 79, 119 ..., never in tick 0.
8. **Shift mode** (`FUN_00547a03`): on a 4000 ms accumulator, reads the local keyboard and may
   send `EEMExitShiftMode` (0x89) as a message. Local input, not simulation.
9. **Players and units** (`UpdateActiveUnits_00547aad`):
   1. the push scale `DAT_008abc84 = max(1, ceil(active / 2000))` over the **active** count
      (corpses included);
   2. **every player in index order, world player 0 first**, runs `EEPlayer::UpdateUpkeep`
      0055c802: group upkeep (the groups at `+0x9bc` and `+0x9c0`, the 20 saved groups and the active
      groups), the
      player's timed events, back to front, when due (`FUN_0049e158`), **its two air traffic
      controls** (`FUN_0055c0c5` → `FUN_0054401a` twice), `FUN_0055f4f7` with the tick's
      milliseconds **[gap]**, **the upgrade queues' countdown and completion**
      (`ChangeUpgradeLevel_0055c0e0`, over the player's list `+0x450`, so not over a unit made
      or rebuilt this tick), and the healing aura on its own countdown (`+0xb42`);
   3. **every active unit, back to front** (index `count − 1` down to 0 of the active deque, in
      activation order, not by id): the action state machine unless `+0x33b`, then the class's
      `UpdateUnit` (slot 45). Projectiles are complex units on this list, so they fly and land
      here, interleaved with everyone else; production and research count down in
      `EEUCBuilding::UpdateUnit`; gathering, building and fighting are actions; visibility
      changes only when a unit's tile changes inside its own update (`notes/world.md` 4).
10. **Effects** (`EEEffectManager::Update_004fc94e`): the effect list's slot 19, removing
    finished effects **[likely: presentation effects with no simulation state]**.
11. **Calamities** (`EnsureCalamityManager_0040cebd`, then `EECalamityManager::Update_004a920d`
    with the tick's milliseconds).
12. **One computer player** (`ThinkNextComputerPlayer_0042f395`): when the clock reaches the
    next due time, the player at the cursor thinks (if active), the cursor moves on round robin
    and the due time is the clock plus the interval. The AI acts directly on its units, without
    messages (`notes/computer_players.md`).
13. **Triggers** (`EEScenarioManager::UpdateTriggers` 005a1ed2).
14. **Victory**: unless the game already ended, `EEWorld::CheckDefeatAndGameEnd_00531913`; an
    outcome ends the game (`EEPhysics::EndGame_00545d2a`).
15. **End of tick** (`EEPhysics_cpp_00545c8f`): `FUN_0053b8ac` (the world's slot 10, then
    releases a pair list **[gap]**); every player's slot 1 with `(0, 1)`, which is
    `RTSPlayer::AddPendingUnits` (0055f8bb): each player, in index order, adds the units and
    projectiles it made during the tick (commands included), in the order made, through
    `EEPlayer::AddUnit` (005549d1), which asks for each one's activation, so they join at the
    next tick's flush grouped by player (`game::active`; the port defers the activation, the
    herd queue, the sectors, the listing, the class tech's research, the population, the computer
    player's slot 48 and the kind's count, and runs only the rest of `OnUnitGained` 00555ce7 as the
    unit is placed **[port]**);
    the walk reads the list's length again each step, so a town's patrol points made by a
    building joining are added in the same walk and none waits past the tick;
    `ApplyUnitReplacements_00547025`, which applies the units replaced during the tick (the
    pairs at `+0xec`: upgrades, garrison upgrades, triggers) to every player's groups and then,
    pair by pair (`ReplaceUnitEverywhere_00546f84`), to the camera, the scenario's objects, the
    contagions, the air traffic and the effects; it makes no draw and no unit; then **every player's deletion
    list, in index order** (`FUN_0055f947`): each unit queued for delete
    (`RTSPlayer::QueueUnitForDelete` 0055fd76, set by the Dead action's entry) leaves its
    player's lists and counts and is released.
16. Bookkeeping: tick costs, `+0xb4` (ticks run, "Dumped on PT"), and the host's periodic
    autosave request.

So **a dead unit leaves its player's list at the end of the very tick its Dead action began**,
after the triggers and the victory check of that tick; it leaves the active list at the start
of the next tick (step 3) **[likely: the deactivation is queued on the way]**, and the
complex-unit list (the checksum's) when its last reference goes **[gap: exactly when]**. The
generator is drawn **twice per tick unconditionally** (steps 2 and 5) before any unit, after
the CT's commands; every other draw comes from units, calamities, the computer player and
triggers, in the order above.

### 5.3 The port's order, and where it differs

The port's tick is `World::step_with` (`crates/game/src/world.rs`; `World::step` is the same with
no computer players or triggers): count the blockers on every tile; apply this tick's commands
on the clock as the last tick left it; advance the clock, so that everything after reads
`k + 1` ticks in tick `k`; flush the active list (`crate::active`: units and projectiles that
asked to join since the last flush are appended in request order, then those that asked to
leave are taken off); `update_units` (the area beat, the air traffic, the upgrade queues, then
the active list back to front: each unit's update, its collisions, its errands with garrisons
and transports, a body's decay, and each projectile's landing when due, interleaved by when they
joined); calamities; the hook, where the callers run the computer player (`Computers::step`) and
then the triggers (`Triggers::step`); victory (`judge`). The app (`crates/app/src/triggers.rs`,
`sim.rs`, `tape.rs`), the lockstep client and replays, and `cargo play` and `cargo replay` pass
both through `lockstep::Scenario`, whose checksum folds in the triggers' state and then the
computer players'; `cargo randommap` has computer players only, as a random map has no
triggers. The lockstep client queues a turn's commands at the turn's first tick and steps; the
commands apply at the start of that tick, as the original runs a CT's messages before its first
tick.

**The communications phase** **[sure]** (`game::communications`, 2026-12-15). Play in the
original's format does not queue: `lockstep::original_feed::Feed::run` takes a whole CT and runs
the checksum, the rate, each message at once in the order sent, whoever sent it, and then the
grant. So a message is decoded (its sender's selection, what the world lets it select) against
the world the messages before it left, a CT of any length runs whole, and a CT that grants
nothing (the host's game stands paused, when selections, tributes, stances, resigning and chat
still go out, `SENT_WHILE_PAUSED`) changes the state the next CT's checksum covers. What the
commands need is prepared once since the last physics tick, at the first of them: the blockers
counted and a new game's teams formed. The computer players answer after each action that asks
them to, as in a step. A unit a message makes, and one it kills, wait for the next physics
tick's end to be placed and deleted: until then the original's checksum does not meet the one
(it is on its owner's pending vector, `player+0x14`) and still meets the other, with no hit
points. A save asked for while units wait so is refused **[port]**. Once the game has ended
(`+0xe6`) messages still run. A CT that asks for the out-of-sync dump sends no checksum
(005470b0 tests the dump byte, `+0x13`, before it posts the 0x32).

**The port's queue** (`World::submit`) stays for orders scheduled for a tick: the port's own
lockstep (`lockstep::Host` orders a turn by player and number itself, so every peer agrees),
replays, saves, and single player. The original's single player plays through its own local
server, so its orders too arrive in a CT and run in the order given. With one person giving
orders the queue's order by number is the same order. What differs **[port]**: an order runs at
the next physics tick, not at the next CT's start, and one given while a lone person's game is
paused waits for the game to go on instead of running in a CT that grants nothing **[likely: the
server alone in its game accepts every message while paused, `+0x2e` clear]**; and a single
person's orders past 512 for one tick are dropped.

Who is on the active list follows `notes/units.md` 2: a unit joins when placed on the map
(spawned, or set down by a transport) and leaves when it boards one; a unit with nothing left of
it (no life, no body) asks to leave in its own turn. Projectiles join at the start of the tick
after their launch and leave when they land. The list is saved (version 48: each unit's and
shot's stamp, the last stamp given and the last that joined) and checksummed.

Differences, with what was done about each:

| # | Original | Port | Status |
| --- | --- | --- | --- |
| 1 | The area beat first falls in tick 39 (the accumulator gains the tick's ms first) | fell in ticks 0, 40, 80 | **reordered**: `game::areas::beat_due` fires when the clock reads 40, 80 ... ticks |
| 2 | Upgrade countdowns run in each player's upkeep, **before** the units | ran after units, shots and calamities | **reordered**: `update_upgrades` runs after the air traffic, before the units |
| 3 | The air traffic controls run in each player's upkeep, before the units | before the units, all players at once | same order **[sure]**; the per-player interleave with upgrades is immaterial, since the two touch disjoint state |
| 4 | Two unconditional draws per tick, before the units, from `URandom` | drew from its own SplitMix64, with no per-tick draws | **changed**: the generator is `URandom` (5.4); `World::step_with` draws the tick's draw after advancing the clock and the wind's after the flush, both discarded (the port models neither `+0xb0` nor the wind yaw). Draws made elsewhere follow the ported rules: where a rule draws at another moment than the original (ObstacleDetected draws only when the answer depends on it; a trigger condition's random choice samples instead of shuffling) or a drawing rule is not ported, the sequences part **[gap]** |
| 5 | The clock reads `(k + 1)` ticks during tick `k` | read `k` during the step | **reordered**: the clock advances after the commands, before the flush. Mana regenerates when the advanced clock is a multiple of its period, one tick later than before; the stamps that added one to the clock (conversion attempts, wonders) read it as it is |
| 6 | Units update in activation order, back to front | table index, back to front | **changed**: an active list in activation order. Differs from index order once a unit leaves and returns (a transport's passengers go to the back when set down); units off the map (aboard) no longer update, so their reload, animation and mana stand still |
| 7 | Projectiles are units, updated in the unit loop | shots landed in their own pass after the units | **changed**: each shot takes its turn on the active list and lands there when due, so a shot can kill a unit before that unit's turn in the same tick |
| 8 | Garrisoning and transports are unit actions, inside the unit loop | their own passes after calamities | **changed**: a unit's garrison entry, boarding, meeting and unloading run in its own turn, after its move; a transport carries its passengers along in its turn |
| 9 | The computer player and the triggers run **before** the victory check, inside the tick | after `World::step`, so after `judge` | **reordered**: `World::step_with`'s hook runs between calamities and `judge`; a player whose last unit they remove loses in the same tick. The computer players' clock is unchanged (it read `k + 1` after the step) |
| 10 | Dead units leave the player's list at the end of the tick, the active list next tick | a dead unit keeps its table slot and leaves the active list once its body is gone | **ported**: `World::delete_queued`, after victory, marks every unit whose body is gone deleted (`Unit::deleted`, saved and checksummed, version 57): it leaves its player's list and count (`+0x460`, trigger attribute 9). The original queues at the Dead action's entry, the port when the body is gone, which is the same moment **[likely]**. Still apart: a lookup by id finds a deleted unit, where the original's returns null; the port's rules test aliveness instead **[gap]**, and when a unit leaves the complex-unit list is still a **[gap]** |
| 11 | The push scale counts active units, corpses included | counted living units | **changed**: it counts the active list (equal below 2,000 units, scale 1 either way) |
| 12 | No per-tile blocker recount | `count_blockers` before the commands | port-only, no draws; harmless to order |
| 13 | The civilization timer and shift mode send messages that act a CT later | not modelled | **ported** for the timer (`World::update_civilization_timer`, after the animals join their herds; a host's outbox its caller sends); shift mode's message is the person's |
| 14 | Inert classes (houses, walls, props, path points) are not on the active list until their hit points fall to zero or they are killed **[sure]** | every unit placed on the map joined | **ported** (`crate::active`, `notes/units.md` 2): the class's inert flag (`dbobjects` 0x36c) keeps a placed unit off, at the start's rebuild too, and its kill joins it at the back; path points never join |
| 15 | Each unit's update runs the action state machine, then `UpdateUnit`: physics and pushes, the timers, the animation step (slot 47) and the shot's release on the attack's release frame | animations were picked from orders before the actions, and shots landed as the attack began | **changed** (`notes/animation.md`): the animation steps after the unit's move and pushes (`World::animation_turn`), with the original's hold, loop delay and idle draws; scripted units change animation only in the entries that start one; a shot is released when the swing crosses its release frame. The reload countdown still runs before the actions **[gap]**, since fixed by 17 |
| 16 | Contacts kept in lists, refreshed on tile changes, found in tile order (newest first), walked newest first | found each step, walked in slot order | **ported** (`game::contacts`, save version 60) |
| 17 | Reload counts down after the physics | before the actions | **reordered**: Reloaded sees a reload restarted by a release a tick later |

**Step by step (2026-12-12)** **[sure]**. `EEPhysics::Update` 00546c63 and
`ProcessCommunicationsTick` 005470b0 read again, each step against the port:

| Original, in order | Port |
| --- | --- |
| statistics report on a wall-clock timer (00547365) | the app's (`interface_statistics`) |
| CT: the checksum, of the state before its messages | `won::playing`, `lockstep::Client::apply`: first |
| CT: the counter, the averages, the PT count and the grant | the guest's and server's counters; the loop over the tick's grant |
| CT: `SetRate(1.0f / rate)`, then `SetTimeStep` | `World::set_rate(whole_rate(rate))`, before the messages. Missing until 2026-12-12 in the app and `cargo lan`: a guest kept 50 ms ticks whatever the host sent, and an original host starts at rate 120 |
| CT: every message in queue order | `original_feed::Feed::run`: each input executed on the world (`World::execute_message`, `game::communications`) before the next is read, with or without a grant. Until 2026-12-15 they went into the queue of the coming tick, sorted by player |
| the clock, the integer clock | `Clock::advance`, after the commands |
| the tick's draw into `+0xb0` | `tick_draw` |
| the stop byte `+0xe6`: nothing more | `World::over` (2026-12-12; before, an ended world went on) |
| pending units; the civilization timer | `flush_activations`; `update_civilization_timer` |
| sun, the wind's draw, the weather | `advance_sun`, the second draw (the yaw only turns the models), `environment` |
| path manager; area beat | the route queues; `areas` |
| shift mode (keyboard) | the app's |
| players' upkeep, then the active list back to front | `update_units` |
| effects | the app's, presentation |
| calamities; one computer player; triggers | calamities; `step_with`'s hook, in that order |
| defeat and the end | `judge` |
| added units, replacements, deletions | pending units, `unit_swaps`, `delete_queued` |
| tick costs, `+0xb4`, the autosave request | the app's (`autosave`); no simulation reads the costs |

**Read again (2026-12-14, `port/unitrestore`)** **[sure for what is listed]**. `EEPhysics::Update`
00546c63, `UpdateActiveUnits_00547aad`, `EEPlayer::UpdateUpkeep` 0055c802, the calamity manager
(004a920d) and the tick's end against `World::step_with` and `crate::tick`:

- The world's order above holds; the victory check after the triggers is skipped in a
  cinematic and once there is a result (`World::judge`). The world's result word (`+0x200`),
  which the update reads before and after the triggers, is written only by the update itself
  from `CheckDefeatAndGameEnd_00531913` (no other write in the export), so a trigger's victory
  or defeat (`MarkPlayerOut` 0052e2b7) ends the game through that check in the same tick, as
  the port's does.
- Each player's upkeep runs, player by player, its selection (`+0x276`, `+0x277`), its groups
  (the two at `+0x26f`, `+0x270`, the 20 saved, the active), its herds from the list's back
  (due ones, then a killed herd's units), its two air traffic controls (`FUN_0055c0c5`), its
  alerts (`FUN_0055f4f7`), its upgrade queues and its wonder's healing. **Ported
  2026-12-14**: `crate::tick` runs each player's upkeep whole before the next's
  (`World::upkeep`); before, each step ran for every player before the next step, which a
  scenario's player-owned herd could tell apart from the original by its draws.
- A ground shot's remains take their turn in their place on the active list, by their shot's
  stamp (`crate::remains`, `World::remains_turn`, save version 258); before 2026-12-14 they
  all updated before the list.
- The deletions at the tick's end walk the unit table, not each player's deletion list in
  index order. Every step of a deletion commutes: sight counts, the owner's list, the stamped
  tile and region lists, the sorted unit list.
- In a unit's own turn, the order of its update's steps was fixed on 2026-12-14
  (`notes/units.md` 3.2): transitions first, then the class's update.

Reorders 1, 2, 5, 6, 7, 8 and 9 change outcomes, so checksums of games that run long enough to
reach them move. Change 4 moves every outcome that depends on a draw. Change 15 moves the
generator (two draws each time a unit goes idle, one each idle loop) and the moment damage lands.

### 5.4 The synchronized generator: seeding and draws

**The generator** **[sure]**. `URandom` (`Low-Level Engine.dll`: constructor 100020cc,
`Generate` 10002117, `Generate(lo, hi)` 10002148, `NextInSeries` 10002167,
`URandomIntegers::Generate` 10002196): `state' = (214013·state + 2531011) mod 2^31`, the
constants stored in the object beside the state word. `Generate` returns `state' / 2^31` **in
`ST0`, unstored** (its last instruction is the `fdivp`; corrected 2026-11-27, 7.18): a 31-bit
state over 2^31 is exact at 53 bits. Only a caller that stores it (`fstp dword`) rounds it to
`f32`, where the top 64 states become 1.0. The constructor turns seed 0 into 1. The port has one implementation, `rts_engine::random::Random`,
which `random_map` re-exports for its three map generators.

**Where the seed comes from** **[sure]**. `EEMStartLoading::Execute` (004bee57) stores the
message's `u32` seed (`+0x14`) straight into the state word `EEPhysics + 0x18` (no constructor,
so 0 stays 0) and into the map seed (`DAT_0091977c + 0x54`), so in a random-map game the
synchronized generator and the map generators start from the same integer. The message is
built in two ways: the multiplayer host's start (`StartLoadingGame_0067e1d6`) calls
`srand(TMGetTime())` and sends `rand()` (0 to 32767); the other starts that build it (`FUN_00521f94`,
`EEUIESIEStart::ProcessEvent` 005d77db, `EEUIESPLELoadFile::ProcessEvent` 005d862d,
`FUN_0065c75d`, through the constructor 00522dfc) send `TMGetTime()`, the millisecond clock,
itself **[likely: these are the single-player and scenario starts; the callers' roles are not
all read]**. Every peer executes
the same message, so every peer starts from the same state. A saved game restores the word
(`RTSPhysics::Restore` 005531fc reads `+0x18` from the stream), and so does a scenario: its load
runs after the 0x5d and puts the file's word back over the seed (§7.9). Nothing else writes it that was
found.

The port: `World::new(seed: u32, ..)` stores the seed as the state (`Random::with_state`), as the
message does. The app's random-map games pass the setup's seed, which is also the map's seed;
scenarios, `cargo play`, replays and the simulator's lockstep tests pass a fixed or drawn `u32`
that every peer shares (a replay's header carries it, version 2). The port's saves keep the state
word (`save::VERSION` 49) and its own checksum hashes it. Where the port's seed comes from (a
fixed 1 for scenarios rather than the clock) is the port's choice: any value reproduces the
original once the same value is used.

**How draws become ranges** **[sure]** for the helpers, as read:

| Helper | Conversion | Port |
| --- | --- | --- |
| `URandom::Generate` (and thunks 004446a5, 004f8c9c) | `u = state / 2^31` unstored, compared against a chance (`fcomp dword`: 56 of the exe's 102 call sites) or scaled on the stack by the caller | `World::random_quotient`; `World::random_fraction` where the caller stores it first (`fstp dword`, 11 sites) |
| `FUN_005531a8`, `FUN_004f8c48`, `FUN_0051a9a3`, `Generate(lo, hi)` | `(hi − lo)·u + lo` at 53 bits on the unstored `u`, returned in `ST0` | `World::random_range` (the caller stores), `World::random_range_unrounded` |
| `FUN_005531c2`, `FUN_004f8c62`, `FUN_0063323f` | `round((float)(u·(hi + 1 − lo) + lo))` on the unstored `u`, ties to even, `hi + 1` folded to `hi` | `World::random_integer`, and `World::random_below(n)` as `(0, n − 1)` |
| `URandomIntegers::Generate` | the same without the `f32` store | `Random::integer` (maps) |
| `FUN_0051a9bd` | truncation, `hi + 1` folded | not used by the port |
| `RandomShuffle` (00478f04 → 0047956d) | for each `i` from 1, swap with `FUN_005531c2(0, i)` (`FUN_0042f2cc`) | `selector::shuffle`, the triggers' shuffle |

The port's call sites take the conversion their original uses: Female Citizen, Circle's and
the airport's turn (`u < 0.5`); conversion, the plague's spread, the casters' chance, the
defence's attribute 90, the selector's shares (`u` against a chance); the lava target's angle
and share (`u`, **[likely]**); the attack size and ObstacleDetected (`FUN_005531a8`); the epoch
timer in fractional minutes (`FUN_005531a8`, 0046de8c); the attack timers in whole minutes
and the catch-up in milliseconds (`FUN_005531c2`, 0043dd2f, 00431533); the explorer's tile,
trigger counts, stockpile picks, OR groups and players (`FUN_005531c2`); the aid's 0 or 1
(`NextInSeries / 2^31` rounded, 00474e85). Animation (`notes/animation.md`): Idle's entry
picks the idle pair with `u < 0.5` and starts its hold at `FUN_005531c2(0, loop delay)`; each
finished idle loop and WaitForOpenPosition's entry pick again with `u < 0.5`. **[likely]**: the
replenish timer (attribute 89)
as whole minutes, and the calamity picked by a trigger as `FUN_005531c2(1, 22)`. The
earthquake's cracks and shake are not modelled; their draws are made and discarded.

**The per-tick draws** **[sure]**: section 5.2 steps 2 and 5. The tick's draw is
`(int)ROUND((float)Generate())` into `+0xb0` (0 or 1), read by nothing the port models; the
wind's is `yaw += (2u − 1)·ms·k` on `DAT_00918e78` (`UpdateWindAndSun_00547b6b`), a wind the port
does not model. Both draws are made and discarded, so the sequence matches.

**A made unit's draw** (2026-11-27, `game::factory`, `notes/units.md` 5.1.1): every complex unit
the class factory makes draws once in `Reset` (005ece5a, a bob phase `u · 2π`), as the patrol
points above do. The port now makes this draw, and drops the phase, for trained units,
foundations, a trigger's created units and a calamity's object; before, none drew, so any game
with one of these fell a draw behind the original from it on. This changes the port's checksums
from the first such unit; `cargo battle`'s did not change (its armies are restored, not made).
Made units also take the owner's hit points (`InitializeUnit` 0062113b), not the class's base.
The facing, reload countdown, mana and other fields `units.md` 5.1.1 lists are still the port's.

## 6. Open questions

- What slots 3 and 4 of the communications object test before a checksum is taken.
- What the 0x20 branch of the unit checksum walks.
- A dying unit's hit points, and the exact moment a unit leaves the complex-unit list.
- Whether `EE-AOC.exe` passes other flags (only the base game was read).
- In the tick: `FUN_0051ee75`, `FUN_0055f4f7`.
- Which draws the original makes that the port does not (rules not ported), and the moments
  where the port draws differently (section 5.3, difference 4).
- Ranged combat, untested against the original: none of the four recordings the gate replays
  (neoee-21, -22, -23 and -26) fires a shot, so the three synchronized draws every projectile
  makes (`notes/combat.md` 2.5.3), the missiles' flight and the computer players' crowding
  factor (`game::crowding`) have never met a checksum. A live capture with ranged combat would
  test them: `notes/private/parity-runbook.md` 12 prepares two sessions, a battle under `cargo parity
  host` and a scripted game of orders recorded under `cargo lan won-serve --no-vote`.

## 7. A fidelity harness: the original and the port, tick by tick

A harness for proving fidelity: run the original and the port from the same start on the same
commands and compare `World::original_checksum` with the original's lockstep sum after every
physics tick, so that the first differing tick names the bug. Built up to the live run: the
puppet host (`lockstep::original_host`), the lobby and start messages (`original_lobby`), a
synthetic original client to test them (`original_client`) and `cargo parity host`. It has run
end to end against the synthetic client over UDP; it has not yet run against the original
(§7.7 has the command, `notes/private/parity-runbook.md` the steps on a Windows machine).

### 7.1 Driving the original: the port is the host, the original a client

The four ways to feed the original commands, weighed:

| Way | Control | Intrusion | Verdict |
| --- | --- | --- | --- |
| The port as **host**, the original joined as a client over its own protocol | total: the start message and its seed, every CT's PT count and rate, the checksum and dump flags, every input and its origin slot | none: a command-line switch and UDP | **recommended** |
| The port as a client of an original host | the port's own inputs only; the host chooses PTs per CT, asks for checksums only from CT 40 (`+0x184`, §4.1 of `notes/network_messages.md`), and never sends its own value (it logs it locally, `LogChecksumResponse` lle:10054154) | a UI click to start | a fallback: a mismatch shows only as the host removing us, from CT 40 on |
| The engine's recorder (`NERecordPlayback`) | message playback only, no checksums compared | needs code injected to call the exported `RecordMode`/`PlaybackMode`, which nothing calls (`notes/recorded_games.md` §3) | rejected: no setting reaches it **[sure]**, and the puppet host is already a better recorder |
| Scenario triggers | the few effects triggers have, at trigger timing | none | rejected: too little of the command set |
| Input injection (clicks and keys) | whichever CT a click happens to land in | Accessibility permissions, a visible window | rejected for commands; at most a one-time aid (§7.6 step 2) |

**Why the host role gives everything** **[sure unless marked]**:

- **The original can be started straight into a join, with one click: Back on the WON
  screen** (corrected after the first live run, 2026-11-27).
  `ParseCommandLine_00522a36` (called by the start-up code after `PlayIntroMovies_00538867`,
  once the engine is up) splits the command line into commands on the characters `-` and `/`,
  and each command into tokens on `"` (the separators are static `UString`s, read from the
  binary's `.data`: `notes/network_messages.md` 6.1). `joinbyip` (`CommandLineJoinByIp_0052290d`)
  needs exactly four tokens; **token 1 is the player name and token 3 the address** (constructor
  00402b1e stores its second argument at `+0x10`, its third at `+0x24`; checked in the
  disassembly), so the command line is `-joinbyip "PLAYER" "ADDRESS"` **[sure]**. What it then
  does, in order, read from the disassembly (0052290d..00522a35) **[sure]**:
  1. Deletes any `EEClient` in `DAT_0091984c`, builds a new one and calls its vtable `+0x34`,
     which is the import `NESynchronousClient::StartThreads` (vtable 008283c4, IAT 00823428).
  2. Pushes form 0xc, which is the **main screen**, not a multiplayer form.
  3. Builds the main screen's **Multiplayer button event** (vtable 0082c74c, whose slot 1 is
     `EEUIEMSEMultiPlayer::ProcessEvent` 005d1653) and fires it on form 0xc. That handler asks
     `FUN_0067f2a5(0)`, which returns 1 for an argument of 0 whatever the state, so it always
     takes the WON branch: `FUN_0067dcef` queues an `EEALobbyAction` (`QueueLobbyAction_0067dcfb`)
     whose function is 0067dd3f, the WON lobby's entry (Ghidra did not make it a function).
  4. Only then queues `EEAJoinOrHostAGame(2, name, address)` on the same queue
     (`QueueMessage_0066192f` with ECX = `DAT_0091977c`, the interface's action queue).
  5. Returns 1, and `ParseCommandLine` treats 1 as "show the default screen" (the test at
     00522c12): it deletes that `EEClient` again, builds another, starts its threads and pushes
     form 0xc a second time. Harmless: the join action uses whichever client is current.

  `EEUserInterface::ProcessActions` (006608d7) runs queued actions in order, on the interface
  thread, under the interface lock and the world write lock. The lobby action comes first, and
  0067dd3f runs the WON lobby **modally**: it builds `WONAPICoreEx` (006de050), shows the lobby
  window (`EELobbyShow` 0067dfc6), then `0067e140` loops on `0074da20`, which runs the lobby
  window's own message loop (00719870) until something calls `0074dab0(result)` **[sure]**. So
  the join action **cannot run while the WON screen is up**: that is the "multiplayer menu" the
  first live run sat on, and the one UDP socket it held, 0.0.0.0:33336 (`LobbyPort` from
  `WONLobby.cfg`), is the WON lobby's, not the game's **[likely: the bind site was not traced]**.
  Nothing was sent because the `EEClient` had not been asked to connect yet.

  The lobby returns 0 from exactly one place, `WONAPI::InitLogic`'s command handler 007cad60
  for command `0x30d46`, which the screen's setup (part-073, around `FUN_0077f5c0`) binds to the
  control named `LoginScreenBack`: **the Back button of the first WON screen** **[sure]**.
  Result 0 takes `0067e140` to `FUN_0067c58f` (`EELobbyClose`, destroy the lobby's resources)
  and out; `ProcessActions` then pops the join action in the same pass. (Result 3 comes after a
  yes/no box at 007c6599 and quits the game through 004cb67a; results 1 and 2 come from the WON
  room's start, 007dac40, and lead to the WON game paths **[likely]**.)

  The join action (`EEAJoinOrHostAGame::Execute` 00402bb8, kind 2) then **[sure]**: checks the
  name with `EEIsValidName` (a refusal shows string 0x2714 in a message box, so a silent stall is
  not this); asks the current client's vtable `+0x10` (004b129f, returns 0) and keeps it; resets
  the game options; calls `SearchForGame(false)` (vtable `+0x1c`, IAT 00823430); and calls
  `NESynchronousClient::Connect(address, "EEService", "")` (lle 10052573), the direct-address
  path of `notes/network_transport.md` §6: UDP from an ephemeral port to ADDRESS:33334,
  `ClientConnectionRequest` 0x22 in the §2 cipher, resent after 10 s and then every 5 s. On
  success it pushes form 0x1a (the game's own lobby). If `Connect` fails (the address does not
  resolve, tcp:10001872 error 9; or a TCP-protocol search left records none of which match,
  error 3) **nothing is shown**: `Execute` just returns, and the main screen stays.

  So `cargo parity host` listens on the right ports already. **On the PC: after the intro, press
  Back on the WON screen**; the join goes out at once. Do not click LAN or Internet there: those
  are the WON paths (§3a, §3b), which the harness does not speak. Whether a key (Escape) also
  triggers `LoginScreenBack` is **[gap]**; automating the start needs either that or a click.
  (`loadgame` starts a one-player game, whose `+0x2e` is false, so it never checksums; it is not
  useful here.)
- **The host decides when a client checksums** **[sure]**. The client's test in
  `ProcessCommunicationsTick_005470b0` is the CT's generate byte and its own communications
  object (slot 4 "is the host", or slot 3 "is a client" with byte `+0xe0` clear, which only a lost
  connection sets); the CT-40 start, the period and the "more than one player" condition are all
  host-side (`SendCommunicationsTick` lle:10054ab8). A host that sets the byte on **every** game
  CT gets a 0x32 for every one (`notes/network_messages.md` 6.5), within the client's rate limit
  of about ten messages a second **[likely]**.
- **The host decides the grain.** A CT carrying **one PT** makes each 0x32 the checksum after
  exactly one more physics tick: tick-by-tick comparison at the cost of one round trip per tick.
  Coarser grants (say 20 PTs) run faster and are bisected afterwards (§7.5).
- **The host decides the tick length** **[sure]**. A PT lasts `1000 · speed / n` game ms, where
  `n` is the whole ticks per second `SetRate(1.0f / rate)` derives from the CT's rate byte
  (sometimes `rate − 1`; `notes/network_messages.md` 6.4). The harness sends **speed setting 0**
  (speed 1.0) in the game options and **rate 20**, which give exactly 50.0 ms, the port's tick.
  At the default setting (1.5) no rate byte gives 50 ms.
- **But a scenario brings its own speed** **[sure]**: a loaded file's world chunk replaces the
  lobby's speed (`notes/world.md` 6.5), so "the basics" runs at 1.5 whatever the 0xa9 says, and
  at rate 20 its PTs are 75 ms (passes every 7 ticks). The port follows the step now
  (`crate::speed`). **What the harness must do** so both sides take the same step:
  1. At the load, nothing for the speed or the area beat: `game::original::load` sets the
     world's speed from the same world chunk the original reads and the area effects' beat
     accumulator from the physics chunk's `+0x9c` (`World::speed()`, `World::area_beat()`;
     log the speed beside the rate).
  2. **Per communications tick**, in this order:
     1. `world.set_rate(rts_engine::time::whole_rate(rate_byte))` with the CT's rate byte,
        before its commands (`RTSPhysics::SetRate` 00553663 runs as the CT is taken). The
        world starts at `Step::STANDARD` (rate 20), so a harness that keeps 20 may skip it.
     2. The CT's game messages, as now, through `lockstep::original_orders::Selections` into
        `world.submit(Command { tick: world.tick(), .. })`, in the CT's order. A keypad speed
        change is message 0x5f (`f32` at byte 5) and decodes to `Action::GameSpeed`, which the
        world applies among that tick's commands: never call `set_speed` for it.
     3. Each physics tick the CT grants: `world.step_with(..)` with the triggers' `step` inside,
        as today. Start Cinematic and the end of a cinematic change the speed themselves
        (`Triggers::step` calls `World::set_speed`).
     4. The checksum after each, as today.
  3. Never assume 50 ms: every millisecond figure the harness prints or compares comes from
     `world.time_step()` and `world.now_milliseconds()` (the original's `+0xd0`), not
     `tick · 50`.
  4. A port save carries the rate, speed, clock and area beat (`save::VERSION` 97).
- **The host decides what executes.** The client's own messages (camera, statistics reports on a
  wall-clock timer, `FUN_00547365`; shift mode; civilization timers) reach the host in 0x27 and
  run only if the host puts them in a CT. The harness drops them all, so nothing wall-clock
  enters the original's simulation, and puts its commands in, each with the origin slot of the
  player it acts for (the client trusts a CT's contents) **[likely]**. The message counter
  (`DAT_00919b68`) is then known exactly: the inputs addressed to everyone the harness sent.
- **No version check stands in the way.** The host compares the version string and content
  checksum (`notes/network_transport.md` §6); as the host, the harness accepts whatever the
  original sends.

### 7.2 Reading the original's checksum

- **Over the network (the main path)** **[sure]**: each 0x32 carries `u32` the client's CT counter
  (its `+0x10`, taken before the increment) and `u32` the checksum, sent as its own datagram to the
  host. With the generate byte on every CT and one PT per CT, there is one value per PT. The
  value covers the state after the previous CT's PTs and before this CT's messages (§5.1), so
  the port computes it at the same place: at the top of the turn, before the commands.
  Pre-game CTs (PT count 0xff) do advance the client's counter, by one each, from the CT number
  its 0x23 announced **[sure]**; the puppet numbers every CT consecutively from there and keeps
  one outstanding at a time, so a 0x32's first word is the number of the CT it answers.
- **The out-of-sync dump (the fine probe)** **[sure]**: the dump byte on a CT makes the client
  write `OOS <date>.log` in its working directory (the game folder under Wine) instead of sending
  a 0x32 for that CT (§3). Nothing in the client reacts to the dump beyond `ESEndRecording`
  rotating the error log, so play can go on **[likely]**.
- **From memory** **[gap, not recommended]**: the last value sits in `DAT_00919b6c`, but it is
  only written on CTs that ask for a checksum, which the network path already returns. Under
  Wine on Apple Silicon the game is an x86 process under Rosetta: `winedbg --gdb` hung on the
  graphics start earlier, and macOS debuggers attach poorly to translated processes. Nothing the
  network path lacks would justify it.

### 7.3 Running without a window

- **On the user's Mac a window is unavoidable** **[likely]**. The display plugins must find a
  DirectDraw driver with `DDCAPS_3D` and a device with `D3DDEVCAPS_HWRASTERIZATION`
  (`notes/private/running_the_original.md`), and there is no software rasterizer to fall back on
  (`Default.dll` is a map plugin). Wine's null graphics driver (`Graphics=null`) or
  `renderer=no3d` would remove the 3D device, so the plugins would be refused and the game would
  fault in `GetRasterizer` **[likely, untested]**. There is no Xvfb for the macOS driver; a
  Linux machine with Xvfb and `winex11` would do it but is not at hand.
- **On the mini, nobody sees it** **[sure for what is there]**: checked read-only over ssh on
  2026-11-26, the mini (macOS 27.2.1, arm64) has `Wine Stable.app`, the game in `~/ee-original`
  (with `redist`, `WONLobby.cfg`, `ee.exe` linked to `Empire Earth.exe`, and a `run1.log` from an
  earlier run), and the prefix `~/.wine-ee11` with the 800x600 virtual desktop set. The
  mini's user holds the console session, so a game launched over ssh can reach the
  WindowServer **[likely; if not, `launchctl asuser`]**, drawing into a display no one watches.
  The harness then runs on the user's Mac and talks UDP to the mini over Tailscale, or runs on
  the mini itself with `xtask` (a copy is already in `~/ee-original`).
- Sound can stay on (the `redist` folder is there); music is off in the registry already.

### 7.4 The same start in both

- **A scenario, not a random map, first.** The port's random-map generator is ported stage by
  stage (`notes/random_maps.md`), so a random start would mix map differences into the tick
  comparison. A scenario both load from the same file isolates the simulation. The file goes in
  `Data\Scenarios` on the mini so no file transfer (TCP 33335) is needed **[likely: the client
  looks it up by the name in the game options]**.
- **The seed** **[sure]**: `EEMStartLoading` (0x5d) carries the `u32` that becomes the
  synchronized generator's state on every peer (§5.4); the harness sends it and passes the same
  value to `World::new`.
- **The players**: the original client in one slot, the harness's player in another, every
  slot's civilization and colour fixed by the options the host sends. Computer players come
  later: they think on the clock through `ThinkNextComputerPlayer_0042f395` and act without
  messages, so they add the whole AI to the comparison; the first runs keep them out.
- **The start sequence** is read from the code (`notes/network_messages.md` 6.2, with every
  field in 6.3) **[sure unless marked there]**: 0x23 (a datagram), then inside pre-game CTs the
  options (0xa9), sixteen lobby blocks (0x5b), the new block again and a 0x23 with result 0; then
  0x5d (seed), the client's 0x5e, every human's network slot (0x6a) and 0x97, the client's 0x98,
  and 0x2d inside a CT. `AddPlayer` (0x20) is never sent. The puppet sends the host as block 0
  and the client as block 1, both human, the others closed.
- **The start's draw** **[sure]**: the client's handler of a 0x2d inside a CT draws once from the
  synchronized generator (`FUN_005531c2(0, 0x7fffffff)`) after loading. The port seeds its world
  one step past the seed and refuses to run if loading drew (`cargo parity` checks it).
- **Still open for a scenario start** **[gap]**: how lobby blocks map onto the scenario's
  players, whether the scenario's other slots run computer players in the original (the port
  runs none, only the triggers), whether the client's loading waits for the file the original
  host would push over TCP 33335 (the puppet accepts the connection and sends nothing, so the
  file must already be in `Data\Scenarios`), and whether the message count (`DAT_00919b68`)
  counts the pre-game CTs' inputs (they run on the receive thread, not in
  `ProcessCommunicationsTick`, so the harness assumes it does not and passes 0). A constant
  difference at tick 0 points at the last; one capture of two originals would settle all four.

### 7.5 What a mismatch localises, and the finer probes

With one PT per CT, the first differing 0x32 names the **physics tick** after which the states
part. The sum cannot say which term moved: the current PT and the message count are equal by
construction, so the difference is in the units' `hp + tile_y + tile_x` or in the generator's
state, and compensating changes cancel (§2). Hence the probes, in order of cost:

1. **Bisect by re-running** **[likely]**: the original's simulation depends only on the CT
   stream once the client's own messages are dropped (§7.1), so a run is repeatable. A coarse
   run (many PTs per CT) finds the failing CT; a second run grants one PT per CT up to it.
   Repeatability is itself the harness's first test: two runs of the original must give the
   same 0x32 stream.
2. **The dump at the failing tick**, and at the tick before: per player the selection and the
   active groups, the air traffic controls, the path manager, then **every complex unit's
   labelled fields** (`EEComplexUnit::DumpOOSInformation` 005eb579: owner, object type, tile,
   hit points, action, goals, physics state, queued-for-delete, ammunition, animation,
   velocities, build queues, collision state, crew hit points, frame, flight time, projectile
   start, rotting timer and more; the lines are not gated by the flags as far as read), and the
   trailer with the generator's state, the current PT and the message count (§3). A port-side
   writer of the same lines, keyed by unit id, turns the two dumps into a diff that names the
   unit and the field.
3. **The generator alone**: the dump's trailer gives the original's state; comparing it first
   separates "a draw differs" (difference 4 of §5.3) from "a unit differs".
4. Bits the CT never sets (positions as floats under bit 2, tiles and visibility under bit 4,
   calamities under 0x10) are reachable only by calling `WriteOutOfSyncDump_00545ebf` with
   other flags, which needs injected code; the dump's lines already print most of them, so this
   is not planned.

### 7.6 The plan

Status: steps 3 and 4 are built, with the encode and decode of every message in the sequence
(`original_engine`, `original_lobby`, `original_game` sizes) and round-trip tests; the comparison
of step 5 reports the first differing tick, and `--dump-at` asks for the dump of step 6's probe
(bisection and the port's dump writer wait on a live run).
Step 2's capture is replaced by the reading of `notes/network_messages.md` 6, and step 1 by
§7.7.

| # | Piece | Exists | Missing | Effort |
| --- | --- | --- | --- | --- |
| 1 | Launch, stop and collect on the mini | Wine, the game and the prefix on the mini; `cargo` and `xtask` there | an `xtask` subcommand that runs `wine ee.exe joinbyip ...` over ssh, kills the wineserver, and fetches `OOS *.log`; the command-line separator (one run with `+loaddll` and a capture) | half a day |
| 2 | The start sequence, captured | the cipher and engine messages (`lockstep::original`, `original_engine`); `tcpdump` worked before (`notes/network_transport.md` §3a) | one capture of an original host and client on the mini (two prefixes) through a game start, decrypted and laid out; the meanings of 0x5b and 0xa9 | one to two days |
| 3 | A puppet host | 0x22/0x23 admission (`original_join`), 0x26/0x27/0x32 encoding (`original_engine`), game message sizes (`original_game`), the port's actions as the original's messages (`original_encode`, select then order) | a host state machine in `lockstep` (admit, the start sequence of step 2, then CTs with a chosen PT count, rate, generate and dump bytes, acknowledgement by 0x27, resend of an unacknowledged CT), and the UDP edge in `xtask` (`cargo parity`) | three to five days |
| 4 | The port in step | `World::original_checksum` and `OriginalCounters`; the lockstep client applies a turn's commands at its first tick | a driver that steps the port one PT per CT, computes the checksum before each CT's commands, counts the messages it sent addressed to everyone, and records both streams; encoding of training and building (tech ids) in `original_encode` | one to two days |
| 5 | The comparison and bisection | | the report: the first differing tick, the re-run with one PT per CT and the dump byte at the tick and the one before | one day |
| 6 | The port's dump | the port's unit fields; the dump's labels in the code (005eb579, 00545ebf) | a writer of the same lines from the port's state, and a field-by-field diff of the two files | two to three days |
| 7 | Widen | | random maps (the map seed is the same 0x5d word), computer players, more command kinds; the same harness as a regression run over a set of scenarios | ongoing |

The first three steps: (1) on the mini, launch the original with `joinbyip` against a listening
UDP socket and confirm a 0x22 arrives, which settles the command-line syntax and the
ssh-to-WindowServer question; (2) capture one original-to-original game start and decode it, which
settles the start sequence; (3) build the puppet host far enough to start a game on a small
scenario with no commands and read 0x32 for every tick, which already compares the loaded
units, the per-tick draws and the tick count.

### 7.7 Running it

`cargo parity host SCENARIO [TICKS]` (`tools/xtask/src/parity_command.rs`) binds UDP 33334 and
TCP 33335, waits for a client, runs the sequence with seed 12345, grants one physics tick per CT
(at most one CT every 110 ms, under the client's rate limit), and after each tick compares the
client's 0x32 with `World::original_checksum` of the port's world on the same scenario, stepped
with its triggers. It prints the first mismatching tick and stops, or `N ticks agree`.

- **At a mismatch** (`tools/xtask/src/parity_report.rs`) it prints both checksums and their
  difference, the port's terms (units, current PT, generator, messages), whether some count of
  draws from the previous tick's generator state explains the difference alone (`the original
  drew N times in tick T, the port M`) or a unit's term must differ, the port's units that
  changed in that tick, and a hint to re-run with `--dump-at T` and `--dump-at T-1`.
- **`--dump-at TICK`** sets the dump byte on the communications tick that reports the state
  after TICK, so the original writes its `OOS <date>.log` instead of that checksum; the harness
  logs every port unit at the same tick beside it.
- **The log** (`game/parity/host-SECONDS.log` unless `--log PATH`): every console line, then per
  tick both checksums and the port's terms, and the port's full unit listing at a mismatch.
- **`--address IP`** is the address the host announces as its own (its 0x6a); by default the
  machine's address on its default route, which it prints with the original's command line.
- **`cargo parity dry-run SCENARIO [TICKS]`** binds the same ports and runs the host against the
  synthetic client in a thread over loopback (`tools/xtask/src/parity_dry_run.rs`);
  `--wrong-from T` makes the client's checksum one too many from tick T, `--draw-from T` its
  generator one draw ahead, to show what each mismatch prints. Its tests run the dry run on an
  ephemeral port: it agrees for 40 ticks, names tick 17 for a client wrong from 17 and finds no
  draw count to explain it, tells a client one draw ahead from 9 by its draw count, and with a
  dump asked at tick 5 compares the other 11 ticks.
- **On Windows**, `xtask` builds for `x86_64-pc-windows-msvc` (checked with `cargo check` from
  macOS; linking needs the MSVC tools there). `notes/private/parity-runbook.md` is the step by step.

**The first live run, for the user's approval** (not yet run). The scenario must be in the
original's `Data\Scenarios` under the same file name (the mini's is empty), and must load without
drawing from the generator. A flat map from `cargo scenario new` is the smallest start. On the
Mac, from the repository root:

    cargo scenario new game/parity.scn 64 0
    scp game/parity.scn USER@MINI:ee-original/Data/Scenarios/parity.scn
    cargo parity host game/parity.scn 200

Then, in a second terminal on the Mac, start the original on the mini joining it (the address is
the Mac's Tailscale address; a batch file carries the quotes, because Wine re-quotes an argument
that contains `"` and the game would see the backslashes):

    MAC=$(tailscale ip -4 | head -1)
    ssh USER@MINI "cd ~/ee-original && printf 'ee.exe -joinbyip \"Probe\" \"$MAC\"\r\n' > parity-join.bat && WINEPREFIX=\$HOME/.wine-ee11 nohup \"\$HOME/Applications/Wine Stable.app/Contents/Resources/wine/bin/wine\" cmd /c parity-join.bat > parity-run.log 2>&1 &"

To stop it afterwards:

    ssh USER@MINI 'WINEPREFIX=$HOME/.wine-ee11 "$HOME/Applications/Wine Stable.app/Contents/Resources/wine/bin/wineserver" -k'

What to expect, and what each failure means: the host prints `… joined` on the 0x22 (if not,
the command line or the ssh-to-WindowServer question of §7.3; macOS may also ask to let `xtask`
accept connections), `the client loaded the scenario` on the 0x5e (if not, the file name, the
transfer gap or the block mapping of §7.4), `the game started` when the 0x2d's CT is
acknowledged, then one comparison per tick. A dump at the failing tick (`Puppet::request_dump`)
writes `OOS <date>.log` in `~/ee-original` for §7.5's probes.

### 7.8 After the join: what the original reads, checked against the harness (2026-11-27)

The first live runs on the user's PC (base game 1.13) joined (`-joinbyip`, then Tab and Enter
on the WON screen) and then failed: run 10 heard nothing from the client for 90 s after its
0x22; run 12's original vanished about 12 s after the join with no dialog (an access violation
in `ntdll.dll`, offset 0x68f56, usually heap corruption). Neither log recorded what was sent,
so the harness now traces every datagram (`tools/xtask/src/parity_trace.rs`, always on): time,
direction, peer, cipher key, length, a reading (kind, routing, a tick's number, PT count, rate
and flags, and each packed input with the size the original's reader gives it) and the
plaintext in hex; every chunk a transfer connection sends, and its closing; and the puppet's
events. Each message the harness sends was then read against the original's importer:

- **Framing and sizes match** **[sure]**. 0x23 (`NEMClientConnectionRequestResponse`
  export 1004d983, import 1004da3f): `i32` result, `u8` block (`+0x28`), `u8` slot (`+0x29`),
  `u32` CT, string; `ExportSize` = string + 14. 0x26 (export 1004e0a0, import 1004e170): `u32`
  number, PTs (`+0x21`), rate (`+0x20`), generate, dump, then `NEMPlayerInput::ImportMessage`
  (1004e01c): a `u8` count and whole messages advanced by each one's `ExportSize`. 0xa9 (export
  004b64ee, import 004b66d9) field for field as `original_lobby` writes it. 0x5b (export
  004bac63, import 004badbc, constructor 004c51b3): index, type, saved type, name, `+0x1c`,
  colour, team, `+0x2c`, then the bytes the receiver stores at block `+0x35`, `+0x34` (which it
  recomputes as "mine", 004b0cbe) and `+0x36`. Strings (`UWideString` export 10080eff, import
  10081146): `u32` strlen + 2, the bytes, two zeros; the importer copies `count` bytes into a
  buffer it grows to `count` first, so a count the harness writes cannot overrun it. No field the
  harness sends is copied without a bound that the field itself sets.
- **The client's checks on a 0x5b** **[sure]**: applied only when the sender's slot (header
  byte 3) is not the client's own (004b0cbe); the index selects one of the 16 blocks.
- **The file transfer** **[sure]**: on a 0x23 whose slot is not 0xff the client connects TCP
  33335 (`ConnectForXfer`, `ProcessMessage` lle:10052b68) and its receive thread waits on it
  beside the UDP socket (lle:10052d3f). It sends nothing on it; it only reads 0x409-byte
  `NEMXferMessage` frames: kind 0 opens a file (`EEClient` slot 9, 004b0015: by extension into
  `data\Saved Games\`, `data\Scenarios\` or `data\Campaigns\`; a local file whose header value
  matches is kept and the client answers `XferStatus` 3 at once), 1 is data, 2 closes, 3 aborts.
  The original host sends the scenario with `XferFileToClient` (004c26ff) right after the join's
  0x23 result 0. A connection held silent costs the client nothing: no timer runs on it.
  **[likely]** loading does not wait for it when the file is already in `Data\Scenarios`.
- **0x6a was wrong** **[sure]**, fixed: its byte 5 is a world player number, not a lobby block.
  The sender (004c483a, disassembly 004c48a6..004c4a12, constructor 004c523d) walks players 1 to
  `DAT_009183cc − 1` and the receiver indexes `DAT_00918374` with it (004b0cbe); player 0 is
  nature. The harness sent 0 for the host. It now sends the client's own player from its 0x5e
  (byte 6, the player's `+0x45c`) and the other human for the host **[likely: which scenario
  player the host's block becomes is a gap]**. A bad index was guarded by a null test, so this
  was not the crash.
- **The start came at once** **[likely the crash]**, fixed: the harness sent 0x5d about 0.3 s
  after the join, while the client was still building its lobby screen (form 0x1a, pushed on the
  0x23 result 1 by `EEClient::HandleMessage` 004b0580, then fed by the 0x437, 0x436 and 0x438
  posts of the options, blocks and join-complete). An original host waits there for its player
  to press Start. The puppet now waits `Config::lobby_ms` (5 s in `cargo parity`) after the join
  is acknowledged before it starts loading, sending keep-alive ticks meanwhile.
- **Live run 13, traced** **[sure]** (`game/parity/live-13.log`): the client's 0x22 carries
  version `v2.00.6345` (not "1.13"). The harness answered with 0x23 result 1 and then CT #1 (511
  bytes: 0xa9, the 16 blocks, the new block again, the 0x23 result 0). **The client never
  acknowledged CT #1**: no 0x27 came, and the transfer connection it had opened was reset 1.8 s
  after the join, which is the process dying. Run 10 was the same (silence for 90 s). So the
  crash happens on the client's network thread while it handles the 0x23 or CT #1, before
  anything the harness sends later (the start, the 0x6a) matters.
- **Why: a `-joinbyip` join runs in WON mode, with the WON lobby gone** **[likely]**.
  `EEAJoinOrHostAGame::Execute` (00402bb8, at 00402dfe) sets `DAT_00918c24` = 1 before it
  connects, the flag `FUN_0067f2a5(1)` reads as "this game comes from the WON lobby". On the
  0x23 result 1, `EEClient::HandleMessage` (004b0580) then skips form 0x1a and instead calls
  `PostUserEvent_0067c6a0(1)`, which posts a `WONAPI::UserEvent` (`FUN_007198f0`) to the lobby
  object in `DAT_009441b8` whenever that pointer is non-zero (`FUN_0074c510`). That pointer is
  written in one place (part-065, the lobby window's setup) and never cleared, while the Back
  button that let the join run closed the lobby (`EELobbyClose` `FUN_0067c58f`). An event
  posted into the freed lobby is a use-after-free on the heap, the `ntdll` fault the event log
  shows. The harness cannot avoid it: the 0x23 result 1 is what admits the client
  (`ProcessMessage` lle:10052b68 resets its CT counter only then). **So `-joinbyip` with Back
  cannot work in 1.13**; the original must join through the live WON LAN lobby (`cargo parity
  host --won GAME`, `notes/network_transport.md` §3a), which is also how players join.
- **NeoEE through the WON LAN lobby (`neoee-1.log`)** **[sure for the trace, likely for the
  cause]**: NeoEE (v2.00.3750) joined "Port" from its LAN list, got Start, sent 0x22, and
  acknowledged every CT, the 0x5d's included, but sent no input on any 0x27 (no 0x94, no 0x5e:
  both ride the client's 0x27 through `ProcessLocalUserInput`, vtable `+0x18`; 0x94 only when
  the client's `+0xb` byte exceeds 1, `AdvanceLoadingProgress_006620a1`). It showed a waiting
  dialog with "Leave Game" until "disconnected". That dialog is the WON room's connecting
  dialog (`EELobbyConnectDialog::Run` 0067748c, modal, done on result 0x186a1 when every human
  row is connected, no timer of its own): on the 0x23 result 1 the client posts
  `PostUserEvent_0067c6a0(1)`, which sends 0x68 (slot, connected) to the host over the lobby's
  TCP connection (`EELobbyGame::SendConnectStatus` 00679e10); the host relays it as 0x69
  (`HandleConnectStatus` 00679d3d, `BroadcastConnectStatus` 00679da7), which marks the row
  (`SetConnected` 006776b5). The interface thread runs that modal loop, so the 0x407 that
  starts loading waits behind it. The port's WON host returned from `won_command::host` half a
  second after Start, closing the lobby connections (hence "disconnected"), and `LanHost` passed
  `dialog: false`, so it would not have relayed a 0x68 anyway. Fixed: the lobby is served on a
  thread after Start, and a started `LanHost` relays 0x68.
- **WON mode on the host side** **[sure]**: with the flag set, the original host skips the name
  checks, sets the joining block's `+0x35` to 1 (sent first of the 0x5b's three bytes; the
  harness now sends 1) and sends **no file transfer** (`XferFileToClient` is guarded by
  `FUN_0067f2a5(1) == 0`, 004c26ff), so the scenario must be in `Data\Scenarios` on the PC.
- **NeoEE past the dialog (`neoee-2.log`)** **[sure for the trace; likely for the cause]**:
  with the lobby served after Start, NeoEE left its connecting dialog and showed its loading
  screen for the first time; 1.8 s after the 0x5d it said "The save game isn't valid" and sent
  0x24 with is-exiting 1 (`SetUpGameFromFile_004ceb70`: a failed `CreateGame` calls
  `EEExitGame` and shows the message). The game type was right (the 0xa9 carries the game's
  numbering, 1 = scenario; only the room's option 0 is swapped, `EELobbyFillGameOptions`
  0067d925). The file was the fault: `cargo scenario new` writes a header the original does not
  (an original header carries the players' summary string after the description; ours does
  not) and leaves out the other chunks, so the scenario header check that saved games share
  rejects it. Live runs now use a scenario the original wrote (`game/parity-basics.scn`, the
  Learning Campaign's "the basics", which the port loads without a draw), copied into the
  client's `Data\Scenarios`. The harness now stops when the client sends 0x24.
- **Only one human block** **[sure]** (neoee-3 and neoee-4 crashed in `CreateGame` 0052599b at
  `+0x67b`, VA 00526016): the walk at 00525fe1..00526016 visits the 16 blocks and, for each of
  kind 1 or 2, takes the next world player after the previous human's, skipping players whose
  state block has `+0x36` set (1 on a free block, cleared on an occupied one, 0067d57f), then
  calls `players[n]`'s vtable `+0x74` (game state `+0x484`). Nothing compares the count with
  the scenario's players. The harness sent two human blocks (the puppet host's and the
  client's), so the second human needed a player 2, which a one-player scenario lacks: a null
  pointer. The puppet host now plays no player: block 0 is closed, the client's block is the
  only human (`+0x35` 1, `+0x36` 0), 0x5d says one human, and no 0x6a goes out for the host.
- **neoee-5: in the game** **[sure]**: NeoEE joined "Port", loaded `parity-basics.scn`
  (0x94 progress, 0x5e), entered the game (0x98, the 0x2d tick acknowledged), and answered the
  first checksum: tick 0, original 0x1d6154eb, port 0x1da067e0. The start differs; the
  harness's reading is that if the units agree the original's generator holds 0x1d611f23 where
  the port's holds 0x1da03218 (§7.4's open questions: draws while loading, computer players).
- **The scenario itself** **[gap]**: `game/parity.scn` comes from `cargo scenario new`, which
  writes only the header, map and players chunks (`scenario::blank`); whether the original loads
  a file without the camera, trigger and world chunks is untested, and a loader that assumes them
  would fail during loading, seconds after the 0x5d. If the trace shows the 0x5d acknowledged and
  then silence, try a scenario the original wrote (a campaign scenario copied into
  `Data\Scenarios` on both sides).

### 7.9 Tick 0 against NeoEE's out-of-sync dump (neoee-5, neoee-6, 2026-11-27)

neoee-6 ran with `--dump-at 0`; NeoEE wrote its dump of the loaded state
(`game/saves/neoee-live/neoee-6-oos-tick0.log`). It names every term of the tick-0 checksum
0x1d6154eb, and all three of the harness's assumptions about the start were wrong:

- **The generator comes from the scenario file, not the 0x5d seed** **[sure]**. The dump's
  generator is 492903672 = 0x1d611cf8, which is the scenario's own multiplayer-chunk word
  (`RTSPhysics+0x18`, 0x455ae566 in `parity-basics.scn`) advanced by exactly 42 draws. The seed
  12345 is far from it. `EEMStartLoading::Execute` (004bee57) does store the seed in `+0x18`,
  but loading runs after it (`PostStartLoading`), and `RTSPhysics::Restore` (005531fc) then
  overwrites the word with the file's. So the reading that the start message's seed replaces a scenario's word holds
  only for a game with no file to load (a random map). neoee-5's autosave, taken after NeoEE took over as
  host, is 57 draws past the same word. The harness now seeds the port from the file's word
  (`parity_command::scenario_physics`), and its synthetic client does the same.
- **The current PT is the file's** **[sure]**. The dump reads "Current PT 45": the scenario's
  `EEPhysics+0x80` (the editor's count), restored and counted on from, not reset to 0. The port
  adds it as `OriginalCounters::physics_ticks_loaded`.
- **Messages executed: 0** **[sure]**, as the harness assumed.
- **Four more complex units: a town's patrol points** **[sure for the units, likely for the
  cause]**. The dump lists 27 complex units, the file's 23 plus four of object 223
  (`PathPoint`), owner 2, id 0xffffffff, 1 hit point, on tiles (64,61), (64,55), (68,63) and
  (70,61). Their terms (126 + 120 + 132 + 132) are exactly the 510 by which the original's
  units exceed the port's 0x35c8; every other unit's hit points and tile agree. These are a
  town's patrol group (§5.4 of `notes/actions.md`): at game start
  `EEUserInterface::RestartLoadedGame_0065f4c6` runs every player's `RegisterTowns` and
  `AssignTowns`, and a town with more than one building builds a group
  (`EETown::BuildPatrolGroup_004a6817`, through `AddBuildingToTowns_00554f11`), whose points
  are PathPoint units made through the object factory (`EEPPatrolGroup::CreatePoint_00552947`,
  synced to the town's tiles by `SyncToTiles_00552c98`). The port did not make them then; it
  does now (0055c7c0, `game::start`, 7.10), and keeps them up in play (`game::town_patrols`).
- **41 draws before the start's** (open here, found in 7.10). 42 draws separate the file's word from tick 0. One
  is the 0x2d handler's. The other 41 happen during the game start: the patrol points'
  creation, `RestartLoadedGame`'s per-player AI restart (player slot 0x90, or the AI's 0xdc),
  and `EEWorld::RestartUnits` (0052d9e8), which calls slot 3 of every complex unit
  **[likely: a restart that re-enters Idle, two draws for each unit that idles, §animation]**.
  A guess that fits the count is two draws each for the 13 idle units, the 4 points and the 3
  other complex units, plus one for the moving unit 0x0200001e. It is not checked.

So tick 0 cannot agree until the port runs the game start as `RestartLoadedGame` does:
towns with their patrol points, and the restart's draws in the original's order. Running again
would only show the same gap. neoee-6 also showed tick 1: original 0x31e36c5d.

`cargo parity host --hold SECONDS` keeps the client connected and still after the comparison
stops (`Puppet::hold`: game ticks that grant no physics tick, one a second), so the original
does not take over as host after its 25 s of silence. NeoEE's in-game menu offers no Save Game
in multiplayer, so the dump, not a save, is the evidence.

### 7.10 The loaded game's start: where the 42 draws are (2026-11-27)

(Corrected 2026-12-23: `EESELoadThread` is the scenario editor's load thread, so
`RestartLoadedGame` runs only on the editor's way into play. A game started on a scenario or a
save does the towns and the computer players in its load and `SetUpGame` 0052e7c8, and gathers
no herds: step 2 below never runs there.)

The loader posts message 0x415 when a file is in (`EESELoadThread`'s dispatch 00562f24, the
only caller of the poster 00661e33), and the interface thread runs
`EEUserInterface::RestartLoadedGame_0065f4c6` **[sure]**. So its draws fall after the file's
generator word is restored and before the 0x2d's draw. In order:

1. `EEAIContinentManager::ResetForNewMap_00426a47` and `AnalyzeMap_00427d42`: no draw
   **[likely: 444 functions reached directly, none draws]**.
2. Player 0's herds (`RegisterHerds` 00556d0d, `AssignHerds` 005560c3): none here. They can
   draw (`FUN_0049c882`, `FUN_00554bfd`), but only for animals `dbanimals` lists, and this
   scenario's gaia has only fish (object 315) **[likely]**.
3. Each player's towns (`RegisterTowns` 00556d6e, `AssignTowns` 0055618a): **12 draws** for
   player 2's four patrol points, 3 each **[sure for the three, likely for the count]**: a
   facing (`EEComplexUnit::Reset` 005ece5a, `u · 2π`), then Idle's entry (0061ad41): the idle
   pair and the hold. Towns are not in the file; the post-load pass (player slot 8, 0055a091)
   builds them while the loading flag `DAT_00918e98` is up, so with no group. At the start
   `RefreshPatrolGroup` (004a7054) puts a point on each hull vertex, in the hull's order:
   (64,55), (70,61), (68,63), (64,61). Ported: `game::start` (`World::start_loaded_game`, run
   by `game::original::load` for a file at time 0, so by the app, `cargo play`, `cargo replay`
   and the harness). The port keeps the points as `TownPoint`s, not units; each adds 1 plus its
   tile to the original's checksum. They make up the +510 exactly **[sure: the dry run's units
   term is now the dump's, 0x37c6]**. If the load-time pass instead ran with the flag down, it
   would make six points and kill two (18 draws) **[gap: which, from the binary]**.
4. `EEPathManager::Reset` (004a332b): no draw **[sure for direct calls]**.
5. Each player's restart: a human's slot 36 (`RefreshTownGroups` 0055c7c0, no town, no draw);
   a computer's AI slot 55 **[sure that 2 and 3 are computer players: the file's kinds, and
   `CreateGame_0052599b` replaces no player in a scenario]**. Player 3's Active flag (`+0xef9`,
   the 21st byte of the AI's own words after `+0xba0` and the land favourite `+0xba8`) is 0, so
   it takes no one. **Player 2's** pool holds 0x0200000a, 0x0200000b (gone), 0x02000018,
   0x02000019 (Child Citizens) and 0x0200001e (Priest); `FUN_00482520` walks it in ascending id
   and hands each to `FUN_00482425`, which puts it in an attack group (`FUN_00450e07` →
   `FUN_00453e10`) and orders it (PrepareToMove 8000, as the dump shows). Each unit's
   personality (`RandomizePersonality` 00463340) draws 6 times (`FUN_005531a8`); the first
   unit's new sub-group also draws one fraction (town under 0.65, else a region), the town's
   random point (`EETown::GetRandomPoint` 004a6da1, two draws a try, up to sixteen) and the
   aggressiveness (0045af8c, two) **[sure for the chain, read by an agent]**. Here: 6 + 1 + 3
   tries + 2 + 6 + 6 = 27. Ported: `game::computer_restart`, its draws made and its values
   dropped (the port's computer players do not take a scenario's attack groups **[gap]**); the
   units are ordered to the drawn tile, (67, 58), where the dump has all three bound for
   (68.5, 62.5) **[gap: the destination's reading is incomplete]**.
6. `EEWorld::RestartUnits` (0052d9e8): every complex unit's slot 3 (005f3467) stamps its sight
   (slot 15, 005ea210); `CopyTileVisibilityToMap_0055bc4e`. No draw **[likely]**.

Two more draws come before the towns'. With them, and only with them, the points' animations
(8, 8, 7, 8), the town fraction (0.649, just under 0.65), the three tries and the total all fit:
2 + 12 + 27 = 41, plus the 0x2d's = 42. **Located (2026-11-28)** **[sure]**: they are not the
start's but the set-up's. neoee-10's cdb draw log (`game/parity/cdb/neoee-10-draws.log`) has
draw 39 at the file's word 0x455ae566, so the first after `RTSPhysics::Restore`, and draws 39
and 40 come from `PickFavoriteLandUnit` (00430492, returns 004304f2 and 00430532, its kind and
class draws) under `RefreshForNewEpoch` (0043d371), `EETechTree::SetStartingEpochs` (005bc8f3)
and `CreatePlayers_0052f327` (return 0052ea21 in `EEWorld::SetUpGame`). `CreatePlayers` runs
each player's `EETechTree::SetUpAtGameStart` (005bc173), which replays the starting epochs
through `EETechTreeEpoch::Research` (005bde0f); that tells the player (`OnResearched` 005bc3b1,
slot 41), and a computer player's hook (0043dcbf) draws its land, sea and air favorites for the
epoch. Here only player 3 (start epoch 0) has a land class to draw; player 2's are all
disabled, and no epoch-0 sea or air class passes the screen. The port draws them where the
original does (`computer::new_epoch`, `World::loaded_epoch_researched`, from
`World::research_epoch` under the loading flag for the players in use of the computer kind)
and keeps them until its computer players start, so the first think draws none; the stand-in
in `World::start_loaded_game` is gone. The replays of neoee-21, -22, -23 and -26 agree on 112,
189, 204 and 204 ticks before and after.

### 7.11 neoee-7: tick 0 agrees; tick 1 draws 13 more (2026-11-27)

With the start ported (7.10), neoee-7 agreed at tick 0 (0x1d6154eb) **[sure]**. NeoEE's dump
after tick 1 (`game/parity/neoee7-oos-tick1.log`) shows:

- The generator 15 draws past tick 0's, the port 2 **[sure]**; tick 2 again drew 13 more than
  the port (the harness's draw search). So something draws 13 times a tick that the port does
  not run **[gap: likely the computer players' per-tick work or their attack group's upkeep,
  `notes/parity.md` 5.2 steps 9.2 and 12]**.
- The four PathPoints have ids now, 0x020000c8 to 0x020000cb in hull order: the world's
  pending-add drain gave them their player's next serials (from 0xc8) during tick 1 **[sure]**.
- The Priest 0x0200001e dropped its goal and is Idle (animation 7, frame 37, not held), while
  the two Child Citizens hold their goal at (68.5, 62.5) in 2015 **[sure]**; the port keeps
  the Priest moving. Why its goal went is open **[gap]**.

### 7.12 The draw tracers, and what they found in ticks 1 to 19 (2026-11-27)

**The port's draws by call site** **[sure]**. `game::draws` keeps each synchronized draw in a
fixed buffer in the world (`World::trace_draws`, `World::take_draws`; off by default, never read
by the simulation). The world's draw helpers are `#[track_caller]`, so each entry names the line
that called the helper; draws through `World::map_and_random` (the engine's point sets) are
found by the state moving and charged to the line that borrowed the generator. `cargo parity`
(host and dry run) turns it on after the start and writes every tick's draws to its log
(`parity_report::log_draws`).

**The original's draws by call site** **[sure]**. `cdb` attached to NeoEE on the PC, with
breakpoints that log and continue on `URandom::Generate` (`Low-Level Engine` + 0x2117) and
`NextInSeries` (+0x2167) when ECX is the synchronized generator (`poi(0x919774) + 0x18`),
writing the state before the draw and an 8-frame stack (scripts in `C:\Users\NAME\eetrace`;
logs in `game/parity/trace1*/draws.log`). The per-tick draw's caller is 00546cef and the wind's
00547c0f. **Pair the two tracers by draws per tick and by caller, not by state**: every sequence
from one state goes through the same states, so a draw made a tick late still "matches".

What the pairing found, in order:

1. **Tick 1, 13 draws missing: trigger objects** **[sure]**. All in the scenario's triggers, none
   in the AI: two FreezeObject effects (`EESMEffect::FreezeObject_005af0bb`) resolve their
   objects (`EESMObject::Resolve` 005b5cae), which **shuffles every match**
   (`RandomShuffle_00440311`, one draw per match after the first) and then cuts the list to the
   maximum. The port drew a reservoir sample, so it made no draw when the maximum held every
   match. Effect 26's object has **type filter 51**, a family filter, which the port did not
   simulate (`EESMObject::UnitQualifies_005b58a3`: 1 to 14 an epoch, `class+0x508`; 15 to 71 a
   family, `class+0x4c4`; 72 to 112 a unit kind, `class+0x4cc`; 113 on a family set; unit
   classes 9, 11, 12 and 20 and unit set 0x79 never qualify). And a freeze **sets the unit's
   action** after advancing goal queue 0: an airplane (unit class 3) to Circle 1008 unless it
   idles, class 25 to 15003, any other but a wall (`class+0x612`) to Idle, whose entry draws
   twice (the Priest 0x0200001e). Ported: `triggers::conditions` (the shuffle, family and unit
   kind filters, the excluded classes), `World::freeze`. Since merged with `triggers::types`,
   which ports all of `UnitQualifies`: the epoch and set filters, `class+0x5f8` (a type-0
   object's candidates), and set 0x79 asked with the class's unit class (`+0x4b4`, what
   005b5916 pushes), not its id. Still a **[gap]**: the freeze's slot 0x74, and the order the
   original collects candidates in (each player's unit list).
2. **Tick 3, ObstacleDetected** **[sure]**: the condition draws its threshold at **every
   evaluation** (`EEUnitAction::EvaluateTransition_00618ccb` → `FUN_005531a8`), not only when
   the blocked time is near it. Ported.
3. **Tick 3, a path to the unit's own tile** **[sure]**: `EEUnitClass::PrepareToMove` (006222a8)
   skips the path request only when the unit stands **exactly** on the goal's point (three
   float compares); a unit on the goal's tile but off its point still plans one waypoint. The
   port skipped any unit on the goal's tile, so Child Citizen 0x02000018 went to
   TurnToUnitFacing instead of LookForEnemies and Advance. Ported, with the point taken as the
   destination tile's centre **[likely for goals other than locations]**.
4. **The game speed** **[sure]**: a loaded scenario's speed comes from its world chunk
   (`EEWorld::SetUpGame_0052e7c8` copies the record's `+0x4dc` into `DAT_009183c0`), and
   `parity-basics.scn` carries 1.5. The original's physics tick was therefore 75 ms (`1000 ·
   1.5 / 20`), the port's 50, and its trigger passes fell every 7 ticks against the port's 10.
   The harness now runs `game/parity-basics-1x.scn`, the same file with speed 1.0, written by
   `cargo scenario speed` and copied beside the other in NeoEE's `Data\Scenarios`. The port's
   tick length not following `1000 · speed / rate` is still a **[gap]** for real games.

neoee-13 (speed 1.0): ticks 0 to 5 agree; ticks 6 and 7 differ only in the units' sum, by 1
(the original's is one lower), 8 to 18 agree, 19 differs again. The generator agrees
throughout.

neoee-14 (dump at tick 6, `game/parity/neoee14-oos-tick6.log`): the units' sum differs by 1
from tick 7 (this run agreed at tick 6). The two Child Citizens in Advance move about 2.5 times
farther in the original than in the port over their first ticks. 0x02000018 starts at
(68.51178, 62.01147). The original has it at (68.50705, 61.99741) at tick 6, already in tile
row 61; the port has (68.51019, 62.00571) at tick 6 and (68.50829, 62.00219) at tick 7.
0x02000019's lag is the same. The original's walk animation (13) is on frame 2, the port's
still on frame 0. Both units head the same way, so the gap is in the walk's acceleration or
speed and in the walk animation's frame time **[gap: Advance's first ticks, physics action 0,
`notes/movement.md`]**.

trace13 also shows the first draw count past tick 7 that differs. In tick 19 the original
makes one draw that the port makes only in tick 54: an idle loop's re-pick
(`AdvanceAnimation_0062462b` at 0062472b, the idle pair's `u < 0.5`). That is probably the
Priest's hold, entered in tick 1 with `FUN_005531c2(0, delay)`, ending 35 ticks earlier in the
original, so the port's loop delay for the Priest's idle animation is likely wrong
**[gap: check the Priest's `dbgraphics` idle delay against the class's `+0x318`]**.

### 7.13 The walk's first ticks, the harness's animations, and the next mismatch (2026-11-27)

neoee-14's lag of the two Child Citizens (7.12) had three causes, all fixed; with them the port
stands exactly at the tick-6 dump for 0x02000018: (68.507050, 61.997406), speed 0.1, yaw rate
-3.054327, walk frame 2 (pinned by `motion::tests::a_child_citizen_walks_as_the_original_dump_says`).

1. **The physics follows the action state machine** **[sure]**. `EEUCLand::UpdateUnit`
   (00605347) runs the physics action (`RunPhysicsAction` 00549f82) with the unit's action
   machine (an earlier reading named `FUN_005edf6b` as that machine; it is `EEGroup::virtual_14`'s
   split of a delivered path into a member's location goals, and no frozen test), so a
   unit entering Advance takes its first step in the same tick. The port walked (and turned in
   place) before the transitions, a tick late. Now `World::physics_action`, after
   `World::behave`; fliers still fly inside `behave`.
2. **The speed controller reads the turn's new rate and its whole error** **[sure]**.
   `EEPMLand::UpdateMovement` (0054d7ae) stores the turn's new yaw rate in `+0x17c` before
   calling `UpdateSpeed` (slot 8), whose `GetSpeedChange` (00548645) reads `+0x17c` for the
   turning displacement; the error it is handed is `Turn_00548266`'s wrapped error before the
   step (stored at 005484bf). The port passed the old rate (so a unit starting a sharp turn
   braked its first tick) and the error left after the step.
3. **The harness had no animations** **[sure]**. `cargo parity`'s peer (and `cargo randommap`)
   never read `dbgraphics`, so every animation was empty: the walk stood on frame 0 and an
   idle's hold took no time. `world_builder::tables` loads them for the app and the tools
   alike, with the graphics table for effect kind 6. This is also what 7.12's "Priest's idle delay" was.

Offline against neoee-13's checksums (same scenario and seed), the port now agrees through
**tick 52** (before: 6). Tick 53 is one draw off, units equal: the original makes tick 52's
five draws in the order *Idle entry pick, Idle entry delay* (0x02000018 arriving, 0061b0bd and
0061b11b under 005f105a), then *ObstacleDetected* (00618d66, 0x02000019 in Advance). The port
draws the condition first, because it visits 0x02000019 first: its active list is in id order
(574, 575), back to front. With the draws swapped, 0x02000018's hold starts at 6941 of 7000 ms
in the port and re-picks in tick 53, where the original's starts at about 2577. So in the
original 0x02000018 stands **behind** 0x02000019 on the active deque
**[sure for the order; gap: why]**. The scenario lists player 2's units in id order, so loading
does not activate them in file order alone; candidates are the complex-unit list's order
(world `+0x18`, the dump's order, where 0x19 precedes 0x18) or activation through
`EEUnit::SetTile` (00616f9d) before `EEPlayer::AddUnit` (005549d1). A cdb breakpoint on
`ActivateUnit_00530896` during the load, logging the word at `+0x24` of its argument (the
field it tests against −1, likely the id), would settle it.

**neoee-15** (live, dump after tick 53, `game/parity/neoee15-oos-tick53.log`): ticks 0 to 52
agree; tick 54 differs exactly as predicted, the port one draw ahead (the generator alone
explains it). The dump confirms it: 0x02000018 is in Idle on animation 7, still held, where the
port had already re-picked 8.

The dump also shows the arrival's coast **[sure]**: 0x02000018 stands at (68.493179,
62.452999) with speed 0, where the port had it at (68.493088, 62.452389). The port zeroed a
scripted unit's speed when it reached its last waypoint; the original keeps it (0.0323 here)
through GetNextMoveWaypoint, TurnToUnitFacing and ReacquireGoal, which set no physics action,
and Idle's physics action 3 then runs `EEPMLand::UpdateStop` (0054de35): the speed falls by
`accel·dt` and the unit drifts one more step of 0.0123 · 0.05 along its facing. Ported:
`World::coast`, run for physics actions 3 and 4. The tile did not change, so the checksum
never saw it. (The actions that set no physics action leave the last one running: ported in
7.15.)

**neoee-16** (live, coasting in): ticks 0 to 52 agree, and tick 53 is the predicted one draw
(the original 3, the port 4). The port's 0x02000018 now stands at the dump's (68.49318,
62.45300) after its coast. A cdb trace (`game/parity/trace16/activate.log`) with a logging
breakpoint on `ActivateUnit_00530896`, attached in the lobby and detached at the first per-tick
draw (return address 00546cef), saw **no activation at all** during the scenario's load
**[sure]**. So loaded units do not reach the active deque through `ActivateUnit` and its
pending queue: the deque is filled some other way.

That way is `FUN_00530989` (called from `EEWorld::SetUpGame_0052e7c8` at 0052f176, and from
`EEUIFScenarioEditor::ExitEditor`) **[sure, from the disassembly]**: it empties the pending
deques (`+0xaf0`, `+0xb04`) and the active deque (`+0xadc`), then walks the complex-unit list
(`DAT_00918318`, world `+0x18`) from its head and pushes each qualifying unit **straight onto the
active deque** (`FUN_00402314` with ECX = world + 0xadc, at 00530b13), and into the by-id map
(`+0xad4`). A unit qualifies when it is in no holder (`+0x1cc`), stands on a tile (`+0x1c` ≠
−10000), is not object type 0xdf, and its class lacks `+0x614` or its hit points (`+0x3c`) are
not positive. So the starting active order is the complex-unit list's order, and the tick
visits it in reverse **[sure]**. What orders that list at load is still a **[gap]**: the dump's
unit order is not it (it changes between ticks 6 and 53 as units walk). A cdb breakpoint after
the push (00530b18), logging `poi(ebp-4)` and its `+0x24` word, would read the order directly.

**neoee-17** read it (`game/parity/trace17/rebuild.log`): 20 pushes, 03000001, 0200001e, 13,
1b, 19, 15, 14, 0f, 16, 01000005, 04, 03, 0200001a, 18, 17, 1d, 0e, 1c, 0000051f, 51e. **neoee-18**
(`ba w4` on the head, `game/parity/trace18/listhead.log`; NeoEE crashed when cdb detached with
the watch armed: every script now runs `bc *` before `qd`) found the linker, `RTSUnit::Link`
(00628d34): with a predecessor that is the list's owner (world `+0x14`) it pushes the unit at
the head, else it links it after the predecessor. Its callers choose the predecessor
**[sure]**:
- `EEWorld::RelistUnitsAfterRestore_005313d6` (the world's pending adds, at load): with no hint,
  after the last unit whose key is below the unit's, so **before every unit of an equal key**;
  with a hint, walking left or right from it to the same place, or right after it on an equal
  key.
- `EEWorld::ResortUnit` (005310b3, world slot 5, when a unit's key changes): unlink, then walk
  from the old neighbours until the previous key ≤ key ≤ the next key, and link there.
- The key is the unit's tile x, `+0x1c` (for a building the footprint's low tile, as the
  checksum's). Checked against the 20 pushes: they run by key, and within a key the unit added
  last comes first (player 2's after player 1's, higher ids first, the world's before the
  players') **[sure for this scenario]**.
Ported for the start only: `World::order_start_list` (`crate::active`), called at the end of
`start_loaded_game`, restamps the listed units by (key ascending, table index descending)
The world's list itself is kept since 2026-12-03 (`crate::unit_list`): units placed by key as
they are made (a unit made in a tick at the tick's end, `FlushQueuedPlacements` 0053b8ac),
resorted as their tile x changes (`ResortUnit` 005310b3, read with the unlink 00628e29 and the
link 00628d34), and saved in its order; EnemyUnitInLOS and the nearest threat walk it. The
towns' patrol points wait in the same queue (`TownPoint::waiting`, 2026-12-22): one made as the
players add their pending units, after the placements (00545c8f), is in no sum until the next
tick's end. The
active list still takes new units at the back, as it should.

With it, offline replays of the live runs (`cargo capture trace` of each harness log, then
`cargo capture replay`) agree on all of neoee-15's and neoee-17's 54 ticks and on neoee-13's
ticks 0 to 60. **Tick 61** is the next mismatch, the generator alone: the original draws 16 times,
the port 5 (trace13, draws 334 to 348). After the tick's, the wind's and an ObstacleDetected
draw, the original's computer player runs **its attack sub-group** (`EECPASGLand::UpdateState`
004491dd → `EECPAttackSubGroup::CheckCondition` → `IsTaskActive` → `IsKind1TaskActive`, one
draw; then `EECPASGLand::SetState` → `TakeTask` → `EECPDefenseCommander::ChooseGuardPost_004769f7`,
five draws and three more through `EEAIArea::GetRandomPoint`'s point set;
`RandomizeAggressiveness`, two; and a shuffle of two through `RandomIndexBelow_0042f2cc`). The
port draws two trigger-condition draws (`triggers/conditions.rs`) there instead, so the
triggers' draws also come at another tick in the original. This is 7.10's gap: the port's
computer players do not take a scenario's attack groups **[gap: computer players' attack
sub-groups, `notes/computer_players.md`]**.

**neoee-19** (live, start order in, dump after tick 61): ticks 0 to 60 agree. Tick 62 is the
attack sub-group's mismatch, the generator alone (the original draws 14, the port 3); the
dump at 61 shifts it one tick from neoee-13's.

**For whoever picks this up.** Live runs: `cargo parity host game/parity-basics-1x.scn 200
--won Port --address 10.0.0.9 --hold 300 --dump-at N --log game/parity/neoee-N.log` (the
1.0-speed copy; the user joins "Port" from NeoEE's LAN list). Offline, every live log replays
against the original's checksums without the PC: `cargo capture trace game/parity/neoee-N.log
OUT.pcapng`, then `cargo capture replay OUT.pcapng --scenario game/parity-basics-1x.scn --log
LOG`. Its log names the first mismatch, whether draws alone explain it, and the port's draws by
call site; pair them with the original's in `game/parity/trace1*/draws.log` by count and caller
(7.12). The dumps are `game/parity/neoeeN-oos-tickT.log`. cdb scripts (`C:\Users\NAME\eetrace`,
run by `trace*.ps1`) log and continue, detach with `qd` after a bounded count, and clear every
breakpoint (`bc *`) before `qd`: a hardware watch left armed crashed NeoEE in neoee-18. Still
open, in order: the attack sub-groups (tick 61, with the computer players' agent);
`ResortUnit`'s re-linking as units move between columns. (The inert classes and object type
0xdf off the start's list: done 2026-11-28.) (The physics action as state: done in 7.15.)

### 7.14 Tick 61: the personnel group's land sub-group (2026-11-27)

Tick 61's 11 extra draws (trace19 336 to 346, the same as trace13's) are player 2's personnel
group, which the restart makes (7.10) and the port used to drop **[sure]**. Its land
sub-group, kind 1 at the town point it drew, updates when its units stand at that point: the
kind 1 re-test (`IsKind1TaskActive` 0045f4f5) draws 0.957, above 0.5, so the task lapses and
state 0 is entered again (`EECPASGLand::UpdateState` 004491dd at 004492b4). The entry
(`FUN_00454485`) seeks no enemy region, because the group has an area (`+0x68`), and asks the
guard post (`ChooseGuardPost_004769f7`): the area chance (0.250, under attribute 71), the
area-list chance (0.248, under 0.35, but the area keeps no list), the neighbour chance (0.974),
the threatened-town chance (0.099, under attribute 73, but no town is threatened), the unused
fraction, then the area's random point (three draws through the engine's point set), and the
task is taken (`RandomizeAggressiveness`, two). The last two of the tick's draws are the
triggers' shuffle. `PickRandomHostilePlayer` at the restart makes no draw in the trace, so
nobody counts as hostile then **[likely: the stances are not yet set]**.

Ported: the restart keeps the group (`computer::area_groups`), and land's state-0
entry runs the region search, the guard post and the area fallback as read
(`notes/computer_players.md` 5.2.11). With it, the offline replay of neoee-13 agrees on ticks 0
to 110. **Tick 111** is next: the units' sum is one lower in the port with the generator
agreeing; Child Citizen 0x02000019 walks toward x = 67 (66.969 at tick 111), so the original
likely has it one tile on, or another unit a tile apart **[gap: needs the original's dump at
ticks 110 and 111]**.

**The tick-111 investigation, where it stands** (for whoever continues):
- *Procedure*: on a mini (through `remote_cargo.sh`), `cargo capture trace
  game/parity/neoee-13.log game/parity/neoee-13.pcapng` once, then `cargo capture replay
  game/parity/neoee-13.pcapng`; it prints the first mismatching tick, the port's terms and the
  units that changed in that tick, and writes its log under `game/captures/`. The inputs
  (`parity-basics-1x.scn`, `parity/neoee-13.log`) were copied into the mini's `~/EE/game`.
- *The term*: after tick 111 the original's checksum is 0x144066ae and the port's
  0x144066ad. The generator agrees (0x14402e4b; the port drew 6 times in tick 111), so the
  units' sum (`hp + tile_y + tile_x`) is one lower in the port: 0x37c6 against 0x37c7.
- *The unit*: of the two units that changed in tick 111, Child Citizen 0x02000019 (class 222)
  is in Advance (10003), walk animation 13, moving +x from (66.94948, 61.57020) to
  (66.96931, 61.56767). The original probably has it already in column 67, or has some unit a
  tile apart. The Priest 0x02000017 (class 32) only advanced its idle frame.
- *Suspect*: the destination of player 2's personnel sub-group after tick 61's guard post (the
  area's random point), how the land machine then moves its units (6002's entry, or
  condition 1018's legs), or that walk's speed or path. Every draw from tick 61 to 111 agrees,
  so the states it entered drew the same; the move differs.
- *Next*: compare with the original's dumps at ticks 110 and 111 (runs 20 and 21 of the
  harness, from b99d7b9): 0x02000019's position, goal and waypoints, then the other units of
  player 2's group.

Marked gaps the draws pass through (their draws are made, the posts never taken): the combat
manager's recorded attacks (`+0x14`, `RecordAttackOnUnit_0046fd28`), the sub-group's post kinds
(`+0x24`), and the AI area records' lists at `+0xa0` and `+0xac`.

### 7.15 Tick 111: the walk that does not stop at a waypoint (2026-11-27)

**neoee-20** (dump after tick 110, `game/parity/neoee20-oos-tick110.log`, trace20) and
**neoee-21** (dump after tick 111, `neoee21-oos-tick111.log`, trace21).

**The off-by-one** **[sure]**. The original reports no checksum for the tick it dumps: neoee-20's
log goes from tick 109 to tick 111, neoee-21's from 110 to 112. So neoee-21 never compared tick
111, and its first mismatch at 112 is the same as neoee-20's and neoee-13's at 111. The dump is
the state after the tick it names: neoee-21's has 0x02000019 in column 67, which is what makes
tick 111's units' sum one higher. (7.13's "the dump at 61 shifts it one tick" is the same
missing report.)

**The term** **[sure]**. Every unit of both dumps agrees with the port's listing in the harness
log (position, tile, hit points, action, animation, frame) except Child Citizen 0x02000019:
the original has it at (66.989227, 61.564438) after tick 110 and (67.009071, 61.561932) after
111, the port at (66.94948, 61.57020) and (66.96931, 61.56767): the port two steps of 0.02
behind, on the same leg toward (67.5, 61.5). At ticks 53 and 54 they agreed exactly.

**Cause 1: the physics action is state** **[sure]**. A per-tick trace of the port (a temporary
`EE_WATCH` print of one unit in `capture_replay::feed`, not kept) showed 0x02000019 standing
still in ticks 76 and 77, in GetNextMoveWaypoint (9000) and LookForEnemies (2015), after it
reached the waypoint (66.5, 61.5) in tick 75. The original's physics action is the unit's
`+0x264`, which `FUN_00549f82` runs every tick whatever the action; the entries in
`EEUnitClass::virtual_29` (0061ad41) set it (Advance 0, Idle 3, the attacks 1, PrepareToMove 4
without waypoints, TurnToUnitFacing 5, the deaths 6, 10006 4, 6004 3), and the entries of
GetNextMoveWaypoint (slot 50, 00620c31), RepathAroundObstacle (slot 53, 006225e7),
GetNextAutoWaypoint, CheckRange, ShouldIFollowEnemyUnit, and the actions with no entry
(LookForEnemies, InitialAttackState, UnderAttack, ShouldIReturnToInitialContactLocation) set
none, so the walk goes on through them. `EEPMLand::UpdateMovement` (0054d7ae) does not read the
arrival flag `+0x33f`; it only stores it, and Advance's entry clears it. The tick-0 dumps have
every unit at 3 (standing), PrepareToMove with a path included. Ported:
`crate::behavior::physics` (`Unit::physics`, set after each entry by `World::set_physics`, run
by `World::physics_action`); the actions whose physics the port has not read set
`Physics::Unset`, which runs nothing, as before **[gap: WaitForReload's 3 (the port keeps
turning), TurnToUnitFacing's 5, 10006's 4, the deaths' 6]**.

**Cause 2: the facing is read back from the transformation** **[sure]**. With cause 1 the port
reached column 67 in tick 111 but at (67.00899, 61.562614), 0.0007 off in y, its yaw rate 0
where the dump has −0.610865 after tick 110. `FUN_005484d9` (the land turn, class slot 7) takes
the current yaw as `UMArcTan2(−x, y)` of the forward axis `(0, 1, 0)` through the unit's
transformation, which `SetOrientationYPR(yaw, 0, 0)` built from the table `UMCos` and
`UMCos(π/2 − yaw)`; the new yaw is that heading plus the step. Through the tables the heading
is not the yaw, so a unit walking straight at its waypoint meets a small error and turns by it,
the rate alternating between ±0.61 and ~0. Ported: `motion::heading`, used by `World::steer`.
The port then has 0x02000019 at (67.00907, 61.56193) after tick 111, the dump's position, with
its rate alternating as the dumps show (pinned by
`motion::tests::a_child_citizen_turns_from_its_read_back_facing`). Turning in place
(`World::turn_toward`, physics action 1) still starts from the yaw itself **[gap: the same read
back in `TurnTowardTarget` 0054db9f is not checked]**.

**Result**: offline replays agree on all of neoee-20's 111 ticks, neoee-21's 112 and neoee-13's
120, which is every checksum each capture holds. The next mismatch needs a longer live run.

**Units made in play** **[sure for ticks 0 to 111]**: none. Every dump from tick 1 to 111 holds
the same 27 units; the only ones not in the tick-0 dump are the four PathPoints (object type
223, 0x020000c8 to cb), which the load placed and the pending-add drain numbered in tick 1
(7.12), not a birth, a trained unit or a calf, and the port keeps them off its unit table. So
`port/fliers2`'s bob-phase draw for a unit made in play (`Initialize_005ed24b`) has nothing to
fire on here, and the generator agrees at every compared tick; rerun the replays after that
branch reaches main to confirm.

**Next**: a live run of 400 ticks with no dump (a dump costs the tick's report), replayed
offline (`cargo capture trace`, then `cargo capture replay`) to find the next first mismatch;
then a run with `--dump-at` that tick, remembering the dump tick itself goes unreported.

### 7.16 Goals' exact points and `SnapLastWaypoint` (2026-11-27)

Read for the herds' wander points and the wolves' circle (`notes/movement.md` 1.7) **[sure,
from the disassembly]**: a path is planned between tiles and pushed as tile centres; at the end
of both deliveries `EEComplexUnit::SnapLastWaypoint` (005ee3d2) replaces the nearest waypoint by
the head goal's raw point (goal slot 10) when both lie on the same tile, for goal types 1, 2, 4,
6, 7 and 12. The port now does this for location goals (`World::snap_last_waypoint`), and only
the herds' and wolves' goals hold a point other than their tile's centre, so every existing
walk is bit for bit as before: offline against neoee-13 the replay agrees on ticks 0 to 60 and
first differs after tick 61 exactly as before the change (the attack sub-group, 7.13), and the
dry run's 120 ticks agree.

**Findings for ordinary moves** (not changed; each would alter walks the harness has agreed on
only where the point is off its tile's centre):
- A player's move carries tile centres (`EEMPathTo`, `notes/network_messages.md`), so its goal
  snaps to the centre it already aims at. But `FUN_005db641` gives each member of a group move
  its own location goal at its formation slot **[likely: the slot's point is not read]**; a
  slot off a tile's centre would be snapped to when the member's path is one tile long.
- The other snapped types read their own `+0x20..+0x28` through slot 10: the attack goal's
  approach point (written by `EEUGAttackUnit::GetDestination` 0060af05 through
  `FUN_0062cf6a` / `FUN_0062c963` and slot 31) **[likely: an exact point near the target]**,
  and the build, gather, 7 and 12 goals' points **[gap: not read]**. An attacker, builder or
  gatherer whose path's nearest waypoint is its target's tile would then aim at that point, not
  the tile's centre, which the port takes.
- PrepareToMove's "already there" test compares the unit's three floats with the goal's point,
  height included; the port compares x and y only, with the tile's centre for every goal but
  the herds' **[gap]**.

**Followed up (2026-11-27, `port/subtile2`)**. Slot 10 read for every snapped goal type
(`notes/movement.md` 1.7): build and gather goals now snap to their standing point, and
PrepareToMove's exact test takes the goal's destination point (a standing point, an exact
point) and, for a player's move, the height of the tile's lowest corner held at 0
(`behavior::points`). Against the baseline after merging main (neoee-21 replayed offline: ticks
0 to 111 agree and the first mismatch is after tick 112; the dry run's 120 ticks agree; `cargo
battle`'s checksum `ad44f562fc01bf2a`), nothing moved: the same 112, 120 and checksum. After
the next merge of main the same holds against main's own `b1214bb41b513302`.

Tick 112's Child Citizen 0x02000019 is none of these points **[sure]**: the scenario saves it with
no goal; its goal (68, 62) is the restart's (`AddUnit` 0045973a builds it with
`FUN_00614c86(x + 0.5, y + 0.5, 0, ..)`, a tile's centre at height 0, as the port has it), and
its path's nearest waypoint is never the goal's tile before tick 112. Its walk is one tick
short of column 67, which `port/parity3` traced to the physics action persisting through
GetNextMoveWaypoint and LookForEnemies, and to the land turn starting from the heading read
back from the transformation.

Still open: the attack goal's approach point (`FUN_0062cf6a`, `FUN_0062c963`), the container
goals' rendezvous points, and the group move's formation slots. `FUN_005db641` builds each
member's location goal at its layout slot's point (the layout's 0x14-byte entries: x, y, z,
the member, a word) with `FUN_00614d47`, after pairing slots with members one of two ways: the
nearest free slot for each member in turn, or both lists sorted by their projection on the
move's direction and paired in order (`FUN_005df4f4`, `FUN_005dfc79`) **[likely; the choice
between them, `FUN_005df4bd` and the spread of the members, not read]**. The port's person
sends each member's slot as a tile in its own command, so a slot off its tile's centre is lost
until the group move is simulated from one command.

**Followed up (2026-11-27, `port/subtile3`)**. The original's move now runs as it does
(`game::group_move`, `notes/movement.md` 4.1): 0x4d decodes to one `Action::GroupMove` per
selected unit, and the last runs the four kinds' groups, the formation's slots, the pairing,
an exact location goal at each slot with the move's height, and one acknowledgement draw per
group, which the port's per-unit moves never made. Exact points keep their height, which
PrepareToMove compares. Against the baseline (neoee-21 and neoee-22 replayed offline: 111 ticks agree in both before
main's 7.17, all 112 and 189 after merging it; `cargo battle` `811cc5574738edc2`) nothing moved; neither replay
carries a move, so the group move is pinned by its tests until a live run sends one. The port's
own player still submits per-unit moves (`app`), which the original runs as one-unit group moves
with a draw each: sending its moves as `GroupMove` is the next step for LAN play **[gap]**.

**Followed up (2026-11-27, `port/subtile4`)**. The app's moves are `GroupMove`s, sent to an
original host as one packed selection and one 0x4d (`notes/neoee_join.md` 5). Batch 6 had
reverted subtile 3 because `capture_command`'s two-player capture disagreed after tick 8. That
capture is synthetic: its "original" checksums came from a port world that ran the plan's plain
`Action::Move`s, which no original runs. Its recorder now runs the actions decoded from its own
messages, and it agrees on all 10 ticks. **No real capture with player orders exists yet**: the
group move, the no-engage byte and attack ground's acknowledgement draw (`notes/movement.md`
4.1.1) are pinned only by tests. The next check is a live NeoEE run in which a person moves units.
Landed with the revert of subtile 3 undone (its merge of 694269f keeps subtile 3). Against main
the replays keep neoee-21's 112, neoee-22's 189 and neoee-23's 203 ticks; `cargo battle`'s
checksum after the merge is `10aafeba713c8bfd`. Next steps: `notes/movement.md` 4.1.2.
Still open: the attack goal's ranged approach point (`FUN_0062cf6a` outside the melee branch
`port/combat4` ports, `FUN_0062c963`) and the container goals' rendezvous points
(`EEUGLoadContainer`, slot 10 `006136e4`).

### 7.17 neoee-22: tick 188, the yield that arrives a tick later (2026-11-27)

**neoee-22** (live, 400 ticks, no dump, hosted from 69213da): ticks 0 to 187 agree; after tick
188 the original drew 3 times, the port 2, units equal. Offline: `cargo capture trace
game/parity/neoee-22.log game/parity/neoee-22.pcapng`, then `cargo capture replay` (the harness
holds the client at the first mismatch, so the capture reports ticks up to 188 only).

**Merging main first cost seven ticks** **[sure]**: the replay fell to 181 (the original drew 7,
the port 6). Main now resolves a `dbunitset` record with no family and no object to **every
object**, as `FamilySetContains_0052bfa4` does (both lists empty → member), which made the
user's GateCrushers (97: no lists, include 96 only) hold every class. Player 2's personnel
sub-group's willingness measure (`ComputeWillingness_0045a2da`, `computer::groups::measure`)
then counted every member special and made no draw. The original asks `FUN_0042e394` (both
lists empty) before consulting set 97, so a listless set is passed over
(`notes/computer_players.md` 5.2.2, "consulted when not empty"). Ported: `effects::load_listless`
and `Catalog::lists_nothing`, which the app and the harness fill.

**Tick 188** **[sure]**: the missing draw is ObstacleDetected for Child Citizen 0x02000019 in
Advance. In tick 187 it walked onto its last waypoint's tile (68, 62), where 0x02000018 stands
idle within half its collision radius of the waypoint's point; the pair's collision
(`EEPhysicsModel::virtual_15` 00549179) then sets its speed to 0 (`FUN_0054a55b`) and its order
code `+0x330` to 8, and nothing else. The arrival flag `+0x33f` is written only by
`EEPMLand::UpdateMovement` (0054d7ae) from the arrival test (`FUN_006213d8`, true on order code
8) in the next physics action, which runs after that tick's transitions. The port set the flag
at the yield, so the unit left Advance (ArrivedAtMoveWaypoint) in tick 188 instead of 189 and
skipped the draw. Ported: `World::yield_last_waypoint` sets the order code only; `World::steer`
already counts order code 8 as arrived. (In tick 188 the original's unit, at speed 0, still
accelerates to 0.02 and steps 0.001 tiles before the test, as the port's steer does.)

**Result**: offline replays agree on all of neoee-22's 189 reported ticks, neoee-13's 120,
neoee-20's 111, neoee-21's 112, and neoee-6's one (`capture_command`'s test now expects that).

**Next**: a live run longer than 189 ticks with no dump, then the first mismatch after it. A
lead from the random maps: `URandom::Generate` (lle 10002117) is said to return its quotient
unrounded (no store in the disassembly), where 5.4 and `Random::generate` round it to `f32`;
each simulation caller of `generate()` should be checked against its x87 use **[gap]**
(done in 7.18).

### 7.18 neoee-23: tick 203, and the unstored quotient (2026-11-27)

**neoee-23** (live, hosted from 49ee2a6, no dump): ticks 0 to 202 agree; after tick 203 the
original 0x52ebef09, the port 0x43f07cea, the generator alone (the original drew 3 times, the
port 2: the tick's and the wind's), units equal. Offline: `cargo capture trace
game/parity/neoee-23.log game/parity/neoee-23.pcapng`, then `cargo capture replay` (on a mini; the
log and the scenario are in its `~/EE/game`).

**What tick 203 is not** **[sure]**. Every unit with an owner is in Idle (5000). A temporary
per-tick listing of each unit's animation, hold flag and carried milliseconds (in
`capture_replay::feed`, not kept), run 40 ticks past the capture, shows no hold ending near 203
in the port: the idle loops re-pick at 197 (0x0200001a, class 480, 7000 ms after its hold at
57), 200 (0x0200001d), then 217 (0x02000014, class 32, restored at 2178 ms of a 13000 ms delay),
224 and 241. The delays are consistent with every earlier re-pick, which agreed in count. The
triggers draw at 201 and 211, the personnel sub-group at 61 and 181. So the original's third
draw comes from something the port does not run at all **[gap: needs the original's caller]**.
Requested: a live run of 260 ticks with the draw tracer (7.12), logging from the state word
0x1b70edf7 (the generator after tick 202, the same in every run of this scenario) for 12 draws,
into `game/parity/trace24/draws.log`.

**trace24** (live run 25, `game/parity/neoee-25.log`, which agreed on 203 ticks again; run 24
is the same without the tracer) **[sure]**. Tick 203's draws are the tick's (00546cef), the
wind's (00547c0f), then the extra one, at **00630f00**: `EEGetWaitingGatherer`
(`FUN_00630e9c`, the waking of a citizen waiting on a resource, its `u` stored and rounded to
0 or 1), called from `EEComplexUnit::SetWorkerPlace` (005f007a, at 005f00bb) giving up a worker
place, called from `EEComplexUnit::AdvanceGoalQueue` (005eae25), called from **Idle's entry** in
`EEUnitClass::EnterAction` (0061ad41, the call at 0061b181), reached through
`EEUCBasicCitizen::EnterAction` (005fec13). The stack unwinds no further. Idle's own two draws
(the idle pick 0061b0b7, the hold 0061b116) are absent, so the unit already played an idle
animation. So in tick 203 **a citizen holding a worker place enters Idle** in the original; in
the port no unit holds a place at any tick (a temporary listing of `Unit::place`).

**The likely cause** **[likely, not confirmed]**: player 2's resource manager. Its assignment
(`FUN_0048a554`, every 10 s from its first update) ends, when any citizen was free, with
`FUN_0048a1ae`: every free citizen still in Idle is sent to a gold site, else iron, else stone
(`FUN_0048c204` with 5, 6, 4), else wood (`FUN_0048c060`), through `OrderGather_0048c81c`,
whatever the gatherer targets say (fishing boats go to `FUN_0048a2b9`). For an idle citizen
`OrderGather` makes a gather goal, clears the goal queue, pushes the goal and enters
MoveToWaitingArea (4023), whose entry (`FUN_00610bb6`) enters Idle when it finds no waiting
spot (`FUN_0060fe7e`), or goes on to MoveToResource (8008), whose entry takes the place
(00610a09). A citizen that took a place and then fell back to Idle would make exactly this
draw. The port's `Computers::assign` has no such last pass. Two things do not fit yet:
- In the port player 2's first think is at tick 1 (its `assign_ms` is 10050) and its thinks
  come every 20 ticks (two computer players at 500 ms each), yet its stored `assign_ms` is still
  10050 after tick 203, so the port has not assigned by then; whether the original's think at
  203 is player 2's is not known. Check the scheduler's ticks (`State::cursor`, `next_ms`)
  against the original's (a cdb log on `FUN_0043f91a`'s entry, with ECX's player).
- A first try of the last pass (`send_idle` in `computer::economy`, git stash on
  `port/parity5`, "parity5 wip") ordered nobody by tick 205, because the assignment had not
  run.
**Next live run**: `parity-basics-1x.scn`, 260 ticks, no dump, with cdb logging (log and
continue, 8-frame stack) on `FUN_0043f91a` (each think: ECX, the `EEComputerPlayer`, and its
player index), `OrderGather_0048c81c` (`poi(poi(esp+4)+0x24)` the citizen's id,
`poi(poi(esp+8)+0x24)` the site's id), `FUN_0048a1ae` and `FUN_0048a554` (entry), and
`SetWorkerPlace` 005f007a (`poi(ecx+0x24)`, `poi(esp+4)`, `poi(ecx+0x1f8)`), armed when a
`Generate` hit leaves the state word at 0x5cbfb8ed (tick 199's first draw), until the extra
draw (from state 0x43f04429 to 0x52ebb648), then `bc *` and `qd`.

**`URandom::Generate` returns the quotient unstored** **[sure, disassembly]**. 10002117 ends
`fild; fild; fdivp; leave; ret` with no store, so `state / 2^31` reaches every caller exact.
`Generate(lo, hi)` (10002148) and the game's `FUN_005531a8` compute `(hi − lo)·u + lo` on it
and return in `ST0`; `FUN_005531c2` (`fimul`, `fiadd`, `fstp dword`, `fistp`) and the sparse
sets' 1005fac2 (`fimul`, `fiadd`, `_ftol`) scale it unstored. The port rounded `u` to `f32`
first in all of them (`Random::generate`), which moves an integer draw over thousands, such as
an idle hold, about once in a few thousand states, and the last bit of every float range.
Ported: `Random::quotient`, used by `range_unrounded`, `integer_stored` and
`integer_truncated` (`Random::integer`, the maps', comes from `port/randommap4`). The
replays agree as before (neoee-23 to 202, the rest to their ends): no draw in these games
landed on a difference.

**The callers, by their first instruction after the call** (all 102 call sites of the import
in the exe, plus thunk 004446a5): `fcomp`/`fcom` 57 (the chance compares), `fstp dword` 11 (stored
first: the tick's draw 00546ce9, `ChooseGuardPost`'s first 00476af9 and two later ones,
`ChooseIdlePlacement` twice, the lava share 004adb59, the landing points, the waiting
gatherer's 0 or 1 00630efa, ambient sounds), `fmul` 10, and a few others. The port's callers
now follow them: `World::random_quotient` (an `X87`) for the compares (the idle pair, the Female
Citizen, airplanes' and fliers' banks, the herds' hunt and mother chances, the dolphins' dive,
the animals' flight, the contagion, conversion's bound formed on the stack as `(1 − resistance)
· susceptibility · chance` (00600039), the computer players' chances in `groups`, `selector`,
`casters`, `military`, `defense`, `upgrades`, the triggers' `draw_range`); a new complex unit's bob phase
`u · 2π` stored once (005ece5a, `World::draw_bob_phase`); the lava angle `u · 2π − π` stored once (004adb42);
`random_fraction` stays for the stored sites. Also from the same reading:
- ObstacleDetected's threshold is whole milliseconds: `round((float)(range(0.75, 1.25) ·
  4000))` by `fimul`, `fstp`, `fistp` (0061bd65), compared with the blocked time as an integer.
  Ported. The 0.5 and 1.5 scalings for some classes and goals (0061bd7c..0061be05) are a **[gap]**.
- The movement shares (`FUN_00495033`): the air share's scaling draw, its clamps, the target's
  air fraction (`fild`/`fidiv`) and the blend by attribute 111 stay on the stack until the
  store at 0049535c; the sea share's likewise until 0049552f, after the `min` with what air
  leaves. The two `share += range(..)` are one rounding each (`fadd`, `fstp`). Ported in
  `computer::selector`.
- The start's are compared unrounded too since 2026-12-12 (port/start1): a town point's idle
  pick (`make_town_point`), and the restart's destination and aggressiveness
  (`computer::area_groups::destination`, `Aggressiveness::randomize` 0045af9b).

### 7.18 Units and projectiles made in a tick wait for its end (2026-11-27)

Every unit placed and every projectile launched while a tick runs, its commands included, now
waits for the tick's end, where its maker's player adds it, players in index order
(`RTSPlayer::AddPendingUnits` 0055f8bb → `EEPlayer::AddUnit` 005549d1, `game::active`), and
joins the active list at the next tick's flush **[sure for the code]**. Before, the port asked
at once: two players' units or shots made in one tick joined in making order, not grouped by
player, and a unit or shot a command made joined a tick early. Measured on the PC before and
after: the offline replays of neoee-21 and neoee-22 agree on the same 111 ticks (first
differing after ticks 112 and 111, the units' sum one low, as 7.14's tick 111); the dry battle
(`cargo battle`, 300 units a player, 600 ticks) keeps every player's survivors (257, 301, 246,
301) and 43 shots in flight, and its checksum changes (b1214bb41b513302 to bac7eb774a48398c),
as the shots now take their turns grouped by player.

### 7.19 The computer players' resource centers, checked against the captures (2026-11-27)

`port/computer4` gave the computer players' resource centers their own site lists
(`computer::centers`), the mineral search (`computer::minerals`) and the hostile pick without
a defeat test. `cargo capture replay` of neoee-21 and neoee-22 agrees on 111 ticks before and
after (the tree this branch started from, merged with main; neither capture has a computer
player). `cargo battle`: alive 257/301/246/301 and 43 shots in flight before and after; the
checksum moves (b1214bb41b513302, computers 13442f0bbfb945f4, to 3c494397862f0f02, computers
4273f6c77d42a1f4) because the centers' saved words, which the checksum covers, changed shape.

### 7.20 The computer players' gatherer assignment, checked against the captures (2026-11-27)

`port/computer5` ported the resource manager's gatherer lists and `AssignGatherers` (0048a554;
`notes/computer_players.md` 3.2.2). `cargo capture replay` agrees on neoee-21's 112 ticks,
neoee-22's 189 and neoee-23's 203 before and after (no capture has a computer player).
`cargo battle`: alive 257/301/246/301 and 43 shots in flight as before; the checksum moves
(0d87030470eca9c2, computers d3354d07e66e5534, to 7f1baca3e5ea9422, computers
4b7077c430f9bbd4) because the computer players' gatherer lists are now kept and hashed. Merged with main
(batch 6) the same counts hold and the battle's checksum is 262dc1e978041a5d (computers
427e02e995ceeee3).

### 7.21 trace26: tick 203 is a fishing boat's short path (2026-11-27)

**trace26** (live run 26, `game/parity/neoee-26.log`, hosted from 38e5c2b; 203 ticks agreed
again) **[sure]**. From tick 199 to the extra draw: one think, at tick 201 with the time 10050
(`FUN_0043f91a`, ECX 0f66e050), which assigns (`AssignGatherers` 0048a554, never
`FUN_0048a1ae`). Its last pass, the free boats (`FUN_0048a2b9`, the order from 0048a377),
sends player 2's two Fishing Boats (object 108) 0x0200001c and 0x0200001d to the fish 0x51e
(`OrderGather_0048c81c`), each giving up its place (from 0048c8a2) and taking one on the fish
in MoveToResource's entry (from 00610657, the gather goal's entry switch calling 006106f9).
In tick 203 boat 0x0200001d enters Idle holding the place (005f007a from 0061b186), which
wakes a waiter: the draw.

**Two port faults** **[sure]**:
- **The scheduler held fifteen computer players.** A scenario file has 17 player slots; the
  header's second word is the players in use, the world included (4 here), and the original
  plays that many (the out-of-sync dumps list players 0 to 3). The port's peer keeps all 17,
  and `scenario_computers` made every computer slot below 17 a computer player, so the interval
  was 1000 / 15 = 66 ms and player 2 thought every 30 ticks (1, 31, ..., 181, 211) where the
  original's two computers at 500 ms give every 20 (1, 21, ..., 201). Both lists hold ticks 61
  and 181, which is why the personnel sub-group's draws agreed. Fixed at the edge: the mask is
  held to the players in use (`play_command::scenario_computers`, `CollectComputerPlayers`
  0042f30a). The world itself still has 17 players **[gap: the peer should make only the
  players in use]**.
- **The gather reach of a path's end was a stand-in.** With the assignment at 201, the port's
  0x0200001d (at 70.16, 63.53) planned three tiles to a standing point (73.45, 61.45) of the
  fish at (72.12, 60.50) and walked. The original's delivered path is checked
  (`CheckPathReachesTarget_00611065`, slot 18) by `GatherDistanceWithinReach_006315b7`:
  `4d² < ((1.42·0.05 + max(r_fish, r_boat) + 1)·1.42)²`, about 4.98 against 4d² = 10.7, so it
  falls short and the evaluator's first step (slot 3) sends the boat Idle in tick 203. The port
  tested whether the end tile touched the footprint. Ported: `World::point_in_gather_reach`
  (`behavior::reach`), from a complex resource's position or a simple one's tile centre.

**Result**: offline replays agree on all reported ticks of neoee-23 and neoee-26 (204 each;
the harness holds the client at the first mismatch, so neither capture goes further), and on
neoee-21's 112 and neoee-22's 189 as before. **Next**: a live run past 204.

### 7.22 The death sequence (2026-11-27)

Bodies now run the original's death actions (`game::death`, `notes/actions.md` 3.4) in place
of the port's timer of the death and decay animations' lengths. What changes for the checksum:
a body keeps its tile term (with 0 hit points) until Dead, which for a land unit is its death
animation, two ticks and its class's rot time (40 s for most soldiers) rather than the two
animations' lengths; a hunted animal keeps its body until its food is gathered or rots away at a
unit every 4 s; and a **dying building draws twice from the synchronized generator every tick**
while it sinks (`EEPMBuilding::UpdateCollapse` 0054bf34), some 310 ticks on level ground, which
the port did not do before. Offline, neoee-21, -22 and -23 agree on 112, 189 and 203 ticks, as
on main without it (nobody dies in them); `cargo battle` keeps its survivors (257, 301, 246, 301) with a new
checksum (the bodies' actions and timers). Not ported: ships' and aircraft's sinking and crashing
and their own end of Dying **[gap]**.

## 8. x87 rounding

The original is an MSVC 6 x87 build: it computes on the FPU stack and rounds to `f32` only when
it stores to memory. The port computes each `f32` operation correctly rounded. Where the original
keeps an intermediate on the stack across operations, the two can differ in the last bit, and a
last bit is enough to move a unit across a tile edge and change the checksum. This section says
what precision the stack holds, where the simulation keeps intermediates, and how the port can
reproduce them exactly.

### 8.1 The precision control word: 53 bits, round to nearest **[sure]**

The simulation's FPU runs in **53-bit precision (`_PC_53`) with round-to-nearest**, not 24-bit
and not 64-bit:

- The engine wraps the control word in four exports, `lle:UMSetFloatingPointPrecision` 1007e067
  (`_controlfp(p, _MCW_PC)`), `lle:UMGetFloatingPointPrecision` 1007df8d,
  `lle:UMSetFloatingPointRoundingMode` 1007e079 (`_controlfp(r, _MCW_RC)`) and
  `lle:UMGetFloatingPointRoundingMode` 1007dfbe. `0x10000` is `_PC_53`; rounding mode `0` is
  `_RC_NEAR`.
- **The physics thread** (`RTSPhysics::Main` 005532fb) sets `_PC_53` once it starts, then after
  **every** message it receives (`TSThread::Receive`) checks the precision and the rounding mode
  and puts back `_PC_53` and `_RC_NEAR` if anything changed them, before it handles the message or
  runs owed ticks. The control word is per thread, so this holds for every tick and every command
  the simulation applies.
- The main thread does the same: `GameMain_00535ca7` sets `_PC_53` before building the fast square
  root table, and `InitializeEngineSubsystems_005360ca` re-asserts precision and rounding after
  each subsystem it starts (threads, timers, window and rasterizer, input, sound, databases, game
  managers). The loading thread (`LoadingWindowThread_005344fb`), data preloading
  (`EEDataPreLoading::Main` 004ce947), `Empire_Earth_cpp_00536308`, `FUN_005110fe` and
  `EEUserInterface_cpp_006603c4` do too. The C runtime's own start-up sets `_PC_53` as well
  (`FUN_00683914`, `_controlfp(0x10000, 0x30000)`).
- Direct3D: the display DLLs call `SetCooperativeLevel` (`IDirectDraw7` slot 0x50) in
  `dx7hrdisplay:DX7Screen::Capture` 1000c3c6 and `DX7Screen::Release` with `0x413`, `0x80`,
  `0x513`, `0x691` and `0x408`: multithreaded, normal or exclusive full screen, never
  `DDSCL_FPUSETUP` (0x800) nor `DDSCL_FPUPRESERVE` (0x1000) **[sure]**. Without
  `FPUPRESERVE`, Direct3D 7 switches the calling thread to single precision **[likely: the SDK's
  documented default, not read from code]**, which is why the main thread re-asserts `_PC_53`
  after creating the rasterizer. Direct3D runs on the main and render threads; the physics
  thread never calls it and restores its own control word on every wake-up anyway.

The developers clearly forced 53 bits on purpose, for lockstep. It decides the approach: at
`_PC_53`, every `fadd`, `fsub`, `fmul`, `fdiv` and `fsqrt` rounds its result to 53 bits, which is
**IEEE `f64` arithmetic** (the 15-bit exponent range differs only for overflow and subnormals,
which no game value reaches). A store `fstp dword` then rounds that `f64` to `f32`. So any x87
expression in the simulation is reproduced **exactly** by doing its operations in `f64` and
converting to `f32` at precisely the original's stores. For a single operation between two
stores, `f64` then `f32` gives the same bits as one correctly rounded `f32` operation (53 ≥ 2·24
+ 2, so the double rounding is innocuous for +, −, ×, ÷ and square root); the port's `f32` code is
therefore already exact wherever the original stores after every operation, and differs only
where the original chains operations on the stack.

Two consequences follow. 24-bit precision would have made most of the port exact for free; it
is not the case. And 64-bit (extended) precision would have needed a soft-float `f80`; it is not
needed either.

### 8.2 Reading where the original rounds

Ghidra's types are a guide, not proof. `float10` marks a stack value, but Ghidra also folds a
store-and-reload into an expression: `EEUnitClass_cpp_0061de61` reads in pseudocode as
`ROUND(fVar4 * _DAT_00832090)` with the product apparently unrounded, while the instructions at
0061e074 are `fild`, `fmul dword [0x832090]`, **`fstp dword [ebp+8]`**, `fld`, `fistp`: the
product is stored as `f32` first, and the port's `ceiling(hit as f32 * 0.1)` is exact. Every site
below was checked against the disassembly (`llvm-objdump -d --disassemble-all` on
`binaries/Empire Earth.exe`; the protector marks `.text` as data) where it is tagged **[sure]**.

Other rules of the build **[sure]**: `(int)x` calls `_ftol` (0053ba92, 587 call sites; the
classic chop-mode `__ftol` 00968808 has one), which does `fistp qword` under round to nearest and
then steps the result toward zero, so it **truncates the unrounded stack value**, not its `f32`
store; the result is the low word of the 64-bit integer, so it wraps outside `i32` and gives 0
beyond `i64` (`X87::truncate`; Rust's `as` saturates instead). Ghidra's `ROUND` is
`fistp` under the thread's round-to-nearest, so ties to even (`scalar::round_ties_even`); a
function returning `float` leaves its result **unrounded** in `ST0`, and the caller decides
whether to store it; `sqrt` (`msvcrt`, 00683738) takes and returns `double` and is `fsqrt`,
correctly rounded at 53 bits.

### 8.3 Simulation sites

| Site | Original | Port | Stack chain in the original | Port today |
| --- | --- | --- | --- | --- |
| Distance to the waypoint | `EEPMLand::UpdateMovement` 0054d7ae: `dx`, `dy` subtracted on the stack, squared and summed, stored as `double`, `sqrt` in `double`, compared with `0.05f` as `double`, then stored `f32` (0054d862 to 0054d898) **[sure]** | `motion.rs` `steer`: `sqrt(dx * dx + dy * dy)` in `f32` | four operations and the comparison unrounded | **matched**: `motion::waypoint_distance`, the root compared unrounded with 0.05 |
| Speed controller | `EEPhysicsModel::UpdateSpeed` 0054858e: accelerate `dt·a + v` kept on the stack, compared with the top speed and the distance, returned unrounded; decelerate `v − c·dt·a` (`DAT_0082cbf0`) compared with `0.005`; the caller stores it once (`fst dword` 0054d92c) **[sure]** | `motion.rs` `throttle`: `speed + accel * DT` and `speed - accel * DT` in `f32` | the product and the sum, one rounding | **matched**: `motion::speed_change`. Also the cap on the last waypoint is the distance itself (the port had `distance / dt`) |
| Step along the facing | 0054d93a: `speed·dt` stored `f32`, then `GETransformation::Apply` (lle 10004b0e) forms each component as a dot product on the stack, one store each, then `GE3DPoint::operator+=` **[sure]** | `unit.x + fx * speed * DT` | `fx·(speed·dt)` with `speed·dt` rounded first | **matched**: `physics::step_along`, for land, ships, helicopters and airplanes |
| Facing and turning | `Turn_00548266` (4 `float10`), `UMArcTan2` (lle, `x / sqrt(x² + y²)` into the `UMArcCos` table), `UMCos` table for `SetOrientationYPR` | `scalar::atan2`, `sin`, `cos` | table index from an unrounded quotient; the error's difference and wrap, `a·dt` and the new rate, the step compared unrounded **[sure]** | **matched**: tables (`rts_engine::trig`, 8.6), the turn controller (`motion::heading_error`, `turn_rate`, `turn_stopping`, `facing::turning_error`) |
| Pair push and head-on collision | `ApplyOverlapPush` 00549179 (13 `float10`), `ResolveHeadOnCollision` 00548a3c (35), `ResolveContacts` 005498c4 | `collision.rs` `pair_push`, `push_step` | squared distances returned unrounded by `GE2DPoint::DistanceToSquared` and compared against `r·r` and `2r + 4` on the stack **[likely]** | pair push **matched** (`collision::pair_push`, 00549179 read: `dx` and `dx²` on the stack, `dy²` stored); head-on **matched** for land and ships (`game::head_on`; 0054f84c read) |
| Static collision (tile slides) | `EEPMLand::ResolveStaticCollision` 0054e275, base 00549ff3, naval 00550300: no `float10` | `physics.rs`, `motion.rs` `place` | none visible **[likely]** | probably exact; confirm in the disassembly |
| Airplanes | `UpdateMovement` 0054aa2b (10), `UpdateYaw` 0054b132 (10), `ChooseSteeringOrder_005fd12f` (11), `PlanStraightFlight_00621277` (8) | `physics.rs` `fly_step` and helpers | yes **[likely]** | distance, speed, step, yaw (`physics::bank_turn`) and steering (`physics::steering`, through `MakeInverse` and `Apply`) **matched**; flight planning **matched** (`physics::Interpolation`, `lle` 10026113 read) |
| Damage | `0061de61`: `F·W` (`FamilyDamageFactor_004d5f2c` returns on the stack, `fmul` the to-hit), compared with 0, `·A`, `− R`, **one** `fstp` (0061df99 to 0061dfd0) **[sure]**. The elevation rule stores `e·raw` but compares it against `raw ± 1` left on the stack | `combat.rs` `unrounded`: `family * weapon_to_hit` rounded, `* attack` rounded, `- armor` rounded | three operations, one rounding | **matched**: `combat::raw_hit`. The elevation rule's comparison on the stack gives the same choice as `f32` (rounding is monotonic). The friendly tenth is exact (8.2) |
| Splash and elevation factor | `ApplySplashDamage_0061dae6` (8), `ElevationFactor_0061e500` (5, returned unrounded, stored by the caller) | `combat.rs` `own_splash`, `elevation` | `share · hit` one operation, stored (61dd88) **[sure]**; the reach's squared distance left on the stack (`FUN_00406d5e`) against `r²` stored | **matched**: the reach (`shots::in_blast`); the share and the elevation factor were exact |
| Projectile arc and speed | `SolveProjectileTrajectory_0062cbb3`, `FUN_0062814d`: `double` throughout (`notes/combat.md`) | `shots.rs` `launch_angle`, `launch_speed` | the whole formula | **matched** (0062cbb3 and 0062814d read): `UMArcTan` (not an arc tangent of two values), the launch speed divided by `2c²` with `c` the table's cos 45° |
| Projectile position | the projectile is a unit moved by its physics model | `shots.rs` `in_flight` interpolation | not comparable | a model difference, not rounding |
| Conversion cost | `ConversionManaCost_005ffeea`: no `float10` | `conversion.rs` | none | exact |
| Tile pathing | `TileAStarSearch_004a5428`, `ComputeTileSearchCap_004a0e2f`: no `float10` | `rts_engine::path` | none | exact |
| Generator draws | `RandomFloatInRange_005531a8`, `RandomIntInRange_005531c2`: product and sum on the stack, one store | `rts_engine::random` `range`, `integer` in `f64` | yes | **already emulated** in `f64`: the pattern to follow |
| Game clock | `+0x94 += +0x98` in `f32` (5.2) | integer ticks | single additions | exact while the clock stays below 2²⁴ ms (4.6 hours); beyond, `+0xd0 = trunc(+0x94)` sticks, which the port's integer clock does not do **[likely]** |

### 8.4 Recommended approach

Emulate at the sites, in `f64`, with no soft float:

1. Add to `rts_engine::scalar` an `X87` newtype over `f64` (`from(f32)`, `+ − × ÷`, `sqrt`,
   comparisons, `store() -> f32`), documented as "the original's FPU stack at `_PC_53`". A
   value is an `X87` from its first load until the original's `fstp dword`; `store` is the only
   way back to `f32`. A function the original returns in `ST0` returns `X87`. This keeps the
   `f32` rule intact: the restriction to correctly rounded operations is unchanged, `f64`
   operations are correctly rounded too, and the store points are explicit in the types.
2. `sqrt` on `f64` needs a correctly rounded root without `std`: Newton in `f64`, then an exact
   check of `r²` against the input using a two-product (Veltkamp split, no `fma`), or an integer
   root on `u128`. Roughly 60 lines with tests against `f64::sqrt` in the edge's tests.
3. Port the sites in order of reach: the waypoint distance, the speed controller and the step's
   association (every moving unit, every tick), then damage, then the pushes, then airplanes and
   the projectile arc. Each is a few lines once the disassembly says where the stores are; the
   cost is reading, about an hour a function, and the 70-line limit is not at risk.
4. The trigonometry tables (`UMCos`, `UMArcCos`, from `lle` `.data` 0x100d9130 and 0x100e9134)
   matter more than any rounding. Their generator was found from their values and they are
   rebuilt (8.6).

Running cost is nil: `f64` is as fast as `f32` on every target, and nothing needs 80 bits.

### 8.6 What the port does now

- **`rts_engine::scalar::X87`** is the stack: `load` from `f32`, `+ − × ÷` and `sqrt` as `f64`
  operations (an `f32` operand is a memory operand), comparisons unrounded, and `store()` the
  only way back. `truncate` is `_ftol`, `round` is `fistp`. `sqrt_double` is the correctly rounded
  double root (an integer root of the widened significand), checked against the platform's.
- **Trigonometry** (`rts_engine::trig`) is the engine's: `UMCos` (reduce by turns on the stack,
  store `5215.189·|x|`, round to the index), `UMArcCos` (table below 0.9995, the stored-and-
  unrounded series above, `π − x` for negatives), `UMArcTan2` (`acos(x / √(x² + y²))` with the
  quotient stored, ±π/2 when `x = 0`, so **π/2 at the origin**) and `UMArcTan` (the series, coarse
  near 1). Sine is `UMCos(π/2 − x)`, as `SetOrientationYPR` takes it. The tables are
  **constructed, not copied**: entry `i` of the cosines is `cos(f32(i·π)/16384)` rounded to
  `f32`, printed with six decimals and read back; of the arc cosines, `acos(i/32768)` the same
  way (half away from zero on an exact tie). Built at compile time, they equal the user's
  `Low-Level Engine.dll` (`.data` 0x100d9130, 0x100e9134) bit for bit, all 16385 and 32769
  entries (`trig::tests::tables_match_the_users_dll`). They replace the port's polynomials
  everywhere `scalar::sin`, `cos` and `atan2` were used, random maps and the view included.
- **Sites matched** (each with a test that pins the store order against a double reference and
  shows the old `f32` order differing): the waypoint distance, the speed controller, the step,
  damage, the pair push, the airplane's distance, speed and step, the projectile's speed and arc,
  the slope climb (`UMArcCos` of the stored product, 0051216a). `_ftol` sites matched: the flee
  octant (0062f451: `UMArcTan2` unrounded, the product truncated) and the military group size
  (00495569: the generator's draw left unrounded, `Random::range_unrounded`, times the strength;
  the difficulty share times the count). `path::expansion_cap` truncates a root of an integer
  below 2²⁰, which no rounding moves across an integer: exact as it is.
- **Then matched** (tests likewise): the turn controller (`Turn_00548266`: the error's
  difference wrapped on the stack and stored once, `motion::heading_error`, and with the facing
  flag `facing::turning_error`; `a·dt` and the new rate unrounded, held only on the side it turns
  to; the step stored but compared unrounded with the error, and not cut at all when the error is
  0), both stopping sums (`virtual_9` 00548645 and `virtual_10` 0054880e: `k` from the class's
  stored reciprocal, stored; the linear one stored and floored at 1e-4, the angular one compared
  unrounded), the sharp-turn throttle and the slope factor (unrounded test against 0, stored test
  against 1); the airplane's turn away (0054b132: one-sided hold, the yaw from the unrounded
  rate) and steering (005fd12f: the target through `MakeInverse` and `Apply`, squared distances
  unrounded); and the head-on rule (00548a3c, `game::head_on`, read in full in
  `notes/movement.md` 3.2) for land units. `_ftol` and `fistp` casts matched: unit and repair
  prices (005be9d0, the share inside the chain), the delete refund (005546f5, no nudge), build
  times (005efc1f, ties to even), morale (006640e6, 006647f5), civilization bonuses (00669b64),
  class loading (gather rates, amounts, reload milliseconds: 0.051 s is now 1 tick, not 2),
  multiplied stats, upgrade steps (00626ff3), the earthquake's blow (004aa748, with the class's
  damage factor) and the search's squared distance (005ffec0). The other casts in `game` and
  `rts_engine` were checked and are exact as they are (integer operands, floors of stored
  non-negative positions, `_ftol` of a stored value) or have no counterpart in the original.
- **Third pass** (each with a test pinning its stores against a double reference and showing
  the old `f32` order differing). The **remaining path** is the waypoints' cumulative lengths
  (`motion::path_lengths`, `FUN_005e8bac`): pushed farthest first, the farthest's the 3D
  distance from where the unit stood, `(dz² + dy²) + dx²` with its double root stored, each
  nearer one's the next one's plus the segment's stored root; `GetRemainingPathLength_005ec655`
  reads the top one's, so it also counts the straight line from the unit's start to the end, and
  adds no distance. The speed controller reads it from two waypoints up; the head-on rule from
  one (00548e72). The **arrival test** (`virtual_34`, 0054da55) takes the distance measured
  before the step (stored, 0 under 0.05) and the tile stood on before it, not a fresh `f32`
  root after (`motion::land_arrival`). **Flight planning** (`physics::Interpolation`):
  `InterpolateTo` normalizes the offset (stores), scales it by the spacing (stores), solves the
  end's parameter (stored) and steps the parameter by the spacing, stored, compared unrounded;
  as the direction already has the spacing's length, the points lie the spacing **squared**
  apart, not the spacing (the notes said so before). **Splash**: the reach's squared distance
  on the stack against `r²` stored (`shots::in_blast`); the share is one operation, exact. The
  **ships' head-on rule** (0054f84c, now read; `notes/movement.md` 3.2) shares land's geometry
  and stores, with a head-on test within 0.75 at any distance ahead, a five-second wait when both
  stand still (`Unit::head_on_until`, `+0x320`), and `B` pushed by its top speed alone. The
  **order code** (`+0x330`, `Unit::order_code`) is ported: 2 when the static collision gives a
  waypoint up to a blocker (0054e275, 00550300), 8 when a neighbour stops a unit on its last
  waypoint, cleared by conditions 9004 and 9006; with 2, a unit meeting another head-on gives up
  its goal and ends the contact walk. Also: `facing::turn_toward`'s brake (`v − (1·dt)·a`, one
  store, 0054dca6), `ApplyPush` (`x·scale` stored, `y·scale` and the floor's sum unrounded,
  `cap / larger` unrounded, `dt·v + position` stored once) and the last-waypoint stop's squares
  (005492e6).
- **Computer players' casts** (disassembled): the attack timer (0043dd2f: the modifier left
  unrounded on the stack by `FUN_00430feb`, `fimul` the whole minutes, stored, `fistp` to whole
  minutes, then × 60000 as integers, where the port rounded the milliseconds), the epoch timer
  (0046de8c: the draw times the modifier stored, then attribute 94's factor, then × 60000.0f,
  stored, `fistp`), the population target (0042f8c1: both weighted populations summed and divided
  unrounded, one store; then `GetPopulationLimitAdjustment`'s unrounded percent × 0.01f `fimul`'d),
  the research interval (00486924 through 0043118f) and the defence room (00476158: the defending
  share compared unrounded, then (share − it) × count, `_ftol`), all through
  `Computers::modifier_x87` and `X87`. The minute and second fields the setup (`Initialize`
  00431697) copies from `dbcpbehavior` keep whole values: easy and medium take the integers,
  hard takes `_ftol` (0053ba92) of the float, and the minutes are then multiplied by 60000 as
  integers (`imul 0xea60`): the replenish re-arm (attributes 88 and 116, 00431f5e), the aid
  expiry (114 and 115, 00431fd0), a human's reinforced package (4, 00431780) and the expansion
  delay in seconds (97, 00431a2b, times 1000 at 0043de7c), all through
  `Computers::whole_by_difficulty` since 2026-12-21. A scenario's Set AI Variable writes 4's
  hard value as `_ftol(f · 60000)` instead (005b06aa), which `Direct::assist_scaled` keeps. The
  shipped table's values are whole, so only a changed table or scenario sees the difference.
  Checked and exact as they are: the aid coin (a stored
  fraction, `fistp`), the flee search's tile (`_ftol` of a non-negative value, though its chain is
  `f32`), `targeting`'s truncations (already double).
- **Float audit outside the random maps (2026-12-21).** The disassembly was searched for every
  function where one float operation feeds another with no store between, and those whose port
  used plain `f32` were compared one by one. Nine differed, all fixed, each with a test whose
  expected value is the original's arithmetic done by hand in doubles:
  the class attributes for speed (38: `now × change × 0.01f × 1.0` or `change × 0.05f`, one store,
  005b8635 to 005b869d) and flight time (005b8329 to 005b8375); stacked price and time powers
  (00669f76; no effect with the shipped tables, where no object is in two of the unit sets whose
  categories have such a power, so cuts never stack); a fire's first blow (`percent × 0.01f × maximum`, one store, `fistp`, 004af9a3); the
  citizen's waiting spot (the spot's squared distance compared unrounded, 00610cd3); a landing
  airplane's near test (005fd490 to 005fd4b2 and its siblings at 005fd757 and 005fda27); the
  selector's sea share (compared before it is stored, 00495432); a speed-scaled animation's frame
  time (006248c7 to 0062493b); and the deep water depth, whose product 0.75 × scale is not a single
  and was the next one down in the port (00516ed1).
- **Left**: casts in `game::computer` not yet disassembled: the economy's citizen target and resource
  shares, the walls' rows; the upgrade price (via 005544d8) and the
  displacement rings (inside an engine import). `time_cut`/`cost_cut` are kept as `1 − factor`,
  which is exact while at least half is left, and may lose a bit below that (two cuts of the
  shipped 0.3 on one class would: 0x3efae149 kept as 0x3efae148). In `f32` with no original instructions to
  follow, because the port's model there is its own: `units.rs` order steps and `World::within`
  (the port's mover and reach for units on orders), the calamity's travel delay (a **[guess]**
  formula), `paced` (`pace/100`: the original's group speed is an averaged `f32`, not ported),
  and the airplane's distance when turning toward a target without waypoints (`TurnTowardTarget`
  0054ae53, unread). The port's land units still read their yaw directly rather than back from
  the transformation (`UMArcTan2` of the forward axis), and take no pitch or roll; the order-code-2 give-up's choice of
  FindNewResource for a gather goal is **[likely]** (the original reads the goal after clearing
  its queue).
- **What moved (third pass).** `cargo battle 600 4 1200`: alive 450/582/397/594 before,
  446/571/391/592 after, the same every run; 3.24 to 3.34 ms a tick against 3.18 ms before.
- **What moved (second pass).** `cargo battle 600 4 1200`: alive 454/596/372/594 before,
  450/582/397/594 after, the same every run; 3.22 ms a tick against 3.37 ms measured before the
  change on the same, loaded machine.

- **What moved.** Trigonometry from tables shifts every facing by up to a table step (π/16384),
  the origin's angle is π/2, ranged speeds lose a few millionths, arcs near 45° come out at the
  series' 0.7238 rather than 0.785, and the land speed cap on the last waypoint is the distance:
  so outcomes and checksums change (`cargo battle 600 4 1200`: alive 437/598/359/595 before,
  454/596/372/594 after; the same on every run). Cost: about 4% a tick (2.73 to 2.84 ms).
- **Matched on 2026-12-21** (read in the machine code, each with a test): a body tipped in pitch
  and roll keeps `sin(pitch)·sin(yaw)` on the stack for its x column's two sums
  (`SetOrientationYPR` lle 100472d3; `models::oriented` stored it, so muzzles, lines of fire and an
  airplane's turning circle were an `f32` step off on a slope); two boxes that only touch meet
  (`ja` in lle 10026b67; `physical::Bounds::overlaps`); a launch at a target straight below or at
  distance 0 is at −π/2 (0062cbb3); and the editor's height scale is 0x3ed105eb, the `f32` just
  below `1/√6` (00598165; `scenario::elevation::SCALE`), as the simulation's was already.

### 8.5 Test plan for the parity harness

- **Precision under Wine.** The harness runs the original under Wine on an Apple Silicon mini,
  so its x87 is Rosetta 2's emulation **[gap]**: whether Rosetta honours the precision control
  bits is the first thing to check, since an emulator that always computes at 64 bits would make
  the reference itself differ from real hardware. A probe: in the original, after `_PC_53`,
  `(1 + 2⁻⁵³) + 2⁻⁵³` must give `1` (64 bits gives `1 + 2⁻⁵²`); read the result through the
  out-of-sync dump or a damage value built to expose it.
- **Distance.** A unit at `(x, y)` and a waypoint at a tile centre where `f32` and `f64` sums of
  squares differ, such as `dx = 0.1`, `dy = 0.3` from a non-representable start: the speed on the
  last waypoint (`min(distance)`) and the arrival tick differ by a bit, then by a tile edge after
  enough steps. Compare positions per tick (§7.5 probes).
- **Speed.** A class with acceleration `a` and top speed `v` such that `v_k + 0.05·a` lands within
  an ulp of `v`: the tick the unit reaches top speed.
- **Step association.** Any unit moving at a facing with `sin` not a power of two, for many ticks;
  the port's `(fx·speed)·DT` drifts from `fx·(speed·DT)` within tens of ticks.
- **Damage.** Search the tables for an attacker and target with `F·W·A − R` within 2⁻²⁰ of `k +
  0.5` in `f64` but on the other side of it after three `f32` roundings; one hit shows the
  difference in hit points.
- **Projectile arc.** A catapult shot at a distance where the `f32` and `f64` discriminants give
  flight tick counts differing by one.

### Checks waiting on the first live run

- Computer players' prices under the Cheat toggle (`notes/computer_players.md` 4.2.1): in a
  random-map game, does a computer player pay a hundredth of each price? Compare its stockpile
  after its first purchases with the port's.
- Computer players' build and training times: the user remembers them building as if without
  timers. The code gives them human times for units, buildings and upgrades and half the time
  for epochs (`notes/computer_players.md` 4.2.1). Time a computer player's first buildings, units
  and epoch advance against the port's.
- Computer players' end statistics: the user finds their resource rows hard to square with what
  they field. Rows 7 to 11 count only deliveries (`DeliverResources` 0062f4d3), so a player paying
  a hundredth gathers little for a large army; resources gained without a delivery (the first
  think's 100 gold and iron, tribute, any other grant) never show there. Compare a computer
  player's rows 7 to 11, its stockpile and its army in the original and the port.


### Projectiles and the models

The original's ballistic projectiles leave from the launcher's weapon mount, aim at the target's
`attack` tag point and strike by the engine's physical-model test (`notes/combat.md` 2.5.3).
The port does the same once a world is given the models (`World::set_models`, `game::models`);
the parity harness does not give them yet (its files are another agent's), so its world keeps
the stand-ins and its checksums are unchanged. Once a parity game has arrows, shells or bombs in
flight the stand-ins will differ from the original: the harness should then build the table as
`world_builder::model_table` does and call `World::set_models`.

### 7.23 The path's end is the deque's back, checked against the captures (2026-11-28)

`port/economy6` moved `SnapLastWaypoint` (005ee3d2) from the nearest waypoint to the path's
last: the unit walks to the deque's front and pops it there (`FUN_005ec69d`,
`PopReachedWaypoint` 005edcf4), so `FUN_0059842d`, the back, is the path's end
(`notes/movement.md` 1.7). With it, a waiting citizen's spot is the point `FUN_0062bfca` fits it
at with its tile's height (`notes/citizens.md` 6.3), an Airport's surrounding tiles ring its
runway, and the gather reach measures a carcass from its dead aim point. `cargo capture replay`
agrees on neoee-21's 112 ticks, neoee-22's 189, neoee-23's 204 and neoee-26's 204 before and
after, merged with main: no capture's path before then ends off its nearest tile on a goal with
a point of its own.

## 9. What the original itself answered: `cargo evidence` (2026-12-15)

Most tests compare the port with itself: two port worlds, a save and its load, a synthetic
client. They pass as well when both sides are wrong alike. The checks here cannot, because the
answer they expect came from the running original (NeoEE v2.00.3750 on the user's PC, 2026-11-27).

`cargo evidence` runs them all and lists each as `compared`, `SKIPPED` (with the file that is
absent) or `FAILED`, then the tests elsewhere that use the original's files, then what nothing
recorded covers. `cargo evidence --require` also fails when anything was skipped; use it on a
machine that has the files, as the gate. Each check is also a test
(`tools/xtask/src/evidence_command.rs`, `checks::*`), and `.config/nextest.toml` makes `cargo
nextest run` show their lines at the end, so a green run says what it compared.

### 9.1 The evidence there is

| Evidence | What it holds | Where it is used |
| --- | --- | --- |
| Recordings `game/parity/neoee-N.log`: 21 that reached play (5 to 17, 19 to 26) | every datagram of a game `cargo parity host` hosted, one person, one physics tick a grant, rate 20. 13 play `parity-basics-1x.scn` (50 ms ticks, up to 204 checksums), 8 `parity-basics.scn` at its own speed 1.5 (75 ms, up to 120). **No player order in any**: the client's inputs never went back into a tick | `recording_neoee_*` (11, 12, 13, 20 to 23, 26 replayed), `the_numbers_are_the_recordings` (all) |
| Draw traces `game/parity/trace*/draws.log`: 11 | each draw of the synchronized generator with its state and stack (7.12). Ticks 0 to 120 of both games, 199 to 203 of the first | `the_numbers_are_the_recordings`, and through `evidence/` the rest |
| Out-of-sync dumps `game/parity/neoee*-oos-tick*.log`: 10 | every complex unit's fields and the counters at ticks 0, 1, 2, 6, 40, 53, 54, 110, 111, 120 | `dump_neoee_*`: each unit's id, owner, object, tile, hit points and action, and the counters. The other fields (position, velocity, animation, goals) are not compared yet |
| Saved games the original wrote, `game/saves/original`: 52 | whole random-map games in play, mostly with computer players; no ticks between them | the crates' own tests (`cargo evidence` lists them): the files read and write back, the load, the map's diamond, cliffs and golden maps |
| `binaries/Low-Level Engine.dll` | the sine and arc cosine tables | `rts_engine::trig`, entry by entry |
| `game/parity/live-13.log` and neoee-1 to 4 | joins that never reached play | the join's bytes, in `lockstep`'s tests |

The recordings of one scenario that reach a tick all report the same checksum for it, so each
number below was seen in as many runs as reached it (for the 1.0 file 13 at tick 0, 4 at tick
203).

### 9.2 The committed numbers

`evidence/*.tsv` holds what those files say, without names, addresses, chat or a unit's fields:

- `evidence/parity-basics-1x.tsv` and `evidence/parity-basics.tsv`: a row a tick: the checksum
  the original reported (its 0x32), its generator's state (the traces) and the draws it made in
  the tick. A tick whose dump was asked for sends no checksum, so that comes from the other runs.
- `evidence/dumps.tsv`: each dump's counters and the sums of its units' hit points and tiles.
- `evidence/recordings.tsv`: packet captures of real games, a row each (`cargo evidence add`):
  how many ticks the original reported and a digest of what it said, so that only that recording
  passes, and how many of them the port must agree with, the least count a check in the code has.

**Every number there is the original's; none was computed by the port.** The sums were taken over
the dumps' text. `the_numbers_are_the_recordings` reads the recordings and traces again and
requires the same numbers, when they are present. A trace's ticks after the harness stopped
granting are left out (the client had become its own host, at a step nobody chose).

Together they check each other with no port in between: nine dumps' `hit points + tile y + tile x
+ current PT + generator + messages` equal the checksum *other* runs reported for that tick,
which confirms section 2's combination (not its message count, 0 in every dump, nor a held
unit's or a projectile's term, for there was none), and 925 recorded draws lead from state to state by 5.4's
formula. On a machine without the user's files those two checks still run, through
`game::parity::{unit_term, combine}` and `rts_engine::random`.

The port's own answers (battle checksums, `World::checksum`, the replays' logs) are not
evidence of this kind and must not be added to `evidence/`.

### 9.3 What it found on its first run **[sure]**

- **A scenario's own speed was not played.** `parity-basics.scn` carries speed 1.5, the original
  runs it at 75 ms a tick, and the port started it at speed 1.0: it left neoee-12 at tick 4. Every
  start of a fresh scenario (the app's too) passed no world chunk to `game::original::load`, and
  the chunk holds the speed (`EEPWorldHelper::CopyToGameState` 0053fe1f). Since 2026-11-27 only
  the 1.0 copy had been replayed, so nothing showed it. With the file's speed the port agrees on
  all 120 ticks at 75 ms. The rest of the chunk comes with it, as in the original: the teams, the
  time of day, the locks (Waterloo's locks its teams) and the counters. A campaign at 1.5 now
  covers 75 ms of game time a tick, so anything timed in ticks against one (a campaign script's
  `M:SS`) comes later in the game than before.
- **A file's town points had the wrong ids.** The dumps have player 2's four path points at
  0x020000c8 to cb, the file's next serial (200) on; the port numbered them from past its last
  unit, 0x1f, and the checksum holds no ids. So every unit a player with towns made later in a
  scenario had an id too low by the number of its points (200 where the original gives 204), and
  messages name units by id. The serials are now restored before the points are numbered
  (`RTSPlayer::Load` 0055fc01 reads `+0x458` with the record). The file's player 2 has four
  empty PathPoint entries of older points, which the original passes over, so a game saved at
  tick 0 starts its points anew past them too.
- **The port's dump lacked the town points**, which the original lists (`game::oos_dump`).

### 9.4 Faults it must catch

`evidence_command::tests` and `original_turns` put each fault in and require the failure: a draw
too many at tick 60 (named at tick 61), a unit too many, seven wrong combinations of the checksum
(a term left out, x for y, exclusive or for add), a generator with another constant, and the
messages of a tick sorted by player or run backwards. The last is checked by fixtures read from
005470b0 alone, since no recording holds two messages.

### 9.5 What is missing

- **A random map in sync, and a recorded saved game.** `capture replay` plays both since
  2026-12-20 (`notes/private/parity-runbook.md` 11). Of the original's there are two random maps:
  neoee-29 (two people, two computer players, a person's orders) and neoee-30, with the saves
  NeoEE wrote during them (`--save` compares one unit by unit). The rebuilt map and its units are
  the save's, and since 2026-12-20 neoee-29 agrees to its end: all 269 checksums, some 2,150
  ticks, and its save unit by unit. `evidence/recordings.tsv` holds how far each recording
  agrees, and the number never goes down. No game resumed from a save has been recorded.
- **Unit fields.** The dumps hold each unit's position to six decimals, velocities, animation and
  frame. The port's dump does not write them. Comparing them would show a drift long before a
  tile or a draw changes.
- **What the checksum does not hold.** Since 2026-12-20 `--save` also writes the port's world over
  the original's own save (`game::original::save_players`) and compares every field of every
  unit's and player's record, as the original words them
  (`tools/xtask/src/capture_records.rs`). neoee-29 agreed on every checksum and differed in the
  fish's bob, unarmed buildings' animations, birds' flight time, load and reload, the citizens'
  action timer, the herds' goals and the last waypoint's height (`notes/units.md`,
  `notes/movement.md`), all the port's own. It lists apart the fields the port never writes.
  Still apart, each read by nothing found in play: a goal's serial id and the time it was made
  (`+0x14`, `+0x10`), the action it resumes (`+0x8`), a waiting point once cleared (a gather
  goal's, a contact's `+0x118` with `+0x214` at -10000), and a builder's shown item (`+0x25c`).
- **Everything 9.1 says no recording reaches**: section 13 of `notes/private/parity-runbook.md` ranks
  the next recordings.
