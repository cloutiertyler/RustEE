# Network messages and turn timing

How the original encodes each game command on the wire, and how the host times communications
ticks, adjusts them to latency and compares checksums. Sockets, discovery, the handshake and the
framing of one message on a connection are in `notes/network_transport.md`; the message-recorder
file format is in `notes/recorded_games.md` §3–4. Addresses are `Empire Earth.exe` unless they
start with `100` (`Low-Level Engine.dll`). Tags: **[sure]** read in the code, **[likely]** read
but with an inference, **[gap]** not found.

## 1. The message model

A game command is an object derived from the engine's `NEMessage` through the game's
`EEMessage`. Its virtual table (the base is 00824b0c) has `ExportMessage` in slot 6,
`ExportSize` in slot 7, `ImportMessage` in slot 8 and `Execute` in slot 10 (vtables read from the
binary, e.g. `EEMAttackUnit` 00824ed4 → 004b3b08, 004b8d0c, 004b3b9d, 004b3958) **[sure]**.
Slots 2–5 are the engine's `GetCanSendWhilePaused`, `GetCountsTowardsPlayerInputThrottle`,
`Get/SetSendToAllAndWaitMessageID` (import table 008231b0..bc) **[sure]**.

**Commands act on the sender's selection.** Almost every unit order names only its *target*
(a unit id, a point, a tech); `Execute` applies it to the originating player's current selection
(`player+0x9bc`, built into active groups by `FUN_005dd18b`), e.g. `EEMAttackUnit::Execute`
004b3958, `EEMCastCalamity::Execute` 004b455d, `EEMRemoveImprovement::Execute` 004bba03
**[sure]**. The selection is therefore simulation state, changed only by the selection messages
of §3.3, which travel through the same communications ticks as orders **[sure]**.

Sending: the UI builds the message with its own constructor (e.g. `FUN_004039f2` for 0x66,
`FUN_00401a41` for 0x56, `FUN_00401dd5` for 0x75) and hands it either straight to the
communications object (`DAT_0091984c` vtable slot 6, which is the engine's
`NESynchronousServer::ProcessLocalUserInput`, import 008235ec, with slot 0xff) or to the game's
outgoing queue (`QueueMessage_0066192f`) **[sure]**.

### 1.1 Header **[sure]**

Object layout common to all: `+0x00` vtable, `+0x04` reference count, `+0x08` type,
`+0x09` for-specific-slot (0xff everyone), `+0x0a` originating slot, `+0x0b` engine flag
(`NEMessage::NEMessage` 1000848c). The game adds `+0x0c` and `+0x0d` (`FUN_00404b58`).

| Wire byte | Object | Width | Meaning |
| --- | --- | --- | --- |
| 0 | `+0x0b` | u8 | engine flag; 0 in every game message (`ExportHeader` 1004d025) |
| 1 | `+0x08` | u8 | type, the index into `NEMessage::sConstructors` |
| 2 | `+0x09` | u8 | for-specific-slot, 0xff = everyone |
| 3 | `+0x0a` | u8 | originating slot; `Execute` acts for this player |
| 4 | `+0x0c` | u8 | the game's extra byte, written by every game `ExportMessage` |
| 5.. | | | the fields of §3, little-endian, packed, no padding |

- **The `+0x0c` byte is the sender's selection stamp** (corrected 2026-12-14; it was read as
  carrying nothing because no constructor and no `Execute` writes or reads it). The sender's
  communications object stamps it as it sends (`EEClient::HandleUserInput` 004b0aa3, the
  client's vtable `+0x48` that `ProcessUserInputMessage` lle:10052903 calls after the rate
  limit): a selection message (0x48 to 0x4b, 0x4e to 0x50, 0x76, 0x82, 0x84, 0x96) raises the
  client's counter `+0xf3` by one and carries the new value, and the selection is applied at
  once on the sender (`FUN_0055636c`, `+0xf4` set around it), unless `+0xf5` is set (then
  nothing is stamped); every other game message (the RTTI cast to `EEMessage`, type descriptor
  `0089f500`, which every game message derives from) carries the counter as it stands. On receipt (the communications tick's message loop,
  `FUN_005470b0`) a selection message goes through `ExecuteSelectionMessage_004b18c5`, which runs
  it and stores its stamp for its player (`comm+0xe2+slot` on a client, `+0x338+slot` on the
  host); any other game message goes through `ExecuteSelectionMessage_004b1a29`, which runs it only
  when its stamp equals that stored stamp, or it is 0x91 (or 0x7c, on a client), and otherwise
  empties the player's selection (`EEPlayer::UnselectAll` 0055c618) and copies the
  player's selection (`player+0x9bc`) into another group (`EESelectedGroup::CopySelection`
  005f92ff, its `this` lost by Ghidra **[gap: which group]**) without the order. Messages a peer refuses are dropped before the stamp, so
  in play the stamps agree: every game message in `game/parity/*.log` carries its sender's last
  selection stamp. Since 2026-12-14 the port stamps its own messages the same way
  (`original_guest_orders::Orders`, and `Orders::stamp` for chat, civilization messages and the
  host's timer, which bypass the queue) and its decoder runs the test
  (004b1a29, `original_orders::Selections::apply_with`); before, it
  wrote 0 everywhere and ran every message.
- `+0x0d` is the base constructor's second argument: 1 for 0x48, 0x49/0x76 and 0x9a, 0 elsewhere.
  It is never exported, so it never crosses the wire **[sure]**; who reads it is a **[gap]**.
  That the export was meant to carry `+0x0d` (an off-by-one in a shared macro) is a guess.
- Width checks: each `ExportMessage` asserts that header plus fields equals `ExportSize`
  (e.g. `ESVerify(theLocation == theMessageSize)` in 004b3b08), so the sizes below are exact
  **[sure]**.
- Receive: `NEMessage::ConvertMemoryToMessage` (1004cfee) reads byte 1 and calls the constructor
  registered for that type. Types 0x41–0xfd all go to `EEMessage::Create_004b1b31`, a switch that
  allocates the class, calls the base constructor with type 0xff and runs the class's
  `ImportMessage`, which reads the header back (`ImportHeader` 1004d071) **[sure]**. A type with no
  case asserts "Undefined message type" (004b1b31) **[sure]**: 0x45, 0x69 and 0x9d have none.

### 1.2 Strings **[sure]**

`UWideString::Export` (10080eff): a `u32` equal to `strlen + 2`, the bytes up to the first zero
byte (`strlen` on the stored buffer), then two zero bytes; `GetExportSize` is `strlen + 6`
(100810d7). Used by 0x5a, 0x7d, 0x7e/0x7f. The bytes are characters of the C runtime's code page,
1252 in the English game (`original_room::saved::widen`), so the port writes and reads in-game chat
through it (`won::playing::chat_bytes`; UTF-8 until 2026-12-22, which spoiled accented letters).

## 2. Where commands travel **[sure unless marked]**

- **Client to host:** a client's local inputs wait in a queue and ride on its next
  `NEMCommunicationsTickResponse` (type 0x27), at most 255 per response
  (`NESynchronousClient::ProcessCommunicationsTickMessage` 10052a16,
  `NEMPlayerInput::AddPlayerInput` 1004dea2).
- **Host to everyone:** `NESynchronousServer::SendCommunicationsTick` (10054ab8) builds one
  `NEMCommunicationsTick` (type 0x26) and moves pending inputs into it, oldest first, while
  `ExportSize(CT) + ExportSize(next) + 0x1c ≤ 0x23f` (575 bytes); the rest wait for the next CT.
- **Embedded inputs have no length prefix.** `NEMPlayerInput::ExportMessage` (1004df3c) writes a
  `u8` count and each input's full export back to back; `ImportMessage` (1004e01c) rebuilds each
  with `ConvertMemoryToMessage` and advances by that object's `ExportSize`. A reader must know
  every type's size, so an unknown type desynchronizes the rest of the CT **[likely]**.

| Message | Type | Wire after the 4-byte header | Constructor |
| --- | --- | --- | --- |
| `NEMCommunicationsTick` | 0x26 | `u32` CT number (`+0x1c`), `u8` PTs to perform (`+0x21`), `u8` PT rate (`+0x20`), `u8` generate checksum (`+0x22`), `u8` dump the world (`+0x23`), `u8` n, n inputs | 10008f87; export order from `recorded_games.md` §5 |
| `NEMCommunicationsTickResponse` | 0x27 | `u32` `+0x1c` (client's `+0x10`; the getter is `GetServersCommunicationTick` 1000261d), `u32` `+0x20` the CT number acknowledged, `u16` `+0x24` average PT time, `u8` n, n inputs | 100090e5, export 1004e223 |
| `NEMWorldDatabaseChecksum` | 0x31 | `u32` PT trigger, `u8` dump | 100099cd |
| `NEMWorldDatabaseChecksumResponse` | 0x32 | `u32` CT number, `u32` checksum | 10009a82, export 1004ed86 |

The client acknowledges every CT: a CT number at or below the last one is not applied again, but
the cached response (with the same inputs) is sent again, so a resent CT is harmless
(10052a16). The client hands a new CT to the game (its vtable slot 0x44), which turns it into
the `NEMPhysicsTick` the physics thread consumes (`notes/world.md` §6.2).

## 3. The game messages

Columns: wire offset in bytes from the start of the message (the header is bytes 0–4), width,
the object offset it is copied from, and the meaning. `p` is a map point, two `f32` (`+0x10` then
`+0x14` unless noted). Size is the whole message. Layouts are read from each class's
`ExportMessage` (its `ImportMessage` mirrors it); the class for each type is from the factory's
vtables (004b1b31) and the constructors. Every layout row is **[sure]** for widths and order;
meanings carry their own tag. "Port" is the `game::command::Action` and its wire tag in
`crates/lockstep/src/wire.rs`.

### 3.1 Unit orders (on the selection)

| Type | Class (Execute) | Size | Fields from byte 5 | Port |
| --- | --- | --- | --- | --- |
| 0x4c | AttackUnit (004b3958) | 10 | 5 u32 `+0x10` target id; 9 u8 `+0x14` shift flag: copied to the group (`+0xb5`) and `SetGoal_005dd436`; any but 0 appends (`notes/actions.md` 5.5) | Attack 2, queued `Action::Queue` 52 |
| 0x4d | PathTo (004b9d7b) | 21 | 5 u32 `+0x10` facing yaw; 9 f32 `+0x14`, 13 f32 `+0x18` the target, each a tile + 0.5 (sender `FUN_0040373e`; which is x is **[gap]**); then the four flags below | GroupMove (save tag after BuildGate), one per selected unit (`game::group_move`) |
| | | | 17 u8 `+0x1c` no-engage (the right click's: bit 1 of the key state clear; 0 carried as `game::group_move::ENGAGE` since `port/groupmove6`, into each member's goal, `Facing::engage`; the port's own moves write 1), 18 u8 `+0x1d` facing required (carried as `game::group_move::FACING_REQUIRED` since `port/heroes11`; the port's player sends 0), 19 u8 `+0x1e` shift flag (bit 0 of the right click's key state, to `SetGoal_005dd436`), 20 u8 `+0x1f` use formation (`notes/actions.md` §5.2, `notes/movement.md` §4.1); the port's player sends it after a packed selection (0x4e), `notes/neoee_join.md` 5 | |
| 0x51 | GatherResource (004b6cbe) | 10 | 5 u32 resource id; 9 u8 `+0x14` shift flag, as 0x4c | Gather 7, queued 52 |
| 0x57 | RepairUnit (004bb27c) | 10 | 5 u32 building id; 9 u8 `+0x14` shift flag: append to the build queue (`AppendToBuildQueue_005e8b19`) rather than put the site first | Construct 6, queued 52 |
| 0x56 | BuildUnit (004b3d85) | 18 | 5 p `+0x10/+0x14` site (shifted by half the footprint; `Execute` truncates each with `_ftol`), 13 u32 `+0x18` tech, 17 u8 `+0x1c` shift (`FUN_00401a41`; `notes/command_panel.md` §3.3); one foundation for the selection's citizens (`game::build_order`) | `Action::PlaceBuilding` (read and written; the port's Build goes as it after selecting the builder) |
| 0x59 | BuildWall (004b420a) | 29 | 5 p `+0x10`, 13 p `+0x18` the two ends **[likely]**, 21 u32 `+0x20` tech, 25 u32 `+0x24` player slot (indexes the player table `DAT_00918374`; the sender's own, 3.7) | BuildWall |
| 0x86 | BuildGate (004b3c04) | 25 | 5 p `+0x10` the middle tile (each coordinate truncated, `_ftol`); 13 u32 `+0x18` the gate class's tech (its tech-tree node's object, `+0x6c`); 17 u32 `+0x1c` orientation 1 to 4; 21 u32 `+0x20` the player it is built for (`FUN_006022e3`'s second, third and fourth arguments, read from the disassembly) | BuildGate (`original_orders`, `original_encode`; the port builds for the sender) |
| 0x66 | SetRallyGoal (004be00d) | 22 | 5 p clicked point; 13 u32 `+0x18` object under the cursor or −1; 17 u32 `+0x1c` building id; 21 u8 `+0x20` append (`FUN_004039f2`, `notes/actions.md` §5.4) | SetRally 18; appended, queued kind 7 |
| 0x80 | SetAirportCommand (004bd8c9) | 22 | as 0x66: p, u32 `+0x18` command (8 to 15, `notes/actions.md` §11.1), u32 `+0x1c` object or −1, u8 `+0x20` append; to every selected airport | AirportCommand 33 + command |
| 0x73 | Patrol (004ba255) | 9 | 5 u32 target id, −1 = the unit's town (`notes/actions.md` §5.4) | none |
| 0x72 | AddPatrolPoint (004b2f61) | 13 | 5 p point | Patrol |
| 0x74 | SelectPatrolGroup (004bcb72) | 9 | 5 u32 unit id | none (the selection, 8.4) |
| 0x9f | AttackGround (004b35b1) | 13 | 5 f32 `+0x10`, 9 f32 `+0x14` the point (`Execute` asks `GETerrainMesh::GetMeshZ` of them); no shift flag (`Execute` passes 0) | AttackGround |
| 0x92 | HealUnit (004b74e0) | 9 | 5 u32 target id (`notes/command_panel.md` §3.8) | Heal 29 |
| 0x61 | DropoffResource (004b586f) | 9 | 5 u32 storage id **[likely]** | none |
| 0x90 | ReturnToBase (004bc0f7) | 10 | 5 u32 the airport's id `+0x10`; 9 u8 `+0x14` Shift: keep the flight time (`notes/actions.md` §5.5) | ReturnToBase, queued kind 6 |
| 0x8f | SmartFarmers (004be8b4) | 10 | 5 u32 the granary's id `+0x10`; 9 u8 `+0x14`, never read by `Execute` (`notes/citizens.md` §6.5) | SmartFarmers |
| 0x81 | ReplantFarms (004bb625) | 9 | 5 u32 granary id, −1 = every selected granary (`notes/command_panel.md` §3.8) | Replant 30; with −1 a Member of 0x81, run on its list |
| 0x67 | LoadTransport (004b9446) | 14 | 5 u32 transport; 9 u32 unit or −1 (the selection); 13 u8 (`notes/movement.md` §5.2) | Load 23 |
| 0x68 | UnloadTransport (004bf756) | 17 | 5 u32 not read by Execute (the port sends the transport); 9 u32 x, 13 u32 y, whole tiles (`notes/movement.md` §5.4) | Unload 24 |
| 0x7b | LoadGarrison (004b8fef) | 14 | 5 u32 container; 9 u32 first selected unit; 13 u8, 0 (`notes/garrisons.md` §2.1) | Garrison 21 |
| 0x95 | ImmediateCargoUnload (004b77fa) | 14 | 5 u32 the holder, 9 u32 the passenger (no sender check); 13 u8, never read | UnloadPassenger |
| 0x78 | ChangeFormation (004b49bc) | 10 | 5 u32 formation type (`CreateFormation_004d7cfc`); 9 u8 → formation `+0x5c`, always 1 (the formation buttons' handler, 005c61b8; a new formation's is 1 too, 004d7869), and nothing found reads it | the slot's formation in `original_orders::Selections`, carried by its moves |
| 0x9e | SetUnitBehavior (004bff1a) | 9 | 5 u32 stance, an index into `dbunitbehavior` | SetBehavior 14 |
| 0x75 | CastCalamity (004b455d) | 25 | 5 u32 caster; 9 u32 target unit or −1; 13 u32 x, 17 u32 y (tile ints, with a target its own tile); 21 u32 tech (`notes/calamities.md` §3.1) | Cast 11, CastOn 12 |
| 0xa0 | ScrambleAircraft (004bc873) | 17 | 5 u32 x, 9 u32 y (ints, made float): the holder's tile; 13 u32 the airplane's id (an earlier reading said the airport's) | Scramble 51 |
| 0x58 | HaltSelectedGroup (004b73c9) | 5 | none | Stop 13 **[likely]**; the factory alone stores its vtable, so nothing sends it |
| 0x8a | StopActiveGroup (004bf2d7) | 5 | none (the Stop button, `notes/command_panel.md`) | Stop 13 |
| 0x79 | Explore (004b6202) | 5 | none | Explore 15 |
| 0x5c | KillUnit (004b7ed0) | 6 | 5 u8 `+0x10` mode: 0 the group's leader alone (`GetGroupLeader_004039d7`, the bare Delete key), else every member (Shift+Delete) (`notes/interface.md` 9.4) | Delete 17; mode 0 `DeleteLeader` (its own save and wire tags) |
| 0xa4 | Disband (004b575d) | 5 | none (`notes/command_panel.md` §3.8) | Disband 31 |
| 0xa5 | SelfDestruct (004bd55f) | 5 | none | SelfDestruct 32 |
| 0x8c | LockUnlock (004b9866) | 6 | 5 u8 1 lock, 0 unlock (each selected unit's `+0x33c`) | Lock 28 |
| 0x87 | ClearAirportCommands (004b5518) | 5 | none (each selected airport's commands) | ClearAirport 50 |

### 3.2 Production and upgrades

| Type | Class (Execute) | Size | Fields from byte 5 | Port |
| --- | --- | --- | --- | --- |
| 0x52 | ResearchTechnology (004bbe02) | 14 | 5 u32 the named unit, whose object picks the selected buildings (a Town Center and a Capitol pick each other); 9 u32 tech id (units are techs too); 13 u8 five-times (Shift): a unit at each picked building, five times with it; research (kinds 0, 2, 7, 8) and a hero once, at the first idle one (`notes/command_panel.md` §3.1; `game::produce_order`) | `Action::Produce` (read and written; the port's Train and Research go as it) |
| 0x53 | RemoveTechnology (004bbbb1) | 15 | 5 u32 producer; 9 u32 tech; 13 u8 `+0x18` cancel the item in production; 14 u8 `+0x19` five (`FUN_00658716`) | Unproduce, CancelProduction; Dequeue 16 goes out as it |
| 0x77 | ImproveUnit (004bfc0d) | 13 | 5 u32 unit id; 9 u32 stat (`notes/economy.md`) | Improve 19 |
| 0x8b | RemoveImprovement (004bba03) | 13 | as 0x77 | Unimprove 20 |
| 0x8e | IncrementRallyTimer (004b7c6d) | 6 | 5 u8 a goal queue index: each selected Airport's queue timer extended by 60 s, which the command panel shows (8.3) | `Action::IncrementRallyTimer` |

### 3.3 Selection (simulation state)

| Type | Class (Execute) | Size | Fields from byte 5 |
| --- | --- | --- | --- |
| 0x48 | SelectUnit (004bcf73) | 9 | 5 u32 unit id (`EEPlayer::SelectUnit` 0055b2e2 with the flag and the clear set, §3.3.3) |
| 0x49 | AddUnitToSelectedGroup (004b3395) | 9 | 5 u32 unit id |
| 0x76 | AlwaysAddUnitToSelectedGroup (004b356c) | 9 | 5 u32 unit id (built as 0x49, then retyped, in `FUN_00403c1e`) |
| 0x4a | RemoveUnitFromSelectedGroup (004bb181) | 9 | 5 u32 unit id |
| 0x4b | UnselectAllUnits (004bf9c7) | 5 | none |
| 0x4e, 0x4f, 0x50 | SelectUnits, AddUnitsToSelectedGroup, AddAndRemoveUnitsFromSelectedGroup (004bd35e, 004b353e, 004b2ee6) | 6 + n | 5 u8 n (`+0x134`); 6 n bytes of packed ids from `+0x34` (a 0x100-byte buffer), §3.3.1 (export 004bd386) |
| 0x96 | SelectTheseUnits (004bcd9d) | 9 + 4k | 5 u32 k; then k × u32 unit ids (a vector at `+0x14`..`+0x18`; export 004bcdee) |
| 0x82, 0x83, 0x93 | SavedGroupAddSelection, Create, Clear | 6 | 5 u8 group number (player `+0x964 + 4·n`) |
| 0x84 | SavedGroupSelect (004bc636) | 7 | 5 u8 group; 6 u8 flag: centre the camera on the group's leader (`notes/interface.md` 7.2) |

#### 3.3.1 Packed ids **[sure]**

The payload of 0x4e, 0x4f and 0x50 (written by `FUN_004bd15a` from the constructor 004bd072,
read by `FUN_004bd2c4` from `ImportMessage` 004bd436). A unit id is the owner's number in the
top byte, sixteen middle bits and a low byte. Byte 0 is the sender's player number (`+0x45c`,
not read from the ids); then groups, each a header byte whose top two bits are the kind and
whose low six bits count its ids:

| Kind | Header | Then | Middle bits |
| --- | --- | --- | --- |
| 0 | `count` | the ids' low bytes | 0 |
| 1 | `count + 0x40` | one byte, then the low bytes | that byte |
| 2 | `count + 0x80` | two bytes, high first, then the low bytes | those two |
| 3 | any | nothing | the previous group's; no ids |

The writer groups the selection by middle bits through a `std::map` (ascending), each group's
ids in selection order, and stops after 63 ids (`local_c` = 0x3f); an empty selection is the
owner and 0xff. So the receiver's selection order is the groups' order, not the sender's. The
reader walks groups until its position equals the byte count exactly; a group that overruns it
reads past the payload (the port refuses it). `Execute`: 0x4e empties the sender's selection and
adds each selectable unit (`EEPlayer::SelectUnits_0055b3fb`); 0x4f adds each selectable unit not
yet held (`AddUnitsToSelection_00554887`). Selectable, in both: the id is found
(`FindUnitById_0055fafb`), the unit is not already in the group (group vtable `+0xc`), its
construction is finished (`+0x340`) and its object (`class+0x4b8`) is not 0xdf, the path point
**[sure]**; the port's test is `original_orders::packed_selectable`. 0x50's class is
`EEMAddAndRemoveUnitsFromSelectedGroup` (vtable 00824ce8, from the RTTI); its `Execute` is
004b2ee6 (vtable slot 10), which the decompilation does not cover; read from the disassembly
(2026-12-03, `port/net3`), it calls `SelectUnitsByIds_00554640` with the decoded ids, which
clears the viewed unit and, for each id the world finds, in order, puts the unit in when it is
not selected, finished and not the path point, and takes it out otherwise; a second call when
the communications object's `+0xf4` (client) or `+0x34a` (server) is set runs only in the
sender's immediate pass, as 0x49's does (`notes/movement.md` 4.1.8) **[sure]**. Ported:
`lockstep::original_selection`, applied in `original_orders::Selections`, which hands every
selection message's changes to the world as `Action::Unselect` and `Action::Select`, so the
simulation keeps each player's selection and its dirty flag (`notes/movement.md` 4.1.5).

**How large a selection grows** **[sure]** (2026-12-22, the same code in NeoEE's program but for
the addresses of imported functions). Nothing caps it. One box or double click makes one message
(`QueueSelectUnitsMessage_0040337d`, constructor 004bd072): `FUN_004bd15a` packs at most 63 ids
and the box's other units are not sent, in that message or a later one. So a larger selection is
made of several messages, one a gesture, each a datagram of at most 261 bytes: Shift's 0x4f adds
its ids behind those held (`AddUnitsToSelection_00554887` → `EESelectedGroup::AddUnit` 005f9329 →
`EEGroup::AddUnit` 005f62fd, none of which tests a count). A saved group copies them all
(`FUN_005f652a`), and an order's groups walk the whole selection (`BuildFromSelection_005dd18b`).
The port's room is twenty boxes (`game::group_move::MEMBERS_MAX`, 1,260: a whole population at
the largest limit a game sets, 1,200); a unit past it is left out and counted
(`Selections::left_out`) and the message's others go on **[port]**. Until save version 313 it was
four boxes (252), and the box that passed it was refused whole, so a person's fifth Shift box
in NeoEE ordered units the port left standing.

The one message with more than 63 ids is 0x96 (`EEMSelectTheseUnits`, a double click on the unit
panel), 9 + 4k bytes with every id in it (export 004bcdee) **[sure]**. A host's own is bounded by
the tick that carries it, 534 bytes, so 131 ids; a client's by the 512 the host reads, so 125
(`notes/network_transport.md`). The port reads up to 131 (`SELECTED_UNITS_MAX`).

#### 3.3.2 Every message's fields

`lockstep::original_messages` holds each fixed message's field widths, read from its class's
`ExportMessage` (the memcpy widths after `ExportHeader` and the game byte), and the string
messages' layouts: chat 0x5a (a byte, a string), in-game chat 0x7d (a string), load or save
0x64 (u8, u8, u32, u32, u8, u32, then a string: 24 + count bytes, export 004b85a0; earlier taken
for a fixed 20 bytes), and the civilization upgrades 0x7e/0x7f (u8 `+0x38`, u32 `+0x34`, a u8
count `k` of the vector at `+0x28`, `k` u16 entries, then a string: 15 + 2k + count bytes,
export 004b51ac, import 004b52bb). The game speed (0x5f) is the only fixed message whose export
is not in the decompilation.

#### 3.3.3 Select unit and the saved groups **[sure unless marked]**

`EEPlayer::SelectUnit` (0055b2e2) first drops the viewed unit (`SetViewedUnit` 0055bb9f with
none) and, with its clear argument, empties the selection (group vtable `+0x24`). A unit the
world does not find (`FindUnitById_0053b889`) leaves it empty. The class's slot 25 (`+0x64`) is
asked next; `EEUnitClass`'s (00832118 in its vtable 008320b4) is `mov al, 1; ret 4`, always
true, read from the binary. The path point (object 0xdf) goes straight to the add; the volcano
(0x16e) is never taken; any other unit is taken with hit points (`+0x3c` above 0), or, with none,
with a resource left (`+0x40` at least 1) when its object is not 0x2a and the fog entry test
(`HasEntryForPlayerAndId_0040e1b5` on `+0x14`) is false. The add (`AddUnitToSelection`
00554e85) puts only the player's own complex units in the group: another player's unit becomes
the viewed unit (`+0x9d8`, unless the group has a leader), and a simple unit of its own (no
world-list node, `+0x8`) is left out. Only the selection sound follows. Ported as
`original_orders::single_selectable` for the group and `original_orders::Judge::views` for the
viewed unit, both over `World::select_unit_takes` (`game::viewed`), whose fog test reads the
world's fog images (`game::remembered`). The executor of every game in this format (`original_feed`:
the app, `cargo lan` and `cargo capture replay`) judges by the world (`InWorld::by_player`) and
sends the viewed unit to the simulation as a `Select` of a unit not the player's, or of no unit to drop it
(`notes/players.md` 19). The fog test is `HasEntryForPlayerAndId_0040e1b5`: whether the unit's
`+0x14` holds a fog image (`+0x8` the unit, `+0xc` the player) that `FUN_0040e41e` makes for
buildings and nature on a tile out of the player's sight. In the app a click on another player's
unit (or nature) views it only when it is drawn and not just remembered, and only with nothing
of the person's selected after the click (`select::viewable`, `Selection::released`).

The saved groups' four messages (`notes/interface.md` 7.2) are applied to each slot's twenty
groups by `original_orders::Selections`: create and select copy through `FUN_005f652a`, which
keeps the units flagged in the world (`+0x2b`) and on a tile; add selection adds the group's
units the selection lacks; clear empties a group with units.

### 3.4 Players, diplomacy and chat

| Type | Class (Execute) | Size | Fields from byte 5 | Port |
| --- | --- | --- | --- | --- |
| 0x44 | PayTribute (004ba6be) | 26 | 5 u32 food, 9 gold, 13 iron, 17 stone, 21 wood; 25 u8 receiver slot (`FUN_005c5e67`; `notes/players.md`); gives only, the sender paid through 0x9b | Tribute 10 (one resource per command); read as one `Tribute` per amount not 0, in `Execute`'s order food, gold, iron, stone, wood (`original_diplomacy`) |
| 0x99 | SetDiplomaticStance (004bddcc) | 13 | 5 u32 other player; 9 u32 stance, passed to `EEWorld::SetDiplomaticStance_0052d5d7` (`FUN_005c5ee9`) | SetStance 8; read with any stance but 0 as war (`SetDiplomaticStance_0052d5d7` tests it against 0; `original_diplomacy`) |
| 0xa3 | Resign (004bb906) | 5 | none | Resign 0; read by `original_diplomacy`. Everyone but the resigner also sees string 0x7c40 with the player's name under 0x7c45 in white, for twice the chat time (the app shows it) |
| 0x41, 0x46 | EdictProposal, EdictPreProposal | 7 | 5 u16 edict; the host opens a vote on a proposal (`EEServer::StartVote` 004c4503, `lockstep::original_vote`; the host's handler 004c3c97..004c3d7e) | `original_vote` (0x41) |
| 0x42 | EdictVote | 9 | 5 u16 edict, 7 u8 choice (1 for), 8 u8 weight; the host counts it (`EEServer::CastVote` 004c4adb) | `original_vote` |
| 0x43 | NewEdictEnacted | 12 | 5 u16 edict, 7 u16 yes weight, 9 u16 no weight, 11 u8 passed (`FUN_004c515f`, sent by the host from 0xfe) | `original_vote` |
| 0x47 | EdictPreProposalResponse | 9 | 5 u16, 7 u16 | none |
| 0x9b | AddRemoveResources (004b3357) | 18 | 5 u32 amount, 9 u32 player (the message's own, not the sender), 13 u32 resource (2 food to 6 iron), 17 u8 adds; the diplomacy form sends one as each tribute amount changes (`notes/players.md` 5) | AddRemoveResources (encoded, and read by `original_diplomacy`) |
| 0x5a | Chat (004b4cf7) | 12 + len | 5 u8 `+0x24`; 6 string `+0x10` (§1.2) | none |
| 0x7d | InGameChat (004b78c7) | 11 + len | 5 string (`len` = its byte length); who hears it: `lockstep::original_chat` (the speaker's type and recipients, its stance toward the listener, the out heard only by the out); every peer copies the line into the triggers' chat buffer | the app's chat (`won::peer::Peer::listen`); Chat (`game::chat`, `original_orders::chat`, `original_encode`) |
| 0xa1 | SelectPlayerChatType (004bcc9f) | 9 | 5 u32 → player `+0x9e0`: 0 everyone, 1 allies, 2 enemies, 3 custom | `original_chat` |
| 0xa2 | SelectCustomPlayerForChat (004bca48) | 10 | 5 u32 player index; 9 u8 on/off → player `+0xb2c + index` | `original_chat` |
| 0x9c | SendFlare (004bd6db) | 13 | 5 u32, 9 u32 the point | none |
| 0xa6 | ReportStatistics (004bb713) | 13 | 5 u32, 9 u32: statistics 0x14 and 0x15 (`FUN_0055dc0d`) | `Action::ReportStatistics` |
| 0xa7 | CivTimerExpired (004b4f9c) | 6 | 5 u8 | none |
| 0x7e, 0x7f | CivUpgradesRequested, Purchased (004b5447, 004b538b) | 15 + 2k + len | 5 u8 `+0x38`, 6 u32 `+0x34`, 10 u8 k, then k u16 entries and a string (export 004b51ac, §3.3.2): the player slot, a name's string id, the civilization's power codes and its name (8.3) | the request and its answer, over both peers: `civ_in_game::network_tests` |

### 3.5 Lobby, loading and session (not orders)

| Type | Class (Execute) | Size | Fields from byte 5 |
| --- | --- | --- | --- |
| 0x5d | StartLoading (004bee57) | 10 | 5 u8 player count → server `+0x2c`, and `+0x2e = count > 1`; 6 u32 map and synchronized-random seed (`notes/random_maps.md` §2) |
| 0x5e | StartLoadingResponse (004beffb) | 8 | 5 u8, 6 u8 slot (0xff none), 7 u8 |
| 0x97, 0x98 | LoadMainScreen, Response | 6, 7 | 5 u8 (0x98: 5 u8, 6 u8 slot) |
| 0x94 | LoadPercent (004b8cef) | 13 | 5 u32 `+0x14`, 9 u32 `+0x10` |
| 0x7a | UpdatePingStat (004bfa9b) | 10 | 5 u8 lobby block `+0x14`; 6 u32 the ping's grade, an `f32` (§7.4), into the block's `+0x1c` |
| 0xa8 | LagStatus (004b805e) | 8 | 5 u16, 7 u8 |
| 0x7c | MigrationSlotInfo (004b9a20) | 7 | 5 u8 world player; 6 u8 its network slot, 0xff gone (§7.3) |
| 0xaa | PlayerInformation (004baa62) | 21 | 5 u32 `+0x1c`, 9 u32 `+0x10`, 13 u32 `+0x14`, 17 u32 `+0x18` (an index ×0x38 into `DAT_0091881c`); the kind is the field: 0 type, 1 the word `+0x1c` (from `+0x14`), 2 colour, 3 team, 4 citizens, 5 ready; a guest applies it to the block it keeps (`lockstep::original_lobby_change`) |
| 0x5b | FullPlayerInformation | 42 + name | a lobby block: index, type, saved type, name, `+0x1c`, colour, team, citizens, ready, local, `+0x36` (export 004bac63; §6.3) |
| 0x6a | PlayerSlotInfo | 14 + address | u8 block, u8 network slot, u8 flag, string address (export 004baec8; §6.3) |
| 0x60 | GameOptions (004b6859) | 19 + text | u32 option kind, u32 value, string (export 004b69c6; §6.3); a guest applies it to the options it keeps (`lockstep::original_lobby_change`) |
| 0xa9 | FullGameOptions (004b642f) | 59 + map | the whole lobby options, then the map or file name (export 004b64ee; §6.3) |
| 0x64 | LoadOrSaveGame (004b876d) | 24 + len | u8 `+0x1c` load/save, u8 `+0x1d` quiet (the save form stays), u32 `+0x14` the wait id, u32 `+0x18` the sender's clock (every copy's header word `+0x4ec`), u8 `+0x1e` autosave, u32 `+0x10` (the tick number the server stamps as it sends it, 004c0a11), then the name (export 004b85a0; `lockstep::original_save`) |
| 0x9a | LoadOrSaveGameResponse | 9 | 5 u32 `+0x10`: the request's wait id `+0x14`, echoed (`AnswerPendingQueries` 005478bb), to the host (`lockstep::original_save`, `notes/neoee_host.md` 12) |
| 0x91 | GameRestarting (004b6af8) | 5 | none |
| 0x5f | GameSpeed | 9 | 5 f32 speed factor. The handler 004b6bd4 (disassembled) stores any value as the speed, with no range and no clamp **[sure]**; the original's own client sends 0.5 to 2.5. The port takes 0.05 to 32 and drops the rest from the message alone, so every peer drops alike |
| 0x6d | RecordFrames (004bb007) | 6 | 5 u8 physics rate for frame capture (`notes/recorded_games.md` §2); the factory alone stores its vtable, so nothing sends it |
| 0x6e | CameraLocationInfo | 17 | 5 12 bytes from `+0x10` (three `f32` **[likely]**) |
| 0x6f | ZoomInfo (004bfde4) | 9 | 5 u32 (acts only for the local player); the factory alone stores its vtable, so nothing sends it |
| 0x88, 0x89 | EnterShiftMode, ExitShiftMode (004b5f36, 004b6045) | 9 | 5 u32 the sender's integer game clock (`EEPhysics+0xd0`), never read; `Execute` sets or clears the sender's `player+0xb49` (`Action::ShiftMode`, `notes/camera_input.md` 6) |
| 0x9d | EndCinematic (004b5e3d) | 9 | 5 u32 (`FUN_00659bf8`); no factory case, so it cannot be received **[likely: local only]** |

### 3.6 Debug and cheats

| Type | Class (Execute) | Size | Fields from byte 5 |
| --- | --- | --- | --- |
| 0x85 | CheatCode (004b4e6a) | 13 | 5 u32 cheat code; 9 u32 argument (`FUN_00520339(code, player+0x45c, argument)`) |
| 0x6b | HackANewUnit (004b7044) | 18 | 5 u32 object (0x300 = from the player's `+0xa2c`); 9 p `+0x14`; 17 u8 `+0x1c` |
| 0x54 | SetWaterLevel | 6 | 5 u8 |
| 0x55, 0x62, 0x63, 0x6c | MakeWorldVisible, ToggleDayNight, SnapToDaylight, IncrementEpic | 5 | none |
| 0x65 | ToggleCollisionDetection | 13 | 5 u32, 9 u32 |
| 0x8d | ChangeSelectedUnitCollisionSphere (004b4af6) | 6 | 5 u8; the factory alone stores its vtable, so nothing sends it |
| 0x70, 0x71 | AttackPlayers, LoadUnitData | 10 | 5 u32, 9 u8 |

That is 104 types laid out (all of 0x41–0xaa that have a factory case or a constructor); the
lobby's are in §6.

### 3.7 What the port's client writes, field by field **[sure unless marked]**

The port's reader leaves out fields it has no use for, so port peers agree whatever its encoder
puts there; an original peer reads them. A wall (0x59) that named the sender's network slot where
the original reads a player's number parted a game with NeoEE at once, and passed every test of
the port against itself (2026-12-22). So every message the app can send was compared with the
original twice: with the constructor, the interface code that fills it, and `Execute`'s reads
(disassembled where the export has no function); and, byte for byte, with the ones NeoEE's own
clients sent in twelve recorded games (`cargo capture fields FILE...`: each is read as the port's
action and written back). The table of expected bytes is the test
`capture_fields::tests::every_message_is_filled_as_the_original_fills_it`, whose sender's slot is
not its player's number.

"Checked": **both**, the code and a recorded game; **code**, the code alone, since no recorded
game of the original's has one. The filling code is named where it was read for this.

| Type | Filled by | Checked | Fault found |
| --- | --- | --- | --- |
| 0x44 tribute | 005c5e67, from 005c5bba; the receiver is a player's number | code | |
| 0x48, 0x4b, 0x4e, 0x83 selection | | both | |
| 0x49, 0x76, 0x4f, 0x82, 0x84, 0x93 selection | 00404b84, 005d9389, 005d93e3, 0063fae5 | code | |
| 0x4c, 0x4d, 0x51, 0x52, 0x53, 0x56, 0x66, 0x77, 0x79, 0x8a orders | | both | |
| 0x57 repair | 0040429f | code | |
| 0x59 wall | 00401934 | both | byte 25 was the sender's slot; its player's number (`+0x45c`) |
| 0x5c delete | 0064a68b | code | |
| 0x5f speed | 0064a631 | code | |
| 0x61 drop off | 00404bb1 | code | |
| 0x67, 0x7b, 0x95 load, garrison, unload one | 00404bde, 006590c5, 00644b02 | code; the byte at 13 (and 0x7b's unit at 9) is never read | |
| 0x68 unload | 006581e3 | code; the word at 5 is never read | |
| 0x70 attack player | 0064a5ac, from 0064a0d5 | code | byte 5 was the sender's slot; and the key sent it with others in the game, where the original's does nothing (`+0x2e`, 0064a0c4) |
| 0x72, 0x73 patrol | 004c047e, 0065836d | code | |
| 0x75 cast | 00401dd5, from 00401b59 | code; with a target, the tile is the target's | |
| 0x78 formation | 005c61a4 | code | byte 9 was 0; the original's is always 1. It becomes the formation's `+0x5c`, of which no reader was found |
| 0x7d, 0xa1, 0xa2 chat | 005c23c6, 005c5eb5 | code | |
| 0x7e civilization asked for | 006651d9 | both | |
| 0x80, 0x87, 0x8e, 0x90, 0xa0 airports | 00659c52, 00658698, 0064a65e, 0040479b, 00644678 | code | |
| 0x81, 0x8f farms | 005f355f, 0040433d | code; 0x8f's byte 9 is never read | |
| 0x85, 0x6c, 0x55 cheats | 005c29fb | code | |
| 0x86 gate | 004019da, from 004018f8 | code | byte 21 was the sender's slot; its player's number |
| 0x88, 0x89 Shift | 0064a5e0, 00547e5a | both; the clock is never read | |
| 0x8b remove improvement | 0064278a | code | |
| 0x8c, 0xa4, 0xa5 lock, disband, self-destruct | 006586bc, 0065826c, 00658290 | code | |
| 0x92 heal | 0040456d | code | |
| 0x99 stance | 005c5ee9, from 005c5c03: 1 war, 0 peace; a player's number | code | |
| 0x9b stockpile | 005c5e25, from 005c5705: the player's number | code | |
| 0x9c flare | | both | |
| 0x9e stance of units | 0064a3b9 | code | |
| 0x9f attack ground | 00658be5: the point clicked, not its tile's centre (`game::clicked_point`) | code | |
| 0xa3 resign | 005d125d | code | |
| 0xa6 statistics, 0xa7 civilization timer | | both | |

0x71 (NeoEE's only, on entering the game) and the host's 0x7f, 0x7c and 0x91 are not a client's
of the port. The engine's own messages (types under 0x41: the join, the acknowledgements, the
checksums) and the loading ones (0x5e, 0x98) are not in this table **[gap: not compared byte for
byte with a recording]**.

### 3.8 Orders on an empty selection **[sure for the code]**

Most orders' `Execute` look for the selection's leader, or build a group and count it, before they
use it: an empty selection makes them do nothing (attack, move, gather, repair, heal, patrol,
attack on the ground, drop off, garrison, load, unload, airport commands, stop, explore, delete,
train and research). Two do not, and stop the game on every machine that runs them:

- **Set rally (0x66, `EEMSetRallyGoal::Execute` 004be00d).** It finds the building by its id,
  which finds a dead one's body too, and makes the goal. It then hands the leader of the
  building's *owner's* selection (`+0x9bc`) to `EEPlayer::PlayOrderAcknowledgement` (004be5fc),
  which reads `leader+0x34` (00558f8d). With nothing selected that is a read through 0. The call
  returns before the read when the same group was acknowledged less than `dbworld+0x924` ms ago.
- **Select these units (0x96, `EEMSelectTheseUnits::Execute` 004bcd9d)** reads `+0x30` of whatever
  `LookUpObjectById` gives, 0 for an id that is gone. The port never sends it. **Load (0x67)** does
  the same for a passenger it names (at 9), when the transport stands and something is selected.

**A cast (0x75, `EEMCastCalamity::Execute` 004b455d)** walks the selection and never the caster it
names, so on an empty selection, or one of other units, nobody casts **[sure: NeoEE, oracle seed
91005, tick 4392]**. Until 2026-12-22 the port let the named unit cast, and its network client did
not tell the host the selection again before a cast, as it does before a rally
(`lockstep::original_guest_orders`, `stand`).

A unit leaves its owner's selection on entering UnitRotting (6002), on a change of owner and on
being taken off the map (`RemoveUnitFromSelection_00559e80`), not as its hit points reach 0: a
building sinks some 310 ticks first. But select unit (0x48, `EEPlayer::SelectUnit` 0055b2e2)
empties the selection before it refuses a unit with no hit points.

So the original can do this to itself: a building selected by a click, or one that is sinking,
whose rally order runs after the building was destroyed (the click) or after it began to rot (the
sinking one). The window is the delay between the click and the order's turn. **[likely]** No such
crash has been seen in a live game; four seeded games in the emulator showed the fault.

The port sent more select units than the original does, one before every order on one unit, which
widened that window and left the host's selection on that one unit, so a rally or a delete after a
training at one of several buildings went to the wrong ones. Now `Orders::stand` sends the
person's selection again before an order on the selection as it stands, `Orders::unrepeated` leaves
out a select unit that changes nothing, a rally always has its building selected (after a look or
a migration too), and `Orders::forget_gone` drops one still waiting when its building dies
(`a_rally_always_has_its_building_selected`). What is left is the original's own window.

## 4. Turn timing

The engine names are exported, so most fields below are named by their getters. `notes/world.md`
§6.1–6.3 covers the client side: the physics timer, how a CT grants physics ticks (PTs), and the
game time per PT (`1000 · speed / rate` ms). This section is the host.

### 4.1 The server's parameters **[sure]**

`EEServer_cpp_004c2536` constructs `NESynchronousServer` (10053460) with
`(16, 350, 60, min/max values from DAT_00919400..24, …)`:

| Field | Set from | Meaning |
| --- | --- | --- |
| `+0x1fc` | 16 | maximum players |
| `+0x19c` | 350 | default send interval in ms; `+0x198`, the live interval, returns to it after boots and pauses |
| `+0x1fa`, `+0x1f9` | 60 | PTs per CT (`GetPTsPerCT` reads `+0x1f9`) |
| `+0x1fb` | `(1000 / 350) · 60` = 120 in integer arithmetic | PT rate sent in each CT; tuned before use (§4.3) |
| `+0x1b4`, `+0x1b8` | `DAT_00919408`, `DAT_0091940c` | maximum and minimum PT rate |
| `+0x1c4`, `+0x1c8`, `+0x1cc` | `DAT_00919410`, `DAT_00919400`, `DAT_00919404` | maximum interval, the margin added to measured latency, the shrink step (overwritten per CT, §4.3) |
| `+0x170` | `100.0 / DAT_00919424` | 100 over the tuning threshold in percent: a physics tick's time is multiplied by it before the rate is worked out (§4.3) |
| `+0x184`, `+0x180` | 40, 1 | first CT that asks for a checksum, and the period after it |
| `+0x1ac`, `+0x1b0` | 3000, 40 | retry period (ms) and retry count for send-to-all-and-wait |

The `DAT_009194xx` values are the game's settings, read from the registry
(`Software\SSSI\Empire Earth`) over the defaults of `InitGameSettings` 0052779d, whose offsets
are 4 below the loader's (part of the function at 005279xx that reads each by name) **[sure]**:
`CT Send Interval Step Up` 125 (`DAT_00919400`, the margin), `CT Send Interval Step Down` 10
(`DAT_00919404`), `Max PTs per Second` 125 (`DAT_00919408`), `Min PTs per Second` 15
(`DAT_0091940c`), `Max CT Send Interval` 2250 ms (`DAT_00919410`) and `PT Rate Tuning Threshold
(percent)` 30 (`DAT_00919424`). A machine whose registry holds others hosts with those.

### 4.2 Sending a CT **[sure]**

The server's send thread (part of `NESynchronousServer`, the loop around 10055dc6) waits on its
events with a timeout of the interval minus 50 ms, and on each timeout calls
`SendCommunicationsTick(checksum, tune)`: `checksum` is true once the CT counter (`+0x190`)
reaches `+0x184`, after which `+0x184` advances by `+0x180`, so from CT 40 on every CT asks
for one. The next timeout compensates for lateness (`2·interval + drift − 50`).

`SendCommunicationsTick` (10054ab8):

1. Unless a desync is being handled (`+0x203`), `TuneServer` (100556b5) runs first. If it
   returns false, no CT goes out this period: the host sends an `NEMServerIsAlive` instead.
2. The PT grant: in the running state (`+0x174 == 3`), not paused and not resending, the CT
   grants `+0x1f9` PTs and the host's PT counter `+0x178` advances by it; paused (state 4) or
   resending it grants 0; before the game starts it carries 0xff. Before the game runs, a
   `NEMPlayerConnectionCheck` (0x29, with the time) goes out every 3000 ms.
3. The checksum flag is set when (`checksum` and PTs > 0, or a desync is pending) and
   `+0x2e` holds; `+0x2e` is "more than one player", set by `EEMStartLoading::Execute` 004bee57.
   The dump flag is `+0x203`.
4. Pending inputs are packed (§2); the CT goes to every client, its message id is kept in
   `+0x1a0` (to test acknowledgements), and `+0x190` increments.

A change of the live interval wakes the thread (the event `+0xf8`), and the next CT is then due
the new interval less 50 ms after it. While `TuneServer` holds the CTs back, or a
send-to-all-and-wait message is out (10050013), the message manager's `+0x4e5` is set; when the
last answer then comes (1004f609) the thread is woken (the event `+0x13c`) and sends the next CT at
once, asking for no checksum, and the flag is cleared. So a late client holds the others up only
until it answers, however long the interval has grown.

### 4.3 Adjusting to latency and to CPU **[sure]**

`TuneForSlowNetwork` (100551b1), every CT, read from the DLL's machine code (`+0x1d4` the state, 0
at first; NeoEE's DLL has the same code). It returns whether the CT may go.

- **State 0** counts a round (`+0x1e0`) and goes on as state 1; the second round's first period only
  holds the CT back.
- **State 1, someone has not answered the last CT** (`FUN_1004f786(+0x1a0)` counts them): no CT this
  period, and a late period more (`+0x1ec`); the second in a row goes to state 2.
- **State 2** resends the last CT to them (`FUN_1004fe4d`) and goes to **state 3**, which resends it
  every third period and, when interval + 125 is at most 2250 ms, sets the interval to 2250. After
  the tenth resending period comes **state 4**: in a running or paused game's first round it starts
  another; in the second, or before the game, `BootAllLaggers`, and the interval is 350 again. An
  answer from everyone in states 2 and 3 clears the rounds and lets the CT go.
- So a silent client goes 23.85 s after the CT it did not answer before the game, and 57.6 s in it.
  Only an answer in state 2 or 3 clears the rounds: after one that comes in the second round's
  state 1, about 26 to 33 s after the CT, the next silence is taken as the second round's and ends
  after about 24 s.
- **State 1, everyone has answered:** `L` is the largest of the clients' average response times
  (`FUN_1004f3ec`). If `L` is above the interval, the interval is `L + 125`, or 2250 when that is
  less; the twentieth such raise to the maximum (`+0x1e4`, which a shrink lowers by one) goes to
  **state 5** instead, which is state 4 for the slowest responder alone
  (`BootTheSlowestResponder`). Otherwise, after ten late periods since the last CT the interval
  grows by 125 (state 5 when it cannot), else it shrinks by 10 ms below 500 ms, 20 below 1000 and
  100 from there, while what is left is above 350. The late periods are counted anew. The CT goes.
- A **response time** (1004f6a9) runs from a CT's first sending, whatever was resent, to each 0x27.
  Ten are kept a client, and the average (`+0x28`) is worked out only when the ring of ten starts
  again, from the ten before. The host's own is 0. So one long stall keeps the interval at the
  maximum for up to ten CTs, and it then shrinks.
- The **grant** after every change is `trunc(rate / (1000 / interval))` in doubles, 254 at most: at
  rate 20, 45 at 2250 ms, 7 at 350, and 28 at 1450, where exact arithmetic gives 29.

Ported as `lockstep::original_server_game` (`Server::tune`, `follow_answers`, `granted`).

Checked again against `TuneForSlowNetwork`'s machine code on 2026-12-21, for a removal under
loss: the port's states, its resends (in state 2, then when `+0x1dc` is 3, 6 and 9) and its two
boots are the original's, so a client is removed no sooner. Four resends a round mean that on a
link losing a quarter of the datagrams each way a resend and its 0x27 both arrive with chance
0.56, and all four fail about once in 25 such silences; at a tenth, once in 750. The port's
lossy-link test loses a tenth for this reason.

`TuneForSlowCPU` (10055099), while the game runs, every CT **[sure, from the DLL's machine code,
which shows the operands Ghidra loses around `FUN_1006207c`, the compiler's `_ftol`]**:

- `t` is the largest average physics tick time the clients last reported (the `u16` of each
  0x27, `FUN_1004f3a9`), at least 1 ms.
- The rate is `trunc(1000 / (t * 100 / threshold))`, so with the default 30 percent
  `300 / t`: physics may take 30 percent of the slowest machine. **Only its low byte is kept**
  before the clamp, so `t` of 0 or 1 ms gives 300, which is 44: a game of fast machines runs 44
  ticks a second, not the maximum. 2 ms gives 125 (150 clamped), 3 ms 100, 4 ms 75, 10 ms 30.
- Above the maximum it is the maximum and a counter falls by 1 (not below 0); at or below the
  minimum it is the minimum and the counter rises by 2. At 15 the counter starts again and
  `GetSlowestClientCPU` names the slot that goes on the laggers' list.
- The grant is `trunc(rate / (1000 / interval))`, 254 at most: 15 at rate 44 and 350 ms. The
  same expression follows every change of the interval in `TuneForSlowNetwork`.

So a game NeoEE hosts opens at rate 120 and grant 60 and from its first running CT has rate 44
and grant 15 while everyone reports 1 ms or less. The port's guest reports 0, as NeoEE's does in
the recordings, and follows whatever rate and grant come. It answers a CT as it comes and runs its
physics ticks at their rate, as the original does (`crates/app/src/won/playing/owed.rs`); a port
machine too slow for the rate falls at most three CTs behind, and then runs them before it reads
on, which holds the host's next CT back **[port]**.

### 4.4 How far ahead commands are scheduled **[likely]**

There is no fixed delay in turns. A command takes effect in the first CT the host builds after
it holds it, before that CT's PTs (`notes/world.md` §6.2). Its latency is the time to reach the
host (a client's input waits for the next CT response it sends, so up to one interval plus the
one-way delay) plus the wait for the next send (up to one interval) plus the trip back. The
lead is set indirectly by the interval tuning above: the interval tracks the slowest client's
response time plus the margin, never below 350 ms.

### 4.5 Checksums **[sure unless marked]**

1. A CT with the generate flag makes each peer compute the world checksum after the CT's
   bookkeeping (`EEPhysics_cpp_00545ebf`, `notes/world.md` §6.2) and send an
   `NEMWorldDatabaseChecksumResponse` (0x32): `u32` CT, `u32` checksum.
2. The host logs each one (`LogChecksumResponse` 10054154) in a map keyed by CT: per CT the
   distinct checksums and who sent each.
3. When every player (`+0x2c`) has reported for a CT, and there are at least two, it counts the
   distinct values. One value: nothing happens. More than one:
   - with exactly two players, every slot but the host (0xfe) is marked out of sync;
   - otherwise the value with the most reporters wins, ties going to the host's value, and the
     reporters of every other value are marked.
   Then `+0x203` is set.
4. The next CT (`SendCommunicationsTick`) skips tuning, grants 0 PTs, sets the dump flag (each
   peer writes its OOS dump, `notes/world.md` §6.2) and the checksum flag, and removes the
   marked players from the game (`RemovePlayerFromGameInProgress`); then `+0x203` clears and
   play goes on without them **[likely: the order of removal and dump in one CT]**.

`NEMWorldDatabaseChecksum` (0x31, a request carrying a PT trigger and a dump flag) exists, but no
caller of its constructor was found in the game **[gap]**; requests travel in the CT flags.

## 5. For the port

`crates/lockstep/src/wire.rs` is protocol-compatible in shape (a host that orders inputs into
CTs, clients that acknowledge with checksums) but not on the wire:

| Aspect | Original | `crates/lockstep` |
| --- | --- | --- |
| Message kind | type byte at offset 1 of a 4-byte header (flag, type, for-slot, origin) | one kind byte (1 turn, 2 submit, 3 checksum) |
| Who acts | origin slot in the header; the actors are the sender's selection | `u8` player per command; each action names its unit or building |
| Selection | selection messages (§3.3) are lockstep commands | not modelled; no selection state in the simulation |
| Turn | `u32` CT, `u8` PTs, `u8` rate, `u8` checksum, `u8` dump, `u8` n, raw inputs; at most 575 bytes | `u32` turn, `u32` first tick, `u8` ticks (≤ 16), `u16` count, up to 64 commands each with `u8` player and `u32` sequence |
| Tick length | variable: rate and PTs per CT retuned every CT | fixed 50 ms ticks |
| Client inputs | ride on the CT response (type 0x27), up to 255 | separate submit message with a sequence number |
| Checksum | `u32`, requested by a flag from CT 40 on, majority vote, losers removed | `u64` after every turn, first disagreement is a desync |
| Coordinates | `f32` map points or `u32` tiles | `u16` tiles |
| Tech and class ids | `u32` tech ids (units trained by tech) | `u16` class for Train, `i32` tech |
| Tribute | five amounts in one message | one resource per command |

Before the game, the port's lobby (`lockstep::lobby`) carries the setup as one revisioned
blob (kind 9, the original's 0xa9 and 0x5b in one), a guest's requests for its own seat (kind
10, the player messages 2 and 3), chat (kind 8, both ways, relayed by the host) and the start
(kind 11, the setup's revision and hash, the original's 0x5d carrying the seed inside the
setup). The game's session then announces every removal with its reason (kind 12: left, lost,
out of sync, lagging, never arrived), as the original shows a message for each.

An encoder that the original could read needs:

1. The 4-byte header with the right type and origin slot, then the `+0x0c` byte (0), then the
   fields of §3 exactly, little-endian, at the sizes the factory expects; inputs inside a CT have
   no length prefix, so any size error breaks the CT.
2. **Selection messages before orders.** To make unit `u` attack `t`, send `SelectUnit(u)` (0x48)
   or `SelectTheseUnits` (0x96), then `AttackUnit(t)` (0x4c), in the same or an earlier CT;
   decoding the original's stream needs a per-player selection in the simulation to know who
   moves. This is the largest gap between the two models.
3. Points as `f32` tile + 0.5 (0x4d), tile ints (0x75, 0x9f), tech ids instead of class ids for
   training (0x52), the shift and five-times flags.
4. CT framing with the PT count and rate the host chose, and `u32` checksums in 0x32 messages,
   which the original compares only from CT 40 and only with two or more players.
5. Still unread: 0x50's `Execute`, the runtime tuning bounds (`DAT_009194xx`) and
   the PT-per-CT formula (§4.3).

## 6. The join and the start, as the host runs them

Read for the fidelity harness (`notes/parity.md` 7), whose puppet host replays it
(`lockstep::original_host`, with the messages in `original_lobby` and a synthetic client in
`original_client`). "Datagram" means a message sent on its own; "in a CT" means an input packed
into a communications tick, which before the game carries PT count 0xff.

### 6.1 The command line **[sure]**

`ParseCommandLine_00522a36` (called from WinMain after `PlayIntroMovies_00538867` with the
command line) splits it with `UString::Tokenize` (lle:1008043e), which treats its separator as
a **set of characters** and skips empty tokens. The separators are global `UString`s built by
static initializers: `DAT_00913328` = `"-/"` (`InitStaticUString_00521ed6`, from 008a915c)
between commands, and `DAT_00913308` = `"\""` (00521f3a, from 008a9164) inside one; `DAT_00913318`
= `"/t"` is not used here. The strings were read from `.data` in the binary (file offset = VA −
0x401800). Each command token is lower-cased and compared by prefix (`EEIsCommand` 00522774)
with `hostgame`, `joinbyip`, `update_saved_games` and `loadgame`; `hostgame` and `joinbyip`
need exactly four quote-separated tokens and pass tokens 1 and 3 to `FUN_005227e4` /
`FUN_0052290d`. Those build `EEAJoinOrHostAGame(kind, token 1, token 3)` (constructor 00402b1e:
kind at `+0xc`, token 1 at `+0x10`, token 3 at `+0x24`, checked in the disassembly at
005229c5..005229f0). `Execute` (00402bb8) uses `+0x10` as the player name (validated, then sent
in 0x22) and, for kind 2, `+0x24` as the address (`Connect` to it with service `EEService`). So:

    -joinbyip "PLAYER" "ADDRESS"

Neither the name nor the address may contain `-`, `/` or `"`; something other than a quote must
separate the two quoted tokens (the space is token 2), and nothing may follow the last quote.
For `hostgame`, token 1 is the host's player name and token 3 the game's name.

### 6.2 The sequence **[sure unless marked]**

`P` is the client's network slot, `i` its lobby block (the first open of blocks 1..15).

| # | Direction | Message | Carried | Gate and effect |
| --- | --- | --- | --- | --- |
| 1 | C→H | 0x22 connection request | datagram | resent after 10 s, then every 5 s |
| 2 | H→C | 0x23 result 1: `+0x29` your slot `P`, `+0x28` your block `i`, `+0x24` the current CT `T` | datagram (`SendMessageTo`, 004c2b65) | the client adopts `P`, sets its engine counter to `T − 1` and its game counter (`+0x10`) to `T`, opens TCP 33335, shows the lobby (form 0x1a). Before it, every CT is dropped unacknowledged |
| 3 | H→C | 0xa9 game options, for `P` | in a CT | `Execute` 004b642f writes the lobby options |
| 4 | H→C | 16 × 0x5b, blocks 0..15, for `P` | in CTs | each block copied to `DAT_0091881c + 0x38·index`, unless from the client itself |
| 5 | H→C | 0x5b, the new block, once per occupied network slot (`GetSendToSlot`) | in CTs | the host's own copy (0xfe) and `P`'s |
| 6 | H→C | 0x23 result 0, for `P` | in a CT | "join complete" (posts 0x438) |
| 7 | H→C | the scenario or saved game, by `XferFileToClient` | TCP 33335 | only for game types 1 and 2; whether loading waits for it is a **[gap]** |
| 8 | H→C | 0x5d start loading: `u8` humans, `u32` seed | in a CT, for 0xff (`StartLoadingGame_0067e1d6`) | `Execute` 004bee57: the seed into the synchronized generator and the map seed, `+0x2c` = count, `+0x2e` = count > 1; loading starts (`PostStartLoading` 00661c8e) |
| 9 | C→H→all | 0x94 load percent (`u32` loading-screen row, `u32` percent) | datagram, every 20 %, queued by the host for everyone's next tick | the row's bar |
| 10 | C→H | 0x5e: `u8` network slot, `u8` game player (`+0x45c`), `u8` 0 | one datagram, when `SetUpGameFromFile_004ceb70` finishes, through `EEClient` slot 6 (`+0x18`), which the binary's vtable (008283c4) points at `NESynchronousClient::ProcessLocalUserInput`, not slot 5's guaranteed path that rides the 0x27s; never sent again **[sure]** | the host counts each sender once (004beffb looks its slot up, `FUN_004c11f8`, before counting); a client removed while the host waits is counted in its stead (`EEServer::RemovePlayer_004c2ff7` hands the host a 0x5e, or a 0x98 in the next wait). A lost 0x5e leaves the host waiting until that client leaves. The port's clients say it again every second until the 0x97 (`original_guest::LOADED_RESEND_MS`, port-only; harmless to an original host) |
| 11 | H→C | 0x6a per human: `u8` block, `u8` network slot (0xfe host), `u8` flag, string address | in a CT (`FUN_004c483a`, when every 0x5e is in) | the player's `+0x464` = its slot; **required**: at the start every human player still at slot 0xff is announced as having left |
| 12 | H→C | 0x97 load main screen, `u8` 0 | in a CT | `Execute` 004b8250 enters the game screen and sends 0x98 at once |
| 13 | C→H | 0x98: `u8` own network slot, `u8` local player index | datagram | the host counts those whose second byte is not 0xff (004b844a) |
| 14 | H→C | 0x2d start game, `u32` the host's clock | in a CT, for 0xff | `FUN_004b0cbe`: the start time, **one draw from the synchronized generator** (`FUN_005531c2(0, 0x7fffffff)`), `+0x2e` = 1, then `HandleStartGame` 004b100a, which blocks until physics is ready. The client sends no 0x2e on this path. A standalone 0x2d skips the draw: never send one |
| 15 | H→C | 0x26 with PTs < 0xff | datagram | each one runs in physics: checksum, then its inputs, then its PTs |
| every CT | C→H | 0x27: `u32` the client's game counter, `u32` the CT number, `u16` average PT time | datagram | a CT numbered at or below the last is not run again; its 0x27 is resent |

The engine's `AddPlayer` (0x20) and `AddPlayerResponse` (0x21) are never sent: the game does not
import their constructors **[likely]**, and the client ignores a 0x20. No chat, 0x60 or 0x6a in
the join. The host addresses one copy per slot rather than using 0xff, because the client runs
an input only if it is for 0xff or for its own slot (004b0580, `FUN_004b0cbe`).

**The counter.** The client's game counter starts at `T` and rises by one per accepted CT,
pre-game ones included, whatever the CT numbers say; a gap is accepted but the counter then
drifts from the numbers. A host that numbers CTs consecutively from `T` and never lets one
overtake another keeps the 0x32's first word equal to the CT's number.

**The two words of a 0x32** (005470b0): the client's game counter before this CT counts, and
`WriteOutOfSyncDump_00545ebf(dump, 1)`. It is sent through `ProcessLocalUserInput` as its own
datagram, so the client's rate limit applies (ten more messages per second after a first)
**[likely]**: a host asking for a checksum faster than that loses some.

### 6.3 The fields **[sure for offsets and globals; meanings from the options handlers]**

**0xa9** (constructor 004b633e from `DAT_0091881c`; 53 bytes then the string). Bytes: 5 `u8`
civilization point limits (`+0x406`, the room's "use custom civilizations"; earlier read as team
islands: `notes/network_transport.md` 3c), 6 `u8` `+0x407` (not applied by `Execute`), 7 `u8` cheat codes, 8 `u32`
difficulty 0..2, 12 `u32` ending epoch, 16 `u32` **speed setting** (`+0x3d4`, 0..3), 20 `u32`
game type (0 random map, 1 scenario, 2 saved game), 24 `u32` variant, 28 `u8` lock speed, 29 `u8`
lock teams, 30 `u32` map size 0..5, 34 `u8` record game, 35 `u32` resources preset, 39 `u8`
reveal map, 40 `u32` starting epoch (14 random), 44 `u32` unit limit, 48 `u8` victory allowed, 49
`u32` wonders for victory, 53 string: the map generator, or the scenario or save file's name.

**0x5b** (constructor 004c51b3 from a 0x38-byte block; 42 bytes plus the name): 5 `u32` block
index, 9 `u32` type (0 computer, 1 or 2 human, 3 open, others closed), 13 `u32` saved type
**[likely]**, 17 string name, then `u32` `+0x1c` the ping's grade (an `f32`, §7.4), `u32` colour, `u32` team (0 none),
`u32` starting citizens, `u8` ready, `u8` local (recomputed by the receiver), `u8` `+0x36`
**[gap]**, 1 by default.

**0x6a** (constructor 004c523d; 14 bytes plus the address): 5 `u8` block, 6 `u8` network slot, 7
`u8` the slot's `+0xd` byte (the behind-firewall flag **[likely]**), 8 string the peer's address
(for host migration **[likely]**).

**0x60** (export 004b69c6): 5 `u32` option kind (0 game type, 1 map size, 2 map name, 3
resources, 4 starting epoch, 5 ending epoch, 6 unit limit, 7 wonders, 8 variant, 9 difficulty, 10
speed, 0xb record, 0xc custom civilizations, 0xd reveal, 0xe lock teams, 0xf lock speed, 0x10 cheats,
0x11 victory), 9 `u32` value, 13 string. Sent only on a change.

### 6.4 The rate, and a 50 ms physics tick **[sure]**

The CT's rate byte (`+0x20`, after the PT count) is physics ticks per second.
`ProcessCommunicationsTick_005470b0` calls `RTSPhysics::SetRate(1.0f / rate)` (00553663): the
wall-clock timer becomes `floor(1000 / rate)` ms and the whole ticks per second `+0x58` =
`floor(f32(1 / f32(1 / rate)))`, which is `rate − 1` for some rates (7, 13–15, 26, 28, 30, 52,
56, 60, 63, 95, 104, 105, 112, 117, 119, 120, 125, 126 and several above 190). Then
`EEPhysics::SetTimeStep` (005476c1) makes the game milliseconds per PT `+0x98` =
`1000 · speed / +0x58`. The speed is `DAT_009183c0`, from the speed setting through `dbworld`
(setting 0 → 1.0, 1 → 1.5, 2 → 2.0, 3 → 2.5 in the user's data; 1 is the default). So:

- **speed setting 0 and rate 20 give exactly 50.0 ms**, the port's tick; settings 2 and 3 need
  rates 40 and 50; at the default 1.5 no byte gives 50 ms (it needs 30 whole ticks a second, and
  rate 30 gives 29).
- The original host's own rate is `(1000 / 350) · 60` = 120 in integer arithmetic, so its PTs
  are `1000 · speed / 119` ms; retuned by `TuneForSlowCPU` once running.
- Rate 0 divides by zero; nothing treats 0 or 0xff specially. Only the PT count's 0xff is a
  sentinel.

### 6.5 The checksum and dump bytes **[sure]**

A client checksums a CT when its generate byte is 1 and its communications object is the
client's with `+0xe0` clear (set only when the connection is lost). PT count 0 still checksums;
0xff never reaches the test. With the dump byte set it writes the out-of-sync dump and sends no
0x32. The original host sets the generate byte from CT 40, every CT, while `+0x2e` (more than one
player) holds, and the dump byte when a desync is pending; a puppet host simply sets the generate
byte on every game CT.

## 7. Host migration and the ping

Ported as `lockstep::original_migration`. Engine messages 0x37 and 0x38 are in
`lockstep::original_engine`.

### 7.1 Losing the host **[sure]**

`EEClient::HandleConnectionLost` (004b0b74) runs when the client's link to the host drops
(the 75 s silence of `notes/network_transport.md` 7, or a closed socket). Before the game
(`+0xbc` zero) it leaves the lobby; in a game, only when `+0xf6` is set (migration allowed
**[likely]**), it logs string 0x779d, sleeps 500 ms and queues an `EEAServerMigration`
(constructor 0040526a) on the game's action queue.

### 7.2 The election (`EEAServerMigration::Execute` 0040529a) **[sure unless marked]**

1. `EEPhysics::RunOwedTicks` runs the physics ticks already granted; the client's `+0xf5` is
   set. Nothing more happens when `+0xe0` (connection lost) is already set.
2. `open`: whether any world player from 1 up is a person (`+0x9b8`), not behind a firewall
   (`+0xb43` zero; the room's 0x6a flag **[likely]**) and holds a client's slot (`+0x464` neither
   0xfe nor 0xff). The local player counts.
3. Unless a game is being set up or loaded (`DAT_00918e98`, which only 004ceb70 and 00540d3b
   set, around their own work), every player's selection, the world's player's too, is emptied
   (vtable `+0x24`, 005f94e4; the viewed unit stays), the person's is copied empty to the
   interface (`EESelectedGroup::CopySelection`, `+0x9c0`), and the client's selection stamps all
   start again at 0: its own count `+0xf3` and what it keeps for each slot, `+0xe2`
   (`EEClient::ResetFastSelection` 004b0fe7; a new server's, `+0x338`, start at 0 too,
   004c459a). From then on `+0xf5` keeps a selection message from raising the stamp
   (004b0aa3), until the restart clears it (§7.3). Every peer does this, so a peer that kept a stamp or a selection would have its
   next order without a fresh selection dropped by the others (004b1a29) and run by itself. The
   port: `original_feed::Feed::migrated` and `original_guest_orders::Orders::migrated`.
4. The walk, players 1 up, people only: the old host (slot 0xfe) gets slot 0xff and is not
   counted; a seat already at 0xff is skipped; every other person is counted present. The first
   present person who is not behind a firewall, or anyone when `open` is false, is chosen and
   gets slot 0xfe. The other present people get 0xff until they reconnect, except the local
   player, who keeps its slot. Every peer walks the same table, so all choose the same host
   without a message.
5. **The chosen peer** logs 0x7790 and 0x7792, destroys its client and builds an `EEServer`
   named "Migrated Server" (004c2536) from its game counter (`+0x10`, which becomes the
   server's communications tick) and the physics tick (`DAT_00919774+0x80`), clears the queued
   server messages, sets "more than one player" (`+0x2e`), seats itself at 0xfe and copies its
   input sequence (`+0xf3` to `+0x349`). With nobody else present it resumes at once (vtable
   `+0x34`); otherwise it waits for `present − 1` reconnections (`+0x1c0`, the inlined
   `StartWaitingForReconnects`).
6. **Every other peer** sleeps 7000 ms, logs 0x7790 and 0x7793, disconnects, connects to the
   chosen player's address with service `EEService`, and on success sets its slot to 0xfe and
   `+0xd8` to 0xff and sends `NEMClientReconnectionRequest` (0x37, 12 bytes: `u32` its game
   counter, `u32` its world player index; lle:10008bba, export 1004dc1d).

### 7.3 The new host's wait and the resume **[sure unless marked]**

- **Waiting** (`NESynchronousServer::Main` lle:1005581d, event 6): a 20 s deadline, the loop
  waking every 1000 ms. A 0x37 (`ProcessPendingPlayerInputs2` lle:100546ab) is taken only while
  fewer than expected are back (`+0x1f0 < +0x1c0`) and the game is not running: the sender's
  slot is registered, the lowest game counter heard is kept (`+0x1f4`, `+0x188`), and the host
  answers `NEMClientReconnectionRequestResponse` (0x38, 13 bytes: `i32` 0, `u8` the client's
  slot, `u32` the host's communications tick, lle:10008c67, export 1004dcef). The game's
  handler (`EEServer::ProcessSystemMessage` 004c3839) sets the named player's slot to the
  sender's. When the last expected one is back, the player count `+0x2c` becomes those back
  plus one and `ResumeMigratedGame` fires (event 9): the expected count is cleared, and a
  deadline more than 3500 ms away is cut to now + 3000.
- **The client's 0x38** (`NESynchronousClient::ProcessMessage` lle:10052b68): a slot other than
  0xff becomes its own (`+0xd8`), and its engine counter becomes the tick less one, as for a
  0x23. An older tick is not run but is always answered (`ProcessCommunicationsTickMessage`
  lle:10052a16): the last response again when it is that tick's, else a new bare one with the
  tick's number. That matters here **[seen live, 2026-12-22]**: NeoEE as the new host named tick
  470 in its 0x38 and then sent 469, an empty tick it had counted while waiting. The port's
  client, which had dropped its last response with the old host, said nothing; NeoEE warned of
  its lag, dropped it, and both played on alone.
- **The checksums after it** **[sure for the reads]**. A peer reports the checksum under its own
  count of communications ticks (`+0x10`; `EEPhysics::ProcessCommunicationsTick` 005470b0). The new
  host counts on with every empty tick it sends while waiting (004c3839, a 0x26 that grants none),
  the 0x38 does not set a returning client's count (lle:10052b68), and the host compares reports by
  that number as it is (`LogChecksumResponse` lle:10054154). So the original compares the states of
  different ticks and removes players who agree. The port sets the numbers right from either side
  **[port]**: as a client it adds the 0x38's tick less its own count (`Guest::checksummed`), as a
  host the same from the 0x37 (`Server::reported`).
- **The resume**, at the first look past the deadline (`EEServer::RestartGame` 004c45bd,
  server vtable `+0x34`): the message manager's lowest tick becomes the current tick less one;
  for every person from player 1 up a `MigrationSlotInfo` (0x7c: the player, its slot) goes to
  everyone; "more than one player" is set unless the count is 1; it logs 0x77aa, posts thread
  message 426, and sends `GameRestarting` (0x91) to everyone. Its `Execute` (004b6af8) clears
  the client's `+0xf5` or the server's `+0x34b`: the change of host is over, and Exit Game is no
  longer refused (`notes/interface.md`, `OnExitGame`).
- **A slot info** (`EEMMigrationSlotInfo::Execute` 004b9a20) with slot 0xff logs 0x7794 with
  the player's name when this peer still had it in a client's slot, and marks a player not
  yet out (`+0x467`) out with result 2 (`EEWorld::MarkPlayerOut`, `SetGameResult(2)`); then the
  player's slot is set. For the local player on the host it logs 0x77aa. Since the slot infos
  travel in a communications tick, a player who did not come back is out on every peer at the
  same tick.

### 7.3.1 The port's migration over live connections

**Removed from the app (2026-12-14, port/noroom).** What follows described the app's games over
the port's own protocol (`crates/app/src/netgame.rs`), which went with the port's own room
(`notes/interface.md` 8.1). The app's LAN games migrate over the original's protocol
(`won::playing`, `lockstep::original_guest_migration`); the session pieces below
(`lockstep::session`, `original_migration::elect`, `Reconnects`) remain in `lockstep` with their
own tests. The app's tests named below went with the module.

Those games migrated as the original does, over the port's own messages. Each guest listens on a port of its own from the start and, once
welcomed, tells the host where (`wire::KIND_CONTACTS`: world player, IPv4 address, port, the
token it rejoins by); the host fills in the address the guest's connection comes from and sends
every contact to every guest, its own with no port. A guest whose host is gone (the connection
closed, an empty message, or the 75 s silence) keeps trying the old host for `LOST_PAUSE_MS`
**[port: the original elects at once; the retry keeps a broken link to a living host from
splitting the game]**, then runs `original_migration::elect` over the contacts (the old host
0xfe, a removed player 0xff, every other person its own slot, behind a firewall as its contact
says). The
elected peer becomes the host from the turn its own client stands at (`Host::resume`, the turn
before taken as answered; `HostSession::migrated`, holding turns) and counts the others back
(`Reconnects`: 20 s, cut to 3 s once all are back); the others wait `CLIENT_WAIT_MS` and rejoin
it with their tokens, and are sent the last turn again. At the resume (`HostSession::release`)
the old host and whoever is not back are announced as lost and resign in the next turn on every
peer, which is what the original's slot infos with no slot do. Tested by
`netgame::tests::the_game_goes_on_when_the_host_is_lost` (three peers over loopback TCP).

**What the original does for a peer ahead of the new host [sure for the reads, likely for the
outcome]:** nothing. The new host's 0x37 handler keeps the lowest game counter it hears as the
server's restart CT (`+0x1f4`, and `+0x188` through `NESynchronousServer::SetRestartCT` 1000a7c5),
but nothing reads it: `GetRestartCT` (1000a6fd, folded with `UIForm::GetDesignedHeight`) is
imported by neither game. `SetMessageManagerLowestCTs` (10054ecf → `FUN_10050086`) only sets each
peer's acknowledged CT (`+0x30` of its record in the message manager, the minimum of which,
`FUN_1004f42a`, throttles the host) to the current CT less one; the manager's ring of 50 CTs is
the new server's own and empty. The 0x38 tells the client the server's CT
(`GetCurrentCommunicationsTick` 1000a6ae, `+0x190`, from the new host's game counter), and the
client accepts it as the next (§7.3), while `ProcessCommunicationsTick` (005470b0) never compares
a CT's number with the game counter `+0x10`: a client that ran the lost host's last CT runs the
new host's CT of that number as well, and falls out of sync until the vote removes it. The host
never sends a CT until every client answered the last (the pacer), so the peers differ by one CT
at most.

**The port's catch-up [port]:** a returning guest that is sent the new host's last turn and finds
it one older than its own last (`Got::Stale`) sends its own last turn back; the held host hears
it as missed (`HostSession::receive` → `Heard::Missed`: only while held, only the next turn from
the host's tick) and adopts it (`HostSession::adopt`, `Host::adopt`): its own client applies it,
every other connected guest is sent it, it becomes the last turn a later rejoin is sent, and it is
taken as answered, as the turn before a resume is. Tested by
`session::tests::a_migrated_host_adopts_a_turn_it_missed` and
`netgame::tests::a_guest_ahead_of_the_new_host_catches_it_up`.

**The firewall flag.** In the original the 0x22's behind-firewall byte is `EEWonNet+0x186 == 1`
(`EEAJoinOrHostAGame::Execute` 00402bb8), which only WON's firewall test sets (the
"TitanServers/Firewall" directory and `RoutingOp_DetectFirewall`, `EEWonNet.cpp`); the
constructor (004c55df) and 004c9e16 clear it, so a LAN game never has it. The port's contacts
carry a flag of their own (`wire::Contact::firewalled`): a guest that cannot listen says so (port
0), and the host marks firewalled any guest it cannot connect to where it says it listens
(`Hosting::heard_contact`, the port's stand-in for WON's test **[port]**); the election passes
them over while another could host, and a firewalled peer still rejoins a migrated game. Tested
by `netgame::tests::the_election_passes_over_a_firewall`.

### 7.4 The ping **[sure]**

Before the game (the server's state not 3) and while pinging is on (`StartPing`, `+0x202`, set
when a client joins, `EEHost::HandleClientConnectionRequest` 004c26ff, and when the
multiplayer server starts, `EEUIELEActivateMultiPlayerServer::ProcessEvent` 005ce4bd), `SendCommunicationsTick` sends a
`PlayerConnectionCheck` (0x29) with the host's clock to everyone when more than 3000 ms have
passed since the last. A client echoes it (0x2a). The host (`EEServer::ProcessSystemMessage`)
finds the sender's block (`GetSendToSlot` over the sixteen), halves the unsigned round trip and
grades it: under 51 ms 1.0, under 151 0.8, under 251 0.6, under 501 0.4, under 751 0.2, else 0
(the `f32` constants at 008254fc, 008257cc, 00825998 and 008254ec, read from the binary).
`SendPingStat` (004c4c7c) sends the grade in an `UpdatePingStat` (0x7a) for a human block
only, and each peer stores it in the block's `+0x1c` (004bfa9b): the lobby's connection bars.


## 8. Completeness: every message a tick can carry, and the port **[sure for the reads]**

Every type the factory (`EEMessage::Create_004b1b31`) builds can ride in a tick's inputs; the
sizes are `original_game::FIXED_KINDS` and its string readers, so a tick never desynchronizes
its reader (§2). What the port does with each, as of `port/messages1` (2026-11-28). Columns:
**Read**, `original_orders` (and `original_feed`'s routing) turns it into actions; **Run**, the
world applies them as the class's `Execute` does; **Write**, `original_encode` (with
`as_original` for training and building) writes it for the port's own player; **NeoEE**, what
an original or NeoEE player sends it for. "Port-side" means the port's own path handles it
outside the simulation (chat, votes, saves, migration). Risk ranks what a NeoEE player meets in
ordinary play: **A** every game, **B** common, **C** rare or a cheat.

| Type | Class | Read | Run | Write | NeoEE, risk |
| --- | --- | --- | --- | --- | --- |
| 0x48, 0x49, 0x76, 0x4a, 0x4b | select, add, always add, remove, unselect all | yes (`Selections`) | yes (`selection_order`) | 0x48, 0x49 before orders | A |
| 0x4e, 0x4f | packed select, add | yes (`original_selection`) | yes | yes (moves) | A: every box selection |
| 0x50 | add and remove (packed) | yes (`original_orders::Selections::toggle`, `port/net3`) | yes: `Execute` 004b2ee6 read from the disassembly, each found unit toggled (§3.3.1) | no | B: every Control box |
| 0x96 | select these units | yes | yes | no | B (double click) |
| 0x82, 0x83, 0x84, 0x93 | saved groups | yes | yes | no | B (Ctrl+number) |
| 0x78 | change formation | yes | yes (`formation_objects`) | yes (moves) | B |
| 0x4c, 0x51, 0x57 | attack, gather, repair (+ shift 9) | yes, as members | yes, with their draws (`selection_orders`, 8.2) | yes | A |
| 0x4d | path to (yaw, point, no-engage, facing, shift, formation) | yes | yes (`group_move`) | yes | A |
| 0x52 | train or research (named unit, tech, five) | **yes, since this branch** (`Action::Produce`) | **yes** (`produce_order`, `Execute` 004bbe02) | yes (select, then 0x52; training through `as_original`) | A: every unit trained; before, a unit's tech was dropped (`order_research` refuses objects) and five ignored |
| 0x53 | remove technology | yes | yes | yes | A |
| 0x56 | build unit (point, tech, shift) | **yes, since this branch** (`Action::PlaceBuilding`) | **yes** (`build_order`, `Execute` 004b3d85) | yes (select the builder, then 0x56; `as_original`) | A: every building placed; before, only the sort was read and nothing was laid |
| 0x59 | build wall | yes | yes (`wall_orders`) | yes | B |
| 0x86 | build gate | yes | yes | yes | C |
| 0x58, 0x8a | halt group, stop | yes | yes | 0x8a | B |
| 0x79, 0xa4, 0xa5, 0x8c | explore, disband, self-destruct, lock | yes (explore as members) | yes (explore's draws, 8.2) | yes | C |
| 0x5c | kill unit (mode) | yes | yes | yes | B (Delete) |
| 0x9e | set unit behavior | yes | yes | yes | B (stances) |
| 0x7b, 0x67, 0x68, 0x95 | garrison, load, unload, cargo unload | yes | yes | yes | B |
| 0x92 | heal | yes, as members | yes, with its draws and `DispatchGoal`'s branch (8.2) | yes | C |
| 0x61 | drop off | yes, as members (`selection_orders::DROP_OFF`) | yes (`game::selection_orders`, `behavior::dropoff`, with its two acknowledgement draws) | yes | B |
| 0x66 | set rally goal | yes | yes (`rally`) | yes | A |
| 0x72 | add patrol point | yes, as members | yes (`patrol`; its draws, 8.2) | yes | C |
| 0x73 | patrol (target, −1 the town) | yes, as members (`selection_orders::PATROL`) | yes: −1 the leader's town's patrol, a named point its group's, with the draws (8.2) | yes: the app's Patrol button sends it | C: the Patrol button |
| 0x74 | select patrol group | yes (`original_orders::Selections`) | yes: the group's points join the selection (8.4) | no | C: a click on a patrol point |
| 0x9f | attack ground | yes | yes | yes | C |
| 0x80, 0x87, 0x90, 0xa0 | airport command, clear, return to base, scramble | yes | yes | yes | C |
| 0x8f, 0x81 | smart farmers, replant farms | yes (smart farmers as members) | yes (smart farmers' draw, 8.2) | yes | A (a granary's replant is sent by every peer) |
| 0x75 | cast calamity | yes | yes | yes | B |
| 0x77, 0x8b | improve, remove improvement | yes | yes | yes | B |
| 0x8e | increment rally timer | `Action::IncrementRallyTimer` | the timers the command panel shows (8.3) | no | C |
| 0x44, 0x9b, 0x99, 0xa3 | tribute, stockpile change, stance, resign | yes (`original_diplomacy`) | yes | yes | B |
| 0x41, 0x42, 0x43 | edict proposal, vote, enacted | port-side (`original_vote`, fed by the host's filter, `Server::player_input`, since 2026-12-12) | the host's | yes | C |
| 0x46, 0x47 | edict pre-proposal and response | no | no | no | never sent **[sure]**: in NeoEE's executable their vtables (00828ed4, 00828ea0) are written only by the factory that reads them |
| 0x7d | in-game chat | yes (`original_orders::chat`) | yes (`game::chat`, the triggers' buffer) | yes | A |
| 0xa1, 0xa2 | chat type, custom player | port-side (`original_chat`) | presentation | yes | B |
| 0x5a | chat (lobby) | no | no | no | lobby only |
| 0x9c | send flare | yes | yes (`flares`) | yes | B |
| 0xa6 | report statistics | yes | yes | yes | A: NeoEE sends one with orders (`neoee-15.log`) |
| 0x5f | game speed | yes | yes | yes | C |
| 0x70 | attack players | yes | yes | yes | C |
| 0x88, 0x89 | enter, exit shift mode | yes | yes | yes | A: every Shift press |
| 0x7e | civilization upgrades requested | the host's (`original_civilization`, `original_feed`, `port/net4`) | yes, on the host (`civilization_request`, 8.3), its own person's too, which stays addressed to 0xfe (`Server::input`): the answer, or the refusal's draw | no | C |
| 0x7f | civilization upgrades purchased | yes (`original_diplomacy`, in parts) | yes (`civilization_purchase`, 8.3) | no (the host's) | C (a civilization bought in the first five minutes) |
| 0xa7 | civilization timer expired | yes (`original_diplomacy`) | yes (`game::civilization_timer`, 8.1) | yes (the host's timer) | B: the host sends three in every network game, at 4:00, 4:30 and 5:00 |
| 0x64, 0x9a, 0x91 | load or save, response, restarting | port-side (`original_save`) | the save | yes | C |
| 0x7c | migration slot info | port-side (`original_feed`) | yes (a player lost) | the host's | C |
| 0x5d, 0x5e, 0x97, 0x98, 0x94, 0x7a, 0xa8, 0xaa, 0x5b, 0x6a, 0x60, 0xa9 | loading, lobby and session | port-side (`original_lobby`, `original_guest`, `original_host`) | n/a | the host's | every game, before the first tick |
| 0x6d, 0x6e, 0x6f | record frames, camera, zoom | ignored | presentation | no | C |
| 0x71 | load unit data (`u32` 0x92, `u8` 1) | ignored | sets `player+0xa2c`, read only by 0x6b | yes (NeoEE's guest) | A: NeoEE sends one entering the game (`notes/neoee_join.md`) |
| 0x85, 0x6c, 0x55 | cheat code, increment epoch, make world visible | yes (`original_diplomacy`, from `port/players13`) | yes (`game::cheats`) | yes | B when cheats are on |
| 0x6b, 0x54, 0x62, 0x63, 0x65, 0x8d | debug: hack a unit, water, day, daylight, collisions, collision sphere | no | no | no | 0x54, 0x62, 0x63, 0x65 and 0x8d are never sent **[sure]**, by the same check; 0x6b only by the unit-hack tool (00650b80) |

Every message read counts toward the checksum's messages term (`game::parity::OriginalCounters`)
whether the port runs it or not, so an unread message still keeps that term; only its effect is
missing. The two closed here were the largest: `EEMResearchTechnology` (0x52) for a unit was
dropped, so a NeoEE player's every trained unit desynchronized a mixed game at once, and
`EEMBuildUnit` (0x56) laid nothing. 0x74 (select patrol group, 8.4) is run since
`port/network5`; a named point's 0x73 and the host's answer to 0x7e (8.3) are run since
`port/net4`, and 0x50's `Execute` is read since `port/net3`. 0xa7 is closed in 8.1, the orders'
acknowledgement draws in 8.2, and 0x8e is run (8.3).

### 8.1 The civilization timer (0xa7) **[sure]**

Read 2026-12-03 (`port/net1`). In a network game a person may buy civilization bonuses during the
first five minutes; the host alone keeps the time.

- **The timer** (`EEPhysics::UpdateCivilizationTimer_0054778a`), step 4 of the physics tick
  (`notes/parity.md` 5.2), while `EEPhysics+0xe3` holds (set to 1 by the physics' reset
  `FUN_0054650e`, with `+0xe4` and `+0xe5` at 0; all three saved with the physics, `FUN_0054664b`,
  and loaded, `FUN_0054744b`). With no network object (`DAT_0091984c` null) or when its slot `0x10` ("is
  server", the test `EEPhysics::AnswerPendingQueries` 005478bb also makes before sending a
  reply itself) is false, it clears `+0xe3` and stops; the host also stops when
  `CanBuyCivilization` (00524ebb) is false: the scenario editor's test play
  (`EEUIManager+0x13c`) or the options' `+0x409`, a scenario's game (`notes/players.md` 9.2).
  Otherwise, on the integer clock `+0xd0` after this tick's advance: past 300 000 ms
  (`FUN_00667d48`) it clears `+0xe3` and sends the end (byte 0); else past 270 000 ms
  (`FUN_00667d54`) with `+0xe5` clear it sets `+0xe5` and sends a warning (byte 1); else past
  240 000 ms (`FUN_00667d4e`) with `+0xe4` clear it sets `+0xe4` and sends a warning. "Past" is
  strict: at 50 ms a tick the warnings go in ticks 4801 and 5401 (counting the first as 1) and
  the end in 6001. A game resumed past 4:30 with neither warning sent sends 4:30's, then 4:00's
  in the next tick, as the `else` reaches the first only once `+0xe5` is set. It makes no draw.
  It also sets the civilization builder's button blinking (`SetCivBuilderButtonBlinking_00667a8a`),
  which is the interface's.
- **The message** (`FUN_00547e2d`: type 0xa7, for everyone, the byte `+0x10`; export 004b50b8,
  six bytes) goes through the network object's send (`vcall 0x18` with 0xff), the host's own
  input, so it runs on every peer in a later communications tick.
- **`Execute`** (004b4f9c) acts only while the local person has not closed the purchase
  (`player+0xb46`) and is still in (`+0x467`): a warning plays sound 0x3a8 and puts string
  0x7c43 on the chat log; the end opens the Civilization Builder or the predefined
  civilizations (`OpenCivBuilderForm_006677da`, 004b50b0, `notes/interface.md` 15.1), puts 0x7c44 on the chat log
  and sets `+0xb45` on every player but the local one. `+0xb45..+0xb47` are the purchase's
  interface flags (saved, never hashed; `+0xb47`, "bought", is the one `EEMCivUpgradesPurchased`
  tests, `notes/players.md` 9 step 24). So a missing 0xa7 never desynchronizes a game: it only
  leaves the purchase window open.

**The port** (`game::civilization_timer`): `World::update_civilization_timer` runs after the
animals join their herds and before the sun and the wind's draw, with `+0xe3..+0xe5` saved
(version 198) and compared after a load; `World::set_hosting` gives the host's role (not saved,
as the original's comes from its network object), and the host's caller sends what
`World::take_civilization_timer_messages` hands it as its own 0xa7 inputs (`cargo lan
won-serve`, the app's WON host). Every peer reads 0xa7 (`original_diplomacy`) into
`Action::CivilizationTimerExpired`, whose run the world keeps for the view; the app plays 0x3a8
and shows the strings to a person still in.


### 8.2 The orders' acknowledgement draws **[sure for the draws; the plain orders stand for the goals]**

Most orders on the selection make one synchronized draw for each group they acknowledge:
`RandomIntInRange_005531c2(0, n − 1)` picks the member handed to the player's slot 35 (`+0x8c`,
the acknowledgement sound, presentation), so only whether a group kept members matters to the
generator. Read 2026-12-03 (`port/net2`) from each `Execute`, its filters and the disassembly.
"Groups" is how `BuildFromSelection_005dd18b` is called: by movement kind 1 to 4 (air, land,
water, under water; `UnitMatchesMovementGroupKind_005dd2d8`) or all at once (kind 0), sorted
first (`param_3` 0, `SortGroupUnitsIfDirty_005f95d3`) or not. Every group takes the selection's
units in the world (`+0x2b`) with hit points that `MoveUnitIntoGroup_005db455` admits (not
object 0x182). `DispatchGoal` (005dd463) removes no member, so a count read after it is the
count before.

| Type | Execute | Needs | Groups | Filter and split | Draws, in order |
| --- | --- | --- | --- | --- | --- |
| 0x4c attack unit | 004b3958 | the leader; the target found with hit points (`+0x3c`), a patrol point too, which none may attack and the split-off walk to | kinds 1–4, the selection unsorted, each group's members sorted (`FUN_005dfd39`) | `FUN_005de49c` drops members not taking commands (`+0x335`), without hit points, unfinished (`+0x340`), or with no attack (stats `+0xd8` exactly 0) unless air traffic (`class+0x28`), objects 0xb6, 0x294, 0x1ff, 0x5a, or a priest (unit class 13, 14, 26). `FUN_005de545` keeps object 0x42, unit kind 15 (`class+0x4cc`), those that may attack the target (`CanAttackTarget_004c02a3` with the member in ECX) and priests that may convert it (`FUN_0062d65d`, class slot 55), each only if its sight (stats `+0xa4`) is not shorter than its range (`+0x9c`; unordered counts as shorter) or it sees the target (`IsUnitVisibleToPlayer_00631b64(target, member's player, 1)`); of the rest, those neither priests nor short-sighted are split off to a move group, filtered by `FUN_005dee09` | per kind: the movers' after their move (point the target's tile `+0x1c`, `+0x20` as floats, no 0.5; yaw from the movers' leader to the tile's centre; `EEUGLocation_00614ce6(p, 1, 1, 1, yaw, 0, 0)`: no engaging, facing required, height 0; the group's shift), then the attackers' **before** their goals (`EEUGAttackUnit`, action 2001) |
| 0x51 gather | 004b6cbe | the leader; the target found with something left (`+0x40`) | kind 0, sorted | `FUN_005de859`: citizens and fishing boats (unit class 6, 22) taking commands with hit points stay; of the rest with hit points and speed (stats `+0xac` above 0.0), those that may attack a target of family 0x11 (`class+0x4c4`) form a hunting group, the others a move group | the movers' (point the tile's centre, +0.5), then the hunters' (an attack goal, 2001), each after its goals; then the gatherers' after theirs (`EEUGGather`, 4004) |
| 0x57 repair | 004bb27c | the leader; the building found | kind 0, sorted | `SplitOffOtherUnitsToMoveToTile_005deb70`, as drop off's: citizens and fishing boats taking commands stay; the rest with hit points and speed walk (point the last mover's footprint tile, `NearestFootprintTile_0061680d`, no 0.5; yaw to the building's tile centre) | the movers' after their move; then, no goal dispatched, each builder takes the site first (`PutSiteFirstInBuildQueue_005e8a3b`, Idle 5000) or, with Shift, appends it, is put back in the group (slot 18), and the builders draw once |
| 0x61 drop off | 004b586f | the leader; the building found | kind 0, sorted | `005deb70` | the movers', then the drop-off group's (`game::selection_orders`; the movers walk as one group) |
| 0x72 add patrol point | 004b2f61 | the leader; not the path point (object 0xdf); its goal (`+0x1f0`) not a patrol, else the point joins that patrol's group and nothing draws | kinds 1–4, sorted | `FUN_005dee09` (taking commands, hit points, speed or object 0x42), then `FUN_005de44a` (not citizens or fishing boats); a patrol group is made for every kind's group even when emptied | per kind, after the goals (8013) |
| 0x73 patrol | 004ba255 | the leader; the target, or for −1 the leader's town (`FindUnitTown_005ecb95`) with a patrol group (`+0x6c`) and its point nearest the leader (`NearestPatrolPoint_005526e3`); a leader that is the path point takes the point into its group, no draw | kinds 1–4, sorted | `FUN_005dee09` | per kind, after the goals (`EEUGPatrol`, 8013) |
| 0x79 explore | 004b6202 | nothing | kinds 1–4, the selection unsorted, each group's members sorted (`FUN_005dfd39`) | `FUN_005dee09` | per kind, after the goals (`EEUGExplore`, 11002, whose entry may draw itself) |
| 0x8f smart farmers | 004be8b4 | the leader; the granary found | kind 0, sorted | `FUN_005de807`: citizens and fishing boats taking commands with hit points | one, after every member's farm (`notes/citizens.md` 6.5) |
| 0x92 heal | 004b74e0 | the target found | kinds 1–4, the selection unsorted, each group's members sorted (`FUN_005dfd39`) | none: every member | per kind, after the goals (16001) |
| 0x4d move, 0x9f attack ground, 0x56 build, 0x59 build wall | | | | | already ported (`group_move`, `build_order`, `wall_orders`) |

Unload (004bf756) builds groups and draws nothing; the rest (stop, garrison, board, return to
base, the airports' orders, stances, rallies, ...) build no groups.

**The port** (`game::selection_orders`): the decoder (`original_orders::mark_members`), the
port's own guest (`original_guest_orders`, which sends a packed selection and the order, as the
original's client does) and the app's selection buttons carry these orders as `Action::Member`s,
first and last marked (`group_move::member_of`; the shift flag as `Action::Queue`). The members
only list their units; the last runs the order's `Execute` on the list in the selection's order
(`World::execute_listed`): the groups and filters above, the split-off movers' move through
`IssueMoveGoals_005db641` (`World::issue_move_goals`), each kept member's plain order (the
port's per-unit order, standing for `DispatchGoal`'s share for it), and the draws where the
original makes them, so an order whose goals draw (explore's entry, Idle's animation) keeps its
draws in the original's order. Tests count the draws per order (`selection_orders::tests`), and
a twin world shows an attack's draws are the plain attacks' own plus one per kind. Heal's
`DispatchGoal` branch (0x3e81, read 2026-12-03, `port/net3`) is ported whole
(`game::air_dispatch`, with `port/transports4`): per member, an airplane held by its airport or carrier (class 3 with
`+0x1d8`) has goal queues 0 and 1 emptied and each given a location goal at the target's place
(`+0x13c`, `+0x14c`, `+0x15c`; `EEUGLocation(p, 0, 1, 0, 0, 0, 0)`: not player-initiated, no
engaging), queue 1's timer extended by 1 ms; a member taking commands that the heal goal's slot
28 (00612fac, read from the disassembly: `CanHealUnit_00630e07(member, target)`) accepts takes
a clone of the heal goal (`PushUnitGoal_005f05bd(goal, 0, 0)`, no queue cleared) and HealUnit
16001; any other member with speed (stats `+0xac` above 0.0), whether or not it takes commands,
walks: that location goal replacing its head, PrepareToMove 8000. So a medic ordered onto a whole
unit walks to it rather than taking the goal. None of it draws (`selection_orders`' and
`healers`' tests pin the one draw per kind); the port leaves an unscripted unit alone
**[port]**. The two patrols give one goal a kind (`World::execute_add_patrol_point`,
`World::execute_patrol`): one new patrol group for the point added, made even when the filters
leave nobody; for 0x73 the leader's town and its point nearest the leader, or the point named,
for every member. A 0x72 with nothing selected travels as one member naming no unit
(`Action::Member` with `u32::MAX`), and makes a group nobody patrols. Gap: the markers
and sounds (`FUN_004b12a2`) are not made.

### 8.3 The in-game civilization purchase (0x7e, 0x7f) and the airports' timer (0x8e) **[sure for the reads]**

Read 2026-12-03 (`port/net2`) from the code and the disassembly.

- **0x7e, civilization upgrades requested** (`EEMCivUpgradesRequested::Execute` 004b5447,
  calling `FUN_00668783(player, name, codes)`): the message (`EEMCivUpgrades`, export 004b51ac,
  import 004b52bb: a `u8` player slot `+0x38`, a `u32` string id `+0x34`, a `u8` count and that
  many `u16` codes into the list `+0x24`, then the name, a wide string `+0x10`) asks for a
  civilization. The handler acts only while the player may still buy (`CanBuyCivilization`
  00524ebb false, or its `+0xb47` clear), checks a premade civilization's codes against the
  premade list's checksum (`ComputePremadeCivsChecksum_0066987e`, skipped when `DAT_00918816`,
  `DAT_00918819` (a scenario's game) or the interface's `+0x13c` is set) and that the player's record can afford
  every code (`EECivilization::CanAffordAll` 00521a57); then it makes the answer, a 0x7f with the
  same fields, and runs it at once when the network object's `+0x2e` is clear, else sends it to
  everyone (`vcall 0x18` with 0xff). Refused, it puts string 0x7c63 on the chat log.
- **0x7f, civilization upgrades purchased** (`EEMCivUpgradesPurchased::Execute` 004b538b): on
  every peer, for the player `+0x38`, while `CanBuyCivilization` is false or the player's
  `+0xb47` is clear: the civilization record (`player+0x468`) is named (`SetName_00521eb4`, the
  wide string or, with a string id, the resource string) and buys the codes
  (`EECivilization::AddUpgrades` 00521c9c with the player and the charge flag 1, each through
  `Buy` 00521c4b: priced, subtracted from the points available, kept, and its power applied to
  the player's classes there and then); `+0xb47` ("bought") is set, and for a player who is not
  the local one `+0xb46` and `+0xb45` too (the purchase window's flags, 8.1). This changes the
  player's units' stats in play, so it is simulation state. `CanBuyCivilization` reads the
  interface's `+0x13c` (the editor's test play) and the options' `+0x409`; `DAT_00918c22`, which
  makes points limit `Buy`, is the options' byte the lobby's option 12 (custom civilizations)
  sets (`EEMGameOption::Execute`'s case 0xc, 004b642f's copy of `+0x52`). The points a player
  starts with are `dbworld` row 0x4c, set by `EEGameState::CreateGame` (0052599b, through
  `EECivilizationSetPointsThunk_0055b8cf`) for every seat but a spectator outside a campaign.
  **Ported** (2026-12-03, `port/net3`; `game::civilization_purchase`): the world keeps each
  player's record (the codes kept at setup by `World::set_up_civilization`) and the bought bits,
  saved (version 202); the points available are the world's civilization points
  (`World::civilization_points`, the triggers' and the carried civilization's). The reader
  (`original_diplomacy`) gives one `Action::CivilizationPurchase` per sixteen codes (one empty
  for none), first and last marked; the first makes the test, each buys while none was refused,
  the last sets `+0xb47`. Not kept: the name and `+0xb45`, `+0xb46` (the interface's); codes
  past 64 **[port]**. Gaps: the app passes the categories but not the custom civilizations
  option nor row 0x4c's starting points; since `port/net4` they do (below).
- **The custom civilizations option and the starting points** (`port/net4`). The room's option
  12 (`UseCustomCivsCheck`, the 0xa9's byte) is the options' `+0x406` (`DAT_00918816`) and the
  lobby store's `DAT_00918c22` (`EEMFullGameOptions::Execute` 004b642f copies `+0x52`,
  `EEMGameOption::Execute` 004b6859's case 0xc sets it). `CreateGame` (0052599b) gives every seat
  not out from the start, outside a campaign game, `dbworld` row 0x4c's integer as its points
  (`FUN_0048e817(0x4c)`, then `SetPoints` through `FUN_0055b8cf`) **[sure]**. The app carries the
  room's option boxes to the game (`won::game::Started::checks`, the game's `--lobby-checks`),
  sets the world's rule with them (`Sim::set_checks`) and
  gives a generated game's seats row 0x4c's points; the port's own lobby has the box too
  (`lobby_messages::Check`, `notes/interface.md` 8).
- **The host's answer to 0x7e** (`SendCivUpgradesPurchased_00668783`, read with the disassembly,
  `port/net4`; `game::civilization_request`). A client sends 0x7e for the host alone
  (`vcall 0x18` with 0xfe, 005d5b00 and 006651d9), so it rides in a tick but only the host runs it:
  `EEServer`'s tick handler (004c3839) executes inputs for 0xff and 0xfe, `EEClient`'s (004b0580)
  those for 0xff and its own slot, and `DAT_00919b68`, the checksum's messages term, counts only
  those for 0xff (005470b0). The handler takes the player the message names: (1) it may still buy
  while `CanBuyCivilization` is false or `+0xb47` clear; (2) unless `+0x406`, `+0x409` or the
  editor's `+0x13c` is set, `ComputePremadeCivsChecksum_0066987e` must pass: the first
  `dbpremadecivs` record whose name equals the request's (`_mbscmp`) gives its string id
  (`+0x70`), and passes when its checksum (`+0x6c`) equals the count of codes, plus each name byte
  as a signed `char` (`UWideString::operator[]`), plus each code, in `int`; a name with no record
  fails; (3) `CanAffordAll` with ECX the player's record (`lea ecx, [esi + 0x468]`, 00668813).
  Granted, it builds a 0x7f with the player, codes, name and that string id and sends it to
  everyone as the host's own input (run at once without a network game, `+0x2e` clear). Refused,
  it formats string 0x7c63 with the player's name, the civilization's name and the local player's,
  sends a 0xa1 (chat type 0) and a 0x7d with that line to everyone, and draws once from the
  synchronized generator (`RandomIntInRange_005531c2(0, 1)` with ECX the physics, 0066890b)
  **[sure]**. Only the host draws, so a refused request leaves the host one draw ahead of every
  client: the original's own desynchronization. The port's host reads the request
  (`lockstep::original_civilization::Request`, its premade check from the user's table) into
  `Action::CivilizationRequest` parts in the tick's order (`original_feed`), the world makes the tests, `CanAffordAll` and the draw, and the host sends a
  granted request's 0x7f (`World::take_civilization_answers`, `original_feed::Event::Send`). Not sent: the
  refusal's 0xa1 and 0x7d, which only the chat log and the host's chat type read, and which every
  peer would count alike **[gap]**.
- **0x8e, increment rally timer** (`EEMIncrementRallyTimer::Execute` 004b7c6d, six bytes: the
  `u8` `+0x10` a goal queue index): for each unit of the sender's selection that is object 0x42
  (the Airport) whose queue at that index (`unit+0x94 + 0x28·i`) holds a goal vector (`+0x14`
  of the container), the queue's timer is started or extended by 60 000 ms
  (`StartOrExtendTimer_005f5b43`). In the simulation an airport's queue timers are written but
  never read (`notes/actions.md` 11.1: only the airplane's update expires timers, on its own
  queues), and they are not hashed; the command panel shows them (`notes/command_panel.md` 10).
  The port runs it: `Action::IncrementRallyTimer`, `World::order_rally_timer` **[sure]**.

### 8.4 Select patrol group (0x74) **[sure for the read]**

Read 2026-12-03 (`port/net4`) from `EEMSelectPatrolGroup::Execute` (004bcb72) and its
disassembly. The message (nine bytes: the `u32` unit id at 5) is sent by a click on a patrol
point. `Execute` finds the unit (`FUN_0053b889`), casts it to the path point's class
(`__RTDynamicCast` to 008a1940), and when it is one calls `FUN_00552c5f` with ECX its group
(`+0x1c4`, `mov ecx, [eax + 0x1c4]`), the sender's player and 1: for each point unit of the group
(`+0xc..+0x10`), in order and while the last answered true, the player's `SelectUnit`
(`FUN_00554e85(point, 1)`, the add branch of 0x49): an own point not yet selected joins the
selection, after clearing the viewed unit (`FUN_0055bb9f(0, 1)`); another player's point is
viewed only while nothing of the player's is selected, else the walk stops. It makes no draw.
Ported 2026-12-12 (`port/network5`): the port keeps a group's points as tiles with their units'
ids, and a selection holds those ids (`game::path_points` answers them as units of object 223,
selectable by their owner and leading an order as the original's do), so a point added after a
selected one goes right behind it and Delete kills the selected points. The view does not draw
the points as units, so the app's own clicks send no 0x74 **[port]**.

**The clicked point and the queued routes (network6) [sure].** The messages carry the exact clicked
point, not the tile's centre: `game::clicked_point` keeps it for rally goals, attack ground and
airport commands (`Action::ClickPoint`, before the order it belongs to). The append byte of 0x80 is
read too: an airport command given with Shift joins the goals already on its queue
(`game::queue_tails`), and an aircraft it launches flies the whole route in turn.

### 8.5 Which orders a recording of the original exercises (2026-12-21, `port/orders-audit`)

What `cargo capture read` prints of the original's own games (`neoee-29`, `-30`, `-31`). An order
absent here is ported from the code alone, and no checksum of the original's has tested it.

A recorded order proves something only while the port still agrees with the recording. Today all
269 checksums of `neoee-29` agree, but `neoee-31` parts at tick #1441 of its capture (physics tick
9,989, 1,401 checksums in), so what was ordered after that is replayed and **not** tested. The
counts are messages.

| Order | `neoee-29` | `neoee-31`, agreeing | `neoee-31`, after it parts |
| --- | --- | --- | --- |
| Move a group (0x4d) | 5 | 24 | 7 |
| Gather (0x51) | 2 | 4 | 2 |
| Train or research (0x52), one at a time | | 14, an epoch among them | 3 |
| Remove from a queue (0x53), one | | 1 | |
| Place a building (0x56), without Shift | 1 | 3 | 1 |
| Attack a unit (0x4c) | | 2, the second 16 s before it parts | 2 |
| Improve (0x77) | | 2, statistics 1 and 9 | 1, statistic 14 |
| Rally to bare ground (0x66) | | 2 | |
| Explore (0x79) | 1 | 1 | |
| Civilization bought (and its timer) | | 1 | |
| Build a wall (0x59) | | | 3 |
| Stop (0x8a) | | | 2 |
| Save a group (0x82), flare | | | 1 each |

`neoee-30` holds only selections and statistics. **No recording holds** anything given with Shift
(sites, attacks, routes, rallies), five at once, a repair, a drop-off, a garrison, a load or an
unload, a gate, a patrol, a stance, a formation, an attack on the ground, a heal, a calamity, a
delete, a disband, a self-destruct, a lock, a tribute, a stance between players, a resignation,
any airport order, smart farmers, an improvement taken back, a rally on an object, or a saved
group used again. Walls, stop, a saved group and a flare are recorded but, as above, not yet tested.

Compared with the code line by line in this pass, so the next reader can start elsewhere. Same
but where said:

- Training and research: 004bbe02, 005e8908, 005ef9ff, 0055574d, 00556e11, 005546f5, 005ef6a7,
  005ef738, 005e94c1, and 00624df8 but for where it puts the unit and moves a rally's point. **One
  difference, fixed**: a research may be ordered again on a building rebuilt while it works on it
  (`notes/units.md` 5.3).
- Delete 004b7ed0 and 005ec2c3, disband 004b575d, tribute 004ba6be, garrison 004b8fef, stance
  004bff1a, repair 004bb27c with its split 005deb70, and the kill 005ed43f for buildings.
- The rally 004be00d. **Left**: it enters TakeOff (1000), or PrepareToMove, for an airplane that is
  parked in its Airport too (004be56c), where the port leaves the Airport to launch it
  (`World::airplane_rally`). Airplanes do have the Rally Point button, so a player who presses
  it for a parked one reaches this.
- The attack, attack-ground, explore, heal and gather branches of `DispatchGoal` 005dd463.
  **Left**: an attack or a move given to an Airport first advances each of its three command
  queues (`AdvanceGoalQueue` 005eae25), which starts a second queued command on the Airport for
  an instant, before it clears them; the port only clears them. It needs two commands queued
  with Shift. Its drop-off branch (0xfab) is the same; the move's (8000, 0x2ee1)
  was not compared.
- Patrols: 004ba255, 004b2f61, 005de44a, 00552616, 005526b7, 0055274c, 00552879,
  005528d3, 00552947, 005526e3, 00615588 and 0061573b.
- Smart farmers 004be8b4 with 005de807, 004be721, 0062fc5f, 0062fb49, 00629ce5 and 00636c0e (not
  the order of a tile's own list in 0062fb49). **Left**: the port wants the granary alive,
  which shows only when one dies while the order is on its way.
- Stop 004bf2d7 with 005f0c73.
- Placing a building 004b3d85 and a gate 004b3c04 with 006022e3; unloading 004bf756.
- Calamities as ordered: 004b455d and its test 004a8952 (not what each calamity then does).
- Taking an improvement back 004bba03, 00556bb4, 005596d5; self-destruct 004bd55f; lock 004b9866;
  unloading one passenger 004b77fa; return to base 004bc0f7; scramble 004bc873; clearing an
  airport's commands 004b5518, and giving it one 004bd8c9.
- A wall 004b420a (its builder 00629ddb only skimmed, and no agreeing recording has a wall).
- Not compared in this pass: how formations are laid out, conversion, healing, and what a unit
  does with a load, unload or cast goal once it has it.
