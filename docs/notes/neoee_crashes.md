# What crashes NeoEE, and how not to do it

For people playing, on NeoEE or on the port. Each of these is a mistake in the original's own code:
the same tick runs on every machine, so it closes NeoEE for **everyone playing on it at once**. The
port plays on. The addresses and the reasons are in `notes/original_bugs.md` 8; "seen" means watched in
NeoEE's own code (mostly in the emulator), "read" means read from the code and not tried.

## 1. Things a player can click

| Don't | What happens | How sure | Does the port still send it? |
| --- | --- | --- | --- |
| Rally an **Airport** onto your own whole Town Center, Capitol, Settlement or Granary with room inside (right click, or Rally and a click) | NeoEE closes when the next airplane takes off (005fba34) | seen | No: the airplane is sent to the place, not into the building |
| Use an **airplane's own Rally** button on such a building of yours | the same, at its next take-off from an Airport | read | Not checked |
| Press **Stop** on an airplane while it is taking off. From an Airport only one moment counts; from a **carrier**, any time in its run along the deck | NeoEE closes at once or within about four seconds (005fba34) | seen | No: Stop leaves such an airplane out |
| Click a **carrier airplane's Rally on itself** during that run | the same | seen | **Yes**: don't |
| **Unload a ship** at a spot its approach finds no water for, on some shores near other land | NeoEE closes (0062976b) | seen for a computer player's ship; a person's order runs the same code | No: the click is refused |
| Give orders to a group with a **Naval Mine** in it, more than once | NeoEE closes at a later order (005dfad6) | seen | Not checked. Random maps have no mines; some scenarios do |
| Send a unit **aboard a carrier** just as that unit dies or is replaced | NeoEE closes (004b9536) | the crash seen, a person's click read | Not checked. Needs very unlucky timing |
| Leave a unit on a **patrol between towns** when one of those towns then loses its last building | NeoEE closes when the unit goes back to that patrol (0061572c, 006158db) | seen, for a computer player's unit; a person's patrol runs the same code | Yes: a patrol is an ordinary order. Give the unit another order when the town falls |
| Set a **patrol point just off the edge** of the playable map | NeoEE closes (005526a2) | seen, from an order written by a test; which click could send it is not checked | No button of the port is known to send it |
| Start a **scenario with fewer open seats than people** (most campaign files) | NeoEE closes at the start (00526016) | seen | No: the port refuses to host it |

Safe, as far as is known: rallying a **carrier** or a helicopter, rallying an Airport on an ally's
building, on open ground, on a damaged building or on a Farm, and moving a group that has a building
selected with it (NeoEE leaves the building out; eleven kinds of order were tried on such a mixed
selection).

## 2. Things nobody clicks

Nothing a player does prevents these. They are rare; a recent save is the only help.

| What | Where it was seen |
| --- | --- |
| A **computer player's ship unloads** at a bad shore (0062976b) | twice, on island maps with computer players |
| A **computer player's Farm**: its builder dies before starting it, and the site is gone when another citizen is sent (0060bb19) | once, in more than 400 games with computer players |
| A **computer player attacks a wonder** that has just gone, while its countdown is still on the screen (0046f8fe) | once |
| A unit going round an obstacle with a patrol that has no current point (00615733) | once; how it got the patrol is not known |
| The same memory freed twice in a fight with ships and aircraft (006153fc) | in test battles; the cause isn't traced |

## 3. Saved games

- A game saved by an **older build of the port** while a building had a saved rally to an attack
  can crash NeoEE a few ticks after it is loaded (0060af05). Builds from 2026-12-23 17:00 write it
  right. Loading such a save in the new port and saving it again repairs it.
- **Loading** a game saved by an older build of the port closed NeoEE in 5 of 25 tries, on a unit that
  still referred to a building site that was gone (005e62c4) [seen]. Whether NeoEE can meet the same
  while it saves is not known.
- When a game **splits**, NeoEE can close while it writes its out-of-sync dump (0060c2eb, 00615733,
  0060af9a) [seen]. The split came first; the crash only follows it.

## 4. Not a player's to cause

Some orders that no click sends crash NeoEE too. They were met only in tests, or could be sent by a
machine already out of sync: one more reason to stop and go on from a save when a game splits.

## 5. When you play

Save often (the host's F4). With computer players, a land map avoids the unloading ship. Leave
airplanes alone until they are in the air, and rally Airports to open ground.
