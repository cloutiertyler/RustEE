//! The axes a file gave a unit, where no angles of the port make them.
//!
//! `EEComplexUnit::Restore` (005e191d) reads a unit's transformation as it is (`+0x130`, at
//! 005e1b48), and everything that asks where the unit faces or leans reads that: its muzzles and
//! the point others aim at, what its arcs and turrets reach, its lines of fire, its neighbours'
//! collisions and its first step. The port keeps a yaw, a pitch and a roll and makes the axes
//! from them, which gives the very same ones for nearly every unit of a saved game
//! (`World::restore_axes`). It cannot for one the scenario editor turned, whose sines and
//! cosines come from no table, nor for a camera object (class 359) the editor tilted, whose class
//! leans no way. Such a unit keeps the nine numbers.
//!
//! A trigger's object to area writes such axes in play as well: it passes one unit's pitch and
//! roll on to the next, whose class may lean no way (`crate::triggers::to_area`). They are kept
//! here too ([`World::keep_axes`]).
//!
//! They are gone once the original writes the transformation again:
//!
//! - `CommitTransformation_005f043b`, which every step, stop and turn of a walker, a ship, a
//!   submarine or a helicopter ends in, a turn a trigger or a snapped facing makes, and a
//!   return to the map;
//! - `FUN_0063854f` and the model's own copy (0054a6da, 0054ab8f, 00550b88) for an airplane and
//!   for animals of the air and the sea;
//! - `EEPMBuilding::UpdateCollapse` (0054bf34) for a building that falls, which starts from them.
//!
//! A unit at rest writes nothing (0054de35), so a building keeps them until it falls. What
//! writes only the place keeps them too (`MoveToPoint_005f0252`): a ship's or a helicopter's
//! push, or a unit put aside for a building. A copy for another owner takes them along
//! (005e980b), and so does a building raised from a ruin.
//!
//! Compared in NeoEE's own memory, every second of a campaign scenario's first 50
//! (2026-12-25): the file's numbers stood in every one of its unmoved units, and one unit that
//! stopped had the tables' in their place, facing as before.

use crate::turrets::Rows;
use crate::units::Unit;
use crate::world::World;

/// The numbers of three axes.
pub(crate) const AXES: usize = 9;
/// Where they lie in a transformation's rows.
const PLACES: [usize; AXES] = [0, 1, 2, 4, 5, 6, 8, 9, 10];
/// The most a file's axis may be: far past any the editor writes, whose lengths are 1.
const AXIS_MAX: f32 = 1_000.0;

/// A file's axes, with the yaw the port gave the unit they are of: they are the unit's while it
/// has that yaw, so a copy asked about at another shows its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FileAxes {
    axes: [f32; AXES],
    yaw: f32,
}

impl FileAxes {
    /// `axes` for a unit at `yaw`; `None` for numbers no transformation holds.
    pub(crate) fn of(axes: [f32; AXES], yaw: f32) -> Option<FileAxes> {
        let sound = axes.iter().all(|axis| axis.is_finite() && axis.abs() <= AXIS_MAX);
        let kept = (sound && yaw.is_finite()).then_some(FileAxes { axes, yaw });
        assert!(kept.is_none() || sound, "numbers");
        assert!(kept.is_none_or(|kept| kept.yaw.is_finite()), "a yaw");
        kept
    }
}

impl Unit {
    /// The file's axes, while the unit stands by them.
    pub fn stands_by(&self) -> Option<[f32; AXES]> {
        let kept = self.file_axes?;
        (kept.yaw.to_bits() == self.yaw.to_bits()).then_some(kept.axes)
    }

    /// Its transformation with the file's axes, while it stands by them.
    pub(crate) fn file_rows(&self) -> Option<Rows> {
        let axes = self.stands_by()?;
        let mut rows = [0.0f32; 12];
        for (place, axis) in PLACES.iter().zip(axes) {
            rows[*place] = axis;
        }
        (rows[3], rows[7], rows[11]) = (self.x, self.y, self.z);
        assert!(rows.iter().all(|number| number.is_finite()), "a transformation");
        assert!(rows[3] == self.x && rows[7] == self.y, "at the unit");
        Some(rows)
    }
}

impl World<'_> {
    /// Unit `index` stands by the axes of `matrix`, its file's transformation, when the angles
    /// the load gave it make others. The last of the load's words on where it faces.
    pub(crate) fn keep_file_axes(&mut self, index: u32, matrix: &[f32; 16]) {
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.yaw.is_finite(), "a heading");
        if crate::models::same_axes(&self.placement(&unit), matrix) {
            return;
        }
        let kept = FileAxes::of(PLACES.map(|place| matrix[place]), unit.yaw);
        self.unit_mut(index).file_axes = kept;
        // A body that sinks, or a helicopter that crashed, shows the angles of its fall.
        let after = &self.units()[crate::map::index(index)];
        if kept.is_some() && !crate::models::same_axes(&self.placement(after), matrix) {
            self.unit_mut(index).file_axes = None;
        }
        assert_eq!(self.units()[crate::map::index(index)].id, unit.id, "the same unit");
    }

    /// Unit `index`, whose transformation was just written with its yaw and `tilt`, its pitch and
    /// roll, stands by those axes when its class's own angles make others.
    pub(crate) fn keep_axes(&mut self, index: u32, tilt: (f32, f32)) {
        let unit = self.units()[crate::map::index(index)];
        assert!(unit.alive && unit.file_axes.is_none(), "written afresh");
        let at = [unit.x, unit.y, unit.z];
        let mut matrix = [0.0f32; 16];
        matrix[..12].copy_from_slice(&crate::models::oriented(unit.yaw, tilt.0, tilt.1, at));
        self.keep_file_axes(index, &matrix);
        let after = &self.units()[crate::map::index(index)];
        assert!(crate::models::same_axes(&self.placement(after), &matrix), "as written");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::tests::Fixture;
    extern crate std;

    /// A transformation the scenario editor might write: turned and tilted by angles whose
    /// sines and cosines are no table's.
    fn editors() -> [f32; 16] {
        let mut matrix = [0.0f32; 16];
        let axes = [0.636_233, -0.758_299, -0.142_091, 0.771_497, 0.625_349, 0.117_18];
        for (place, axis) in PLACES.iter().zip(axes) {
            matrix[*place] = axis;
        }
        (matrix[9], matrix[10], matrix[15]) = (-0.184_176, 0.982_893, 1.0);
        matrix
    }

    /// A unit whose file's axes no angles make has those very ones, through a save too; a copy of
    /// it turned another way has its own. They go as it steps, though it still faces the same.
    #[test]
    fn a_unit_keeps_its_file_s_axes_until_it_steps() {
        let (mut fixture, mut copy) = (Fixture::new(), Fixture::new());
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let matrix = editors();
        world.face(id, crate::original::facing(&matrix).unwrap());
        let made = world.placement(world.unit(id).unwrap());
        let sum = world.checksum();
        world.keep_file_axes(index, &matrix);
        let unit = *world.unit(id).unwrap();
        let shown = world.placement(&unit);
        assert!(crate::models::same_axes(&shown, &matrix), "the file's");
        assert_eq!((shown[3], shown[7], shown[11]), (unit.x, unit.y, unit.z), "where it stands");
        assert_ne!(world.checksum(), sum, "every peer has them");
        let turned = Unit { yaw: 0.5, ..unit };
        assert_eq!(world.placement(&turned), world.placement(&Unit { file_axes: None, ..turned }));
        let mut bytes = std::vec![0u8; 1 << 20];
        let length = crate::save::save(&world, &mut bytes).unwrap() as usize;
        let mut loaded = copy.world(3);
        crate::save::load(&mut loaded, &bytes[..length]).unwrap();
        assert_eq!(loaded.placement(loaded.unit(id).unwrap()), shown, "through a save");
        assert_eq!(loaded.checksum(), world.checksum(), "the same world");
        world.relocate(index, unit.x, unit.y);
        let stepped = world.unit(id).unwrap();
        assert_eq!((stepped.yaw, stepped.file_axes), (unit.yaw, None), "facing the same");
        assert_eq!(world.placement(stepped), made, "the tables'");
    }

    /// A building whose file tilts it by next to nothing, as one minaret of a campaign is, stands by
    /// the file's axes though a pitch is read from them. Its collapse starts from them and writes
    /// its own.
    #[test]
    fn a_building_a_hair_off_level_keeps_its_file_s_axes_until_it_falls() {
        let mut fixture = Fixture::new();
        fixture.classes[1].unit_class = 2;
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        let hair = f32::from_bits(0x2fa9_3d43);
        let mut matrix = [0.0f32; 16];
        let axes = [1.0, hair, hair, -hair, 1.0, hair, -hair, -hair, 1.0];
        PLACES.iter().zip(axes).for_each(|(place, axis)| matrix[*place] = axis);
        (world.unit_mut(index).attitude.pitch, matrix[15]) = (hair, 1.0);
        world.keep_file_axes(index, &matrix);
        let unit = *world.unit(id).unwrap();
        assert!(crate::models::same_axes(&world.placement(&unit), &matrix), "the file's");
        world.collapse(index);
        assert_eq!(world.units()[crate::map::index(index)].file_axes, None, "the fall's");
    }

    /// Axes the port's angles make are not kept beside them, nor are numbers no transformation
    /// holds.
    #[test]
    fn axes_the_tables_make_are_not_kept() {
        let mut fixture = Fixture::new();
        let mut world = fixture.world(3);
        let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let index = world.index_of(id).unwrap();
        world.face(id, 0.7);
        let mut matrix = [0.0f32; 16];
        matrix[..12].copy_from_slice(&world.placement(world.unit(id).unwrap()));
        world.keep_file_axes(index, &matrix);
        assert_eq!(world.unit(id).unwrap().file_axes, None, "the tables'");
        for bad in [f32::NAN, f32::INFINITY, 2_000.0] {
            matrix[1] = bad;
            world.keep_file_axes(index, &matrix);
            assert_eq!(world.unit(id).unwrap().file_axes, None, "{bad}");
        }
    }
}
