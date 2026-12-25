//! Empire Earth's rules and world, on [`rts_engine`]: the deterministic simulation, the
//! game's state as a pure function of its commands. The original kept these rules in
//! `Empire Earth\Units`, `Empire Earth\Tech Tree`, `Empire Earth\Scenario Manager` and their
//! neighbours, run by its physics thread.
//!
//! Empire Earth's multiplayer is lockstep (`NESynchronousClient`/`NESynchronousServer` advance a
//! shared "communications tick"): every machine runs the same simulation on the same commands
//! and compares checksums. This crate is that simulation, under three rules (see PORT.md,
//! "Architecture"):
//!
//! - **Time** advances in ticks of `1000 · speed / rate` game milliseconds (`speed`), 50 ms at
//!   the default rate and speed 1.0. Nothing reads a clock.
//! - **Commands** are scheduled for a tick and applied in a fixed order (tick, player,
//!   sequence), never in the order they arrived.
//! - **Numbers** are IEEE `f32` restricted to operations every 64-bit target rounds the same
//!   way; anything else (square roots, later trigonometry) is implemented from those
//!   ([`rts_engine::scalar`]). Being `no_std` enforces the rule: core has no `sqrt` or `sin` to call.
//!
//! Every tick ends with a [`world::World::checksum`], the value lockstep peers compare.
//!
//! The crate never allocates: state lives in fixed-capacity arrays sized by explicit limits.
//!
//! # Modules
//!
//! - `active`: the active list, the units and projectiles a tick updates, in joining order.
//! - `agreed`: the game the players agreed, whoever asked for it, its terms from the user's
//!   tables, and the original's order of making its world ready for the first tick.
//! - `active_groups`: a move's groups as objects that last after the order: their members and the
//!   rates they share.
//! - `air_dispatch`: `DispatchGoal`'s branches for airplanes, the Airport and carriers:
//!   attack, attack ground, explore and heal.
//! - `air_queues`: the airplanes queued at each airport to land and to take off.
//! - `air_controls`: a player's two air traffic controls: the airports that joined each, in order.
//! - `airplane`: airplanes' height: waypoint heights, the cruise altitude, the pitch.
//! - `airplane_crash`: an airplane's crash as it dies, and its stop in Idle.
//! - `alerts`: player alerts the simulation raises for the view (a build it cannot pay for).
//! - `ammunition`: a unit's attack timer in milliseconds and a bomber's rounds.
//! - `anchors`: the units each tile anchors, as chains, for questions about one tile's units.
//! - `animation`: unit animation as simulation state (frame ranges, timing, looping).
//! - `areas`: area effects, the healing and morale auras some classes carry.
//! - `attributes`: unit attributes a scenario trigger changes (hit points, garrison, mana).
//! - `ballistic`: arrows, shells and bombs flown along their arc, landing on what they strike.
//! - `behavior`: scripted unit behaviour, the `.tai` action tables run each tick; one submodule
//!   per family of scripts (citizens, priests, healers, gates, aircraft, airports, ...).
//! - `behavior::ranged`: where an attacker goes when it does not fight hand to hand or its
//!   target moves (the attack goal's destination, `EEUGAttackUnit::GetDestination`).
//! - `behavior::forests`: a woodcutter whose tree has no free tile beside it takes another tree
//!   of the same forest, the first along the line from its drop site.
//! - `behavior::{garrisons, launches}`: a garrison building's script (its load-garrison goal,
//!   the wait, the bump and the upgrade) and an airport's (choosing, clearing and launching its
//!   airplanes), with a building's own entries.
//! - `behavior::launch_copies`: the goals a launched airplane takes: its queue 1, else its
//!   host's commands for its kind, each whole queue in order.
//! - `behavior::carriers`: a carrier's airplanes leaving its deck (the launch on its deck's
//!   mounts, the take-off's run along it and the climb off its bow) and landing on it (the way
//!   in behind the deck, the brake to its end, a landing laid again when the carrier moves).
//! - `behavior::unloads`: a transport's unload by its script (the unload goal's conditions and
//!   UnloadTransport).
//! - `behavior::gather_conditions`: the gather goal's conditions the original answers with
//!   integers, tile classes and the goal's own point.
//! - `behavior::drop_sites`: the drop site a gatherer carries its load to (`FindDropSite`):
//!   the storage kept, a Farm's granary, else the owner's nearest that takes the load.
//! - `behavior::loads`: a transport's load by the scripts (the load goal, its passengers'
//!   clones, the container conditions and entries, the transports' reach test).
//! - `behavior::repath`: RepathAroundObstacle (the local path round a blocker and the melee
//!   sidestep), the blocker GetNextMoveWaypoint finds, and the tiles a unit's searches avoid.
//! - `behavior::wall_side`: the side of its target's wall a hand-to-hand attacker's free spot
//!   keeps (the wall or gate as a vertical plane, `FUN_00632a8b`).
//! - `behavior::order_answers`: the order behind auto waypoints answering the conditions, and
//!   the transitions that skip the waypoints to reach it (`RunGoalAcquisition`).
//! - `behavior::target_scan`: how a unit that looks for enemies chooses one: the region cells
//!   in scrambled order and the `dbaiunittargeting` weights (`ScanForEnemy`).
//! - `behavior::stamps`: the head goal's time stamp every action entry writes and the elapsed
//!   conditions that read it, Idle's held citizens keeping their goals, and Stop's entry.
//! - `behavior::attack_conditions`: the attack goal's conditions no script reaches under it
//!   (ReadyToFireAgain, UnitOnTileBorderingTarget, TargetIsNotDefensiveBuilding), EnemyUnitInLOS.
//! - `behavior::valid_map`: fliers far off the map coming back (LocationOffMap,
//!   LocationWayOffMap and MoveToValidMapLocation's entry).
//! - `behavior::{air_animals, aircraft, airports, animals, approach, builds, casts, citizens,
//!   clearing, conditions, diversion, dropoff, explore, farms, flee, gates, healers, melee,
//!   moving_spot, passes, physics, places, points, priests, reach, safe_location, search, smart,
//!   unit_facing, unreachable}`: the families' actions, the air animals' and herd animals' own,
//!   approach points beside a target, a hand-to-hand attacker's destination, the spot beside a
//!   target that moves, the scripts' conditions, the citizen's build queue and build goal hooks, a
//!   build site's tests and asking units off it, the cast goal, a gatherer's stop to build a town
//!   site on its way to storage, the drop-off order (loads taken to a drop site), the farm search,
//!   running from threats, a computer priest's safe point, the physics action each unit runs every
//!   tick, worker places, the goals' raw and destination points, the turn to a location goal's
//!   facing, whether a gatherer's path reaches its target, the ring search for the next resource, a
//!   person's citizen's next task after a build, and the targets a unit has given up on.
//! - `births`: births in herds, and animals added in play waiting to join a herd.
//! - `boarding`: a passenger's load goal that waited in its queue (a saved game's) coming to
//!   the head: the walk to its rendezvous point, bound for its transport or garrison.
//! - `bombing`: whether a bomb dropped now would land on an airplane's target.
//! - `build_order`: the original's building placement on the sender's selection (0x56): one
//!   foundation, its site queued by each selected citizen, a granary's farms shared out.
//! - `build_spill`: the citizens' build queues past the sites each unit holds itself.
//! - `building_morale`: morale from buildings, the owner's finished Houses an area effect counts.
//! - `calamity`: calamities a prophet casts, each living for a while and acting every tick.
//! - `calamity_begin`: the height a hurricane's or a volcano's `Begin` records.
//! - `calamity_object`: the storm or volcano a calamity makes: where, how high, finished.
//! - `calamity_quake`: the earthquake's cracks and camera shake, from their synchronized draws.
//! - `calamity_restore`: the calamities in play of the original's saved games, restored.
//! - `calamity_save`: the calamities in play, written as the original's saved games hold them.
//! - `calamity_sites`: where a hurricane or a volcano may be cast.
//! - `calamity_source`: where a calamity comes from: its caster, else its own point.
//! - `carried_load`: a file's passengers and parked airplanes put back aboard their holders.
//! - `can_path`: whether a unit can come within its range of a target (`CanPathToUnit`), by
//!   a short bounded search whose goal moves to the first node in range.
//! - `can_build`: whether a player may build a tech now (`CanBuildTech`): the population with
//!   its allowance, the limited units, the price and the producers.
//! - `chains`: chained units, a gate's five parts: their links, building a gate over wall
//!   pieces, and the part an attacker or repairer is sent to.
//! - `chat`: chat as simulation state, the line the triggers' chat conditions read.
//! - `cheats`: the cheat codes: the chat's phrases, the message they send and what each does.
//! - `cliffs`: the cliff sets of `dbcliffterrain`, and the cliffs a scenario's map is restored
//!   with.
//! - `cloak`: cloaked units, hidden from enemies until one that detects comes near.
//! - `closest_tile`: the map's tile nearest a point off it (`GETerrainMesh::GetClosestTile`).
//! - `cluster_paths`: a move group's own route: its members clustered, a sub-sector route a
//!   cluster, and each member's waypoints at its formation slot along it.
//! - `choke_points`: the choke points the map analysis finds, open land squeezed between two
//!   obstacles, which computer players keep buildings out of.
//! - `civilization`: a civilization's bought powers and the bonuses they apply.
//! - `civilization_purchase`: the in-game civilization purchase (0x7f): each player's record
//!   and bought flag, and the purchase bought part by part.
//! - `civilization_record`: a player's civilization record: points, pricing and buying powers,
//!   the population powers held for the limit.
//! - `civilization_request`: the host's answer to a civilization request (0x7e): the premade
//!   table's check, the points, and the answer or the refusal's draw.
//! - `civilization_timer`: the host's five minutes to buy civilization bonuses: the timer that
//!   warns at 4:00 and 4:30 and ends at 5:00, and what its message does on every peer.
//! - `classes`: object classes, what the simulation needs from each `dbobjects` record.
//! - `cleared_ground`: the scenery a building deletes from its ground as it is placed.
//! - `collision`: soft collision, units pushing each other apart after they move.
//! - `combat`: damage from the combat tables (family and to-hit multipliers).
//! - `construction_finished`: trigger attribute 16, which finishes a site or makes a building
//!   a site again (`SetConstructionFinished_005eff65`).
//! - `contacts`: contact lists and the order of units on a tile, which order collision pushes.
//! - `create_game`: the lobby's players as `EEGameState::CreateGame` seats them: world slots,
//!   colours, the teams' stances and the spectators.
//! - `continents`: the land and water areas, every tile labelled with its connected area, and
//!   the hills.
//! - `crash`: a dying helicopter's crash: its spin, dive and fall to the ground.
//! - `crowding`: the crowding count, the computer attack goals made on a unit and not yet
//!   destroyed, which computer attackers read to spread over their enemies.
//! - `command`: commands, the simulation's only input, and their per-tick queue.
//! - `communications`: a communications tick's messages, each run as it is taken.
//! - `computer`: computer players and their managers (economy, military, research, walls, ...).
//! - `computer::{abandoned, afflicted, aid, air_sites, area_groups, assign, build, casters, centers, civic_spots, defense, economy,
//!   epoch_attack, expansion, explore, favorites, food, forests, gatherers, groups, intelligence, military, minerals, nations,
//!   new_epoch, population, reach, records, research, sectors, selector, shore, site_handoff, spots, standing, swept,
//!   targeting,
//!   tower_sites, towns, training, upgrades, wall_plans, wall_route, walls}`: one module per
//!   manager (`afflicted` what a calamity's sick do in an attack sub-group, `abandoned` a site left before any work on it, `wall_route` the wall planner's route and its bounded paths, `reach` the path tests
//!   of a sub-group unit's choice of target, `air_sites` the
//!   anti-aircraft search, `civic_spots` the civic, House and Granary spots, `gatherers` the resource manager's gatherer and food lists, `forests` its
//!   forest list and wood site, `assign` the citizens' assignment to them and `food` its food passes, `centers` the resource centers' site
//!   lists, drop sites and centres, `minerals` the mineral site search, `nations` a random-map
//!   game's nation pick, `favorites` the favourite units a trigger names, `new_epoch` what an epoch researched in play or while a file loads sets
//!   off for the computer players at once, with the personnel refresh's retirements, `epoch_attack`
//!   the attack a computer player sends as it reaches epoch 9, `swept` the think's end, which kills
//!   the units the path sweep gave up on, `build` the build manager and the epoch advance, `shore`
//!   its shore search and the Dock's foundation, `site_handoff` a lost builder's site handed to
//!   the nearest citizen or queued again, `spots` the centers' building spots, the military
//!   search and the towers' centers and gates passes, `tower_sites` the tower search's island pass
//!   and keep-out, `training` the unit manager's update and its population room, `records` its records of
//!   each object's units, buildings nearest the base first, and the base, `upgrades` the
//!   town center and capitol upgrades); `targeting` is how an attack-group unit scores and picks
//!   its enemy, `sectors` the continent manager's sectors and sub-sectors that attack groups plan
//!   routes by.
//! - `computer::task_target`: what a sub-group's task aims at, a target deleted since included.
//! - `computer::older_explorers`: the computer players' state in a save older than version 272.
//! - `computer::chat`: what a computer player says to a person (its interaction manager's pick
//!   of words and cooldown, run by that person's view).
//! - `computer::at_hand`: the classes the personnel's pool holds, which a selection takes before
//!   it draws.
//! - `computer::attack_regions`: the target player's regions an attack sub-group may go for
//!   (one building per influence cell, scored by the target's influence and sorted).
//! - `computer::idle_hook`: a computer player's unit going idle (its player's slot 50): a held
//!   transport's goals, a hurt one's way to the Dock, the hold's lifting and the gatherer list.
//! - `computer::idle_placement`: where a computer player's idle transport lets out the
//!   passengers it came back to the personnel with (00483d97).
//! - `computer::improvements`: a group's unit improvements (`FUN_0045720d`): the classes the
//!   selection chose, shuffled, each buying levels of its shuffled stats at once.
//! - `computer::influence`: the influence grid's sums (`EEInfluenceTable`: each player's threat
//!   by nine-tile cell), asked of the units directly.
//! - `computer::landing`: a land sub-group and its transport: boarding, riding, the landing it
//!   chooses, the unloading, and the split of whoever cannot come.
//! - `computer::transport_group`: the transport sub-groups (types 3 and 4): how one is found and
//!   asked for, and the sea's and the air's machines.
//! - `computer::land_reach`: whether a land attack sub-group can reach a place: its own area, or
//!   another by a ship or a helicopter (slot 50).
//! - `computer::land_route`: a land attack sub-group's route: the route planner its query runs
//!   with, the mask and weights it is given, and the legs read from the route (slots 94 to 97).
//! - `computer::choke_towers`: the tower search's last pass, over the base continent's choke
//!   points near a town with no tower of the type in reach.
//! - `computer::keep_outs`: the placement test's threat, hill and Airport keep-outs, and the
//!   threat test the gatherer searches ask (an armed unit near under a hostile influence).
//! - `computer::respond`: the combat manager's hit buckets (a computer player's citizens lost,
//!   by influence-grid cell) and its answer to an attack or an ally's flare.
//! - `computer::air_members`: the records of an air sub-group's airplanes: who looks for a target,
//!   who keeps one, and how a request's airplanes join.
//! - `computer::air_orders`: how an air sub-group sends its airplanes, out of their Airports too.
//! - `computer::air_strike`: the air sub-group's strike region and its fuel reach.
//! - `computer::kill_answer`: what the computer players lend the world so that a death is
//!   answered inside its `Kill`.
//! - `computer::cluster_point`: a sub-group's cluster point (slot 10), the mean of its members'
//!   tiles, which a unit pulling back walks towards.
//! - `computer::location_object`: the object a sub-group's task location names (a defended
//!   town), which state 6008 re-reads a point from and whose loss ends a land defence.
//! - `computer::member_order`: slot 83: a sub-group's members sorted by their records'
//!   priority, the first quarter's marks, and the flag that lets the sea take wall pieces.
//! - `computer::order_unit`: how a sub-group's order goes on the front of a unit's goal queue,
//!   the goals behind it staying.
//! - `computer::formation`: the attack formation: a land or sea sub-group sent to a tile is
//!   analysed into rings and each unit given an exact goal round it.
//! - `computer::retask`: an existing group sent to the player's own town before one is built.
//! - `computer::reuse`: an attack group's size held to the military room, and the defending
//!   units it takes over.
//! - `computer::start_forces`: the three groups a computer player makes as a deathmatch begins.
//! - `computer::sea_post`: the sea sub-group's post: an enemy ship, a listed task or water.
//! - `computer::sea_split`: the sea sub-group's parting: by water body, and its submarines.
//! - `computer::enemies_near`: a sub-group's enemy search over the region table, the hostile
//!   test by movement type, and its two lists.
//! - `computer::guard_lists`: the guard post's forests, touching areas and hills near a
//!   sub-group, one picked and a random tile of it.
//! - `computer::attack_choice`: the attack launcher's choice of enemy, by the files' boxes.
//! - `computer::attack_group`: making an attack group (`CreateAttackGroup`): the selection's
//!   classes as personnel request slots, filled from the units at hand or ordered.
//! - `computer::town_threat`: the threat against a town, its leader and its records.
//! - `computer::threatened`: the most threatened town, as the town guard, the guard post and
//!   the aid to allies ask for it.
//! - `computer::scenario_ai`: the groups the scenario's AI effects ask the computer players
//!   to make (Create AI Military Group, Build Object), posted by the trigger pass.
//! - `computer::tasks`: the combat manager's task list, which the scenario's Modify AI
//!   Military Target effect fills and the land guard post draws from.
//! - `computer::variables`: the scenario's Set AI Variable effect and the attribute overrides
//!   it leaves on each computer player.
//! - `computer::repairs`: the repair pass, damaged buildings and abandoned sites given the
//!   nearest free citizens.
//! - `computer::older`: the computer players' state in a save older than version 273.
//! - `computer::beside_lists`: the rest of that comparison: the requests, resource centers,
//!   research, walls, pool, packages and combat marks.
//! - `computer::beside_save`: a computer player beside its record in a game of the original's
//!   saved at the same tick, for `cargo capture replay --save`.
//! - `computer::outlook`: what a computer player plans its economy against, for reports.
//! - `computer::demand`: the resource manager's demand, a counter of what the player asked for.
//! - `computer::bonzai`: a computer player with hardly a building left sends its citizens at an enemy.
//! - `computer::prophets`: the casters of an attack sub-group (prophets, cyber casters, heroes):
//!   their member states, what they cast and when they retreat or step away.
//! - `computer::analyzers`: the calamity analyzers: each power's score and target.
//! - `computer::breach`: a land attack sub-group's breach (state 2002): the wall, gate or
//!   building in its way it attacks (slot 122's point, slot 140, conditions 5002, 5006, 5007).
//! - `computer::cancel`: the unit manager's cancel of unit requests and a personnel request's
//!   unfilled slot closed.
//! - `computer::planting`: the Settlement a citizen plants as it looks for somewhere to unload.
//! - `computer::island`: island expansion, citizens ferried to a mineral site on other land.
//! - `computer::groups::older`: the attack groups of a save older than version 271.
//! - `computer::groups::beside`: a computer player's attack groups beside a save's, by id.
//! - `computer::groups::load`: an original saved game's attack groups, their requests and their
//!   repairs.
//! - `computer::groups::store`: where the attack groups are kept: a player's sub-groups' heads,
//!   members and request slots in pools.
//! - `computer::saved_groups`: a computer player's personnel requests, attack groups, aid
//!   packages and explorers' requests as its record saves them, from the world alone.
//! - `computer::saved_record`: a computer player's record written from the world alone, as the
//!   original's save writes it: the managers' words, the tuning block and the closing words.
//! - `computer::file_tuning`: a computer player's attributes as its scenario or saved game has
//!   them, over the table installed.
//! - `computer::loaded`: a computer player's managers from the original's saved game, held until
//!   the first step, with the load's repair pass.
//! - `computer::personnel`: the personnel's pool of fighters by class, the units requests are
//!   filled from, and the offer of a unit gained to the oldest request with room for it.
//! - `computer::claim`: a fighter won by conversion taken by the nearest attack sub-group of its
//!   type within 18 tiles, before the pool; and a member's personality draws.
//! - `computer::wonder_response`: the computer players' answer to a wonder gained (defend a
//!   friend's, attack an enemy's) and the check on an enemy team holding the wonders to win.
//! - `conversion`: priests converting enemy units.
//! - `day`: the time of day: the sun's position, its cycle and the hour triggers test.
//! - `debris`: the debris unit a building leaves on its ground as it dies.
//! - `deletion`: whether a player may delete a unit, its byte `+0x334`.
//! - `death`: the death sequence, a body's Dying, ResourcesRotting, UnitRotting and Dead.
//! - `digest`: a diagnostic digest of everything that decides later play, a value a part, for
//!   finding where two worlds part (`World::checksum` leaves some of it out).
//! - `dispatch_goal`: `DispatchGoal`'s patrol branch, the gather's replace and the priest's
//!   attack.
//! - `dispatch_walk`: how `DispatchGoal` walks its group while members leave it: the next is
//!   passed over, and the last can have several turns.
//! - `displace`: Teleport and Time Warp, the calamities that lift a unit off the map and back.
//! - `draws`: a record of the synchronized generator's draws by call site, for the parity
//!   harness.
//! - `edge_clip`: the base static collision: a step's point held inside the map's diamond
//!   (`EEPhysicsModel::ResolveStaticCollision` 00549ff3).
//! - `effects`: events, effects and unit sets, what a researched tech does.
//! - `enemy_avoidance`: the enemy avoidance a computer player's citizens route with: who asks
//!   for it and the step cost it gives the sub-sector graph.
//! - `eviction`: the units a building pushes off its footprint as its player gains it.
//! - `explore_tried`: the tiles each exploration has tried, a bit a tile, in one table the world owns.
//! - `far_waypoints`: a long walk's farther auto waypoints, past those a unit's chain keeps.
//! - `environment`: the weather's manager: its storms, which never come, and the clouds'
//!   drift, with their draws.
//! - `epochs`: starting epochs, the highest epoch allowed and the wonder rules.
//! - `exit_spot`: where a trained unit comes out of its building: the free-spot search with
//!   no unit, one ring for a person and five for a computer, sorted toward the rally point.
//! - `facing`: turning to face a target before firing.
//! - `factory`: what the class factory gives a unit made in play: its draw and hit points.
//! - `farm_effects`: the Farms' effects a file lists, without which a Farm has no stalks.
//! - `farm_ground`: the ground a Farm's mesh was made on, where a levelling has changed the map's.
//! - `farm_mesh`: a finished Farm's ground and stalks, the body a shot meets, and their swing.
//! - `file_axes`: the axes a file gave a unit, where no angles of the port make them.
//! - `flares`: the flares players send to map points, and the portrait's production cancel.
//! - `fog_images`: which players hold a fog image of each building, kept and saved, which a rally
//!   click in the fog asks.
//! - `herd_leaving`: a herd leaving the map, as the eagles a forest's gathering startles do.
//! - `herd_load`: a file's herds put back together as a game loads.
//! - `herds`: herds of wild animals: forming, roaming, growing and leaving as members die.
//! - `head_on`: the head-on rule between two large mobile units, instead of the overlap push.
//! - `free_spot`: the free-spot search (`FUN_0062e201`) that sets carried and warped units back
//!   down: rings round a tile, the area and wall tests, and room among the objects there.
//! - `hot_checks`: the checks that stand in for assertions in the functions asked most often.
//! - `hover`: a helicopter's turn, stop, collisions and straight flight from PrepareToMove.
//! - `hull`: a ship's hull bob after every naval physics action: phase, height, pitch.
//! - `formation`: a group's shared pace (the layouts are `group_move`'s).
//! - `formation_objects`: the formation objects the selection, the saved groups and the active
//!   groups share, and what change formation, create group and select group do to them.
//! - `flight`: flying units' height and attitude: cruise altitude, pitch, the hover bob.
//! - `flight_path`: fliers' paths: the points a straight flight is cut into, kept as points.
//! - `flight_order`: the order an airplane or an air animal steers by, kept from tick to tick.
//! - `forest_areas`: the forests the map analysis makes, their tiles as trees are used up, and
//!   the regrowth draws a tree gathered from asks of its forest.
//! - `ground_range`: whether a tile of the ground lies in a unit's weapon range.
//! - `group_claims`: the points a group's members claim from their goals' destinations, which
//!   the room test refuses to the group's other members.
//! - `group_load`: the player's load order as the original runs it on a list: the split into
//!   the units the transport takes and the rest, the set sorted by id, the rendezvous from the
//!   set, and the rest walking to it.
//! - `group_move`: the player's move on a selection as the original runs it: its groups by kind,
//!   the formation's slots, their pairing with the members, and each member's goal.
//! - `group_unload`: the player's unload on a selection as the original runs it: the transports
//!   of each kind's group unloading at their own slots, the others moving to the tile.
//! - `garrison`: garrisons, citizens entering settlements and granaries.
//! - `given_up`: the marks of unreachable targets past the newest each unit holds itself.
//! - `ghost_sites`: the placement ghosts with tests of their own: a dock's shore and the
//!   Volcano's ground.
//! - `graphic_effects`: which graphic effects the game loads and their types, which decide a
//!   scenario's graphic effect's draws.
//! - `graphical_goals`: the rally flags, marching lines and waypoints a player's selection shows
//!   (`EEGraphicalGoalManager`), read for the view.
//! - `clicked_point`: the exact point of a click an order names, which the rally, airport
//!   command or attack on the ground after it takes when it lies on its tile.
//! - `gone_bodies`: the old bodies of rebuilt units that a victim or a shot still names.
//! - `goal_queues`: the goals waiting behind each unit's current one, in one arena outside
//!   the unit table, bounded far past the longest queue the original kept in real games.
//! - `keep_alive`: the units that keep each player in the game, counted as they come and go
//!   (`+0xb14`), as the victory check reads them.
//! - `land_collision`: a scripted land unit's static collision: the tile test, the slides and
//!   the blocker on its next waypoint's tile.
//! - `laid_waypoints`: a walk's auto waypoints waiting in the goal queue while the unit's chain
//!   leads elsewhere.
//! - `load_room`: whether a file of the original's fits the port's stores, checked before
//!   anything of it is loaded.
//! - `load_sets`: whom a container's load goal waits for, written to and read from the
//!   original's records.
//! - `line_of_fire`: whether a wall or the ground stands between a unit and its target or a
//!   ground tile, tile by tile along the line between them.
//! - `local_input`: the messages the simulation sends as the local player's input: a granary's
//!   replant, laid or finished.
//! - `lookup`: derived indexes over the units: ids to slots, and a grid of positions.
//! - `media`: a class's graphic, button and sounds per player, which tech effects replace.
//! - `media_references`: the classes' media references, which decide when a graphic loads and
//!   when a shared model file is freed.
//! - `missiles`: missiles and torpedoes flown turn by turn: boost, steering, reach, aground.
//! - `model_skips`: the animations a graphic plays at half their frames, and the frame maps
//!   its models load with.
//! - `models`: the model data the simulation reads: each graphic's models, aim point and weapon
//!   mounts, handed in by the edge.
//! - `motion`: a scripted unit's movement along its waypoints.
//! - `move_costs`: what a step of a unit's path search costs: the default and the sea rules.
//! - `noises`: the sounds the rules make (a gate's door, a refused load, an unload, an announced
//!   attack or flare), kept for the view to play.
//! - `off_map`: airplanes and air animals flying off the map, on the map's nearest tile.
//! - `oos_dump`: the out-of-sync dump a communications tick asks for, in the original's lines.
//! - `oos_dump_unit`: the rest of a unit's lines there: goals, movement, class, transformation.
//! - `order_markers`: the rings an order on a group leaves at its members' goals, for the view.
//! - `original`: the original's scenarios and saved games into a world, and back out.
//! - `owner_lists`: each player's unit list in the original's order, which searches over a
//!   player's units walk.
//! - `panel_orders`: the command panel's orders that remove or lay objects.
//! - `parity`: the original's lockstep checksum, computed from the port's state.
//! - `pair_rules`: the contacts collision passes over (citizens at work, gates) and a
//!   hand-to-hand attacker's slide off a comrade in its fight.
//! - `participants`: what the world asks of its players' hook: the kit, the answers, the pass.
//! - `path_areas`: the path areas the map analysis makes, which the sub-sectors point to and
//!   which carry the water and land groups, and the upkeep that moves tiles between them.
//! - `path_hooks`: the class path hook (slot 3): submarines' and fishing boats' thinning and
//!   sea animals' swimming heights on a delivered path.
//! - `path_points`: patrol points as objects the selection holds: select patrol group, the
//!   point inserted after a selected one.
//! - `patrol`: patrol groups and the patrol goal.
//! - `paths`: the path manager: path requests, the queue of tile searches run a slice a tick,
//!   delivery, and the history of requests.
//! - `physical`: physical models: the engine's model and line hit tests, with their geometry.
//! - `physics`: which physics model moves a class, and the non-land models' static rules.
//! - `pointing`: the tests the mouse pointer asks of the world: may a unit gather, attack,
//!   convert or heal another.
//! - `player_events`: the players' attack events: the sight of the attacker a hit gives its
//!   victim's owner for 15 s, updated in the upkeep, and the list's trim.
//! - `player_records`: a file's player records beside its units: the upgrades and their queue,
//!   out and the result, and the tribute records, which play keeps and the triggers read.
//! - `placed_with`: the ghosts shown round a building being placed: an Airport's runway, a
//!   granary's farms
//! - `placement_test`: whether an object may be set down on a tile, by a player or by no one.
//! - `probe`: timing marks a benchmark can take from each part of a tick.
//! - `production_start`: what a building's front item must pass besides `CanBuildTech` as it
//!   starts: still available, and air traffic room for an airplane.
//! - `produce_order`: the original's train-or-research message on the sender's selected
//!   buildings (0x52): research at the first idle one, units at each, five times with Shift.
//! - `queue_tails`: the goals behind the heads of goal queues 1 to 3: an Airport's and a
//!   carrier's further commands, and an airplane's queue 1.
//! - `queue_one`: an airplane's goal queue 1, where a move and a scramble wait for its launch,
//!   and the timer that empties it after.
//! - `queues`: production queues: each building's items in a pool of fixed queues outside the
//!   unit table, bounded past the longest the original kept in real games.
//! - `rally`: a building's rally goals: what a rally click makes, on the ground or on a unit,
//!   and what each unit it trains does with them.
//! - `rally_timers`: the timers of an airport's commands: what starts and extends them, and
//!   what is left, which only the panel shows.
//! - `rebuilt`: a unit the original rebuilds as a new one (an upgrade, a new owner): its new id,
//!   its move to the back of the active list and to its new bucket.
//! - `record_serials`: the serials of the continent manager's records, by which a saved game's
//!   tasks name them.
//! - `rectangle_areas`: the rectangles of a scenario's trigger areas as places for the computer
//!   players' tasks.
//! - `refusals`: why the world would ignore a person's build, train, research or load
//!   order, asked before it is sent, for the scripted campaign runner's log.
//! - `region_cells`: the region table's cells as chains of their units in entry order.
//! - `regions`: the map's unit region table, and the circle search that walks it.
//! - `remains`: projectiles as complex units: ids, checksum terms, a ground shot's remains.
//! - `remembered`: what each player remembers of units it saw and lost to the fog (the
//!   doppelgangers), learnt and forgotten as its sight of their tiles comes and goes.
//! - `remembered_saves`: the original's saved doppelgangers restored, and the memory in the
//!   port's own saves.
//! - `repair_sites`: each player's unfinished wall pieces, which a person's citizen moves on to.
//! - `research`: buildings researching techs, and the effects that change class stats.
//! - `restore`: the rest of a complex unit's saved record (`EEComplexUnit::Restore`) into a
//!   loaded unit: its references, timers and flags, the goals behind its current one and its
//!   rally points.
//! - `restore_goals`: a saved goal as the port's goal, for the queues and the heads no order
//!   gives, and the players' patrol groups the patrol goals name.
//! - `restore_path`: a complex unit's saved path (waypoints, order code, arrival) into the
//!   port's.
//! - `restore_production`: a building's saved production, the item being made with its timer
//!   and the units waiting; the waiting researches are lost, as in the original.
//! - `restore_state`: a scripted unit of a game saved in play put back in the middle of its
//!   action, with its physics action, timers, head goal and auto waypoints; bodies, felled
//!   trees, and the path searches that waited, asked for again.
//! - `rosters`: which slots of the unit table hold each owner's units, the kept, the queued
//!   airplanes and the airports, as sets of bits for the walks that want only those.
//! - `routes`: the A* over the sub-sector graph, its queue, and the auto-paths it gives units.
//! - `reserved_ids`: the unit ids and checksum terms of the patrol points, which the port does
//!   not make as units.
//! - `runway_ground`: the strip of ground an airport made in play levels along its runway.
//! - `runway_pieces`: the three runway units an airport made in play lays, chained after it.
//! - `save_entry`: a unit's whole entry of the players chunk written from the world alone, as
//!   the original's savers write it.
//! - `save_fresh`: the entries a saved game in the original's format gets for the units play
//!   made.
//! - `save_player`: a player's statistics, tech tree, air traffic queues and herds in the
//!   original's saved game, written from the world.
//! - `state_text`: the changing state as text, for comparing two worlds.
//! - `save_players`: the whole players chunk of a saved game in the original's format, written
//!   from the world alone.
//! - `shot_entries`: projectiles in the original's saved game: each record made the shot in
//!   flight or the remains the original's restore leaves, and written back from the world.
//! - `save_record`: a complex unit's record in the original's saved game, written from the world:
//!   the inverse of `restore` and `restore_state`.
//! - `save`: the port's own saved games, the world's whole changing state as bytes.
//! - `save::checks`: what a load refuses before it writes: the lists, places and commands the
//!   world itself would refuse only as it fills them in.
//! - `save::compare`: two worlds compared field by field, a loaded one against unbroken play.
//! - `save::covered`: the unit's and the player's records taken apart, so that a field the save
//!   does not write cannot be added unseen.
//! - `saved_checksum`: the checksum a scenario or saved game keeps (`ESChecksum`): each player's
//!   name, roster, tree, stockpile and population, the player count and the map seed.
//! - `set_up`: pieces of the game's set-up: the players' passes (a human's town points),
//!   the options' population limit and the revealed map.
//! - `seated`: a person on a file's computer seat: the computer player replaced by a human
//!   one as the load ends, its units placed again on the world's list and the catch-up draws.
//! - `scenario_game`: whether the game was set up from a scenario's file (`DAT_00918819`), and
//!   the rules that lifts: the heroes' limit, the loser's sight, the civilization purchase.
//! - `saving`: what saving a game changes in the game that goes on: the computer players' plan
//!   and count timers, and gather goals whose resource is gone.
//! - `score`: the end of the game's record and the players' scores, which the summary shows.
//! - `sea_hunts`: the sea herds' hunts, dolphins following a ship and sharks circling a fish.
//! - `sea_tile`: the tile a ship's placement ghost takes, where a line meets sea level.
//! - `saved_selections`: every player's selection and saved groups as a saved game holds them,
//!   given back on every machine.
//! - `selection_order`: each player's selection as the simulation keeps it, its dirty flag
//!   and its sort.
//! - `selection_orders`: the orders on the selection run once on the whole list (attack,
//!   gather, repair, the patrols, explore, smart farmers, heal), with their groups'
//!   acknowledgement draws.
//! - `sharing`: shared sight between allies, what one sees the other sees.
//! - `ship_blockers`: the standing ships in contact that a ship's path search goes round.
//! - `ship_exit`: where a new ship comes out of its building: round the footprint to the first
//!   point in its water body with a way out off the shore and no ship or Dock in the way.
//! - `ship_rendezvous`: where a ship and the passengers it is ordered to take meet: the ship's
//!   tile toward them and the shore tile beside it (class slot 56 and `FindUnloadTile`).
//! - `sight`: what a unit sees by its state: nothing for a site not yet begun, its footprint
//!   while unfinished or dead, its disk when finished (a Lighthouse's water too), moved by ring
//!   deltas; a wonder seen by every player.
//! - `shots`: hits, splash damage and projectiles.
//! - `sinking`: a dying ship's tip and fall, and the fishing boats' and naval priests' end under
//!   the water.
//! - `sites`: units in the way of a building being laid, as a Build command and the ghost see them.
//! - `smoothing`: ships' path smoothing (`FUN_006291a0`), the class path hook that drops
//!   waypoints in open water.
//! - `speed`: the game speed and the physics step: how much game time a tick covers, and the
//!   game clock.
//! - `subsectors`: the path sub-sector graph: the tiles' shore and forest values, sectors,
//!   sub-sectors cut by path kind, their links and path-area groups, and the upkeep that cuts a
//!   sector again when what stands on it changes.
//! - `computer_restart`: a computer player's restart at the start of a loaded game: its
//!   personnel into an attack group, with the draws.
//! - `stalking`: the wolves' herd states: finding a herd to stalk, surrounding its first member,
//!   stalking and attacking it.
//! - `shown_graphics`: the graphic effects triggers showed lately, for the view.
//! - `strikes`: the weapons fired lately, for the view's muzzle flashes, smoke and tracers.
//! - `struck`: a ballistic projectile's hit test with the models: its goal's target, then its cell.
//! - `stood`: where a unit stood as a trigger took it off the map, whence it comes back.
//! - `swap_log`: a unit swap's air traffic, and the log of the swaps applied that the lists
//!   kept outside the world follow.
//! - `start`: the start of a loaded game: the towns' patrol points and their draws.
//! - `stl_sort`: the library sort the original was linked with, so that tied keys end where
//!   they end in the original.
//! - `statistics`: a player's statistics, the running counts the end-game summary and triggers
//!   read.
//! - `submerged`: sea animals' stop, turns, contacts and push, the submerged naval model's.
//! - `submerged_depth`: the depth a submarine or sea animal is made at.
//! - `swimming`: sea animals' swim: the step along their waypoints' heights and its speed.
//! - `team_bonus`: the team population bonus of wonder power 4, applied and withdrawn.
//! - `teams`: the teams that win together, formed from the stances and kept as they change.
//! - `tech_costs`: a tech's price with the unresearched techs it needs, as computer players sum it.
//! - `tech_nodes`: each tech node's prerequisite bits and the moment it is made available,
//!   which statistic 22 counts.
//! - `tech_tree`: a player's tech tree as the original walks it: node states, disabling and
//!   enabling, the saved-game checksum entry and the stored tree.
//! - `tech_sound`: a tech's sound effect (kind 11), recorded for the interface to play.
//! - `tech_triggers`: a trigger's technology effect, taking a tech away or opening and granting it.
//! - `techs`: what each tech costs and takes, and who can make it.
//! - `town_list`: each player's towns as the original keeps them: founded, joined, merged and
//!   left as buildings are gained and lost, read by the computer players and triggers.
//! - `town_patrols`: a town's patrol points synced to its hull as it gains or loses a building.
//! - `tick`: a unit's turn in the tick, its transitions and then its class's update in the
//!   original's order (`TickUnit_00547e0e`).
//! - `traffic_load`: a file's air traffic queues put back as a game loads.
//! - `transfer`: what a unit built anew from another keeps of it, its passengers passing to it,
//!   and how one that changes hands starts again.
//! - `transport`: ships, helicopters and other transports carrying units.
//! - `transport_rules`: which units a transport takes and where it may unload, by its kind.
//! - `triggers`: scenario triggers, their conditions and effects, loaded and saved.
//! - `triggers::{conditions, effects, load, save}`: evaluating conditions, running effects,
//!   and reading and writing the trigger pools.
//! - `triggers::{dialogs, objects}`: the person's message queue, which holds a cinematic's end
//!   back, and the object effects acting unit by unit (kill, owner, name, facing).
//! - `triggers::extra`: the copies of effects a saved game runs again.
//! - `triggers::fields`: what of the triggers' state decides later play, for the digest.
//! - `triggers::cast_toward`: object to object's casts on a unit, group by group.
//! - `triggers::centre`: an area's centre tile, worked out once and kept.
//! - `triggers::placement`: what areas hold and list, and where effects put units
//!   (`PickTargetPoint`).
//! - `triggers::to_area`: object to area, the units sent to an area, off the map or back.
//! - `triggers::toward`: object to object, the groups that gather, attack, heal, build, board
//!   or walk at a target.
//! - `triggers::class_names`: the names effects give a player's classes.
//! - `triggers::town_tiles`: a town area's tiles, its towns' hulls filled row by row.
//! - `triggers::game_effects`: the game effects that start calamities and graphic effects, at
//!   an area's tiles or on an object's units, with their draws.
//! - `triggers::ai`: the AI effects that make computer players' groups (Create AI Military
//!   Group, Build Object), their draws in the trigger pass.
//! - `triggers::compare`: player attribute conditions, against a constant or other players.
//! - `triggers::stats`: the unit attributes object tests read from the player's class stats
//!   (attack, flight time).
//! - `triggers::class_stats`: the unit attributes object tests read whole from the stats and
//!   the class (reload, hit points, carry, healing, mana, transport room and fits).
//! - `triggers::types`: which classes a trigger object takes, by unit type and type filter
//!   (epoch, family, unit kind, unit set), and the class a filter draws.
//! - `triggers::x87_stats`: the unit attributes object tests make whole on the x87 stack
//!   (work period, repair, morale, range, sight, armours, the model-height share).
//! - `triggers::unported`: what each trigger reaches that is not simulated yet, and which
//!   triggers end the game, for the campaign runner (`cargo campaigns`).
//! - `turn_in_place`: a land unit or ship turning in place: the aim, the turret count's
//!   decay, the brake and the drift through its collision.
//! - `turret_models`: a graphic's turrets found in its base model's bytes.
//! - `turrets`: the turrets of a unit's model, which turn toward its target on their own, from
//!   the table the edge reads from the models.
//! - `unit_swaps`: the tick's unit swaps: a replaced unit's cast goals and contagions
//!   repointed to its replacement at the tick's end.
//! - `unit_copy`: what a unit made anew from another takes of it: its load and its share of
//!   hit points
//! - `unit_paths`: the waypoints of a long path past the ones its unit's record holds
//! - `unit_list`: the world's list of complex units, kept sorted by tile x as they move
//!   (`EEWorld::ResortUnit`), which the outward walks read.
//! - `units`: units in the world: spawning, orders, paths, attacks and death.
//! - `unload_all`: a land transport or Fortress lets its passengers out as a blow takes it to a
//!   tenth of its hit points.
//! - `unload_approach`: where a ship goes to unload at a point on land (class slot 57), and
//!   the reach test every unloading transport asks of its first passenger.
//! - `upgrade_offers`: what an upgrade button offers next: the gain, the price, or exhausted.
//! - `upgrades`: unit upgrades, stat levels bought one at a time through a queue.
//! - `variant`: the game variant's factors (Scenarios, Tournament, Standard).
//! - `victory`: defeat and victory by conquest and by wonders.
//! - `viewed`: the one unit of another player each player looks at, lockstep state the triggers
//!   read as selected.
//! - `wall_lines`: drawing a wall from one tile to another: the line's tiles, its joins to
//!   the wall standing at its ends, each piece's shape, and the junctions (`EEBuildWall`).
//! - `wall_orders`: a player's wall order: foundations along the line, the acknowledgement's
//!   draw, and the pieces shared among the selection's citizens (`EEMBuildWall`).
//! - `war`: each player's war state and the count of its units' attack goals, which make war
//!   and end it.
//! - `water`: a ship's water mode, which keeps it off the shore's water tiles.
//! - `weapon_range`: whether a unit's weapon reaches its target, mount by mount for lobbed
//!   projectiles.
//! - `wonders`: the wonders' powers: conversions spreading, hit points and healing.
//! - `world`: the world, all simulation state, its tick (`World::step_with`) and checksum.
//! - `world::fields`: every field of the world classed by whether it decides later play, and
//!   the walk the digest and the comparison of a loaded save share.
//! - `world_tables`: the world's largest tables, which the caller provides and the world
//!   borrows, so that building a world takes little stack.
//! - `world_options`: the world's game flags and town counter a saved game's world chunk carries.
//! - `zones`: whether a tile lies where a unit can go and whether two units can meet, from the
//!   areas and the path areas' water groups.

#![no_std]

// The engine's modules, under the paths the rules use for them.
pub use rts_engine::room;
use rts_engine::{map, path, random, scalar, time};

pub mod active;
pub mod active_groups;
pub mod agreed;
#[cfg(test)]
mod agreed_tests;
pub mod air_controls;
mod air_dispatch;
pub(crate) mod air_queues;
pub mod airplane;
mod airplane_crash;
pub mod alerts;
mod ammunition;
pub mod anchors;
pub mod animation;
pub mod areas;
pub mod attributes;
pub mod ballistic;
pub mod behavior;
pub mod births;
pub mod boarding;
mod bombing;
mod build_order;
pub mod build_spill;
pub mod building_morale;
pub mod calamity;
pub mod calamity_begin;
mod calamity_object;
pub mod calamity_quake;
pub mod calamity_restore;
pub mod calamity_save;
pub mod calamity_sites;
pub mod calamity_source;
pub mod can_build;
pub mod can_path;
pub mod carried_load;
pub mod chains;
pub mod chat;
pub mod cheats;
pub mod choke_points;
pub mod civilization;
pub mod civilization_purchase;
pub mod civilization_record;
pub mod civilization_request;
pub mod civilization_timer;
pub mod classes;
mod cleared_ground;
pub mod clicked_point;
pub mod cliffs;
pub mod cloak;
pub mod closest_tile;
pub mod cluster_paths;
pub mod collision;
pub mod combat;
pub mod command;
pub mod communications;
pub mod computer;
pub mod computer_restart;
pub mod construction_finished;
pub mod contacts;
pub mod continents;
pub mod conversion;
pub mod crash;
pub mod create_game;
pub mod crowding;
pub mod day;
pub mod death;
mod debris;
pub mod deletion;
pub mod digest;
mod dispatch_goal;
mod dispatch_walk;
pub mod displace;
pub mod draws;
pub(crate) mod edge_clip;
pub mod effects;
pub(crate) mod enemy_avoidance;
pub mod environment;
pub mod epochs;
pub mod eviction;
pub(crate) mod exit_spot;
pub(crate) mod explore_tried;
pub mod facing;
pub mod factory;
pub mod far_waypoints;
pub mod farm_effects;
pub(crate) mod farm_ground;
pub mod farm_mesh;
pub(crate) mod file_axes;
pub mod flares;
pub mod flight;
mod flight_order;
mod flight_path;
mod fog_images;
pub mod forest_areas;
pub mod formation;
pub mod formation_objects;
pub mod free_spot;
pub mod garrison;
pub mod ghost_sites;
pub(crate) mod given_up;
pub mod goal_queues;
pub mod gone_bodies;
pub mod graphic_effects;
pub mod graphical_goals;
mod ground_range;
pub(crate) mod group_claims;
pub mod group_load;
pub mod group_move;
pub mod group_unload;
pub mod head_on;
pub mod herd_leaving;
pub mod herd_load;
pub mod herds;
mod hot_checks;
pub mod hover;
pub mod hull;
mod keep_alive;
mod laid_waypoints;
pub(crate) mod land_collision;
pub mod line_of_fire;
mod load_room;
mod load_sets;
pub mod local_input;
pub mod lookup;
pub mod media;
pub mod media_references;
pub mod missiles;
pub mod model_skips;
pub mod models;
pub mod motion;
pub mod move_costs;
pub mod noises;
pub(crate) mod off_map;
pub mod oos_dump;
mod oos_dump_unit;
pub mod order_markers;
pub mod original;
pub mod owner_lists;
mod pair_rules;
pub mod panel_orders;
pub mod parity;
pub mod participants;
pub mod path_areas;
pub mod path_hooks;
pub mod path_points;
pub mod paths;
pub mod patrol;
pub mod physical;
pub mod physics;
pub mod placed_with;
pub mod placement_test;
pub mod player_events;
pub mod player_records;
pub mod pointing;
pub mod probe;
mod produce_order;
pub mod production_start;
pub mod queue_one;
pub(crate) mod queue_tails;
pub mod queues;
pub mod rally;
pub mod rally_timers;
pub mod rebuilt;
pub mod record_serials;
pub mod rectangle_areas;
pub mod refusals;
pub mod region_cells;
pub mod regions;
pub mod remains;
pub mod remembered;
pub mod remembered_saves;
pub mod repair_sites;
pub mod research;
pub mod reserved_ids;
pub mod restore;
pub mod restore_goals;
pub(crate) mod restore_path;
pub(crate) mod restore_production;
pub(crate) mod restore_state;
pub mod rosters;
pub mod routes;
pub mod runway_ground;
pub mod runway_pieces;
pub mod save;
pub mod save_entry;
mod save_fresh;
pub mod save_player;
pub mod save_players;
pub(crate) mod save_record;
pub mod saved_checksum;
pub mod saved_selections;
mod saving;
pub mod scenario_game;
pub mod score;
pub mod sea_hunts;
pub mod sea_tile;
pub mod seated;
pub mod selection_order;
pub mod selection_orders;
pub mod set_up;
pub mod sharing;
pub(crate) mod ship_blockers;
pub(crate) mod ship_exit;
pub mod ship_rendezvous;
mod shot_entries;
pub mod shots;
pub mod shown_graphics;
pub mod sight;
pub mod sinking;
pub mod sites;
pub mod smoothing;
pub mod speed;
pub mod stalking;
pub mod start;
pub mod state_text;
pub mod statistics;
pub mod stl_sort;
pub mod stood;
pub mod strikes;
pub mod struck;
pub(crate) mod submerged;
pub(crate) mod submerged_depth;
pub mod subsectors;
pub mod swap_log;
pub(crate) mod swimming;
pub mod team_bonus;
pub mod teams;
pub mod tech_costs;
pub mod tech_nodes;
pub mod tech_sound;
pub mod tech_tree;
pub mod tech_triggers;
pub mod techs;
mod tick;
pub mod town_list;
pub mod town_patrols;
pub mod traffic_load;
pub(crate) mod transfer;
pub mod transport;
pub mod transport_rules;
pub mod triggers;
pub mod turn_in_place;
pub mod turret_models;
pub mod turrets;
pub(crate) mod unit_copy;
pub mod unit_list;
pub(crate) mod unit_paths;
pub mod unit_swaps;
pub mod units;
pub mod unload_all;
pub mod unload_approach;
pub mod upgrade_offers;
pub mod upgrades;
pub mod variant;
pub mod victory;
pub mod viewed;
pub mod wall_lines;
pub mod wall_orders;
pub mod war;
pub mod water;
pub mod weapon_range;
pub mod wonders;
pub mod world;
pub mod world_options;
pub mod world_tables;
pub mod zones;

#[cfg(test)]
mod first_object_tests;
#[cfg(test)]
mod seeded;
#[cfg(test)]
mod spent_tests;
