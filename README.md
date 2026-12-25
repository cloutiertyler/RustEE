# RustEE

RustEE is a from-scratch Rust rewrite of *Empire Earth*, the 2001 real-time strategy game
by Stainless Steel Studios. It runs natively on **macOS, Windows, and Linux**.

Play the campaigns, start a random map, build a scenario, or load an old save. You can
even host a LAN game on a Mac and have a friend join from Windows running NeoEE, the
community patch for Empire Earth. Your friend can host, too.

The goal is to match the original simulation tick for tick, **bugs included**. If you
spot a difference, [please report it](#report-a-difference). Mixed games with NeoEE can
still go out of sync, so save often.

## Play

You'll need [Rust and Cargo](https://rustup.rs/) and **your own copy of Empire Earth 1.13**
(the base game). The game files aren't included.

```sh
git clone https://github.com/cloutiertyler/RustEE.git
cd RustEE
```

Create `game/installed/Empire Earth/` inside the repository. Copy the **entire** `Data`
folder and `Language.dll` from your installation into it. The DLL supplies the menu text
and unit names. Check that both files are in place.

```text
game/installed/Empire Earth/Data/data.ssa
game/installed/Empire Earth/Language.dll
```

Unpack the archive once, then run `cargo game` whenever you want to play.

```sh
cargo ssa extract "game/installed/Empire Earth/Data/data.ssa" game/data
cargo game
```

| Platform | Renderers |
| --- | --- |
| macOS | Metal, OpenGL, CPU |
| Windows | OpenGL, CPU |
| Linux (X11, ALSA audio) | OpenGL, CPU |

To pick a renderer, run `cargo game --renderer software`, `cargo game --renderer opengl`,
or `cargo game --renderer metal` (macOS only).

## LAN games and saves

Open **Multiplayer** and choose **Host Game**, or select a game and click **Join Game**.
The [LAN guide](docs/lan.md) covers setup, playing with NeoEE, and what to do when someone
drops out.

RustEE reads and writes Empire Earth's `.ees` saves. To pick up an old game, copy its
`.ees` file into `game/data/Saved Games/` and choose **Play Saved Game**. If you see a
second file ending in `.eesv`, that's a RustEE-only save.

## Why keep the bugs?

In Empire Earth, when 255 sources of vision cover the same tile, the game treats it as
**unexplored**. The visibility counter reaches 256, but the game reads only the low byte.
That's zero. You can [see the test](crates/rts_engine/src/map.rs) or run it yourself.

```sh
cargo test -p rts_engine --lib counters_are_read_by_their_low_byte
```

In a LAN game, each machine runs the entire simulation from the same orders. Fix that
bug on just one machine and its units can see things the other machines can't. If an archer
picks a different target, the two armies are now fighting different battles.

That includes games with the original. RustEE can share a LAN game with NeoEE only if both
compute the same result on every tick, so the rules, their order, the rounding, and the random
draws all have to match. Comments in the code note where a behavior comes from and how sure we
are of it.

## How it's built

I worked out how the original behaves by reverse engineering it, then wrote the Rust fresh.
It follows [TigerBeetle's TigerStyle][tigerstyle], and it took a boatload of Claude Opus 5.5
and 5.6 credits and some good old-fashioned elbow grease.

- **Zero third-party Rust crates.** The [platform layer](crates/platform) calls the OS directly.
- **Zero heap allocations in the simulation.** The `no_std` core borrows fixed-size buffers
  from the app, which uses `std` for allocation and I/O.
- **Assertions stay on** in release builds. A broken rule stops the game instead of quietly
  playing on.

Start with the [architecture](docs/ARCHITECTURE.md), look up how the original works in the
[notes](docs/notes/README.md), and see
[CONTRIBUTING](docs/CONTRIBUTING.md) before sending a change.

## Report a difference

[Open an issue](https://github.com/cloutiertyler/RustEE/issues/new) with what happened,
what Empire Earth did instead, and the steps to reproduce it. Include your OS and build.
For a desync, tell us who hosted, which versions everyone used, the map and settings,
and what you were doing just before the games split.

To record a game, run `cargo game --record game/match.rec`. LAN games record themselves in
`game/recordings`. Recordings and `OOS` files may contain player names and chat, so please
keep them private.

## License

RustEE's code is under the [MIT license](LICENSE). That covers this project's own code only.

Empire Earth, its files and its trademarks belong to their owners. RustEE is an unofficial fan
project, not affiliated with or endorsed by them, and it includes none of the game's files.

Happy EEing!

[tigerstyle]: https://github.com/tigerbeetle/tigerbeetle/blob/main/docs/TIGER_STYLE.md
