# Architecture

How the code is laid out and how data moves through it. Each crate's `lib.rs` (and
`crates/app/src/main.rs`) opens with a list of its modules; read that before searching.

## The crates

There are three groups: the **simulation**, which every machine in a game must compute
identically; the **presentation**, which reads the simulation and is never read by it; and the
**edges**, which own files, memory and the operating system.

| Crate | What it does | Group |
| --- | --- | --- |
| `ssa` | Reads `.ssa` archives | Simulation |
| `db` | Reads the game's databases, through the schemas in `crates/db/schemas/` | Simulation |
| `tai` | Reads unit AI scripts (`.tai`) | Simulation |
| `scenario` | Reads and writes scenarios, saved games and campaigns | Simulation |
| `model` | Reads models (`.cem`) | Simulation |
| `rts_engine` | The generic engine: ticks, random numbers, arithmetic, the map, pathfinding | Simulation |
| `random_map` | Generates random maps from the game's scripts | Simulation |
| `game` | Empire Earth's rules: units, combat, economy, computer players, triggers, saves | Simulation |
| `lockstep` | Network play: hosting, joining, orders, checksums, replays | Simulation |
| `texture` | Reads textures and pictures | Presentation |
| `sound` | Sounds, the mixer, and the songs | Presentation |
| `bink` | Plays the movies (`.bik`) | Presentation |
| `render` | The drawing commands and the software renderer | Presentation |
| `view` | What the player sees: the scene, the interface, fonts, effects, the minimap | Presentation |
| `platform` | The window, input, graphics and sound of each system; the only `unsafe` code | Edge |
| `lan` | The LAN lobby's sockets | Edge |
| `world_builder` | Loads the game's files and builds a world from them | Edge |
| `app` | The game itself, `empire-earth` | Edge |
| `xtask` | The `cargo ssa`, `cargo db` and `cargo mac-app` commands | Edge |

`rts_engine` holds no Empire Earth rule. When unsure where something goes, put it in `game`.

## One tick

The world is `game::world::World`. `World::step_with` runs one tick, 50 milliseconds of game time
at the default speed. In order:

1. The players' commands due this tick are applied, in a fixed order whatever order they arrived.
2. The clock, the sun and the weather advance.
3. Waiting path searches run for a bounded slice.
4. Every active unit and projectile updates: its script, movement, collisions and combat.
5. Calamities act.
6. The computer players and the scenario's triggers run, called through the hook.
7. Victory and defeat are decided, and units built or lost this tick join or leave.

The order follows the original's, down to when each random number is drawn, because a difference
there would put two machines in different games.

**In a LAN game** the host collects everyone's orders and grants ticks. Each machine runs only the
ticks granted and reports a checksum, which shows when a machine has gone another way. The
original's network protocol is in `lockstep`, in the modules named `original_*`.

## One frame

`crates/app/src/main.rs` owns the loop. A frame reads the input, moves the camera, steps the
world as far as real time or the host allows, then records the scene as a list of drawing
commands. Metal, OpenGL or the software renderer executes the list, the interface is drawn over
it, and the sounds are mixed. Drawing never changes the simulation.

## Rules worth knowing

- **Arithmetic.** The simulation uses only operations every machine rounds the same way. Where the
  original kept extra precision between steps, `rts_engine::scalar` does too.
- **Memory.** The simulation allocates nothing. The app and `world_builder` lend it fixed-size
  storage when a world is made.
- **Two checksums.** `World::checksum` covers more of the state and is what replays compare.
  `game::parity` computes the original's own checksum, for playing with NeoEE.
- **Two save formats.** `.eesv` is RustEE's own and keeps the most. `.ees` is the original's.
- **Units have an id and a slot.** Commands and saves use the id, which is never reused. Slots are
  internal to `game`.
- **Shaders come in pairs.** `opengl.rs` and `metal.rs` say the same thing in two languages. Change
  both.

## Where does it go?

| To add | Put it in |
| --- | --- |
| A game rule | The `game` module for that subject |
| A unit's behavior | `game::behavior` |
| Something a computer player does | `game::computer` |
| A trigger condition or effect | `game::triggers` |
| New saved state | The module that owns it, and `game::save` (raise `VERSION`) |
| A database field | `crates/db/schemas/`, then `cargo db generate` |
| Something drawn | `view` for the rules, `app` for the screen |
| Anything that calls the system | `platform` |
