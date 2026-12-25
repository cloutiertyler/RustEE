//! The mouse pointer (`notes/command_panel.md` 3.7): which of the game's 24 pointer pictures
//! shows over the world, by the interface's aim or, with none, by the selection and the unit
//! under it, drawn from the user's pointer textures at the mouse.
//!
//! The engine keeps ten pointers (`RTSMouse::virtual_1` 00510abc, from the table at 008a8478)
//! and the game fourteen more (the `EEMouse` loader at 004ffede, from 008a7d20), numbered in
//! table order; `EEMouse`'s lookup (004ffec0) answers 10..23 from its own slots and the rest from
//! the engine's. The interface picks one by number (`DAT_009197a8+0x98`) each frame.
//!
//! With no aim the hover pointer is the original's choice (`crate::hover`).

use game::world::World;

/// The pointers by number: the engine's ten, then the game's fourteen, as the binary's tables
/// list their files (under `textures`, lower case as installed).
pub const FILES: [&str; 24] = [
    "normal pointer.tga",
    "attack pointer.tga",
    "invalid target pointer.tga",
    "target too close pointer.tga",
    "gather pointer.tga",
    "build pointer.tga",
    "blank pointer.tga",
    "no los.tga",
    "plus pointer.tga",
    "blank pointer.tga",
    "convert pointer.tga",
    "board transport pointer.tga",
    "leave transport pointer.tga",
    "calamity pointer.tga",
    "invalid calamity pointer.tga",
    "rally point pointer.tga",
    "protected conversion pointer.tga",
    "protected calamity pointer.tga",
    "heal.tga",
    "invalid heal.tga",
    "patrol pointer.tga",
    "garrison pointer.tga",
    "flare pointer.tga",
    "attack ground pointer.tga",
];

/// The pointers the port chooses, by their numbers.
pub const NORMAL: u8 = 0;
pub const ATTACK: u8 = 1;
pub const INVALID: u8 = 2;
pub const TOO_CLOSE: u8 = 3;
pub const GATHER: u8 = 4;
pub const BUILD: u8 = 5;
pub const NO_SIGHT: u8 = 7;
pub const CONVERT: u8 = 10;
pub const BOARD: u8 = 11;
pub const UNLOAD: u8 = 12;
pub const CALAMITY: u8 = 13;
pub const INVALID_CALAMITY: u8 = 14;
pub const RALLY: u8 = 15;
pub const PROTECTED_CONVERSION: u8 = 16;
pub const PROTECTED_CALAMITY: u8 = 17;
pub const PATROL: u8 = 20;
pub const HEAL: u8 = 18;
pub const INVALID_HEAL: u8 = 19;
pub const GARRISON: u8 = 21;
pub const ATTACK_GROUND: u8 = 23;

/// A pointer's side in pixels: the engine makes each a 32 × 32 surface (`RTSMouse_cpp_005109f7`).
pub const SIDE: u32 = 32;

/// The colour keyed out of a pointer's picture: pure blue, which fills every pointer's
/// background in the user's files. `RTSMouse::LoadPointer` (005109f7) keys its surface on
/// `DAT_00912ff8`, which the static initializer 005105f0 sets to (0, 0, 1).
pub const KEY: u32 = 0x0000_00ff;

const _: () = assert!(ATTACK_GROUND as usize == FILES.len() - 1, "the last is attack ground");
const _: () = assert!(SIDE > 0 && SIDE <= 64);

/// What the pointer shows over the world while `aim` is in force and `over` is what it finds
/// there (the mode handlers of `notes/command_panel.md` 3.6, [`crate::aim_mouse::over`]): the
/// aim's own pointer, or, for a building, the normal one (mode 1 sets none).
pub fn for_aim(aim: crate::panel::Aim, over: crate::aim_mouse::Over) -> u8 {
    use crate::aim_mouse::Over;
    use crate::panel::Aim;
    let pointer = match (aim, over) {
        // Gate placement (mode 11) sets none either **[likely: its mouse handler, 0063fbf4,
        // sets no pointer]**.
        (Aim::Build { .. } | Aim::Gate { .. } | Aim::Wall { .. }, _) => NORMAL,
        (Aim::Cast { .. }, Over::Refused) => INVALID_CALAMITY,
        (Aim::Cast { .. }, Over::Protected) => PROTECTED_CALAMITY,
        (Aim::Cast { .. }, _) => CALAMITY,
        (Aim::AirportCommand { .. }, Over::Enemy) => ATTACK,
        // The airport's rallies show the rally pointer, as Rally (006587bc).
        (Aim::Rally { .. } | Aim::AirportCommand { .. }, _) => RALLY,
        (Aim::Garrison { .. }, _) => GARRISON,
        (Aim::Unload { .. }, _) => UNLOAD,
        (Aim::AttackGround { .. }, Over::Unseen) => NO_SIGHT,
        (Aim::AttackGround { .. }, Over::TooClose) => TOO_CLOSE,
        (Aim::AttackGround { .. }, _) => ATTACK,
        (Aim::Heal { .. }, Over::Refused) => INVALID_HEAL,
        (Aim::Heal { .. }, _) => HEAL,
    };
    assert!((pointer as usize) < FILES.len(), "a pointer the game has");
    assert!(pointer != TOO_CLOSE || over == Over::TooClose, "too close only within the minimum");
    assert!(pointer != INVALID_CALAMITY || over == Over::Refused, "refused only when refused");
    assert!(pointer != INVALID_HEAL || over == Over::Refused, "an invalid heal when refused");
    pointer
}

/// Whether the ground `point` lies at or beyond `unit`'s minimum range from it, as the attack
/// ground handler measures (`AttackGroundModeMouse_00658a41`: `class+0x41c` squared against the
/// squared distance in space from the unit's place, 0060a86b); true when the unit is gone or has
/// no minimum.
pub fn beyond_minimum_range(world: &World<'_>, unit: u32, (x, y, z): (f32, f32, f32)) -> bool {
    let Some(found) = world.unit(unit) else { return true };
    let minimum = f64::from(world.kind(found.owner, found.class).minimum_range);
    let square = |to: f32, from: f32| (f64::from(to) - f64::from(from)).powi(2);
    let distance = square(x, found.x) + square(y, found.y) + square(z, found.z);
    let beyond = minimum * minimum <= distance;
    assert!(distance >= 0.0, "a distance between numbers");
    assert!(minimum.is_finite(), "a class's range is a number");
    assert!(minimum > 0.0 || beyond, "no minimum, never too close");
    beyond
}

/// The pointer over the world at `mouse` this frame: the aim's when one is in force, else the
/// hover pointer (`crate::hover`) for the person's selection and the unit under the mouse; the
/// normal pointer with nothing of the person's selected.
pub fn choose(
    world: &World<'_>,
    (selection, camera, size): (&crate::select::Selection, &view::scene::Camera, (u32, u32)),
    aim: Option<crate::panel::Aim>,
    mouse: (i32, i32),
) -> u8 {
    if let Some(aim) = aim {
        let over = crate::aim_mouse::over(world, (selection, camera, size), aim, mouse);
        return for_aim(aim, over);
    }
    let (_, under) = selection.under(world, camera, size, mouse);
    let mine: Vec<u32> = selection
        .selected
        .iter()
        .copied()
        .filter(|id| world.unit(*id).is_some_and(|u| u.alive && u.owner == selection.player))
        .collect();
    let pointer = crate::hover::pointer(world, selection.player, &mine, under);
    assert!(!mine.is_empty() || pointer == NORMAL, "the normal pointer with nothing selected");
    assert!(under.is_some() || pointer == NORMAL, "the ground shows the normal pointer");
    assert!(mine.len() <= selection.selected.len(), "of the selection");
    pointer
}

/// The game's pointer pictures, by number, as `0x00RRGGBB` with the key colour marking the
/// see-through texels; `None` for a file the install lacks. Each is kept a second time as a
/// texture, `0xAARRGGBB` with the keyed texels transparent, for a GPU to draw.
pub struct Pictures {
    pictures: Vec<Option<Vec<u32>>>,
    textures: Vec<Option<Vec<u32>>>,
}

impl Pictures {
    /// Reads every pointer under `game/data/textures`.
    pub fn load(root: &std::path::Path) -> Pictures {
        let pictures: Vec<Option<Vec<u32>>> = FILES
            .iter()
            .map(|name| {
                let bytes = std::fs::read(root.join("game/data/textures").join(name)).ok()?;
                let image = texture::parse_tga(&bytes).ok()?;
                if image.width != SIDE || image.height != SIDE {
                    return None;
                }
                let texels = (0..SIDE * SIDE).map(|at| {
                    let [r, g, b, _] = image.rgba(at % SIDE, at / SIDE);
                    u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
                });
                Some(texels.collect())
            })
            .collect();
        assert_eq!(pictures.len(), FILES.len(), "a slot per pointer");
        assert!(pictures.iter().flatten().all(|p| p.len() == (SIDE * SIDE) as usize));
        assert!(pictures.iter().flatten().all(|p| p.iter().all(|t| t >> 24 == 0)), "no alpha");
        assert!(pictures.iter().flatten().count() <= FILES.len(), "a picture per file at most");
        let keyed = |texel: &u32| if *texel == KEY { 0 } else { 0xff00_0000 | *texel };
        let textures =
            pictures.iter().map(|p| p.as_ref().map(|p| p.iter().map(keyed).collect())).collect();
        Pictures { pictures, textures }
    }

    /// Pointer `pointer`'s picture as a texture: opaque texels and transparent keyed ones,
    /// drawn with alpha blending at the nearest texel to the same pixels as [`Pictures::draw`].
    pub fn texture(&self, pointer: u8) -> Option<render::raster::Texture<'_>> {
        assert!(usize::from(pointer) < FILES.len(), "a pointer the game has");
        let texels = self.textures.get(usize::from(pointer))?.as_deref()?;
        assert_eq!(texels.len(), (SIDE * SIDE) as usize, "a whole picture");
        assert!(self.has(pointer), "a texture of a picture the install has");
        assert!(texels.iter().all(|t| t >> 24 == 0 || t >> 24 == 0xff), "keyed or opaque");
        Some(render::raster::Texture { width: SIDE, height: SIDE, texels, levels: &[] })
    }

    /// Whether the install has pointer `pointer`'s picture.
    pub fn has(&self, pointer: u8) -> bool {
        assert!(usize::from(pointer) < FILES.len(), "a pointer the game has");
        let found = self.pictures.get(usize::from(pointer)).is_some_and(Option::is_some);
        assert!(!found || usize::from(pointer) < FILES.len(), "a pointer the game has");
        assert_eq!(self.pictures.len(), FILES.len(), "a slot per pointer");
        found
    }

    /// Draws pointer `pointer` with its top-left corner, the hot spot, at `(x, y)` on a
    /// `width × height` frame, leaving the key colour's texels. Returns the pixels written.
    pub fn draw(
        &self,
        pointer: u8,
        (x, y): (i32, i32),
        (width, height): (u32, u32),
        pixels: &mut [u32],
    ) -> u32 {
        assert_eq!(pixels.len(), (width * height) as usize, "a whole frame");
        let Some(Some(picture)) = self.pictures.get(usize::from(pointer)) else { return 0 };
        assert_eq!(picture.len(), (SIDE * SIDE) as usize, "a whole picture");
        let mut written = 0u32;
        for (at, texel) in picture.iter().enumerate() {
            let at = u32::try_from(at).expect("a small picture");
            let (px, py) =
                (i64::from(x) + i64::from(at % SIDE), i64::from(y) + i64::from(at / SIDE));
            let inside =
                (0..i64::from(width)).contains(&px) && (0..i64::from(height)).contains(&py);
            if *texel == KEY || !inside {
                continue;
            }
            let index = usize::try_from(py * i64::from(width) + px).expect("on the frame");
            pixels[index] = *texel;
            written += 1;
        }
        assert!(written <= SIDE * SIDE, "a picture's texels at most");
        assert!(written <= width * height, "within the frame");
        written
    }
}

#[cfg(test)]
mod tests {
    use super::for_aim;
    use crate::panel::Aim;

    /// Each aim shows its mode's pointer (`notes/command_panel.md` 3.5, 3.6): garrison 21,
    /// unload 12, attack ground 23's handler's attack (1) or too close (3), rally 15, a cast's
    /// calamity pointer (13) or its refusal (14), and a building the normal one.
    #[test]
    fn aims_choose_their_pointers() {
        use crate::aim_mouse::Over;
        assert_eq!(for_aim(Aim::Garrison { citizen: 1 }, Over::Allowed), 21);
        assert_eq!(for_aim(Aim::Unload { transport: 1 }, Over::Allowed), 12);
        let ground = Aim::AttackGround { unit: 1 };
        assert_eq!(for_aim(ground, Over::Allowed), 1);
        assert_eq!(for_aim(ground, Over::TooClose), 3, "inside the minimum");
        assert_eq!(for_aim(ground, Over::Unseen), 7, "out of sight");
        assert_eq!(for_aim(Aim::Rally { building: 1 }, Over::Allowed), 15);
        let airport = Aim::AirportCommand { airport: 1, command: 8 };
        assert_eq!(for_aim(airport, Over::Allowed), 15);
        assert_eq!(for_aim(airport, Over::Enemy), 1, "an enemy the fighters hurt");
        let cast = Aim::Cast { caster: 1, tech: 1018, on_unit: false };
        assert_eq!(for_aim(cast, Over::Allowed), 13);
        assert_eq!(for_aim(cast, Over::Refused), 14, "a refused target");
        assert_eq!(for_aim(cast, Over::Protected), 17, "an immunity area");
        assert_eq!(for_aim(Aim::Heal { unit: 1 }, Over::Allowed), 18);
        assert_eq!(for_aim(Aim::Heal { unit: 1 }, Over::Refused), 19, "not in the heal set");
        assert_eq!(for_aim(Aim::Build { builder: 1, class: 34 }, Over::Allowed), 0);
    }

    /// Over Waterloo's running world (`crate::hover`, `PickHoverPointer_0065029e`): with
    /// nothing selected, or over the ground, the normal pointer; with a fighter of the largest
    /// army selected, over another of its own the normal one, and over an armed enemy at war
    /// attack, too close or no sight, as the attack test and the sight decide.
    #[test]
    fn hovering_follows_the_selections_kinds() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scenario =
            root.join("game/campaigns/EETheBritish/scenarios/een1ve1s_the battle of waterloo.scn");
        if !scenario.exists() || !root.join("game/data/db").exists() {
            eprintln!("no game data; skipping");
            return;
        }
        let path = scenario.to_str().unwrap();
        let mut simulation = crate::sim::Sim::from_path(&root, path).unwrap();
        let world = simulation.world().unwrap();
        let fighter = |u: &&game::units::Unit| {
            u.alive
                && u.owner > 0
                && crate::kinds::of_unit(&world, u.id) & crate::kinds::SOLDIER != 0
                && world.kind(u.owner, u.class).attack > 0.0
        };
        let mine = *world.units().iter().find(fighter).unwrap();
        let friend = world.units().iter().filter(fighter).find(|u| {
            u.owner == mine.owner
                && u.id != mine.id
                && crate::kinds::of_unit(&world, u.id)
                    & (crate::kinds::LAND_TRANSPORT | crate::kinds::PATH_POINT)
                    == 0
        });
        let hover =
            |selected: &[u32], under| crate::hover::pointer(&world, mine.owner, selected, under);
        assert_eq!(hover(&[], Some(mine.id)), super::NORMAL, "nothing selected");
        assert_eq!(hover(&[mine.id], None), super::NORMAL, "the ground");
        if let Some(friend) = friend {
            assert_eq!(hover(&[mine.id], Some(friend.id)), super::NORMAL, "one's own fighter");
        }
        let enemy = world.units().iter().filter(fighter).find(|u| {
            world.at_war(mine.owner, u.owner) && world.may_attack(mine.id, u.id) && !u.frozen
        });
        if let Some(enemy) = enemy {
            let shown = hover(&[mine.id], Some(enemy.id));
            let expected = [super::ATTACK, super::TOO_CLOSE, super::NO_SIGHT];
            assert!(expected.contains(&shown), "an enemy at war: {shown}");
        }
    }

    /// The user's pointer pictures, when installed, are 32 × 32 with a blue key: the normal
    /// pointer draws its arrow from the hot spot, leaving the keyed texels untouched.
    #[test]
    fn the_pointers_load_and_draw() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let pictures = super::Pictures::load(&root);
        if !pictures.has(super::NORMAL) {
            eprintln!("no game data; skipping");
            return;
        }
        assert!((0..24).filter(|p| pictures.has(*p)).count() >= 20, "most pointers installed");
        let mut blank = vec![0x0012_3456u32; 64 * 64];
        assert_eq!(pictures.draw(6, (0, 0), (64, 64), &mut blank), 0, "the blank pointer is blank");
        let mut pixels = vec![0x0012_3456u32; 64 * 64];
        let written = pictures.draw(super::NORMAL, (10, 10), (64, 64), &mut pixels);
        assert!(written > 50 && written < 32 * 32, "an arrow, not a square");
        assert_ne!(pixels[10 * 64 + 10], 0x0012_3456, "the tip at the hot spot");
        assert_eq!(pixels[41 * 64 + 41], 0x0012_3456, "the far corner is keyed out");
        let clipped = pictures.draw(super::NORMAL, (60, 60), (64, 64), &mut pixels);
        assert!(clipped < written, "clipped at the frame's edge");
    }
}
