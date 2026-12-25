# What is still missing

RustEE aims to play as Empire Earth 1.13 does, down to each random number, so that a copy of it can
sit in a LAN game with the original. This page is for players and contributors who want to know
where it does not yet. It lists what we know of. It is not a plan, and it promises nothing.

## How the count is made

A tool of ours compares the port with the base game's decompiled code one function at a time, each
weighted by its length. On 2026-12-25 it counts 99.93% of the lines as ported, with two functions
marked partial. Two things to know before trusting that number:

- The count is by function. A function counts as ported once its work is done in Rust and somebody
  has judged it so. It can still hold a mistake that nobody has found, and games played against the
  original still find some.
- In the code and the notes, `[gap]` marks a hole we know of and have not filled, and `[port]` marks a
  place where RustEE does something its own way on purpose. Searching for `[gap]` is the best way to
  find something to work on. Some of those marks are older than the code beside them, so check
  first.

An address such as 00537fe5 is where the function starts in the original's `Empire Earth.exe`, and
one after `lle:` is in its `Low-Level Engine.dll`.

## The two functions ported in part

**Changed game files are not noticed in a LAN game (00537fe5).** At start-up the original adds up the
bytes of its engine files, loose databases, unit scripts and models. Players whose sums differ cannot
join each other. RustEE sends the sum the ordinary 1.13 or NeoEE files give, whatever files it was
given, and refuses anyone whose sum is another. So a RustEE player with modified files is let in, and
the game may then go out of step. A player would notice only then. To guard against it, the LAN
screen shows a short number made from the files, which RustEE players can compare before they start
(`notes/network_transport.md` 6).

**The host's update rate is fixed (004c2536).** The original's host measures the computers in the game
and settles on a good machine at about 44 updates a second. A game RustEE hosts always runs at 20, each
covering more game time, so the game goes at the same speed. When RustEE joins somebody else's game
it follows that host's rate. Movement may look a little less smooth where a program draws no more
often than it updates, and nothing goes out of step (`notes/neoee_host.md` 4).

## Other differences we know of

These are inside functions that count as ported.

### In the game's rules

These can put a game shared with the original out of step. The scenarios are the ones to expect; the two
after them are rare. There may be others: long games played against the original still find one now and
then.

**Some scenarios.** On 2026-12-25 we played the first 2,000 ticks (100 seconds at the usual speed) of the 37
campaign scenarios and 17 others in NeoEE and in RustEE, with nobody giving orders, and compared the two
after every tick. 40 of the 54 agree to the end. Two of our own test maps gave no result. These 12 campaign
scenarios part before the end, so for now a LAN game on one of them with the original will too:

- in the first seconds: We Band of Brothers, The Red Baron, Supply and Demand, The Return of Young William,
  Preparations for Invasion, Warriors from the Sea;
- later: Cavalry of the Sky, The Peloponnesian War, Jewel in the East, The Rise of Athens, The Trojan War,
  A Bad Case of Déjà Vu.

Played alone they work, though not in every detail as in the original. That a scenario agrees for 2,000
ticks does not show that it does for a whole game, or with several people in it. Random maps have been
compared for much longer.

**Spoken messages in a scenario.** RustEE times a message by the length of its voice, read from the
player's own files. Should one player in a LAN game lack that file, the message would end at another moment
for them, and the game could go out of step. The original has a like weakness of its own: there each
computer's own clock ends a message (`notes/triggers.md`). We have read this in the code and not tried it.

**A building with no hit points that becomes another (0062f192).** A nearly dead building that a priest
converts can be left standing with exactly 0 hit points, when its new owner's buildings of the kind have
half its old hit points or less. Should it then be replaced by a building of another class (walls made a
gate, or a full settlement made a town center), the original makes the new one but fails to remove the
old, because its kill does nothing to anything at 0. The two then stand on the same ground. RustEE
removes the old one.

**A unit deleted with no hit points (00557585).** When one standing with exactly 0 is deleted, its kill
does nothing, so the original never tells its player (0055c397). Nothing on the way out makes up for it:
neither the deletions at the tick's end (0055f947) nor the unit's own clearing (005e91c3, 0061637d) take
it out of its town, or, for a computer player, out of the count of its class (0048f885) or the lists of
its gatherers (0048a857). The original's counts there stay one higher from then on. RustEE takes it out of
all three. It needs a unit that was left with none by a priest or a prophet and is then deleted as
stranded, which should hardly ever happen.

RustEE's lists also have limits where the original's grow. They are set far above what recorded games
needed, and most stop the game with a message when full, so that it does not play on wrongly
(`notes/port_bounds.md`).

### On the screen only

These cannot put a game out of step.

- **Terrain textures are always 32-bit (004d586f), on purpose.** The original can keep the ground's
  textures in 16 bits a pixel to save video memory, and does so by default. Today's hardware has no
  need of that, so RustEE always uses 32. The ground's colours are very slightly smoother.
- **Two of the original's registry settings.** RustEE keeps the screen's colour depth and the use of an
  input method's window without acting on them: it always draws in 32 bits, and has no input method
  for Chinese, Japanese or Korean (`notes/options.md` 5).

## If you find another

If RustEE does something the original does not, that is worth reporting even when it is small. Say what
you did, what you expected, and which version of the game's files you use. If you fix one of the things
above, take it off this page and correct the note and the comment that name it.
