# Contributing

Bug reports, fixes and improvements are welcome. For anything large, open an issue first.

## Check your change

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets
cargo test --workspace
```

Run them without `--release`: the dev profile is lightly optimized and rebuilds faster. Tests
that need Empire Earth's own files look for them in `game/` and skip themselves without them.

## Rules the code keeps

- **Match the original first.** A change to the simulation must do what Empire Earth does, even
  where that looks like a bug. Say how you know.
- **Stay deterministic.** Every machine in a LAN game must compute the same result. Simulation
  crates never read a clock, a file, a thread or the system's randomness, and iterate only
  ordered collections.
- **No dependencies.** No third-party crates.
- **`unsafe` only in `crates/platform`**, each block with a `// SAFETY:` comment.
- **Assertions guard the program's own rules; errors handle bad input.** Files and network data
  return `Err`. Never remove an assertion to stop a crash: fix what broke the rule.
- **Bounded work.** Loops have a limit, nothing recurses, and the simulation allocates nothing.
- **Explicit integer sizes** (`u32`, not `usize`), except where a slice is indexed.
- **Saves.** If you change what a game saves, raise `VERSION` in `crates/game/src/save.rs`.

After editing a file in `crates/db/schemas/`, run `cargo db generate`.

## Reading the comments

Comments say where a behavior comes from, so that it can be checked.

- `004fcdf9`, `FUN_004fcdf9` and `DAT_009183c0` are addresses in the original `Empire Earth.exe`:
  a function, or a piece of data (`DAT_`). Offsets such as `+0x264` are fields of its objects.
- `notes/...` are the research notes in [`docs/notes/`](notes/README.md): how the original works,
  by subject. Those in `notes/private/` aren't published.
- `cargo oracle`, `cargo parity`, `cargo capture` and `cargo campaigns` are development tools that
  aren't published here either. The first three compare RustEE with the original game; the last
  plays the campaigns through.

Tags say how far to trust a comment:

| Tag | Meaning |
| --- | --- |
| `[sure]` | Seen directly, and consistent wherever it appears |
| `[likely]` | One clear reading, not confirmed |
| `[guess]` | Plausible, not confirmed |
| `[gap]` | Not known, or not done yet |
| `[port]` | RustEE does this its own way, on purpose |

## Never commit the game

Don't add Empire Earth's files, saved games, recordings or captures. `game/` and `binaries/`
are ignored for that reason. Please don't paste decompiled code into issues or pull requests.

Contributions you submit are licensed as the project is, under the MIT license.
