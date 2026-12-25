# Playing on a LAN

RustEE plays with other copies of RustEE and with NeoEE.

## What each machine needs

- The same local network as everyone else. A VPN address won't work.
- One folder that holds the program and a folder named `game` with your own Empire Earth files,
  set up as the [README](../README.md#play) says.
- For RustEE players, the **same build**. Build it once for each system and copy it to everyone.

To make the program, run `cargo build --release -p app`. It's `target/release/empire-earth`, or
`empire-earth.exe` on Windows. On a Mac, run `cargo mac-app` instead: macOS only asks about local
network access for an application, and this makes `target/Empire Earth.app`. Keep it out of
Desktop, Documents and Downloads, or macOS will ask again before it can read the game's files.

## Allow the network

- **macOS:** allow local network access when asked. To change it later, open System Settings,
  Privacy & Security, Local Network.
- **Windows:** when the firewall asks, tick **Private networks** and choose **Allow access**. Your
  network must also be set to Private.

If you open a firewall by hand, the ports are UDP 8585, TCP and UDP 33336, UDP 33334 and
TCP 33335.

## Start a game

1. Open **Multiplayer**. Check that the **Build** and **data** numbers at the bottom match on every
   RustEE machine. If `data` differs, somebody's Empire Earth files are another version.
2. The host presses **Host Game**, names the game, and sets the map and options. The host should be
   on a cable and stay to the end.
3. Everyone else selects the game in the list, presses **Join Game**, picks a color and presses
   **Ready**. **Refresh List** looks again.
4. When everyone is ready, the host presses **Start Game**.

Give every player a different name and keep it: a saved game knows people by name. The **Game Unit
Limit** is shared by the whole room, so raise it when there are many players.

## Playing with NeoEE

Either side can host. Before NeoEE hosts, set `Active:` to `false` in its `NeoEE.cfg` and restart
it, or RustEE can't connect. Pick one of the original's map types, not NeoEE's extra ones.

Mixed games have been played with six people and four computer players on a huge map. They can
still go out of sync, so save often. Ships and aircraft have had the least testing.

## Saves

Only the host can save, with **Save Game** in the game's menu. The game also saves itself every
ten minutes and keeps the last ten. Saves are in `game/data/Saved Games`.

To go on from one, the host sets the game type to **Saved Game**, picks the file and presses
**Load**. Everyone joins under **exactly the name they had**.

- With NeoEE in the room, pick the `.ees` file.
- With only RustEE, pick the `.eesv` file, which keeps more. Everyone needs the build that made it.

## When something goes wrong

- **The game isn't in the list.** Check the network permissions on the host's machine, then yours.
- **Someone drops out.** The game waits up to about 20 seconds, then goes on without them. Nobody
  can rejoin a running game. To bring them back, save, leave, and go on from the save.
- **The host drops out.** Wait up to two minutes: the other machines pick a new host. If they don't,
  go on from the last automatic save.
- **Out of sync.** Someone's game no longer matches and they're removed, without being told. Go on
  from the last save, and please [report it](../README.md#report-a-difference). Keep the newest
  files in `game/recordings`, any file starting with `OOS`, and `game/log.txt`.
- **The program stops.** `game/crash.txt` says why. Please include what it says in a report.
