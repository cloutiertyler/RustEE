# The port's bounds, and the original's

The original keeps its lists in `std::vector`, `std::deque` and `std::map`, which grow. The port
allocates nothing, so each has a bound. Past one the port does something NeoEE does not, and the
two games part: a group's transports did it in game 7052 (12, NeoEE 13 and more), a unit's goals
in a recorded battle (256, NeoEE 257 and up to 391). A bound is right only when play cannot reach
it.

**Past a bound the original has not, the game stops** (decided 2026-12-23). A refusal in silence
leaves a mixed game parted with nothing to say why, so a full store is an invariant broken: an
assertion with the counts in its message. A file with more than fits is an error of the load, not
a panic: a saved game's reader counts as it reads, and the original's files are counted before
anything of them is loaded (`crate::load_room`). Since 2026-12-25 the stores of the simulation
work so but for those section 4 lists, nearly all of them through one place (`rts_engine::room`),
whose message is "the X are full: 4,096, 4,096 fit". Where the original has a limit of its own
(section 2) the port refuses as the original does.

## 1. How they were measured

On 2026-12-23 a build that noted the fullest each bound got replayed 98 recorded games on the
minis: the 55 longest and others spread over the kinds, with up to eight players. A second build
measured 80 more, and played three games of one to three hours by itself, with eight computer
players and a population limit of 1,200. "Fullest" below is the most in any of them; `-` is a
bound that was not measured or never used. Some of the tables (goals, production items, unit
paths, searches' parked nodes) fill up and are then packed, so only what is live in them counts:
`live`.

Raised because of it, or because reading showed how play fills them:

| Bound | Was | Is | Why |
| --- | --- | --- | --- |
| `computer::groups` `FERRIES_MAX` | 12, then 48 | 200 | refused in game 7052 (`computer_players.md` 5.2.34) |
| `choke_points` `LABELS_MAX` | 32 | 128 | 28 in a recorded game |
| `goal_queues` `QUEUED_MAX` | 255 | 16,383 | 391 in NeoEE in a battle (`movement.md` 4.1.10) |
| `goal_queues` `GOALS_MAX` | 8,192 | 65,534 | 8,185 live |
| `far_waypoints` `UNIT_BLOCKS_MAX` | 12 | 24 | 80 waypoints of one unit in game 7019 |
| `far_waypoints` `BLOCKS_MAX` | 512 | 2,048 | 256 units with two blocks each filled it [read] |
| `paths` `PATH_TILES` | 1,024 | 2,048 | a flight of 444 |
| `routes` `ROUTES_MAX` | 512 | 2,048 | 49, and a whole selection asks once a unit |
| `queues` `QUEUE_MAX` | 960 | 4,096 | 297 at one Capitol |
| `build_spill` `BUILD_SPILL_MAX` | 4,112 | 8,224 | four builders with the longest wall each |
| `queue_tails` `TAILS_MAX` | 1,024 | 4,096 | never seen used; a person's shifted rally orders |
| `town_list` `TILES_MAX` | 1,536 | 4,096 | 854 in a saved game; a full pool of units, all buildings |
| `town_list` `TOWNS_MAX` | 32 | 128 | 20 in the same game |
| `town_list` `VERTICES_MAX` | 512 | 1,024 | eight a town; 95 in the same game |
| `repair_sites` `REPAIR_SITES_MAX` | 512 | 8,192 | an unfinished wall a tech rebuilds joins every player's list (00547025), so 64 with eight players filled it [read]; 229 in a recorded game |
| `computer::explore` `EXPLORERS_MAX` | 3 | 1,024 | a scenario may ask for any number (005b0581, 0047b395 [read]), one a kind every 30 seconds |
| `computer::personnel` `EXPLORE_REQUESTS_MAX` | 3 | 144 | three every 30 seconds for the 600 a request lasts make 66 [read]; 72 more for a file's |
| `given_up` `PLACES` | 65,536 | 1,048,576 | 86,016 held in a saved game, some of them on fallen targets; one past the bound was let go in silence, and the game parted from NeoEE's |
| `computer::tasks` `TASKS_MAX` | 32 | 262,144 for all the players together | a trigger that repeats adds one each time (005ac03f [read]), two a second at most |
| `explore_tried` | 196,608 tiles of all the goals | the whole largest map for 9,600 goals | 22 explorers of one player filled it 2,000 ticks after the load of a user's save, and one goal may try every tile (`actions.md` 5.3) |

The rest keep their sizes, with at least three times the room of the most seen. Bigger tables
are not free: a debug build builds some on the main thread's 8 MB stack, which overflowed when
five more were raised.

Raised since, for the same reasons: `unit_swaps` `SWAPS_MAX` (a tech rebuilds every unit of a
class in one tick, 0054770c [read]; 161 seen, and one player of the party's ten-seat game of
2026-12-24 had 935 units) and `patrol` `GROUPS_MAX` (one an order, for all players, 004b2f61
[read]; 254 is what a goal's byte can name). Past either the game stops.

**A patrol's points** (2026-12-25). A person who went on adding points to a patrol had them left
out in silence past 64, so a game with NeoEE would part. Nothing in the original bounds them
**[sure]**:
the order (message 0x72, 004b2f61) carries one point, the group's points are a vector
(`EEPPatrolGroup+0x0c`, `CreatePoint_00552947`), a patrol is one goal however long its chain, so
the goal queue is not asked, and each point is a unit whose serial has 24 bits. The groups now
share one store of 8,192 points, half the bytes the old table of 254 times 64 took, so one group
may have as many as there are. The same points stand on two lists, whose rooms were smaller than
it looked: 1,024 on the owners' lists, which the projectiles share, and 2,048 on the world's. They
are 36,864 and 32,768 now, with the stand-ins of replaced units apart. Past any of them the game
stops; a point an order makes keeps its places on those two for good. A town
whose hull has more than 64 vertices has its group too, where the port gave it none.

**The sweep of 2026-12-25.** A recorded game parted because the store of the targets units gave
up was full, and every other store was then read and measured. The fullest of each was noted, live
or not, in the 60 longest recordings; in games the port played by itself with ten computer
players: 60,000 ticks on from two late saves, a Huge map from the first epoch and one from a late
one, and a Huge islands map; and in `cargo battle` with 300 and with 600 units for each of eight
players. "2026-12-25" in section 3 is the most in any of them. These were full, or near it:

| Bound | Was | Is | What dropping did, and who could meet it |
| --- | --- | --- | --- |
| `continents` `HILLS_MAX` | 256 | 4,096 | a Huge Highlands map has some 170 to 370 (three seeds and a played game). A hill past 255 was on no list, so a computer player's group that may post itself at a hill (`computer::guard_lists`) drew among fewer hills, or drew nothing: the synchronized generator parts from the first group posted by one. Three seeds of every other type and size had 154 at most, Highlands a size smaller 140, and the recordings and saves 37 |
| `units` `UNIT_COUNT_MAX` | 65,536 | 131,072 | a slot is never used again, and ten computer players at a late epoch use some 16,500 an hour: full after about three hours and a half, when nothing more was made |
| `computer` `REQUESTS_MAX` | 1,024 | 4,096 | a late save of a ten-player game holds 446 for one player and gains some 4.5 every 1,000 ticks; 731 seen |
| `computer::respond` `PENDING_MAX` | 8 | 128 | a flare to nine computer allies asks nine answers in one tick |
| `player_events` `EVENTS_MAX` | 2,048 | 16,384 | a hit on a player is an event for 15 s. With more than 2,048 in that time the oldest went before its time and with it the attacker's tile in the victim's sight, which targets are chosen by. 600 units for each of eight players had 2,756, 300 had 1,710; the largest real game seen had 464, so only a battle of several times its size could part |
| `computer::defense` `KILLS_MAX` | 1,024 | 8,192 | 275 seen; every unit on a list of an enemy's |
| `computer::attack_regions` | 1,000 | 1,000 regions of 8,192 units | 446 units seen; the bound is of the regions, and the units were counted in it |

Four more went on past their bounds, none of them near it: the most in every scenario of the
campaigns (9,000 ticks each) and in games of ten computer players on Huge maps (48,000 ticks) was
64 herds of the 256 there was room for, 80 buildings sharing their training of 1,024, and 26 steps
of a sub-group's route of 192. They have room for 1,024, 4,096 and 255 now (`herds`,
`computer::records`, `computer::land_route`), and stop. The fourth, a plague's list as a unit it
holds is rebuilt, always has the place the old unit leaves (`unit_swaps`).

**The nearest to a large late game** (2026-12-25). A stop ends everybody's game, so those with the
least room over what was seen were raised, to their true bound where there is one:

| Bound | Was | Is | Why that size |
| --- | --- | --- | --- |
| resources one gatherer passes over in a tick | 1,024 | none | 495 seen, in one forest with no free place to stand. The list is gone: the searches already keep an answer for every unit (`behavior::passes`), and the ones passed over keep theirs through the chain |
| `computer::walls` `PAIRS_MAX` | 240 | 2,048 | a pair a center and hostile player: 27 centers against nine enemies filled it. 136 against fifteen now |
| `computer::centers` `CENTERS_MAX` | 255 | 1,024 | 79 seen; one collection keeps no more sites than that |
| `computer::respond` `CELLS_MAX` | 255 | 3,249 | 77 seen; every cell of nine tiles on a map of 512 a side, the true bound |
| `computer::aid` `PACKAGE_IDS_MAX` | 64 | 128 | 9 seen; a sub-group may be listed twice, so there is no true bound |
| `computer::cancel` and `computer::training` producers | 256 | 4,096 | 17 seen; buildings take no population |
| `computer::intelligence` `POINTS_MAX` | 2,047 | 16,384 | 446 seen; one a unit at most |
| `computer::land_route` `LEGS_MAX` | 255 | 1,024 | under 347 on any map |
| a computer player's builders for a wall's line | 8 | 80 | a line from corner to corner of the largest map asks 73 |

The saves of games that fitted before are the same words: each longer count has its high bits where
the old form had zeros. And `lookup::near`, which gives nothing when more units are about than its
512, had one caller that took that for nobody: a projectile in such a crowd struck no one in
passing (`ballistic`). It looks at every unit then.

**Triggers that loop** (2026-12-25, [read]). Three lists grow for as long as a scenario's trigger
repeats, and the original plays on:

- a rectangle's kept list grows by its tiles each time it is built again, 150 seconds after its
  last use (005aa1e1), and a town area's by its towns'. One drawn tile needs no list of the
  repeats: the draw ranges over all of them and names a tile of the first. A placement shuffles
  the whole list with a draw a tile, so it is written out, into room for ten hours of the largest
  map or 34 of 200 by 200 tiles (786,432 tiles before, 50 minutes of the latter);
- the messages waiting (0059fdf2 only appends): 65,536, ten hours of two a second, for 1,024;
- the copies of effects a saved game holds (0059fe04): one a class changed, so forty classes give
  80 a second. Only a saved game reads them, so play goes on past 262,144 (65,536 before) and
  writing a game in the original's form is refused, with a message.

**What was never measured** (2026-12-25). `explore_tried` had a dash in both columns, and a user's
save filled it within 2,000 ticks: it had been full before too, in silence, so nobody had noticed.
The saves had only been played for 80 ticks each, and the long games had begun on new maps. So
every row with two dashes was given a figure or an argument, 16 of the saves were played on for
12,000 ticks, and each list was asked whether anything ever leaves it. The bar: **no list fills in
24 hours of the hardest game a lobby can start** (the largest map, eight players, the highest
population), with twice the room to spare. These were short of it:

| List | Was | Is | Why |
| --- | --- | --- | --- |
| `computer` `REQUESTS_MAX` | 4,096 | 24,576 | nothing takes some requests back: some 430 an hour in the busiest save |
| `town_list` `DROPPED_MAX` | 4,096 | 20,480 | never emptied: some 370 an hour in a ten-seat game |
| `unit_list` `POINT_PLACES` | 4,096 | 32,768 | a point an order makes keeps its place: eighty an hour for each of eight persons, for two days |
| `computer::wall_plans` `FALLBACK_MAX` | 240 | 2,048 | grows until a line is found; 11 seen |
| `computer::aid` `PACKAGES_MAX` | 48 | 256 | one a town, of which a player may have 128, and its allies more. With all taken a town got none, in silence |
| enemies, structures and refused landings of a player's groups | 16,384, 8,192 and 4,096 | 65,535, 32,768 and 16,384 | what found no room was only counted for the log; now the game stops |
| `unload_approach` tiles | 8,192 | 32,768 | 4,770 on a new map; a shore's list |
| `path_areas` `PATH_AREAS_MAX` | 8,192 | 16,384 | 3,071 seen; one a sub-sector at most |
| `computer::attack_regions` `ENTRIES_MAX` | 1,000 | 3,249 | every cell of the largest map |
| `subsectors` neighbours and corners | 128 and 32 | 192 and 64 | at most 144 neighbours fit round a sector of 21 tiles; 18 corners seen, 23 in a campaign |

`units` is the exception. A slot is never used again, and 262,144 last about twenty hours of eight
computer players at a late epoch; then the game stops with its message. The records start with
65,536 slots (`UNITS_AT_FIRST`), 190 MB, and take the larger table only when a game has used them
all (`units::MoreUnits`). But the tables by slot beside them, some 210 bytes a slot, are whole in
every game, so each doubling costs everybody: 26 MB for this one. To go further, let those tables
grow with the records.

Some that grow stay as they are. The marks of targets given up (`given_up`) and the units handed to
a computer player (`computer::swept`) grow in the original too: a mark is lost only when it is
looked up expired or moved, and ours go when the unit or the target has left the table, so living
soldiers times standing targets bound them, 86,016 at most in a save against 1,048,576. A handed
unit is killed at its player's next think, and only a scenario can switch a player's thinks off.
The searches' waiting nodes and the units' paths fill to the brim and are then packed, so a high
figure there says nothing, and what is live was counted apart. Eight armies of 500 on a Huge map,
each unit ordered at once to attack one across it, had 3,387 searches waiting: with room for 2,048
the game stopped, which no save or long game had shown. There is room for 8,192 now. Their live
nodes were 199,020 at most, under two fifths of the room, on a Continental, a Large Islands and a
Highlands map.

**Units on one tile** (2026-12-25). The original's list of a tile's objects has no end
(`world.md` 3.3.1), and its rules put no number on who may stand there. Those on foot push
each other apart; fliers may cross on a tile, and one past the map's edge is listed on the map's
nearest tile, so an air force bound for a corner is all on one. A trigger, too, may make its units
at one place, before they part. Units held in another are on no tile's list. So all of a lobby's
4,000 may be on one tile, and there is room for twice that. The fullest seen in play is 77; the 497
of the long game were citizens its tool puts where the person's first building stands, eight a
minute, which no player can do.
`cargo battle` with 1,000 units for each of eight players fills a search's parked tiles in
`rts_engine`, twice the 4,000 units a lobby shares out among its players.

### A larger bound and the saves before it

Raising a bound must never refuse an older save. The port's own save (`game::save`, `.eesv`: the
quick save, and the file a LAN room resumes from) named some of its build's rooms, and its readers
asked for exactly those: with the triggers' lists longer, every save of a game with triggers was
refused, which was seen on 2026-12-25 before any build had it. The saves in the original's format
(`.ees`), which the app writes for every other game, name none.

So no reader compares a room of its own with the file's. It reads as many as the file has, puts
each where it is kept now, and refuses only what does not fit. The rooms a save names are the
classes, the projectiles' places in the world's list (`game::save`), and each listing object's
members (`game::triggers::save`); for each a test reads a save written with less. Tables saved
whole, with no count before them, have the size of their room: a test holds the length of an
empty world's save, which may change only with the save's version.

## 2. Limits that are the original's own

These are kept as they are, although some are full in many games:

- a selection box takes 63 units (004bd15a);
- a computer player's commander posts 35 orders a think (004516c6);
- an area's group is filled below 10 (00453f0f), and a unit class is used again for a transport
  under the rule of five (00482f00), nine classes a reuse (00492ddb);
- a search for a path near the unit has a radius that grows with those waiting, up to 10
  (004a24e1), and an unload's search expands 50 times (00635924);
- four near choke points, three threat records a town, 35 categories of a civilization.

And from the data, not the code: the gatherers a resource takes, a herd's size, the wonders and
the population limits.

## 3. The bounds

The lists the original lets grow, and what the port does with one more. In `rts_engine` there is
one: a search's parked tiles (`path::PARKED_TILES`, 1,048,576), past which the game stops: 545,962
were live in `cargo battle` with 4,800 units, more than a lobby shares out, and 36,550 at most in
the saves. "Fullest" is of 2026-12-23, "2026-12-25" of the sweep (section 1).

| Module | Bound | Value | What | One more | Fullest | 2026-12-25 |
| --- | --- | --- | --- | --- | --- | --- |
| `active` | `UNITS_ADDED_MAX` | 8,192 | Units made in one tick | the game stops | - | 200 |
| `active_groups` | `GROUPS_MAX` | 1,024 | Groups the world holds at once | the game stops | - | 11 |
| `air_queues` | `PLACES_MAX` | 1,024 | Airplanes in all airports' queues | the game stops | 63 | - |
| `behavior::airports` | `LISTED_MAX` | 256 | Airports with room one search lists | the game stops | 3 | - |
| `behavior::clearing` | `TILES_MAX` | 1,024 | Tiles a footprint lists: the widest footprint squared, four times over for an Airport's runway | the game stops | - | 77 |
| `behavior::diversion` | `DIVERSIONS_MAX` | 64 | Sites one storage trip may stop for | the game stops | - | 1 |
| `behavior::farms` | `SMART_FARMS_MAX` | 16 | Free farms a smart-farmers order lists: one a farm square, with room for a square listed twice by a large farm | the game stops | 6 | - |
| `behavior::flee` | `TIED_MAX` | 1,024 | Threats at one distance | the game stops | - | 6 |
| `behavior::forests` | `lookup::NEAR_MAX` | 512 | Trees on a tile | the game stops | - | 1 |
| `behavior::moving_spot` | `NEAR_MAX` | 8,192 | Units round a spot | the game stops | - | 81 |
| `behavior::places` | `PLACES_MAX` | 2,048 | Resources worked at | the game stops | - | 303 |
| `behavior::places` | `WAITERS_MAX` | 2,048 | Units on the second ring's tiles' lists that the waking search considers | the game stops | - | 96 |
| `behavior::repath` | `AVOID_TILES_MAX` | a line, two footprints and 3 | Tiles an avoided set expands to: a line across the largest map, a footprint, a disk and three single tiles | the game stops | 189 | 227 |
| `behavior::search` | `CANDIDATES_MAX` | 16,384 | Resources in reach of a search | the game stops | - | 450 |
| `behavior::smart` | `SET_ASIDE_MAX` | 1,024 | Resources one gatherer finds full, one after another | the game stops | - | none seen: each has its workers, and a player has far fewer |
| `behavior::target_scan` | a caller's list | 4,096 | Units a scan weighs | the game stops | - | 101 |
| `births` | `PENDING_MAX` | 1,024 | Animals waiting for a herd | the game stops | - | 13 |
| `births` | `KEPT_MAX` | 1,032 | Calves of a mother: a herd's, and those waiting | cannot fill | - | - |
| `build_spill` | `BUILD_SPILL_MAX` | 8,224 | Sites past the citizens' own eight | the game stops | 89 | - |
| `calamity` | `CALAMITIES_MAX` | 128 | Calamities alive at once | the game stops | 3 | - |
| `calamity` | `INFECTED_MAX` | 2,048 | Units one calamity afflicts at once | the game stops | 13 | 33 |
| `choke_points` | `CHOKE_POINTS_MAX` | 1,024 | Choke point records a world holds, ids `1..CHOKE_POINTS_MAX` | the game stops | 52 | 63 |
| `choke_points` | `LABELS_MAX` | 128 | Labels a choke point keeps | the game stops | 28 | 17 |
| `classes` | `POWERS_MAX` | 16 | Powers kept of one class's buildable list | the data is refused | 5 | - |
| `cluster_paths` | `LIST_MAX` | 67 | Waypoints one member of a group is given | the game stops | 17 | - |
| `cluster_paths` | `POOL_MAX` | 8 selections | The members' ids all the waiting requests keep together | the game stops | 20 | - |
| `cluster_paths` | `REQUESTS_MAX` | 1,280 | Requests waiting at once | the game stops | 8 | - |
| `cluster_paths` | `ROUTE_MAX` | 256 | The tiles a request's route keeps | the game stops | 20 | - |
| `command` | `PENDING_COMMANDS_MAX` | 5,040 | Commands waiting for their turn | the game stops | 1 | - |
| `computer` | `REQUESTS_MAX` | 24,576 | Outstanding requests a computer player keeps | the game stops | - | 731 |
| `computer::aid` | `PACKAGES_MAX` | 256 | Packages one player keeps | the game stops | - | 10 |
| `computer::aid` | `PACKAGE_IDS_MAX` | 128 | Sub-groups one package lists | the game stops | 8 | 9 |
| `computer::air_sites` | `SQUARES_MAX` | 1,024 | The squares the third pass makes | the game stops | 54 | 33 |
| `computer::assign` | `NEAREST_MAX` | 1,024 | Objects of its classes `nearest_of` sorts | the game stops | 11 | 9 |
| `computer::attack_regions` | `ENTRIES_MAX` | 3,249 | Regions one look finds | the game stops | - | 80 |
| `computer::attack_regions` | `GATHERED_MAX` | 8,192 | Units one look at the regions to attack gathers | the game stops | - | 446 |
| `computer::breach` | `ROUTE_MAX` | 32 | The route tiles one search keeps | the game stops | - | 12 pops at most |
| `computer::build` | `BUILDERS_MAX` | 2,048 | The free citizens a builder search sorts | the game stops | 55 | 250 |
| `computer::build` | `SITES_MAX` | 1,024 | Unfinished sites the two-minute pass tends at once | the game stops | 30 | 77 |
| `computer::cancel` | `PRODUCERS_LISTED_MAX` | 4,096 | Units of a producer's record the queue pass looks at | the game stops | 7 | 17 |
| `computer::centers` | `CENTERS_MAX` | 1,024 | Centers one player keeps, as many as the sites one collection lists | the game stops | 77 | - |
| `computer::centers` | `SITES_MAX` | 32 | Sites one center lists | the game stops | 4 | - |
| `computer::chat` | `COOLING_MAX` | 8 | Messages one manager keeps cooling down at once | the game stops | - | seven messages exist |
| `computer::choke_towers` | `CANDIDATES_MAX` | 8,192 | Tiles of one choke point the pass sorts | the game stops | 292 | 104 |
| `computer::civic_spots` | `HOUSES_MAX` | 512 | Houses the House case lists | the game stops | - | 3 |
| `computer::defense` | `KILLS_MAX` | 8,192 | Units one kill list holds | the game stops | 75 | 275 |
| `computer::enemies_near` | a caller's list | 4,096 | Enemies near a place | the game stops | - | 703, of a lobby's 4,000 units |
| `computer::expansion` | `COLLECTED_MAX` | 1,024 | Sites one collection keeps | the game stops | 101 | - |
| `computer::explore` | `EXPLORERS_MAX` | 1,024 | Explorers a computer player keeps | the game stops | 1 | - |
| `computer::food` | `PICKED_MAX` | 4,096 | Hunts or Farms one pass lists | the game stops | - | 13 |
| `computer::forests` | `COLUMNS_MAX` | 512 | The columns one forest's hull is built from: a tile's lowest and highest each | the game stops | - | the widest map's columns |
| `computer::forests` | `FORESTS_LISTED_MAX` | 1,024 | Forests a player's list holds | the game stops | 148 | 187 |
| `computer::gatherers` | `FOOD_SITES_MAX` | 512 | Hunts and fish one player lists | the game stops | - | 96 |
| `computer::gatherers` | `LISTED_MAX` | 2,048 | Citizens and fishing boats one player's lists hold | the game stops | 63 | 541 |
| `computer::groups` | `FERRIES_MAX` | 200 | Transports a group keeps | the game stops | 13 | - |
| `computer::groups` | `MEMBERS_MAX` | 3,840 | Units one sub-group holds, and slots its personnel request does | the game stops | - | a unit once; 256 in a save |
| `computer::groups` | `POSTED_MAX` | 1,024 | The orders of a group's queue waiting at once | the game stops | 3 | - |
| `computer::groups` | `USED_MAX` | 1,152 | Landing points a land sub-group keeps as used | the game stops | - | 1; a tile once, two sides of the map |
| `computer::groups::load` | `store`'s | as the store | What a file's groups hold | the file is refused, or the game stops | - | 38 groups of 160 |
| `computer::guard_lists` | `COLUMNS_MAX` | 512 | Columns one hull is built from: two tiles each | the game stops | - | the widest map's columns |
| `computer::guard_lists` | `LISTED_MAX` | 4,096 | Objects one list holds | the game stops | 114 | - |
| `computer::idle_hook` | `DOCKS_MAX` | 1,024 | The Docks one player's list is sorted from | the game stops | 6 | - |
| `computer::improvements` | `LISTED_MAX` | 2,048 | Units one pass improves | the game stops | - | 289 |
| `computer::intelligence` | `ARMIES_MAX` | 256 | Armies one player's forces make | the game stops | 11 | 19 |
| `computer::intelligence` | `POINTS_MAX` | 16,384 | The points the armies of one player hold | the game stops | 53 | 446 |
| `computer::land_route` | `LEGS_MAX` | 1,024 | The legs a sub-group keeps | the game stops | - | 26 |
| `computer::landing` | `BODIES_MAX` | 128 | Bodies of water two areas share | the game stops | - | 9 |
| `computer::loaded` | `CITIZENS_MAX` | 4,096 | Citizens one player's repair looks at | the game stops | - | 272 |
| `computer::new_epoch` | `RETIRED_MAX` | 2,048 | The units one refresh lists | the game stops | 25 | - |
| `computer::personnel` | `EXPLORE_REQUESTS_MAX` | 144 | Requests for explorers one player has open | the game stops | 2 | - |
| `computer::personnel` | `PENDING_MAX` | 4,096 | Units the personnel's set of units no group took holds (434 at most in the saves seen) | a full one drops its dead, whom nothing offers again; then the game stops | 51 | - |
| `computer::personnel` | `POOL_MAX` | 4,096 | Units a pool holds | the game stops | 34 | - |
| `computer::records` | `ENTRIES_MAX` | 262,144 | Units the records of all computer players hold | the game stops | 765 | - |
| `computer::records` | `LISTED_MAX` | 4,096 | The units of one area's record a new building shares its training with | the game stops | 54 | 80 |
| `computer::repairs` | `REPAIRS_MAX` | 4,096 | Damaged buildings and free citizens one repair pass lists | the game stops | 55 | 77 |
| `computer::research` | `CANDIDATES_MAX` | 384 | Techs to choose from: the tree has 270 | the game stops | - | 222 |
| `computer::research` | `QUEUED_MAX` | 16 | Techs one player's queue holds | the game stops | - | 1 |
| `computer::respond` | `CELLS_MAX` | 3,249 | Cells one player's buckets hold: every one of the largest map, 57 a side | the game stops | 35 | 77 |
| `computer::respond` | `PENDING_MAX` | 128 | Answers noted and not yet run | the game stops | 1 | - |
| `computer::scenario_ai` | `ORDERS_MAX` | 64 | Orders the trigger pass may post before the computer players step | the game stops | - | a file's; emptied each tick |
| `computer::scenario_ai` | `UNITS_MAX` | 48 | Units one order names, and units it wants | the game stops | - | a file's; one effect's |
| `computer::sea_post` | `SHIPS_MAX` | 8,192 | Units and shots of a player over the water, 256 before | the game stops | - | 101 |
| `computer::selector` | `PICKS_MAX` | 3,840 | Picks one request makes of a movement type | the game stops | 5 | - |
| `computer::shore` | `SHORE_MAX` | 32,768 | Shore tiles the list keeps | the game stops | 3,271 | 4,886 |
| `computer::site_handoff` | `REFILED_MAX` | 250 | The mailbox's room | the game stops | - | 8 |
| `computer::spots` | `SITES_MAX` | 32 | Sites one center lists | the game stops | 4 | - |
| `computer::swept` | `LISTED_MAX` | 262,144 | Units every computer player's list may hold at once | the game stops | 27 | - |
| `computer::tasks` | `TASKS_MAX` | 262,144 | Tasks the players keep between them (36 hours of a trigger that adds one at every pass) | the game stops; an original save of more than 65,536 of one player is refused | - | a file's; two a second |
| `computer::town_threat` | `RECORDS_MAX` | 128 | Corners of a town's hull near armies, 32 before | the game stops | - | 6 |
| `computer::training` | `PRODUCERS_MAX` | 4,096 | Producers of a class | the game stops | - | 18 |
| `computer::transport_group` | `DOCKS_MAX` | 1,024 | Docks a station is chosen among | the game stops | 7 | - |
| `computer::upgrades` | `CHOICES_MAX` | 64 | Buildings a choice lists | the game stops | 9 | 10 |
| `computer::upgrades` | `FILED_MAX` | 2,048 | Citizens the filling walks | the game stops | 57 | - |
| `computer::variables` | `OVERRIDES_MAX` | every key | The overrides one player keeps | the game stops | - | a key once |
| `computer::wall_plans` | `FALLBACK_MAX` | 2,048 | Fallback lines a manager keeps | the game stops | 8 | 11 |
| `computer::wall_plans` | `ROUTE_MAX` | 4,096 | The longest joined route the port keeps | the game stops | - | 350 |
| `computer::wall_route` | `NODES_MAX` | 512 | Nodes of a search of 50 pops, eight a pop | cannot fill | - | 119 |
| `computer::wall_route` | the route's | 4,096 | Tiles of a wall's route | the game stops | - | 350 |
| `computer::walls` | `PAIRS_MAX` | 2,048 | A building and a hostile player, one computer player's | the game stops | - | 9 |
| `computer::walls` | `ROUTE_POINTS_MAX` | 256 | The route's points one manager keeps (the request's `+0x08`, the centres of the planner's route) | the game stops | - | the sub-sectors of one route: 32 |
| `computer::wonder_response` | `NOTICES_MAX` | 8 | Notices the world may post before the computer players step | the game stops | - | emptied each tick |
| `computer::wonder_response` | `WONDERS_MAX` | 256 | Wonders of one team the check chooses among | the game stops | - | a building once |
| `contacts` | `CONTACTS_PER_SLOT` | 8 a unit slot | Nodes of the contact lists, one a unit slot more | the game stops | 80,222 of 589,824 | - |
| `continents` | `AREAS_MAX` | 1,024 | Areas of a map; a tile past them is labelled `OVERFLOW` | the game stops | 80 | 303 |
| `continents` | `HILLS_MAX` | 4,096 | Hills of a map; a tile past them is labelled `OVERFLOW` | the game stops | 60 | 368 |
| `continents` | `PAIRS_MAX` | 2,048 | Pairs of touching areas the table holds | the game stops | 177 | 596 |
| `eviction` | `LISTED_MAX` | 8,192 | Units on a footprint | the game stops | - | 16 |
| `explore_tried` | `TRIED_WORDS` | 1,572,864 blocks of 32 by 32 tiles | The tiles the living explore goals have tried: the whole largest map for each of 9,600 units, eight people's at the highest population limit | the game stops, once those of goals gone are dropped | - | 194,909 tiles, in one save |
| `far_waypoints` | `BLOCKS_MAX` | 2,048 | The blocks of all units together | the game stops | 2 | - |
| `far_waypoints` | `UNIT_BLOCKS_MAX` | 255 | The blocks one unit's chain leads to | the game stops | 2 | - |
| `farm_ground` | `FARMS_MAX` | 1,024 | Farms with ground of their own | the game stops | - | 3 |
| `flight_path` | `POINTS_MAX` | a path's tiles | Points a flight keeps | the game stops | 444 | - |
| `forest_areas` | `FORESTS_MAX` | 4,096 | Forest records a world holds, ids `1..FORESTS_MAX` | the game stops | 149 | 187 |
| `given_up` | `PLACES` | 1,048,576 | Marks of unreachable targets past each unit's own eight, of all units | the game stops, once those of units and targets gone are dropped | 86,016 | - |
| `goal_queues` | `GOALS_MAX` | 65,534 | Goals of all queues | the game stops | 8,185 live | - |
| `goal_queues` | `QUEUED_MAX` | 16,383 | Goals behind a unit's head | the game stops | 391 | - |
| `gone_bodies` | `BODIES_MAX` | 4,096 | Bodies kept: as many as one tick's swaps | the game stops | 23 | - |
| `group_move` | `MEMBERS_MAX` | 1,260 | Units a selection holds, and the most members one move takes | the game stops | 19 | 19 |
| `herd_load` | `herds`' | 1,024 and 8 | A file's herds, and the members of one | the file is refused | - | 52 and 8, the data's own size |
| `herds` | `HERDS_MAX` | 1,024 | Herds a world keeps, every player's | the game stops; a file with more is refused (`load_room`) | - | 64 |
| `herds` | `PENDING_MAX` | 1,024 | Animals waiting to join a herd | the game stops | - | 15 |
| `load_sets` | `SET_MAX` | 65,536 | Units one set writes | the game stops | - | a unit once |
| `lookup` | `NEAR_MAX` | 512 | Units one grid query hands back | play goes on, the whole table walked instead | - | - |
| `lookup` | `TILE_UNITS_MAX` | 8,192 | Units listed on one tile, 512 before: every unit of a lobby's 4,000 may be, twice over | the game stops | - | 77; 497 where a tool put a person's citizens on one tile |
| `owner_lists` | `PENDING_MAX` | 8,192 | Units made in one tick that wait for its end to join their lists | the game stops | 63 | 33 |
| `owner_lists` | `POINTS_KEPT_MAX` | 36,864 | The path points and projectiles listed at once | the game stops | - | 222 |
| `owner_lists` | `STAND_INS_MAX` | 4,096 | Units replaced in one tick that are listed to its end | the game stops | - | 180 |
| `path_areas` | `PATH_AREAS_MAX` | 16,384 | Path area records a world holds, ids `1..PATH_AREAS_MAX` | the game stops | 2,147 | 3,071 |
| `paths` | `HISTORY_MAX` | 65,536 | Requests remembered at once | the game stops | 1,338 | - |
| `paths` | `PATH_TILES` | 2,048 | Tiles of one path | the game stops | 369 | - |
| `paths` | `REPEATS_MAX` | 65,536 | Repeated (unit, goal) requests the ten-second scan has counted that the thirty-second sweep keeps at once | the game stops | - | 198 |
| `paths` | `REQUESTS_MAX` | 65,536 | Requests waiting at once | the game stops | - | 407; one a living unit |
| `patrol` | `GROUPS_MAX` | 254 | Patrol groups alive at once | the game stops; a file whose units patrol more is refused (`load_room`) | - | a goal's byte |
| `patrol` | `POINTS_MAX` | 8,192 | Points all groups hold together, the towns' copies among them | the game stops; a file whose units patrol groups of more is refused (`load_room`) | - | fewer than their places, 222 |
| `player_events` | `EVENTS_MAX` | 16,384 | Events a player's list holds | the game stops | 427 | 2,756 |
| `queue_tails` | `TAILS_MAX` | 4,096 | Goals all units hold behind the heads of their queues 1 to 3 | the game stops | 0 | - |
| `queues` | `ITEMS_MAX` | 16,384 | Items of all production queues | the game stops | 1,187 | - |
| `queues` | `QUEUE_MAX` | 4,096 | Items one building's queue holds | the game stops | 297 | - |
| `rally` | `RALLIES_MAX` | 8 | Rally goals kept in the unit itself | on to `queue_tails` | - | goes on |
| `rectangle_areas` | `RECTANGLES_MAX` | 512 | Rectangle areas of a scenario's trigger areas (60 areas at most in the campaigns) | the file is refused | - | a file's, 60 |
| `region_cells` | `SPREAD_MAX` | 65,536 | Cells the wide buildings touch | the game stops | - | 669 |
| `regions` | `FOUND_MAX` | 4,096 | Units a search hands back | the game stops | 249 | 334 |
| `remains` | `REMAINS_MAX` | 2,048 | Remains kept at once | the game stops | 105 | 24 |
| `repair_sites` | `REPAIR_SITES_MAX` | 8,192 | Sites all players' lists hold together | the game stops | 229 | 127 |
| `research` | `FREE_RESEARCH_MAX` | 8 | Techs one frees | the game stops | - | the data's |
| `restore` | `UNRESOLVED_MAX` | 262,144 | Units the players' lists of unresolved patrols hold | the game stops | - | a unit once |
| `routes` | `NODES_MAX` | 16,384 | Nodes one search may open | the game stops | 1,454 | 1,060 |
| `routes` | `ROUTES_MAX` | 8,192 | Graph searches waiting at once, one a unit | the game stops | 49 | 180; 3,387 with every unit of a full lobby ordered at once |
| `routes` | `WAITING_NODES` | 508,928 | The nodes the waiting searches hold | the game stops, once those of searches done are packed away | 8,856 | 199,020 live, in the same |
| `selection_order` | `MEMBERS_MAX` | 1,260 | Units a player selected | the game stops | - | 61 |
| `ship_blockers` | `CONTACTS_MAX` | 1,024 | The contacts the port looks at: more than the units that fit round one ship | the game stops | - | 27 |
| `shots` | `SHOTS_MAX` | 2,048 | Shots in flight at once | the game stops | 50 | 94 |
| `start` | `TOWN_POINTS_MAX` | 2,048 | The towns' patrol points, every player's together (354 in the party's ten-seat game) | the game stops | - | 354 |
| `statistics` | `EPOCH_SAMPLES_MAX` | 32 | The epoch's pairs, one a start and one an epoch | the last is replaced | - | 15 epochs |
| `subsectors` | `NEIGHBOURS_MAX` | 192; 64 corners | Neighbours and corner records a sub-sector keeps | the game stops | 49 | 63 |
| `subsectors` | `SUB_SECTORS_MAX` | 16,384 | Sub-sector serials a world holds, `1..SUB_SECTORS_MAX` | the game stops | 1,847 | 2,277 |
| `tech_costs` | `STACK_MAX` | 256 | Techs the cost walk holds at once | the game stops | 8 | - |
| `tech_costs` | `VISITS_MAX` | every tech | The nodes the walk visits | the game stops | 10 | - |
| `techs` | `DEPENDS_DEPTH_MAX` | 64 | Prerequisites followed in a chain | the game stops | - | the data's chains |
| `town_list` | `DROPPED_MAX` | 20,480 | Town points killed in the flush that made them, for good (101 in 19,520 ticks of that game) | the game stops | - | 101 |
| `town_list` | `LEAVING_MAX` | 2,048 | Town points deleted in one tick (24 in that game) | the game stops | - | 24 |
| `town_list` | `TILES_MAX` | 4,096 | Tiles of one player's towns | the game stops | 854 | - |
| `town_list` | `TOWNS_MAX` | 128 | Towns one player keeps | the game stops | 20 | - |
| `town_list` | `VERTICES_MAX` | 1,024 | The vertices of one player's towns' hulls | the game stops | 95 | - |
| `transport` | `OCCUPANTS_MAX` | 1,024 | Occupants a holder lists | the game stops | 16 | 13 |
| `triggers` | the caller's storage | 65,536 | Effects waiting | the game stops | - | a file's |
| `triggers::dialogs` | `DIALOG_COUNT_MAX` | 65,536 | Messages waiting at once | the game stops | - | a file's |
| `triggers::extra` | `EXTRAS_MAX` | 262,144 | Trigger copies kept | play goes on; the copies left out are counted, and a saved game of the original's is refused | - | a file's |
| `triggers::placement` | `TILES_MAX` | 33,554,432 | Tiles one placement lists, an area's repeats among them | the game stops | - | a file's |
| `triggers::placement` | `TOWN_TILES_MAX` | 8,388,608 | Tiles the town areas keep, all together | the game stops | - | a file's |
| `unit_list` | `PENDING_MAX` | 8,192 | Units made in one tick waiting for their placement | the game stops | 63 | 33 |
| `unit_list` | `POINT_PLACES` | 32,768 | The patrol points on the world's list: the towns', and every one an order made | the game stops | - | 222 |
| `unit_paths` | `PATHS_MAX` | 16,384 | The paths kept here at once | the game stops | 528 live | packed when full; one a living unit |
| `unit_paths` | `POINTS_MAX` | 524,288 | The waypoints all units keep past their own | the game stops | over 65,533 live | - |
| `unit_swaps` | `SWAPS_MAX` | 4,096 | Units rebuilt or given away in one tick | the game stops | 161 | - |
| `units` | `UNITS_AT_FIRST` | 65,536 | The slots a world starts with | the world takes its larger table | - | goes on |
| `units` | `UNIT_COUNT_MAX` | 262,144 | Units one game makes, bodies and trees among them: a slot is never used again | the game stops; a file with more is refused | - | 18,729 |
| `upgrades` | `QUEUE_MAX` | 10 | The levels a class can have waiting at once | the game stops | 1 | - |
| `victory` | a team's | 1,024 | Wonders of a team | the game stops | - | six or so may stand |

## 4. What still goes on past a bound

Read on 2026-12-25 and left as they are for now, each with what would have to happen first:

- a computer player's requests and landing spots past the port's room as an original save is
  loaded (`computer::groups::load`);
- in the lists the triggers' objects resolve to (`triggers::conditions`, and the units a calamity
  struck), units past the room lent are left out. The app, the campaign runner and the tools
  lend room for every unit; only the simulation tests' made-up scenarios lend less;
- a civilization's powers past 64 (`civilization::POWERS_MAX`), in a file, a purchase (0x7f) or a
  request (0x7e), and a tech's producers past four. The points a lobby gives buy far fewer than
  64, and the game's data has at most three producers;
- a removal (0x2b) past seventeen in one tick (`lockstep::original_guest`) and a vote's result past
  sixteen (`lockstep::original_server`): more than there are players;
- a player's techs past 4,096 in a file (`original`), and an AI effect's objects past its first
  four (`triggers::load`);
- `computer::selector` allocates 4,096 units of a kind at most in one request, a think;
- `statistics` `EPOCH_SAMPLES_MAX`: the last of more than 32 samples is replaced. Nothing the
  simulation computes reads it.
