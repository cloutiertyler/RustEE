//! Commands: the only input the simulation has.
//!
//! A command is what a player did (the original's `EEM*` messages), scheduled for a tick.
//! The queue holds pending commands in the order they will apply (tick, then player, then the
//! player's own sequence number), so two peers that receive the same commands in different
//! orders apply them identically. Commands arrive from the network, so a bad one is an
//! operating error, returned as `Err`, never an assertion.

use crate::world::PLAYER_COUNT_MAX;

/// The most commands waiting at once: in a game of the person's own, one selection of
/// [`crate::group_move::MEMBERS_MAX`] units replaced by another and ordered (a removal, an add
/// and a member's order each), and as many again. The original's list of
/// messages has no bound, and a command dropped parts the games, so one more stops the game.
pub const PENDING_COMMANDS_MAX: usize = 4 * crate::group_move::MEMBERS_MAX;

/// A rally click on no unit: the original's −1 in `EEMSetRallyGoal` `+0x18`.
pub const NO_TARGET: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// The player leaves the game: removed from a network game, or dropped
    /// (`EEWorld::PlayerLeft_00530bf8`, from `EEClient::OnPlayerDropped` 004b02fc and the
    /// server's removal). It goes out without a result.
    Resign,
    /// The player resigns from the game's options form (`EEMResign`, 0xa3, which the Resign
    /// button's confirmation 005d05cc sends to everyone): `EEMResign::Execute` (004bb906)
    /// takes a player still in out with defeat, `MarkPlayerOut(0, player)` then
    /// `SetGameResult(2)`.
    Concede,
    /// The player says a line (`EEMInGameChat`, 0x7d): it fills the triggers' chat buffer
    /// (`crate::chat`). Who hears it is the interface's.
    Chat { line: crate::chat::Line },
    /// One of the player's units walks to a tile (`EEMPathTo`).
    Move { unit: u32, goal: (u16, u16) },
    /// One of the player's units attacks another unit until it dies.
    Attack { unit: u32, target: u32 },
    /// One of the player's buildings queues a unit of `class`, paying for it now.
    Train { building: u32, class: u16 },
    /// One of the player's buildings researches tech `tech` (a tech id), paying for it now.
    Research { building: u32, tech: i32 },
    /// One of the player's units lays the foundation of a building of `class` with its corner
    /// at `tile`, paying for it now, and starts building it.
    Build { unit: u32, class: u16, tile: (u16, u16) },
    /// One of the player's units helps build a foundation.
    Construct { unit: u32, target: u32 },
    /// One of the player's units gathers from a resource, carrying loads to the nearest
    /// building that accepts them.
    Gather { unit: u32, target: u32 },
    /// The player sets its stance toward player `other`: at war or not
    /// (`EEMSetDiplomaticStance`, 004bddcc, through `FUN_0052d5d7`).
    SetStance { other: u8, war: bool },
    /// A move in a group (`EEActiveGroup`): as `Move`, at no more than `pace` hundredths of a
    /// tile a second, the group's shared speed (`game::formation::group_pace`), until the
    /// unit's next order.
    MoveAt { unit: u32, goal: (u16, u16), pace: u16 },
    /// The player pays player `to` a tribute of `amount` of resource `resource` (2 food to 6
    /// iron; `EEMPayTribute`, 004ba6be): the receiver gains it. The sender paid it already, as
    /// the diplomacy form set the amount ([`Action::AddRemoveResources`]).
    Tribute { to: u8, resource: u8, amount: u32 },
    /// Player `player`'s stockpile of `resource` (2 food to 6 iron) gains `amount`, or loses it
    /// when it holds that much (`EEMAddRemoveResources`, 004b3357): the diplomacy form sends one
    /// for each change of a tribute amount, taking it from the person as it is set and giving
    /// the amounts back when the tributes are cleared or the form cancelled.
    AddRemoveResources { player: u8, resource: u8, amount: u32, add: bool },
    /// One of the player's prophets casts the power tech `tech` (a tech id) grants on `tile`
    /// (`EEMCastCalamity`), paying its cost from the prophet's power.
    Cast { unit: u32, tech: i32, tile: (u16, u16) },
    /// One of the player's prophets casts the power tech `tech` grants on the unit `target`
    /// (`EEMCastCalamity` with a target), paying its cost from the prophet's power. `tile` is
    /// the target's own (`+0x1c`, `+0x20`, its corner) when the order was given
    /// (`SendCastCalamity_00401b59`, `World::cast_tile`): what `CanCast` asks about.
    CastOn { unit: u32, tech: i32, target: u32, tile: (u16, u16) },
    /// One of the player's units stops (`EEMStopActiveGroup`): it drops its goals and its path.
    Stop { unit: u32 },
    /// One of the player's units takes stance `stance`, a `dbunitbehavior` position
    /// (`EEMSetUnitBehavior`).
    SetBehavior { unit: u32, stance: u8 },
    /// One of the player's units explores (the Explore button, `EEUGExplore`).
    Explore { unit: u32 },
    /// One of the player's buildings drops one of its queued items of tech `tech` (a tech id),
    /// refunding its price (`EEMRemoveTechnology`).
    Dequeue { building: u32, tech: i32 },
    /// The original's message for the same (`EEMRemoveTechnology`, 0x53, `Execute` 004bbbb1),
    /// on the sender's selection: each selected producer of `named`'s object drops one queued
    /// item of tech `tech`, or with `five` (Shift) five (`World::order_unproduce`).
    Unproduce { named: u32, tech: i32, five: bool },
    /// One of the player's units is deleted (`EEMKillUnit`); a paid-for unfinished building
    /// gives back part of its price.
    Delete { unit: u32 },
    /// One of the player's buildings sets its rally point to `tile`, on the unit `target` the
    /// click was on ([`NO_TARGET`] for the ground), which decides the goal: a resource, an enemy,
    /// a site, a garrison, or the building itself to clear it (`EEMSetRallyGoal` `+0x18`,
    /// `crate::rally`).
    SetRally { building: u32, tile: (u16, u16), target: u32 },
    /// The player buys the next level of upgrade stat `stat` for its unit's class
    /// (`EEMImproveUnit`), paying now.
    Improve { unit: u32, stat: u8 },
    /// The player takes back a queued level of `stat` for its unit's class, refunded
    /// (`EEMRemoveImprovement`).
    Unimprove { unit: u32, stat: u8 },
    /// A citizen walks into a garrison building of its owner's (`EEMLoadGarrison`, 0x7b;
    /// `notes/garrisons.md` 2).
    Garrison { unit: u32, container: u32 },
    /// One of the player's units adds a patrol point at `(x, y)` (`EEMAddPatrolPoint`, 0x72;
    /// `notes/actions.md` 5.4): to the group it is patrolling, or to a new group it starts to.
    Patrol { unit: u32, x: u16, y: u16 },
    /// One of the player's units boards one of its transports (`EEMLoadTransport`, 0x67;
    /// `notes/movement.md` 5.1): it walks to the rendezvous point, which the transport moves
    /// to as well.
    Load { unit: u32, transport: u32 },
    /// One of the player's transports unloads its passengers at tile `(x, y)`
    /// (`EEMUnloadTransport`, 0x68; `notes/movement.md` 5.4); an empty one moves there.
    Unload { transport: u32, x: u16, y: u16 },
    /// The player adds a living unit to its selection (`EEMAlwaysAddUnitToSelectedGroup`, 0x76).
    /// The original's selection is lockstep state; trigger objects test it.
    Select { unit: u32 },
    /// The player takes a unit out of its selection (`EEMRemoveUnitFromSelectedGroup`, 0x4a).
    Unselect { unit: u32 },
    /// An order of the original's message type `order` on the player's selection, aimed at
    /// unit `target` (`u32::MAX` for none), sorts the selection when a unit joined it since
    /// its last sort (`SortGroupUnitsIfDirty_005f95d3` from `BuildFromSelection_005dd18b`;
    /// `crate::selection_order`). The decoder sends it ahead of the order's own actions.
    SortSelection { order: u8, target: u32 },
    /// The player's selection's formation object changes (`crate::formation_objects`): change
    /// formation (`message` 0x78, `EEMChangeFormation`) to `value`, a type 0 to 7; create group
    /// (0x83, the selection not empty) or select group (0x84) on saved group `value`, 0 to 19.
    /// The decoder sends it after the selection's own changes. `message` 0 says that the
    /// selection still comes from saved group `value` (`formation_objects::STILL_FROM`).
    GroupFormation { message: u8, value: u8 },
    /// One of the player's units attacks the ground at `tile` (`EEUGAttackGround`, group
    /// action 2002): only a class that can attack the ground takes it.
    AttackGround { unit: u32, tile: (u16, u16) },
    /// One of the player's units is locked or unlocked (`EEMLockUnlock`, 0x8c; the unit's byte
    /// `+0x33c`): a locked gate opens only for enemy gate openers (`notes/actions.md` 7).
    Lock { unit: u32, locked: bool },
    /// One of the player's healers heals the unit `target` (`EEMHealUnit`, 0x92): a heal goal,
    /// the player's own, in HealUnit (group action 16001; `notes/command_panel.md` 3.8).
    Heal { unit: u32, target: u32 },
    /// One of the player's granaries lays unpaid farms on the free farm-sized squares around it
    /// (`EEMReplantFarms`, 0x81, through `EEUnitClass_cpp_0061efd9`).
    Replant { granary: u32 },
    /// One of the player's units whose class allows it is disbanded (`EEMDisband`, 0xa4): it
    /// is removed at once, three quarters of its price, scaled by its health, given back.
    Disband { unit: u32 },
    /// One of the player's units whose class explodes is killed (`EEMSelfDestruct`, 0xa5).
    SelfDestruct { unit: u32 },
    /// One of the player's airports takes command `command` (8 to 15) at `tile`, on unit
    /// `target` if any (`EEMSetAirportCommand`, 0x80): the goal it gives the airplanes it
    /// launches of one kind, or all (`notes/actions.md` 11.1).
    /// With `append` it joins what the queue holds.
    AirportCommand {
        airport: u32,
        command: u8,
        tile: (u16, u16),
        target: Option<u32>,
        append: bool,
    },
    /// One of the player's airports drops its commands (`EEMClearAirportCommands`, 0x87).
    ClearAirport { airport: u32 },
    /// One of the player's airports times its command for airplanes of one kind a minute longer
    /// (`EEMIncrementRallyTimer`, 0x8e): its goal queue `queue`, 1 to 3
    /// (`crate::rally_timers`).
    IncrementRallyTimer { airport: u32, queue: u8 },
    /// One of the player's airplanes held in an airport takes off for `tile`, its airport's
    /// own from the panel (`EEMScrambleAircraft`, 0xa0).
    Scramble { unit: u32, tile: (u16, u16) },
    /// One of the player's units takes `order` shift-queued (the active group's flag `+0xb5`,
    /// byte 0x14 of the original's order messages; `EEActiveGroup::DispatchGoal` 005dd463): a
    /// scripted unit with a goal appends it to its goal queue and carries on; any other takes
    /// it as the plain order.
    Queue { unit: u32, order: Queued },
    /// One of the player's airplanes takes the airport `airport` as its home
    /// (`EEMReturnToBase`, 0x90, `Execute` 004bc0f7): an airplane in flight (flight time left)
    /// belongs to it from now (`SetAirport_005f0755`) and its flight time is cut to 0, so its
    /// script brings it down there at once (FlightTimeAlarm). Shift-queued
    /// (`Queued::ReturnToBase`) the flight time is kept: it lands there when its time is up.
    ReturnToBase { unit: u32, airport: u32 },
    /// One of the player's citizens is put to farming around the granary `granary`
    /// (`EEMSmartFarmers`, 0x8f, `Execute` 004be8b4). The original's message orders the whole
    /// selection, sharing one list of free farms out member by member; `first` marks the
    /// selection's first member, whose command makes the list afresh, and the members that
    /// follow in the same tick take from it (`World::order_smart_farmers`).
    SmartFarmers { unit: u32, granary: u32, first: bool },
    /// Passenger `unit` is set down from `transport` where the transport stands
    /// (`EEMImmediateCargoUnload`, 0x95, `Execute` 004b77fa: the icon bar's click on a
    /// passenger). The message names both units, not the selection, and is not the sender's
    /// own order for a unit, so it ends no errand.
    UnloadPassenger { transport: u32, unit: u32 },
    /// The player's selected producers of `building`'s object type each cancel the item they
    /// have in production, refunded in full (`EEMRemoveTechnology`, 0x53, with its current
    /// flag `+0x18`: `Execute` 004bbbb1 calls `CancelCurrentProduction` 005ef6a7 for each). The
    /// unit portrait's click sends it (`EEUICPortrait::MouseLButtonDown` 00642657).
    CancelProduction { building: u32 },
    /// The player sends a flare to map tile `tile` (`EEMSendFlare`, 0x9c, `Execute` 004bd6db):
    /// a minimap flare for the sender and each of its allies (`crate::flares`).
    Flare { tile: (u16, u16) },
    /// The attack-player key (`EEMAttackPlayers`, 0x70, `EEUIEMGAttackPlayer::ProcessEvent`
    /// 0064a0b9, built by 0064a5ac): its `Execute` (004b3851, `FUN_005346e4`) has every live
    /// computer player hostile to the sender attack the sender's most valued unit, and with
    /// `defend` (Control+Shift) every friendly one defend it (`computer::wonder_response`).
    AttackPlayers { defend: bool },
    /// The game speed becomes `speed`, an `f32`'s bits (`EEMGameSpeed`, 0x5f, which the
    /// keypad's + and − send, `EEUIEMGChangeGameSpeed` 0064a2a3): its `Execute` (004b6bd4)
    /// stores it in `DAT_009183c0` and calls the speed's listener, so every peer's step changes
    /// on the same tick (`crate::speed`).
    GameSpeed { speed: u32 },
    /// One selected unit of a player's move as the original runs it (`EEMPathTo`, 0x4d, on the
    /// selection; `crate::group_move`): the point `(x, y)` and the facing `yaw` as `f32` bits,
    /// and the settings (`group_move::FORMATION`, `QUEUED`, `KEEP_FORMATION`, `FIRST`,
    /// `LAST`, `FRESH_FORMATION` in the low byte, `FACING_REQUIRED` above it). The selection's
    /// units come in its order; the last one runs the move.
    GroupMove { unit: u32, x: u32, y: u32, yaw: u32, settings: u16 },
    /// One selected unit of another order the original runs on its selection and acknowledges
    /// with one synchronized draw per kind's group (`crate::group_move::member`): `order` is the
    /// message type (0x9f attack ground), `a` and `b` the order's fields, `marks` the selection's
    /// first and last (`group_move::FIRST`, `LAST`). The last makes the draws.
    Member { order: u8, unit: u32, a: u32, b: u32, marks: u8 },
    /// The player builds a gate of the class tech `tech` (its id) makes over the five wall
    /// pieces on the line centred on `tile` in `orientation` (1 along x, 2 along y, 3 and 4 the
    /// diagonals; `EEMBuildGate`, 0x86, `Execute` 004b3c04, which finds the class through the
    /// player's tech tree, `FUN_006022e3`; `crate::chains`).
    BuildGate { tech: i32, tile: (u16, u16), orientation: u8 },
    /// The sender's interface counts, for every peer (`EEMReportStatistics`, 0xa6, `Execute`
    /// 004bb713): its statistics 20 (clicks that hit units) and 21 (selections) are reported at
    /// `clicks` and `selections` (`EEPlayer::ReportStatistic_0055dc0d`). The person's interface
    /// sends it every 2.5 to 5 seconds when either changed (`FUN_00547365`).
    ReportStatistics { clicks: u32, selections: u32 },
    /// The sender enters (`on`) or leaves the shift mode (`EEMEnterShiftMode` 0x88, `Execute`
    /// 004b5f36; `EEMExitShiftMode` 0x89, 004b6045): its player's `+0xb49`, which the airport's
    /// launch check reads (`crate::behavior::launches`). `clock` is the sender's integer game
    /// clock (`EEPhysics+0xd0`), which the message carries and `Execute` never reads.
    ShiftMode { on: bool, clock: u32 },
    /// The exact point of the player's click, its coordinates' bits, which the rally, airport
    /// command or attack on the ground that follows names by its tile (`crate::clicked_point`).
    ClickPoint { x: u32, y: u32 },
    /// How the person changed the selection, for the original's protocol, which sends the
    /// gesture's own message (`notes/interface.md` 7.1, 7.2): a click's select unit (0x48), add
    /// unit (0x49, Control) or always add (0x76, Shift) on unit `value`, unselect all (0x4b); a
    /// box's or a double click's select units (0x4e), add units (0x4f, Shift) or add and remove
    /// (0x50, Control), one per unit the box carries (`u32::MAX` alone for a box over none); a
    /// saved group's add (0x82), create (0x83), select (0x84, the camera flag at bit 8) or clear
    /// (0x93) of group `value`. The world does nothing with it.
    Gesture { message: u8, value: u32 },
    /// The bare Delete key's `EEMKillUnit` (0x5c, mode 0): the sender's selection's leader is
    /// deleted, the first of the selection as the simulation keeps it, sorted by the orders that
    /// sort it (`Execute` 004b7ed0 with `GetGroupLeader_004039d7`; `crate::selection_order`).
    DeleteLeader,
    /// One of the player's units delivers what it carries to the player's drop site
    /// `building` (`EEMDropoffResource`, 0x61, `Execute` 004b586f; group action 4011): the
    /// original's message orders the whole selection, member by member (`crate::behavior::dropoff`).
    DropOff { unit: u32, building: u32 },
    /// One selected unit of a player's wall order (`EEMBuildWall`, 0x59, `Execute` 004b420a;
    /// `crate::wall_orders`): the wall of the class tech `tech` (its id) makes, from tile
    /// `start` to tile `end` (the message's points, truncated), its foundations shared among
    /// the selection's citizens. The selection's units come in its order, the first and the
    /// last marked (`group_move::FIRST`, `LAST`); the last runs the order.
    BuildWall { unit: u32, start: (u16, u16), end: (u16, u16), tech: i32, marks: u8 },
    /// A typed cheat code (`EEMCheatCode`, 0x85, `Execute` 004b4e6a): `code` and its
    /// `argument` for the sender's player, applied only when the game allows cheat codes
    /// (`ApplyCheatCode_00520339`, `crate::cheats`).
    Cheat { code: u32, argument: u32 },
    /// The game was saved at the tick's start (`crate::saving`): what the save changed in the
    /// world, for a recording's playback (the app's tape), which makes no save of its own. The
    /// original's save over the network is a message of its own (`EEMLoadOrSaveGame`, 0x64),
    /// never an input of a tick.
    GameSaved,
    /// The sender's tech tree advances one epoch (`EEMIncrementEpic`, 0x6c, `Execute` 004b7c49).
    IncrementEpoch,
    /// The sender's whole-map sight is turned on or off (`EEMMakeWorldVisible`, 0x55, `Execute`
    /// 004b99db): the cheat code 4 sends it (`CheatMakeWorldVisible_00520e33`).
    ToggleWorldVisible,
    /// The host's civilization timer ran out (`EEMCivTimerExpired`, 0xa7, `Execute` 004b4f9c;
    /// `crate::civilization_timer`): a `warning` at 4:00 and 4:30, else the end of the five
    /// minutes in which civilization bonuses may be bought. Whoever sends it, it is the game's.
    CivilizationTimerExpired { warning: bool },
    /// Part of the host's answer to a civilization request (`EEMCivUpgradesPurchased`, 0x7f,
    /// `Execute` 004b538b; `crate::civilization_purchase`): player `player` buys the first
    /// `count` of `codes`, this part `first` and `last` of the message's. Whoever sends it, it
    /// is the named player's.
    CivilizationPurchase {
        player: u8,
        codes: [u16; crate::civilization_purchase::CODES_PER_PART],
        count: u8,
        first: bool,
        last: bool,
    },
    /// Part of a person's civilization request, which the host alone runs
    /// (`EEMCivUpgradesRequested`, 0x7e, `Execute` 004b5447; `crate::civilization_request`):
    /// player `player` asks for the first `count` of `codes`, this part `first` and `last` of
    /// the message's; `premade` is whether the request's name and codes match the premade
    /// table's checksum (`FUN_0066987e`, which the reader computes from the name).
    CivilizationRequest {
        player: u8,
        codes: [u16; crate::civilization_purchase::CODES_PER_PART],
        count: u8,
        first: bool,
        last: bool,
        premade: bool,
    },
    /// The original's train-or-research message (`EEMResearchTechnology`, 0x52, `Execute`
    /// 004bbe02; `crate::produce_order`): tech `tech` (a unit's tech too) at the sender's
    /// selected buildings like unit `named`, five times each with `five` (Shift) for a unit.
    Produce { named: u32, tech: i32, five: bool },
    /// The original's building placement (`EEMBuildUnit`, 0x56, `Execute` 004b3d85;
    /// `crate::build_order`): the building tech `tech` makes, at the point `(x, y)` (two `f32`
    /// as bits, each truncated to its tile), laid for the sender's selected citizens, who
    /// queue its site first, or last with `shift`.
    PlaceBuilding { x: u32, y: u32, tech: i32, shift: bool },
}

/// The orders a player can shift-queue: the group actions `EEActiveGroup::DispatchGoal`
/// 005dd463 and `IssueMoveGoals_005db641` test the flag for (move, attack, attack-ground,
/// gather, construct), and the messages whose own `Execute` reads it (a building placed, return
/// to base, a rally point). Smart farmers carries the flag too, but its `Execute` (004be8b4)
/// never reads it, so it has no queued form.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Queued {
    Move {
        goal: (u16, u16),
    },
    Attack {
        target: u32,
    },
    AttackGround {
        tile: (u16, u16),
    },
    Gather {
        target: u32,
    },
    Construct {
        target: u32,
    },
    /// A building placed with Shift (`EEMBuildUnit` byte 17, `+0x1c`): the site is appended to
    /// the citizen's build queue rather than put first (`AppendToBuildQueue_005e8b19`).
    Build {
        class: u16,
        tile: (u16, u16),
    },
    /// Return to base with the flag (`EEMReturnToBase` byte 9, `+0x14`): the flight time is
    /// kept.
    ReturnToBase {
        airport: u32,
    },
    /// A rally click with the append byte (`EEMSetRallyGoal` byte 21, `+0x20`): one more rally
    /// point behind the building's others, where the plain click replaces them. The unit is
    /// the building.
    Rally {
        tile: (u16, u16),
        target: u32,
    },
}

impl Queued {
    /// The order as `unit`'s plain action.
    pub fn plain(self, unit: u32) -> Action {
        let action = match self {
            Queued::Move { goal } => Action::Move { unit, goal },
            Queued::Attack { target } => Action::Attack { unit, target },
            Queued::AttackGround { tile } => Action::AttackGround { unit, tile },
            Queued::Gather { target } => Action::Gather { unit, target },
            Queued::Construct { target } => Action::Construct { unit, target },
            Queued::Build { class, tile } => Action::Build { unit, class, tile },
            Queued::ReturnToBase { airport } => Action::ReturnToBase { unit, airport },
            Queued::Rally { tile, target } => Action::SetRally { building: unit, tile, target },
        };
        // A rally is the building's, not an order for a unit to carry out.
        let rally = matches!(self, Queued::Rally { .. });
        assert_eq!(action.ordered_unit(), (!rally).then_some(unit), "an order for the unit");
        assert!(!matches!(action, Action::Queue { .. }), "a plain action");
        action
    }
}

impl Action {
    /// A queued order's plain action, with the flag; `None` for any other action.
    pub fn queued(&self) -> Option<(Action, bool)> {
        let Action::Queue { unit, order } = *self else { return None };
        let plain = order.plain(unit);
        assert!(!matches!(plain, Action::Queue { .. }), "one level");
        Some((plain, true))
    }
    /// The unit an order directs, whose errand with a transport the order ends; none for a
    /// player's action, a building's, or a change of stance or upgrades.
    pub fn ordered_unit(&self) -> Option<u32> {
        let unit = match *self {
            Action::Move { unit, .. }
            | Action::MoveAt { unit, .. }
            | Action::Attack { unit, .. }
            | Action::AttackGround { unit, .. }
            | Action::Build { unit, .. }
            | Action::Construct { unit, .. }
            | Action::Gather { unit, .. }
            | Action::Cast { unit, .. }
            | Action::CastOn { unit, .. }
            | Action::Stop { unit }
            | Action::Explore { unit }
            | Action::Garrison { unit, .. }
            | Action::Heal { unit, .. }
            | Action::Patrol { unit, .. }
            | Action::ReturnToBase { unit, .. }
            | Action::SmartFarmers { unit, .. }
            | Action::DropOff { unit, .. }
            | Action::Unload { transport: unit, .. } => unit,
            // The original leaves the transport out of its own selection (004b9446).
            Action::Load { unit, transport } if unit != transport => unit,
            _ => return None,
        };
        assert!(!matches!(self, Action::Resign | Action::Concede), "a player's action");
        assert!(!matches!(self, Action::Tribute { .. }), "a player's action");
        assert!(!matches!(self, Action::AddRemoveResources { .. }), "a player's action");
        assert!(!matches!(self, Action::Train { .. } | Action::Research { .. }), "a building's");
        Some(unit)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    pub tick: u32,
    pub player: u8,
    /// Numbers a player's commands; with `player`, it identifies the command.
    pub sequence: u32,
    pub action: Action,
}

impl Command {
    fn order(&self) -> (u32, u8, u32) {
        (self.tick, self.player, self.sequence)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rejected {
    /// Scheduled for a tick that has already run.
    TooLate,
    NoSuchPlayer,
    /// The same player and sequence number was already queued.
    Duplicate,
}

/// Pending commands, sorted by `(tick, player, sequence)`. A fixed array: no allocation.
#[derive(Clone, Copy, Debug)]
pub struct Queue {
    commands: [Command; PENDING_COMMANDS_MAX],
    /// Where the pending ones begin: taking one moves it on instead of moving the rest back.
    start: usize,
    length: usize,
}

const EMPTY: Command = Command { tick: 0, player: 0, sequence: 0, action: Action::Resign };

impl Queue {
    #[allow(
        clippy::large_stack_arrays,
        reason = "made once, into the world; a chat line (`crate::chat`) widens every command"
    )]
    pub const fn new() -> Queue {
        Queue { commands: [EMPTY; PENDING_COMMANDS_MAX], start: 0, length: 0 }
    }

    pub fn len(&self) -> usize {
        assert!(self.length <= PENDING_COMMANDS_MAX);
        self.length
    }

    /// The pending commands, in apply order.
    pub fn commands(&self) -> &[Command] {
        let pending = &self.commands[self.start..self.start + self.length];
        assert!(pending.windows(2).all(|w| w[0].order() < w[1].order()));
        pending
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Queues `command` for a tick no earlier than `now`, in apply order.
    pub fn insert(&mut self, command: Command, now: u32) -> Result<(), Rejected> {
        if command.tick < now {
            return Err(Rejected::TooLate);
        }
        if usize::from(command.player) >= PLAYER_COUNT_MAX {
            return Err(Rejected::NoSuchPlayer);
        }
        let pending = &self.commands[self.start..self.start + self.length];
        let at = match pending.binary_search_by_key(&command.order(), Command::order) {
            Ok(_) => return Err(Rejected::Duplicate),
            Err(at) => at,
        };
        assert!(
            self.length < PENDING_COMMANDS_MAX,
            "the waiting commands are full: {}, {PENDING_COMMANDS_MAX} fit",
            self.length
        );
        assert!(at <= self.length);
        if self.start + self.length == PENDING_COMMANDS_MAX {
            self.commands.copy_within(self.start.., 0);
            self.start = 0;
        }
        let (at, end) = (self.start + at, self.start + self.length);
        self.commands.copy_within(at..end, at + 1);
        self.commands[at] = command;
        self.length += 1;
        let earlier = at == self.start || self.commands[at - 1].order() < command.order();
        assert!(earlier, "after those before it");
        assert!(at == end || command.order() < self.commands[at + 1].order(), "before the rest");
        Ok(())
    }

    /// Drops every pending command, whatever its tick: a loaded game brings its own.
    pub(crate) fn clear(&mut self) {
        (self.start, self.length) = (0, 0);
        assert!(self.is_empty(), "nothing waits");
        assert!(self.commands().is_empty(), "and nothing is shown");
    }

    /// Removes and returns the next command if it is for `tick`.
    pub fn pop_for(&mut self, tick: u32) -> Option<Command> {
        let first = *self.commands[self.start..self.start + self.length].first()?;
        assert!(first.tick >= tick, "commands for past ticks were applied or rejected");
        if first.tick != tick {
            return None;
        }
        self.length -= 1;
        self.start = if self.length == 0 { 0 } else { self.start + 1 };
        assert!(self.length < PENDING_COMMANDS_MAX);
        Some(first)
    }
}

impl Default for Queue {
    fn default() -> Queue {
        Queue::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resign(tick: u32, player: u8, sequence: u32) -> Command {
        Command { tick, player, sequence, action: Action::Resign }
    }

    /// Room for a selection of twenty boxes replaced and ordered in one frame; taking some and
    /// queueing more goes round the array's end, in order.
    #[test]
    fn a_full_queue_goes_on_in_order_after_some_are_taken() {
        let mut queue = Queue::new();
        let room = u32::try_from(PENDING_COMMANDS_MAX).unwrap();
        assert!(room >= 3 * 1260, "a removal, an add and an order for each unit");
        (0..room).for_each(|n| queue.insert(resign(1, 1, n), 0).unwrap());
        assert!((0..100).all(|n| queue.pop_for(1).map(|c| c.sequence) == Some(n)));
        (room..room + 100).for_each(|n| queue.insert(resign(1, 1, n), 0).unwrap());
        assert!((100..room + 100).all(|n| queue.pop_for(1).map(|c| c.sequence) == Some(n)));
        assert!(queue.is_empty() && queue.pop_for(1).is_none());
    }

    /// A command past a full queue stops the game: dropped, it would part it from the others'.
    #[test]
    #[should_panic(expected = "the waiting commands are full: 5040, 5040 fit")]
    fn a_command_past_a_full_queue_stops_the_game() {
        let mut queue = Queue::new();
        let room = u32::try_from(PENDING_COMMANDS_MAX).unwrap();
        (0..=room).for_each(|n| queue.insert(resign(1, 1, n), 0).unwrap());
    }

    #[test]
    fn orders_commands_whatever_order_they_arrive_in() {
        let mut queue = Queue::new();
        for command in [resign(5, 2, 0), resign(4, 3, 1), resign(5, 1, 7), resign(4, 3, 0)] {
            queue.insert(command, 0).unwrap();
        }
        assert_eq!(queue.insert(resign(5, 2, 0), 0), Err(Rejected::Duplicate));
        assert_eq!(queue.insert(resign(1, 0, 9), 2), Err(Rejected::TooLate));
        assert_eq!(queue.insert(resign(9, 200, 0), 0), Err(Rejected::NoSuchPlayer));
        assert_eq!(queue.pop_for(3), None);
        assert_eq!(queue.pop_for(4), Some(resign(4, 3, 0)));
        assert_eq!(queue.pop_for(4), Some(resign(4, 3, 1)));
        assert_eq!(queue.pop_for(4), None);
        assert_eq!(queue.pop_for(5), Some(resign(5, 1, 7)));
        assert_eq!(queue.len(), 1);
    }
}
