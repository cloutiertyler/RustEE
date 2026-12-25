# NeoEE against base 1.13

Scope: what NeoEE, the community release the user's group plays (it calls itself 2.00.3466),
changes against the base 1.13 game `decomp/` was exported from, and what the port must do to
play a LAN game with NeoEE players. Static analysis only, 2026-11-27: the user's NeoEE installer
contents (git-ignored `game/neoee-extract`), the files of the NeoEE install on the user's PC
(copied, git-ignored, to `game/neoee-pc`), and `binaries/`. No NeoEE program was run.

Tags: **[sure]** read directly; **[likely]** one clear reading; **[gap]** not settled here.
Addresses are base 1.13's (`Empire Earth.exe` at `0x400000`, the DLLs at `0x10000000`).

## 1. What the install is

- **Two layers.** NeoEE ships patched copies of the game's own binaries (`Empire Earth.exe`,
  `Low-Level Engine.dll`, `TCP Protocol.dll`) and, beside them, add-ons the binaries do not
  name: `neoee.dll` (exports `punch_hole` and `get_peer`, the "RIP hosting" of `NeoEE.cfg`:
  server `titan.neoee.net`, firewall port 10002, game port 33334, relay port 33340),
  `dreXmod.dll` ("dreXmod 3.4": lobby themes, ranking, a cheat detector, camera, HUD, pause and
  timeout settings, in `dreXmod.config`), `EEDiscord.dll`, `DX7HRGame.dll` (a 6 KB proxy that
  loads the system's `d3dim700.dll`) and dgVoodoo (`DDraw.dll`, `D3DImm.dll`,
  `dgVoodoo.conf`) **[sure]**. dreXmod patches the running game; how it is loaded was not found
  (no binary names it in the clear) **[gap]**.
- **Data.** `data.ssa` is base 1.13's, byte for byte (SHA-256 `c4972d07…`), and so are
  `sxlrt233.dll` and `Data\Models\amb_rock.cem` **[sure]**. NeoEE adds loose files that the
  game reads beside the archive: four databases in `Data\db` (section 4), about thirty random
  map scripts (`_Neo Plains.rmv` and others, with per-size folders), lobby resources, and
  `WONLobby.cfg` pointing the directory server at `titan.neoee.net:15106` with
  `zzWONVersion.cfg` holding `Version: 2.0.0.5` (base: `2.0.0.0`) **[sure]**.
- **The executable variants.** The installer carries four: the installed one (identical to the
  installer's `Empire Earth.exe$2`), the installer's main `Empire Earth.exe` (one byte apart:
  0069f6e1 picks `HKEY_CURRENT_USER` instead of `HKEY_LOCAL_MACHINE`, plus its signature),
  `$1` (an older build without the 007a5abc change below) and `$0`, whose `.text` is base
  1.13's byte for byte (the copy-protected layout, `.cms_t`/`.cms_d`) **[sure]**.

## 2. The executable: base 1.13's code with 38 patches **[sure]**

NeoEE's `Empire Earth.exe` is not a rebuild. It is a digital-distribution copy of 1.13 wrapped
in ActiveMARK (its runtime strings, `AMCLIENT_VERSION`, `AmBrowser.AmInternetProtocol`, sit in a
new 1.4 MB section at `0x9c1000`; a 3.4 MB encrypted section follows), unwrapped with ImportREC
(the `IMPORTREC` marker; the import table rebuilt at `0xb2f000`) and patched by NeoEE (a
`.neoee` section at `0xf6f000`). Its code section sits at base's addresses, `0x401000` to
`0x822680`.

Compared with `binaries/Empire Earth.exe` over that whole range, treating as equal any dword
that names the same import in each file's table, **38 runs and 185 bytes differ**. Everything
else, every simulation function included, is byte-identical. The runs:

| Where | Function (`names/`) | Change | Kind |
| --- | --- | --- | --- |
| 004b98ea | `EEMLockUnlock::Execute` | jump to a stub at 00822680: when the `EEUCGate` lookup (00683720) returns null, return instead of calling 006030fc on it | crash guard |
| 00535cda | `GameMain_00535ca7` | the branch on `CheckSingleInstance_0053883f` removed: several copies may run | start-up |
| 0067937a, 006793a5, 006793c3 | `InitLobbyGameOptionTables_006792e3` | option limits: resources 5 to 7, unit limit 1201 to 4001, and option 6 (game variant) and 11..15 no longer limited to 2 (a `pop edi` became `pop esi`, so their limit is the caller's `edi`: at the only call, 00678c16, the room object plus 0x180, a heap address, so every value a byte or flag reads as positive is kept; the port's room takes these limits, `original_room::LIMITS`, 2026-12-21) | lobby limits |
| 0067b002 | `EELobbyGameOptionsCtrl::InitComponent` | the unit-limit list runs to 4000 instead of 1200 | lobby |
| 007a3a1a | FUN_007a3880 (WON lobby) | calls a `.neoee` stub: `FindWindowA("SSSI Empire Earth")`, `IsIconic`, `FlashWindow` | taskbar flash |
| 007a5abc | FUN_007a5a60 (a date check) | the year bound 1999 becomes 2999 | WON account form |
| 30 sites | loading, intro, WON sockets and windows, file listing, `EERandomMap::EERandomMap` | `call [import]` became `nop; call` into the ActiveMARK runtime (`CreateWindowExA`, `GetMessageA`, `CloseHandle`, `GetProcAddress`, `LoadLibraryA`, `FindFirstFileA`, `CoInitialize` and others) | wrapper stubs **[likely: they forward]** |

`.data` differs only in strings (the updater `NeoEEUp.exe`, `neoee.net` for `sierra.com`, the
registry key `Neo\Empire Earth` for `SSSI\Empire Earth`) and one 256-byte block at 008bac54
(likely a WON key) **[sure for the bytes]**. The CRC-16 table at 008bd670 that makes the LAN
version is unchanged.

**The window procedure** (`GameWindowProc`, 006622dd, `notes/network_transport.md` §6) is
unchanged, so the WON screen's minimizing is not fixed in the executable **[sure]**. NeoEE's
`dgVoodoo.conf` differs from the base install's on the PC (`DeferredScreenModeSwitch`,
`AppControlledScreenMode`, `WindowedAttributes = Borderless, AlwaysOnTop, FullscreenSize`,
output `d3d11_fl10_1`), and dreXmod patches the menus at run time; one of them is the likely
fix **[gap: which]**. dreXmod's and NeoEE's logs on the PC (2026-11-23) show a game reached
the room and its rules (`apply_game_rules`), so NeoEE does get past the WON screen there
**[likely]**.

## 3. The DLLs: timeouts and the host's socket

**`Low-Level Engine.dll`**: two constants, both in `NESynchronousClient::Receive` (10052d3f)
**[sure]**: the wait slice 10 s becomes 5 s (10052d5b) and the host-silence timeout 75 s becomes
25 s (10053127). `URandom`, the message classes and the server are unchanged.

**`TCP Protocol.dll`**: six runs, and a `.neoee` section whose stubs call the executable's
import table at fixed addresses (they work only inside NeoEE's executable) **[sure]**:

- In the host's socket set-up (the bind at 100022d8): the `bind` call is skipped and
  `neoee.dll!punch_hole(socket)` called instead, so NeoEE's DLL binds and opens the host's game
  socket **[sure]**. Its port, read from `neoee.dll`'s machine code (1000a840) **[sure]**:
  - `Active: false` in `NeoEE.cfg` (`+0x20` of the settings, 1000a8c2): `bind` to 33334 at once,
    with no server asked.
  - The port check (NeoEE's server reaches `DefaultPort` from outside): `bind` to `DefaultPort`,
    33334 as shipped (1000af9d).
  - Any failure on the way (no internet, no answer, the saved lobby names
    `_wonlobbypersistent.dat` missing, as on a PC that never signed in to the online lobby, which
    the PC's log shows): `bind` to 33334 (1000bddc).
  - Hole punching that succeeds (1000b7dd to 1000bb76): **no `bind` at all**. The punches are
    sent from the game socket itself, so Windows gives it a free port, and only NeoEE's server
    knows which. On a LAN neither the port nor base 1.13 can find that game.

  So a PC that has signed in online, with internet, behind a router that neither forwards 33334
  nor does UPnP, may host a game no port client can join. For a LAN party set `Active: false` on
  every NeoEE machine that may host; it also saves the seconds the checks take.
- In the client's address resolution (FUN_10001872, 100019e7): the port the client sends to is
  `neoee.dll!get_peer(socket)` instead of the constant 33334 **[sure]**; it asks NeoEE's server
  for the host's port (1000bee0, request 0x97) and starts from `DefaultPort`, which it keeps when
  no ten-byte answer comes **[likely]**: NeoEE joined the port's host at 33334 in every
  recording.
- `NPIMConnect` (10001758): a failed `bind` of the client's socket no longer fails the connect.
- `NPIMConnectForXfer` (100017fd): `connect` replaced by failure, so a NeoEE client never opens
  the transfer connection (TCP 33335) to the game host **[sure]**.
- Unchanged: the datagram cipher and key table (100024ba, 100025bb), send and receive, the
  discovery packets **[sure]**. On the wire a NeoEE game is base 1.13's (`notes/network_transport.md`
  §2 to §8).

## 4. The databases NeoEE overrides **[sure]**

The loose `Data\db` files replace the archive's. Existing records are unchanged; NeoEE widens
limits and adds choices:

| Table | Change |
| --- | --- |
| `dbworld` | row 26 (unit limit range) 50..1200 becomes 200..4000; row 48 (a slot's default citizens, FUN_004c26ff) 5 becomes 20; row 77 (most wonders) 6 becomes 30 |
| `dbgamevariant` | adds Hyperion (6), DeathMatch (7), Medium (8) after Scenarios, Tournament, Standard |
| `dbstartingresources` | adds Unlimited and NoResources after the five base levels |
| `dbuicontrols` | interface only |

The added presets and variants, by place (the port goes on the base game's lists with them,
`game::agreed::NEOEE_PRESETS` and `game::variant`, so a machine with the base game's tables plays
a room that names one): preset 5 "Unlimited" gives 16,771,834 of each and 2,030,037,754 iron, 6
"NoResources" nothing; variant 3 Hyperion is Tournament with gather factor 0 and morale bonus −2,
4 DeathMatch is Tournament with gather factor 0.5, 5 Medium is Standard with 1.33 and 1.

So a NeoEE game can carry options base 1.13 cannot hold: `EEGameOptions::AssignChecked_00524b8f`
with base data replaces a unit limit above 1200 by 50. The simulation code is the same; the
inputs it reads (the limits, the new variants and resource levels, the new map scripts) are
not. The map type option is an index into the game's generator list, which NeoEE's loose
scripts lengthen and reorder **[likely]**.

## 5. Versions on the wire

- **LAN browsing** (`notes/network_transport.md` §3b): the summary's LAN version is
  `crc16(ProductName + LanVersion)`, and `LanVersion` takes the value of `Version` when no file
  sets it (00743dc0). NeoEE's `zzWONVersion.cfg` says `2.0.0.5`, so it announces 0x8b57 **[sure:
  captured 2026-12-21]**; base 1.13's says `2.0.0.0`, 0x8b49 **[likely]**. Neither lists the
  other's LAN games **[likely]**; the port lists both **[port]**. The ports are the same (8585, 33336, 33335).
- **Joining a room and the game**: both compare the game's version string and content checksum
  (§3b "Version checks", §6). The checksum sums `Low-Level Engine.dll`, `sxlrt233.dll`,
  `TCP Protocol.dll`, `Data\Db\*.dat`, `Data\Unit AI Scripts\*.tai` and `Data\Models\*.cem`
  (00534814). NeoEE's first, third and fourth differ from base's, so NeoEE and base 1.13 refuse
  each other (room status 0x2711/0x2712, join result 4 or 8) **[likely]**. The values a NeoEE
  copy sends were read off the wire: `v2.00.3750` and `0x140f4ea6` (base: `v2.00.6345`,
  `0x140c98c9`; `notes/neoee_join.md` 1). A port host that takes any version (`original_won`'s "none to take any") logs them from
  a NeoEE joiner's room join (type 1: string and number) or its `ClientConnectionRequest`.
- `zzWONVersion.cfg`'s `2.0.0.5` feeds the WON `Version` CRC (lobby `+0xb4`), used for Internet
  play, not LAN **[likely]**.
- dreXmod's run-time changes (pause requests from any player, the cheat detector, "host not
  responding" after 20 s, autosaves when a player drops) may add messages or change who may
  pause **[gap]**.

## 6. The saved games **[sure]**

All 52 saves in `game/saves/original` carry format 0.231, as base 1.13 writes, and none holds a
NeoEE or dreXmod string. Their options tell: every one has a unit limit of 1500 to 4000 (37 at
3500), which only NeoEE's `dbworld` row 26 allows, so NeoEE wrote them. The rest is base
territory: variant word 2 (Standard), resources 3, speed 3, random maps, no wonders. Base saves
load in NeoEE (the user's report) because the format and code are the same; a NeoEE save loads
in base 1.13 with its unit limit reset to 50.

## 7. For the port

1. **Simulation.** NeoEE runs base 1.13's simulation code byte for byte, except the
   `EEMLockUnlock` guard, which only matters where 1.13 would crash **[sure for the executable
   and DLLs; gap for dreXmod's run-time patches]**. The port's 1.13 simulation should match
   NeoEE tick for tick when it reads NeoEE's data: the four loose databases, the map scripts,
   the unit limit through row 26.
2. **Network.** Same transport, cipher, messages, LAN lobby and ports. To join a NeoEE host the
   port must send NeoEE's version string and content checksum (taken from a NeoEE copy, or
   computed from NeoEE's files once §6's gaps are closed), must not need TCP 33335 from NeoEE
   clients when hosting, and must keep the host's datagrams under the clients' 25 s silence
   timeout. As a client it must reach the port that NeoEE's `punch_hole` bound: 33334, except
   after a successful hole punch (3).
3. **Live test.** On the LAN, `cargo lan won-host` (accepting any version) with NeoEE joining
   from the PC records NeoEE's version values and shows whether NeoEE sees the port's game; then
   `cargo parity host --won` compares checksums tick by tick against NeoEE.
