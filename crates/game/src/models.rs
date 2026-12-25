//! The model data the simulation reads (`notes/combat.md` 2.5.3): each graphic's models, as
//! `EEGraphicObject::LoadGraphics` (004d29bc) loads them, and what it gathers from their tag
//! points (`FUN_004d2f81`).
//!
//! A graphic (`dbgraphics`) has a base model (`+0x26c`) and one model per animation
//! (`+0x234 + 4·i`, the base model where the animation names none). The simulation reads:
//!
//! - the **aim point** (`+0x158`): the position in frame 0 of the last tag point whose name
//!   starts `attack`, over the animations' models in order and each hierarchy root first, put
//!   through the hierarchy's frame-0 transformations (`GetAimPoint_00633413` scales it by the
//!   unit and places it);
//! - the **weapon mounts** (`+0x114 + 4·i`): per animation, the tag points whose names start
//!   `weapon_mount`, in the same order; a projectile leaves from the one the unit's
//!   `+0x2e8` names, at the unit's frame (`LaunchProjectile_0062028b`, `FUN_004d4d8e`);
//! - the **physical model** (`+0x170`): the current animation's model, which the projectiles'
//!   hit test reads at the unit's frame (`crate::physical`).
//!
//! The edge reads the files (`Data\Models\*.cem`) and hands the world a [`Table`]
//! (`World::set_models`); every peer reads the same files, so every peer holds the same table.
//! Without one the port falls back on its own stand-ins (`crate::ballistic`) **[port]**.

use crate::physical::{Body, rows_of};
use crate::scalar::X87;
use crate::turrets::{Rows, apply};
use crate::units::Unit;
use model::Model;
use rts_engine::transformation::compose;

/// Animations a graphic has (`dbgraphics`).
pub const ANIMATIONS: usize = 14;
/// No model.
pub const NONE: u16 = u16::MAX;
/// How deep a weapon mount may sit in its model's hierarchy.
pub const DEPTH_MAX: usize = model::DEPTH_MAX as usize;
/// The most an entry of a rotation made from the engine's cosines comes to: they are a table's, in
/// steps of π/16384, so the sine and the cosine of one angle can lie up to 0.0002 off the unit
/// circle, and an entry that sums their products passes 1 by as much, or by a rounding.
pub(crate) const AXIS_MAX: f32 = 1.0 + 1.0e-3;

/// The most weapon mounts an animation may have.
pub const MOUNTS_PER_ANIMATION_MAX: usize = 32;
/// Graphics the table describes at most (`dbgraphics` has 858).
pub const GRAPHIC_COUNT_MAX: usize = crate::turrets::GRAPHIC_COUNT_MAX;

const _: () = assert!(MOUNTS_PER_ANIMATION_MAX <= u8::MAX as usize);
const _: () = assert!(DEPTH_MAX <= u8::MAX as usize);

/// A weapon mount: the tag point `tag` of the model reached from the animation's model by
/// taking child `path[0]`, then `path[1]`, ... (`depth` steps).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mount {
    pub path: [u8; DEPTH_MAX],
    pub depth: u8,
    pub tag: u16,
}

/// What a graphic holds: its animations' models (indices into the table's models, [`NONE`]
/// for none), its aim point, and each animation's mounts (a first index and a count into the
/// table's mounts).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Graphic {
    pub base: u16,
    pub animations: [u16; ANIMATIONS],
    pub attack: Option<[f32; 3]>,
    pub mounts: [(u32, u8); ANIMATIONS],
}

impl Default for Graphic {
    fn default() -> Self {
        Graphic {
            base: NONE,
            animations: [NONE; ANIMATIONS],
            attack: None,
            mounts: [(0, 0); ANIMATIONS],
        }
    }
}

/// Why a graphic could not be described.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// A model index beyond the models given.
    Model,
    /// A hierarchy too deep or wide for the walks (`crate::physical::fits`).
    Hierarchy,
    /// More mounts than the output or an animation holds.
    Mounts,
    /// A tag point that is not a finite number.
    NotFinite,
}

/// Every graphic's models, borrowed from the edge: the parsed files, each graphic's
/// [`Graphic`] (by `dbgraphics` position) and the mounts they share; and the files whose
/// frame map depends on which graphic loads them first ([`Shared`]), with the variant the
/// world's loads chose for each ([`Table::record_load`]). The world keeps its own copy.
#[derive(Clone, Copy, Debug)]
pub struct Table<'a> {
    pub models: &'a [Model<'a>],
    pub graphics: &'a [Graphic],
    pub mounts: &'a [Mount],
    /// The order-dependent files (`crate::model_skips`), at most [`SHARED_MAX`].
    pub shared: &'a [Shared],
    /// Each model's place in `shared` when it is a file's first variant, [`NO_SHARED`]
    /// otherwise; empty when there are none.
    pub shared_of: &'a [u8],
    /// The variant each shared file was first loaded as, [`NO_SHARED`] before any load.
    pub chosen: [u8; SHARED_MAX],
    /// The stalks of a finished Farm's own mesh (`crate::farm_mesh`), `None` without the farm
    /// effect's record: then its graphic's model stands in.
    pub stalks: Option<crate::farm_mesh::Stalks>,
}

/// The most model files whose frame map depends on the load order (9 in the install).
pub const SHARED_MAX: usize = 16;
/// The most maps one shared file loads with, and graphics that load it.
pub const VARIANTS_MAX: usize = 4;
pub const LOADERS_MAX: usize = 8;
/// No shared file, or no variant chosen.
pub const NO_SHARED: u8 = u8::MAX;

/// A model file graphics load with different frame maps (`notes/rendering.md`, "When a file
/// gets its map"): the engine keeps the first load's, so the file's frames depend on which
/// graphic loads first. `variants` are the file as each distinct map makes it, the first the
/// one the graphics' animations name; `loaders` each graphic that loads it and its variant.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shared {
    pub variants: [u16; VARIANTS_MAX],
    pub variant_count: u8,
    pub loaders: [(u16, u8); LOADERS_MAX],
    pub loader_count: u8,
}

/// What [`each_tag`] calls for each tag point.
type Visit<'v> =
    dyn FnMut(&[u8; DEPTH_MAX], usize, &Model<'_>, &Rows, u32) -> Result<(), Error> + 'v;

/// The tag points of one model hierarchy, root first, each model's tags in order then its
/// children: calls `visit(path, depth, model, placed, tag)` with `placed` the model's frame-0
/// transformation under its parents' (`FUN_004d2f81`'s `local_9c`, from the identity).
fn each_tag(root: &Model<'_>, visit: &mut Visit<'_>) -> Result<(), Error> {
    const IDENTITY: Rows = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
    // A stack of (model, path, depth, parent's transformation): children pushed last first.
    let mut stack = [(*root, [0u8; DEPTH_MAX], 0usize, IDENTITY); crate::physical::PENDING_MAX];
    let mut count = 1usize;
    for _ in 0..crate::physical::PENDING_MAX * 4 {
        if count == 0 {
            return Ok(());
        }
        count -= 1;
        let (model, path, depth, parent) = stack[count];
        let placed = crate::physical::compose(&parent, &rows_of(&model.frame_transform(0)));
        for tag in 0..model.tag_count() {
            visit(&path, depth, &model, &placed, tag)?;
        }
        if model.children > 0 && depth == DEPTH_MAX {
            return Err(Error::Hierarchy);
        }
        for which in (0..model.children).rev() {
            if count == stack.len() {
                return Err(Error::Hierarchy);
            }
            let mut child_path = path;
            child_path[depth] = u8::try_from(which).map_err(|_| Error::Hierarchy)?;
            stack[count] = (model.child(which), child_path, depth + 1, placed);
            count += 1;
        }
    }
    assert!(count <= stack.len(), "a bounded walk");
    Err(Error::Hierarchy)
}

/// Describes a graphic whose base model is `base` and whose animations' models are `animations` (indices into `models`, the
/// base model's where an animation names none, [`NONE`] where there is no model), writing its
/// mounts to `mounts` from `first` (their index in the table's mounts); returns the graphic
/// and how many mounts it wrote (`FUN_004d2f81` over the animations in order).
pub fn describe(
    models: &[Model<'_>],
    base: u16,
    animations: [u16; ANIMATIONS],
    first: u32,
    mounts: &mut [Mount],
) -> Result<(Graphic, usize), Error> {
    let mut graphic = Graphic { base, animations, ..Graphic::default() };
    if base != NONE && usize::from(base) >= models.len() {
        return Err(Error::Model);
    }
    let mut written = 0usize;
    for (i, &at) in animations.iter().enumerate() {
        if at == NONE {
            continue;
        }
        let root = models.get(usize::from(at)).ok_or(Error::Model)?;
        if !crate::physical::fits(root) {
            return Err(Error::Hierarchy);
        }
        let start = written;
        each_tag(root, &mut |path, depth, model, placed, tag| {
            let name = model.tag_name(tag);
            if name.starts_with(b"weapon_mount") {
                let slot = mounts.get_mut(written).ok_or(Error::Mounts)?;
                let tag = u16::try_from(tag).map_err(|_| Error::Mounts)?;
                let depth = u8::try_from(depth).map_err(|_| Error::Hierarchy)?;
                *slot = Mount { path: *path, depth, tag };
                written += 1;
            }
            if name.starts_with(b"attack") {
                let point = apply(placed, model.tag_position(0, tag), true);
                if !point.iter().all(|v| v.is_finite()) {
                    return Err(Error::NotFinite);
                }
                graphic.attack = Some(point);
            }
            Ok(())
        })?;
        let count = written - start;
        if count > MOUNTS_PER_ANIMATION_MAX {
            return Err(Error::Mounts);
        }
        let at = first + u32::try_from(start).map_err(|_| Error::Mounts)?;
        graphic.mounts[i] = (at, u8::try_from(count).map_err(|_| Error::Mounts)?);
    }
    assert!(written <= mounts.len(), "within the output");
    assert!(graphic.mounts.iter().all(|m| usize::from(m.1) <= MOUNTS_PER_ANIMATION_MAX));
    Ok((graphic, written))
}

impl<'a> Table<'a> {
    /// Graphic `graphic`'s description, if the table has it.
    pub fn graphic(&self, graphic: i32) -> Option<&'a Graphic> {
        let found =
            u32::try_from(graphic).ok().and_then(|g| self.graphics.get(crate::map::index(g)));
        assert!(self.graphics.len() <= GRAPHIC_COUNT_MAX, "a bounded table");
        assert!(found.is_none_or(|g| {
            g.animations.iter().all(|m| *m == NONE || usize::from(*m) < self.models.len())
        }));
        found
    }

    /// A table with no order-dependent files.
    pub fn new(models: &'a [Model<'a>], graphics: &'a [Graphic], mounts: &'a [Mount]) -> Self {
        let table = Table {
            models,
            graphics,
            mounts,
            shared: &[],
            shared_of: &[],
            chosen: [NO_SHARED; SHARED_MAX],
            stalks: None,
        };
        assert!(table.shared.is_empty() && table.shared_of.is_empty(), "none shared");
        assert!(table.chosen.iter().all(|c| *c == NO_SHARED), "nothing chosen");
        table
    }

    /// The model at `at` as the loads so far made it: a shared file's chosen variant, else
    /// itself. Free of assertions: every model read asks it.
    pub fn resolve(&self, at: u16) -> u16 {
        let Some(&slot) = self.shared_of.get(usize::from(at)) else { return at };
        let Some(shared) = self.shared.get(usize::from(slot)) else { return at };
        let chosen = self.chosen.get(usize::from(slot)).copied().unwrap_or(NO_SHARED);
        shared
            .variants
            .get(usize::from(chosen))
            .copied()
            .filter(|_| chosen < shared.variant_count)
            .unwrap_or(at)
    }

    /// Graphic `graphic` loads its models (`LoadGraphicModels_004d29bc`, first reached from
    /// `UnitClassAddMediaReference_00627d0f` as a class's first unit is made, or from
    /// `EEUnitClass::SetGraphic_00627fed` for a class with units): every shared file it loads
    /// that no graphic loaded before takes the variant its map makes. Returns how many files
    /// it settled.
    pub fn record_load(&mut self, graphic: i32) -> u32 {
        let Ok(graphic) = u16::try_from(graphic) else { return 0 };
        let mut settled = 0u32;
        for (slot, shared) in self.shared.iter().enumerate().take(SHARED_MAX) {
            if self.chosen[slot] != NO_SHARED {
                continue;
            }
            let loaders = &shared.loaders[..usize::from(shared.loader_count).min(LOADERS_MAX)];
            if let Some(&(_, variant)) = loaders.iter().find(|(g, _)| *g == graphic) {
                self.chosen[slot] = variant;
                settled += 1;
            }
        }
        assert!(self.shared.len() <= SHARED_MAX, "a bounded list");
        assert!(settled as usize <= self.shared.len(), "a file once");
        settled
    }

    /// Whether graphic `graphic` loads a shared file.
    pub fn loads(&self, graphic: i32) -> bool {
        let Ok(graphic) = u16::try_from(graphic) else { return false };
        let found = self.shared.iter().take(SHARED_MAX).any(|s| {
            s.loaders[..usize::from(s.loader_count).min(LOADERS_MAX)].iter().any(|l| l.0 == graphic)
        });
        assert!(self.shared.len() <= SHARED_MAX, "a bounded list");
        found
    }

    /// A graphic was released: every shared file whose loaders `loaded` no longer holds is
    /// freed, so the next graphic to load it picks its variant again. Returns how many.
    pub fn release(&mut self, loaded: &dyn Fn(i32) -> bool) -> u32 {
        let mut freed = 0u32;
        for (slot, shared) in self.shared.iter().enumerate().take(SHARED_MAX) {
            if self.chosen[slot] == NO_SHARED {
                continue;
            }
            let loaders = &shared.loaders[..usize::from(shared.loader_count).min(LOADERS_MAX)];
            if !loaders.iter().any(|(g, _)| loaded(i32::from(*g))) {
                self.chosen[slot] = NO_SHARED;
                freed += 1;
            }
        }
        assert!(freed as usize <= self.shared.len(), "a file once");
        assert!(self.chosen.len() == SHARED_MAX, "a fixed record");
        freed
    }

    /// The model graphic `graphic` shows in animation `animation` (`+0x234 + 4·i`).
    pub fn model(&self, graphic: i32, animation: u8) -> Option<Model<'a>> {
        let at = self.graphic(graphic)?.animations.get(usize::from(animation)).copied()?;
        let model = (at != NONE).then(|| self.models[usize::from(self.resolve(at))]);
        assert!(at == NONE || model.is_some(), "an index into the models");
        model
    }

    /// The aim point at frame `frame` (`graphic+0x164`, `FUN_004d2f81` with the end frame of
    /// the graphic's animation 5, `graphic+0x39c`): the last tag whose name starts `attack`
    /// over the animations' models in order, each hierarchy root first, in a model with more
    /// than `frame` frames, its position at that frame put through the hierarchy's frame-0
    /// transformations. `None` when no such tag is met (the graphic's point stays 0).
    pub fn attack_at(&self, graphic: i32, frame: u32) -> Option<[f32; 3]> {
        let found = self.graphic(graphic)?;
        let mut point = None;
        for &at in &found.animations {
            if at == NONE {
                continue;
            }
            let root = self.models[usize::from(self.resolve(at))];
            let walked = each_tag(&root, &mut |_, _, model, placed, tag| {
                if model.tag_name(tag).starts_with(b"attack") && frame < model.frames {
                    point = Some(apply(placed, model.tag_position(frame, tag), true));
                }
                Ok(())
            });
            walked.ok()?;
        }
        assert!(point.is_none_or(|p: [f32; 3]| p.iter().all(|v| !v.is_nan())), "a point");
        assert!(found.animations.iter().all(|m| *m == NONE || usize::from(*m) < self.models.len()));
        point
    }

    /// How many weapon mounts graphic `graphic` has in animation `animation`.
    pub fn mount_count(&self, graphic: i32, animation: u8) -> u32 {
        let count = self
            .graphic(graphic)
            .and_then(|g| g.mounts.get(usize::from(animation)))
            .map_or(0, |m| u32::from(m.1));
        assert!(count as usize <= MOUNTS_PER_ANIMATION_MAX, "a bounded count");
        count
    }

    /// The position of mount `which` of graphic `graphic` in animation `animation` at `frame`,
    /// in the unit's own space (`FUN_004d4d8e`): the tag's position in that frame, put through
    /// the frame's transformation of its model, then of each parent up to the animation's
    /// model, each a point stored. `None` without the mount.
    pub fn mount(&self, graphic: i32, animation: u8, which: u32, frame: u32) -> Option<[f32; 3]> {
        self.mount_turned(graphic, animation, which, frame, None)
    }

    /// Mount `which` of graphic `graphic` in animation `animation`: the model path and tag.
    pub fn mount_entry(&self, graphic: i32, animation: u8, which: u32) -> Option<Mount> {
        let found = self.graphic(graphic)?;
        let (first, count) = *found.mounts.get(usize::from(animation))?;
        if which >= u32::from(count) {
            return None;
        }
        let mount = self.mounts.get(crate::map::index(first + which)).copied();
        assert!(mount.is_none_or(|m| usize::from(m.depth) <= DEPTH_MAX), "a bounded path");
        mount
    }

    /// Which turret of graphic `graphic` (`graphic+0x8`, in [`model::turret_parts`]' order)
    /// is the model mount `mount` of animation `animation` sits in (`FUN_004d2979`: the part
    /// whose model is the mount's): a part of the base model (`+0x26c`), so only where the
    /// animation shows the base model; `None` for a mount in no turret.
    pub fn turret_of(&self, graphic: i32, animation: u8, mount: &Mount) -> Option<u32> {
        let found = self.graphic(graphic)?;
        let shown = *found.animations.get(usize::from(animation))?;
        if shown == NONE || shown != found.base {
            return None;
        }
        let mut node = self.models[usize::from(shown)];
        let mut count = 0u32;
        for step in 0..usize::from(mount.depth) {
            count += u32::from(node.name.starts_with(model::TURRET_PREFIX));
            let next = u32::from(mount.path[step]);
            for earlier in 0..next {
                count += model::turret_parts(&node.child(earlier), &mut []);
            }
            node = node.child(next);
        }
        assert!(usize::from(mount.depth) <= DEPTH_MAX, "a bounded path");
        assert!(count as usize <= crate::turrets::PARTS_MAX, "a bounded count");
        node.name.starts_with(model::TURRET_PREFIX).then_some(count)
    }

    /// [`Table::mount`], with the tag's position first put through `turn` when given
    /// (`FUN_004d4f4b`'s turret transformation, before the models' frames).
    pub fn mount_turned(
        &self,
        graphic: i32,
        animation: u8,
        which: u32,
        frame: u32,
        turn: Option<&Rows>,
    ) -> Option<[f32; 3]> {
        let mount = &self.mount_entry(graphic, animation, which)?;
        let mut chain = [self.model(graphic, animation)?; DEPTH_MAX + 1];
        for step in 0..usize::from(mount.depth) {
            chain[step + 1] = chain[step].child(u32::from(mount.path[step]));
        }
        let own = chain[usize::from(mount.depth)];
        let frame = frame.min(own.frames - 1);
        let mut point = own.tag_position(frame, u32::from(mount.tag));
        if let Some(turn) = turn {
            point = apply(turn, point, true);
        }
        for model in chain[..=usize::from(mount.depth)].iter().rev() {
            let at = frame.min(model.frames - 1);
            point = apply(&rows_of(&model.frame_transform(at)), point, true);
        }
        assert!(usize::from(mount.depth) <= DEPTH_MAX, "a bounded path");
        assert!(point.iter().all(|v| !v.is_nan()), "a point");
        Some(point)
    }

    /// The turning mount `which` has in the unit's own space (`EETagPoint::GetTransformation`
    /// 004d4ff2): `turn` behind the frame's transformation of its model, then of each parent up
    /// to the animation's model. `None` without the mount.
    pub(crate) fn mount_rows(
        &self,
        graphic: i32,
        (animation, frame): (u8, u32),
        which: u32,
        turn: Rows,
    ) -> Option<Rows> {
        let mount = &self.mount_entry(graphic, animation, which)?;
        let mut chain = [self.model(graphic, animation)?; DEPTH_MAX + 1];
        for step in 0..usize::from(mount.depth) {
            chain[step + 1] = chain[step].child(u32::from(mount.path[step]));
        }
        let mut rows = turn;
        for model in chain[..=usize::from(mount.depth)].iter().rev() {
            let at = frame.min(model.frames - 1);
            rows = compose(&rows_of(&model.frame_transform(at)), &rows);
        }
        assert!(usize::from(mount.depth) <= DEPTH_MAX, "a bounded path");
        assert!(rows.iter().all(|v| !v.is_nan()), "a transformation");
        Some(rows)
    }

    /// A unit's physical model (`+0x130`), for graphic `graphic` in animation `animation` at
    /// `frame`, placed at `transform` and scaled by `scale`.
    pub fn body(
        &self,
        graphic: i32,
        (animation, frame): (u8, u32),
        transform: Rows,
        scale: f32,
    ) -> Option<Body<'a>> {
        let model = self.model(graphic, animation)?;
        let body = Body { transform, model, frame: frame.min(model.frames - 1), scale };
        assert!(body.frame < model.frames, "a frame of the model");
        assert!(!scale.is_nan(), "a scale");
        Some(body)
    }

    /// The physical model of a foundation still to begin: graphic `graphic`'s base model
    /// (`+0x26c`, which `EEComplexUnit::virtual_25` 005ed737 sets with `GEPhysicalModel::SetModel`
    /// for a unit laid unfinished) at the unit's own `frame` (`+0x178`), placed at `transform`
    /// and scaled by `scale`. `SetModel` (`lle` 10033e28) writes only the model, so the frame
    /// stays the one the unit's animation keeps (`Reset` 005ecd26 zeroes it at creation, and
    /// `GEPhysicalModel::Intersects` 10032efd reads the model's frame `frame` from it); a frame
    /// past the model's last is held at its last, as [`Table::body`] does **[port: the
    /// original reads past its frames]**. `None` when the graphic has no base model.
    pub fn base_body(
        &self,
        graphic: i32,
        frame: u32,
        transform: Rows,
        scale: f32,
    ) -> Option<Body<'a>> {
        let base = self.graphic(graphic)?.base;
        if base == NONE {
            return None;
        }
        let model = self.models[usize::from(self.resolve(base))];
        let body = Body { transform, model, frame: frame.min(model.frames - 1), scale };
        assert!(body.frame < model.frames, "a frame of the model");
        assert!(body.frame == frame || frame >= model.frames, "its own frame when it has it");
        Some(body)
    }
}

/// `SetOrientationYPR(yaw, pitch, roll)` (`lle` 100472d3) at `at`: the rows the engine writes
/// ([`rts_engine::transformation::set_orientation_ypr`]). The product of the two sines that the
/// first row's outer elements share is never stored (10047355 to 10047385), so a body tipped both
/// ways has its x axis from the unrounded product.
pub fn oriented(yaw: f32, pitch: f32, roll: f32, at: [f32; 3]) -> Rows {
    let mut rows = rts_engine::transformation::IDENTITY;
    rts_engine::transformation::set_orientation_ypr(&mut rows, yaw, pitch, roll);
    (rows[3], rows[7], rows[11]) = (at[0], at[1], at[2]);
    assert!(rows.iter().all(|v| v.is_finite()), "a finite orientation");
    assert!(rows[9].abs() <= 1.0, "a table value");
    rows
}

/// Whether two transformations hold the same three axes, compared as numbers: a file's identity
/// has zeros of the other sign from a turn to 0.
pub(crate) fn same_axes(rows: &Rows, matrix: &[f32; 16]) -> bool {
    const AXES: [usize; 9] = [0, 1, 2, 4, 5, 6, 8, 9, 10];
    #[allow(clippy::float_cmp, reason = "the very numbers")]
    let same = AXES.iter().all(|at| rows[*at] == matrix[*at]);
    assert!(!same || matrix[..3].iter().all(|v| v.is_finite()), "numbers");
    assert!(rows.iter().all(|v| v.is_finite()), "a transformation");
    same
}

/// The graphic's animation `unit` plays (`+0x260`, `dbgraphics`' numbering, which the table's
/// animations follow): its place in `crate::animation` through
/// [`crate::animation::GRAPHIC_INDEX`].
pub(crate) fn model_animation(unit: &Unit) -> u8 {
    let place = usize::from(unit.animation);
    assert!(place < crate::animation::GRAPHIC_INDEX.len(), "a place of the animations");
    let animation = crate::animation::GRAPHIC_INDEX[place];
    assert!(usize::from(animation) < ANIMATIONS, "an animation of the graphic");
    animation
}

/// The construction object a foundation of class `object` and footprint `tile_size` shows
/// (`FUN_0062c5c3`): the Airport's own (717) for the Airport (0x42), else by footprint 1x1
/// (310), 2x2 (306), 3x3 and 4x4 (307), and 360 (6x6) for any other.
pub fn construction_object(object: u16, tile_size: u32) -> u32 {
    const AIRPORT: u16 = 0x42;
    let construction = match (object, tile_size) {
        (AIRPORT, _) => 717,
        (_, 1) => 310,
        (_, 2) => 306,
        (_, 3 | 4) => 307,
        _ => 360,
    };
    assert!(construction >= 306, "a foundation object");
    assert!(construction <= 717, "a foundation object");
    construction
}

/// The pitch and roll in the transformation of a flier or an animal of the air or the sea
/// ([`crate::flight::shown_attitude`]); none of a sea animal a stop or a turn has levelled
/// ([`Unit::kept_yaw`]); `None` for every other class.
fn flown_attitude(unit: &Unit, class: &crate::classes::Class) -> Option<(f32, f32)> {
    let swims = crate::swimming::swims(class.unit_class);
    let flies = crate::physics::airborne(class.unit_class)
        || crate::physics::model(class.unit_class) == crate::physics::Model::Helicopter;
    assert!(!(swims && flies), "the sea or the air");
    if swims && unit.kept_yaw.is_some() {
        return Some((0.0, 0.0));
    }
    let shown = (swims || flies).then(|| crate::flight::shown_attitude(unit, class));
    assert!(shown.is_none_or(|(p, r)| p.is_finite() && r.is_finite()), "an attitude");
    shown
}

/// Whether a unit of `class` stands pitched and rolled with the ground: the class's own flags
/// (`+0x5f3`, `+0x5f4`) for what walks or rolls on it. A building, a wall, a tower or a gate
/// (unit classes 2, 0x18, 0x19 and 0x1d) is made level whatever its flags (0061e99b, 0061ed60),
/// as two anti-aircraft buildings have them; a flier, a ship and a sea animal hold their own
/// model's attitude.
pub fn leans(class: &crate::classes::Class) -> (bool, bool) {
    const LEVEL: [i32; 4] = [2, 0x18, 0x19, 0x1d];
    let stands = crate::physics::model(class.unit_class) == crate::physics::Model::Land
        && !crate::physics::airborne(class.unit_class)
        && !crate::submerged::submerged(class.unit_class)
        && !LEVEL.contains(&class.unit_class);
    let leans = if stands { class.tilts } else { (false, false) };
    assert!(!leans.0 || class.tilts.0, "pitched by its flag");
    assert!(!leans.1 || class.tilts.1, "rolled by its flag");
    leans
}

impl<'a> crate::world::World<'a> {
    /// Gives the world every graphic's models, once, before play.
    pub fn set_models(&mut self, table: &'a Table<'a>) {
        assert!(self.models.is_none(), "models are given once, before play");
        self.models = Some(*table);
        assert!(self.models.is_some());
    }

    /// The variant each shared model file was first loaded as ([`Table::chosen`]), all
    /// [`NO_SHARED`] without models: saved with the world.
    pub fn loaded_variants(&self) -> [u8; SHARED_MAX] {
        let chosen = self.models.map_or([NO_SHARED; SHARED_MAX], |t| t.chosen);
        assert!(chosen.len() == SHARED_MAX, "a fixed record");
        assert!(self.models.is_some() || chosen.iter().all(|c| *c == NO_SHARED), "none");
        chosen
    }

    /// Graphic `graphic` loads its models now ([`Table::record_load`]): a unit of a class
    /// showing it is made, or a class with units is given it.
    pub(crate) fn graphic_loaded(&mut self, graphic: i32) {
        if let Some(table) = self.models.as_mut() {
            table.record_load(graphic);
        }
        assert!(self.models.is_none_or(|t| t.chosen.len() == SHARED_MAX), "a bounded record");
    }

    /// Unit `unit`'s transformation (`+0x130`): its yaw's turn at its position, pitched and
    /// rolled with the ground for a land class that tilts ([`World::land_tilt`],
    /// `SetOrientationYPR(yaw, pitch, roll)` with each angle stored), by its flight for an
    /// aircraft or an air or sea animal, pitched by its hull's bob
    /// for a ship (`EEPMNaval::ApplyHullBob` 0054ecf5 rebuilds it as `SetOrientationYPR(yaw,
    /// pitch, 0)` after every naval physics action, `crate::hull`), level otherwise. So a ship's
    /// shots, aim point and body take the bob, as the original's `+0x130` does.
    ///
    /// Every step, stop and turn of a flier ends in `SetOrientationYPR(yaw, shown pitch, shown
    /// roll)` (`EEPMAirplane::UpdateMovement` 0054aa2b, `TurnTowardTarget` 0054ae53,
    /// `UpdateStop` 0054bc24, `EEPMHelicopter::UpdateMovement` 0054c19d, with the models' slots
    /// 22 and 23: [`crate::flight::shown_attitude`]). Nearly every aircraft's class has the
    /// tilting flags too, which its model's slots read for themselves: the ground under it
    /// plays no part once it has flown.
    pub(crate) fn placement(&self, unit: &Unit) -> Rows {
        let class = self.class_of(unit);
        let tilts = leans(class);
        let naval = crate::physics::model(class.unit_class) == crate::physics::Model::Naval;
        let mut rows = if let Some(rows) = unit.fallen_rows(class) {
            // A helicopter's crash turns the transformation it died with (`crate::crash`).
            rows
        } else if let Some((pitch, roll)) = crate::sinking::shown(unit, class) {
            // A sinking hull rolls as it tips (`EEPMNaval::UpdateSinking` 0054f49b).
            oriented(unit.yaw, pitch, roll, [unit.x, unit.y, unit.z])
        } else if let Some(rows) = unit.file_rows() {
            // The file's own, until a step, a stop or a turn writes it again.
            rows
        } else if let Some((pitch, roll)) = flown_attitude(unit, class) {
            oriented(unit.yaw, pitch, roll, [unit.x, unit.y, unit.z])
        } else if tilts.0 || tilts.1 {
            let (pitch, roll) = self.land_tilt(unit);
            oriented(unit.yaw, pitch, roll, [unit.x, unit.y, unit.z])
        } else if naval || unit.attitude.pitch != 0.0 && crate::death::tips(unit, class) {
            // A ship's bob, or a fallen building's tilt (0054bffc).
            oriented(unit.yaw, unit.attitude.pitch, 0.0, [unit.x, unit.y, unit.z])
        } else {
            crate::turrets::level(unit.yaw, (unit.x, unit.y))
        };
        rows[11] = unit.z;
        assert!(rows[11].is_finite(), "a height");
        assert!(rows[3] == unit.x && rows[7] == unit.y, "at the unit");
        rows
    }

    /// Unit `unit`'s transformation as a save holds it (`+0x130`, [`World::placement`]): what
    /// the tools compare with the original's own.
    pub fn transformation(&self, unit: &Unit) -> [f32; 12] {
        let rows = self.placement(unit);
        assert!(rows[3] == unit.x && rows[7] == unit.y, "at the unit");
        assert!(rows.iter().all(|v| v.is_finite()), "a transformation");
        rows
    }

    /// The pitch and roll a land unit's transformation holds: what its last step, stop or turn
    /// took from the ground ([`World::ground_tilt`]), or what a push or a facing's snap left
    /// ([`Unit::held_tilt`]); level for a class that does not tilt. A tilt without its class's
    /// flag, which only object to area gives, is never here but in the axes the unit stands by
    /// (`crate::file_axes`), which [`World::placement`] puts first.
    pub fn land_tilt(&self, unit: &Unit) -> (f32, f32) {
        let tilts = leans(self.class_of(unit));
        let tilt = unit.held_tilt.unwrap_or_else(|| self.ground_tilt(unit, tilts));
        assert!(tilts.0 || tilt.0 == 0.0, "no pitch without its flag");
        assert!(tilts.1 || tilt.1 == 0.0, "no roll without its flag");
        tilt
    }

    /// What `AlignToGround_005ee7d7` makes of the transformation `rows` at `at`: the yaw read
    /// back from its forward axis, and the pitch and roll for each flag of `tilts`, sampled
    /// along `rows`' own axes as they are, tilted (`TerrainTiltAngleAlongY_0051216a`,
    /// `FUN_00512257`), so nearer than 0.65 tiles; each stored.
    pub(crate) fn aligned(
        &self,
        rows: &Rows,
        at: (f32, f32),
        tilts: (bool, bool),
    ) -> (f32, f32, f32) {
        let yaw = crate::scalar::atan2(-rows[1], rows[5]);
        let point = [at.0, at.1, self.ground_under([at.0, at.1, rows[11]])];
        let (forward, right) = ([rows[1], rows[5], rows[9]], [rows[0], rows[4], rows[8]]);
        let pitch = if tilts.0 { self.climb_along(point, forward).store() } else { 0.0 };
        let roll = if tilts.1 { self.roll_along(point, right) } else { 0.0 };
        assert!(yaw.is_finite(), "a heading");
        assert!(pitch.abs().max(roll.abs()) <= crate::scalar::HALF_PI + 1.0e-5, "a tilt");
        (yaw, pitch, roll)
    }

    /// The pitch and roll `AlignToGround_005ee7d7` gives `unit`: for each flag of `tilts`, the
    /// slope along its facing (`TerrainTiltAngleAlongY_0051216a`, `World::climb`) or across it
    /// (`FUN_00512257`: the heights 0.65 tiles to its right and left, the same arc cosine),
    /// each stored; 0 without the flag. The movement samples along a fresh level transformation
    /// at the new point (`EEPMLand::UpdateMovement` 0054d9ea, `UpdateStop` 0054e07f,
    /// `TurnToFacing` 0054e227) and keeps the result in the unit's, so the tilt is a function of
    /// the point and the yaw, derived here when it is needed.
    pub(crate) fn ground_tilt(&self, unit: &Unit, tilts: (bool, bool)) -> (f32, f32) {
        self.ground_tilt_at((unit.x, unit.y), unit.yaw, tilts)
    }

    /// [`World::ground_tilt`] at `(x, y)` turned to `yaw`.
    pub(crate) fn ground_tilt_at(
        &self,
        (x, y): (f32, f32),
        yaw: f32,
        tilts: (bool, bool),
    ) -> (f32, f32) {
        let pitch = if tilts.0 { self.ground_climb((x, y), yaw) } else { 0.0 };
        let across = [crate::scalar::cos(yaw), crate::scalar::sin(yaw), 0.0];
        let point = [x, y, self.ground_under([x, y, 0.0])];
        let roll = if tilts.1 { self.roll_along(point, across) } else { 0.0 };
        assert!(pitch.abs() <= crate::scalar::HALF_PI + 1.0e-5, "a pitch");
        assert!(roll.abs() <= crate::scalar::HALF_PI + 1.0e-5, "a roll");
        (pitch, roll)
    }

    /// The roll at `point` across a transformation's own x axis `axis` (its entries as stored):
    /// the heights 0.65 times the axis to either side (`TerrainTiltAngleAlongX_00512257`),
    /// stored.
    fn roll_along(&self, point: [f32; 3], axis: [f32; 3]) -> f32 {
        /// `DAT_0082c560`, `-1/1.3`.
        const SLOPE_SCALE: f32 = f32::from_bits(0xbf44_ec4f);
        let (right, left) = self.ground_either_way(point, axis);
        let cosine = ((X87::load(right) - left) * SLOPE_SCALE).store();
        let roll = (rts_engine::trig::arc_cos(cosine) - crate::scalar::HALF_PI).store();
        assert!(roll.is_finite(), "a roll");
        roll
    }

    /// The graphic `unit` shows (unit slot 21, `vtable+0x54`): its stats' (`stats+0x68`), or
    /// while its foundation is still to begin (`+0x345`, a foundation not [`Unit::begun`]) the
    /// construction graphic (`SetFoundation` 005ecd26, `FUN_0062c5c3`): the owner's stats of the
    /// construction object for its footprint, [`construction_object`]. The second answer is
    /// whether it is the construction graphic, whose base model is the physical model.
    ///
    /// A unit deleted, but named by a goal still, shows its class's own graphic (its deletion,
    /// `EEComplexUnit::Invalidate` 005e91c3, clears `+0x345`), and only while some unit's class
    /// holds it ([`World::graphic_held`]): the last such unit's deletion releases the graphic, and
    /// with it the base model (`+0x26c`) and every animation's models and mounts
    /// (`ReleaseUnitGraphicsMedia_004d343b`), which leaves `None` here.
    pub(crate) fn graphic_of(&self, unit: &Unit) -> Option<(Table<'a>, i32, bool)> {
        let table = self.models?;
        let class = self.class_of(unit);
        let construction = unit.foundation && !unit.begun && !unit.deleted;
        let graphic = if construction {
            let object = construction_object(unit.class, class.tile_size);
            let object = u16::try_from(object).ok()?;
            if usize::from(object) >= self.rules.classes.len() {
                return None;
            }
            self.kind(unit.owner, object).graphic
        } else {
            class.graphic
        };
        table.graphic(graphic)?;
        if unit.deleted && !self.graphic_held(graphic) {
            return None;
        }
        assert!(!construction || unit.foundation, "a foundation");
        assert!(table.graphic(graphic).is_some(), "a described graphic");
        Some((table, graphic, construction))
    }

    /// The object whose graphic `unit` shows (as [`World::graphic_of`] picks it): its own
    /// class, or while its foundation is still to begin, the construction object for its
    /// footprint ([`construction_object`]); the view draws that object's graphic for its owner.
    pub fn shown_object(&self, unit: &Unit) -> u16 {
        let object = if unit.foundation && !unit.begun {
            let size = self.class_of(unit).tile_size;
            u16::try_from(construction_object(unit.class, size)).expect("objects below 718")
        } else {
            unit.class
        };
        assert!(object == unit.class || unit.foundation, "only a foundation shows another's");
        assert!(object == unit.class || !unit.begun, "only while it waits");
        object
    }

    /// `GetAimPoint_00633413` for `unit` with the models: the aim point of its graphic
    /// ([`World::graphic_of`]) times the unit's scale (`+0x174`), each stored, its height then
    /// times its hit points over its maximum (`fild`, `fidiv`, the product stored) while it is
    /// not finished (`+0x340` clear, [`Unit::foundation`]), put through the unit's
    /// transformation; without a base model, its tile's centre at the tile's lowest corner.
    /// A Farm's scale is its tile size ([`World::farm_body_scale`]). `None` without the
    /// models.
    pub(crate) fn modelled_aim_point(&self, unit: &Unit) -> Option<[f32; 3]> {
        let table = self.models?;
        let class = self.class_of(unit);
        let scale = self.farm_body_scale(unit).unwrap_or(unit.scale);
        let modelled = self
            .graphic_of(unit)
            .and_then(|(_, graphic, _)| table.graphic(graphic))
            .filter(|g| g.base != NONE);
        let point = if let Some(graphic) = modelled {
            let attack = graphic.attack.unwrap_or([0.0; 3]);
            let mut scaled = attack.map(|v| (X87::load(v) * scale).store());
            if unit.foundation {
                let share = X87::load_double(f64::from(unit.hit_points))
                    / X87::load_double(f64::from(class.hit_points));
                scaled[2] = (X87::load(scaled[2]) * share).store();
            }
            apply(&self.placement(unit), scaled, true)
        } else {
            // A deleted unit is on no tile's list, but keeps its tile (`+0x1c`, `+0x20`) and its
            // tile's record (`+0x14`): its deletion clears neither (0055f947, 00559db2, 005e91c3).
            let (x, y) = if unit.deleted {
                self.anchor(unit)
            } else {
                let tile = self.hot[crate::map::index(self.index_of(unit.id)?)].tile;
                (tile % 512, tile / 512)
            };
            #[allow(clippy::cast_precision_loss, reason = "fild of a tile")]
            let centre = ((x as f32 + 0.5), (y as f32 + 0.5));
            [centre.0, centre.1, self.map.lowest(x, y)]
        };
        assert!(point.iter().all(|v| !v.is_nan()), "a point");
        assert!(scale.is_finite(), "a scale");
        Some(point)
    }

    /// How the turret `unit`'s weapon mount sits in is turned (`SetOrientationYPR` of its angle
    /// in the unit's `+0x204`); `None` for a unit with no turrets, or a mount in none of them.
    fn mount_turn(&self, unit: &Unit) -> Option<Rows> {
        if self.turrets_of(unit).is_empty() {
            return None;
        }
        let (table, graphic, _) = self.graphic_of(unit)?;
        let animation = model_animation(unit);
        let mount = table.mount_entry(graphic, animation, u32::from(unit.weapon_mount))?;
        let turret = table.turret_of(graphic, animation, &mount)?;
        let angle = *unit.turret_angles.get(crate::map::index(turret))?;
        assert!(angle.is_finite(), "a turret's angle");
        assert!(crate::map::index(turret) < crate::turrets::PARTS_MAX, "a turret part");
        Some(oriented(angle, 0.0, 0.0, [0.0; 3]))
    }

    /// Where a projectile from `unit` appears (`LaunchProjectile_0062028b`): the weapon mount
    /// `+0x2e8` of its animation at its frame (`(0, 0, 0.5)` without one), times its stats'
    /// scale, each stored, through its transformation as a point. A mount in a turret turns
    /// with it first (`LaunchProjectileUnitFromTurret_00623a53`). `None` without the models.
    pub fn muzzle(&self, unit: &Unit) -> Option<[f32; 3]> {
        self.muzzle_at(unit, u32::from(unit.frame), self.mount_turn(unit).as_ref())
    }

    /// The launch point the range tests ask for (`GetWeaponLaunchPoint_00630a9e`): the mount at
    /// the frame the attack releases its shot (graphic `+0x3f8`), whatever frame the unit
    /// shows, and with no turret's turning. An attack that names no sound has no such frame
    /// (the original reads before the table): the unit's own then **[port]**.
    pub(crate) fn weapon_launch_point(&self, unit: &Unit) -> Option<[f32; 3]> {
        let attack = usize::from(crate::animation::ATTACK);
        let release = self.class_of(unit).animations[attack].release_frame;
        let frame = if release == u32::MAX { u32::from(unit.frame) } else { release };
        self.muzzle_at(unit, frame, None)
    }

    /// The transformation a projectile from a turret leaves with
    /// (`LaunchProjectileUnitFromTurret_00623a53`): the unit's, after the mount's
    /// ([`Table::mount_rows`]) with the turret's turning, at the muzzle. The shot faces where the
    /// barrel does, not its target. `None` when no turret holds the mount.
    pub(crate) fn turret_rows(&self, unit: &Unit) -> Option<Rows> {
        let turn = self.mount_turn(unit)?;
        let (table, graphic, _) = self.graphic_of(unit)?;
        let shown = (model_animation(unit), u32::from(unit.frame));
        let own = table.mount_rows(graphic, shown, u32::from(unit.weapon_mount), turn)?;
        let mut rows = compose(&self.placement(unit), &own);
        let muzzle = self.muzzle(unit)?;
        (rows[3], rows[7], rows[11]) = (muzzle[0], muzzle[1], muzzle[2]);
        assert!(rows.iter().all(|v| v.is_finite()), "a launch");
        assert!(!self.turrets_of(unit).is_empty(), "from a turret");
        Some(rows)
    }

    /// `unit`'s weapon mount at `frame`, its turret turned by `turn`, as a point of the map.
    fn muzzle_at(&self, unit: &Unit, frame: u32, turn: Option<&Rows>) -> Option<[f32; 3]> {
        self.models?;
        let class = self.class_of(unit);
        let mounted = self.graphic_of(unit).and_then(|(table, graphic, _)| {
            let which = u32::from(unit.weapon_mount);
            table.mount_turned(graphic, model_animation(unit), which, frame, turn)
        });
        let local = mounted.unwrap_or([0.0, 0.0, 0.5]);
        let scaled = local.map(|v| (X87::load(class.model_scale) * v).store());
        let point = apply(&self.placement(unit), scaled, true);
        assert!(point.iter().all(|v| v.is_finite()), "a muzzle");
        assert!(local.iter().all(|v| v.is_finite()), "a mount");
        Some(point)
    }

    /// Where `unit`'s last shot left, for the view's muzzle flash (`EEE2DMuzzleFlash::Initialize`
    /// 004dd7a5 places it at the mount `+0x2e8` as the attack starts): [`World::muzzle`] at the
    /// mount before the one [`World::next_mount`] moved it on to. Reads only.
    pub fn fired_muzzle(&self, unit: &Unit) -> Option<[f32; 3]> {
        let count = self.mount_count(unit);
        let mut fired = *unit;
        if count > 0 {
            let before = (u32::from(unit.weapon_mount) + count - 1) % count;
            fired.weapon_mount = u8::try_from(before).expect("fewer mounts than a byte holds");
        }
        assert!(count == 0 || u32::from(fired.weapon_mount) < count, "a mount of the animation");
        assert_eq!(fired.id, unit.id, "the same unit");
        self.muzzle(&fired)
    }

    /// A Farm's body scale (`+0x174`) as `EEComplexUnit::SetModel_005f010d` sets it:
    /// the class's tile size (`class+0x58c`, `fild`), with the farm effect's procedural mesh as
    /// its physical model. Its one caller is the 3D farm effect's update (`EEE3DFarm::Update`
    /// 004e76be, effect kind 0x29), which every Farm's effect, a site's too (004e7782 skips only
    /// the stalks), runs on the game's update (it advances by the step's milliseconds, `DAT_00919774+0x98`; effects are saved
    /// with the game, `EEEffect::Save` 004f97bc). The port derives it where the aim point reads
    /// it rather than storing it, and the hit test strikes the mesh itself, whose stalks sway
    /// (`crate::farm_mesh`). `None` for any other unit, and for a Farm whose file listed no effect
    /// for it (`crate::farm_effects`), which keeps its own scale.
    pub(crate) fn farm_body_scale(&self, unit: &Unit) -> Option<f32> {
        if unit.class != crate::units::FARM || unit.stalks.bare {
            return None;
        }
        let size = self.class_of(unit).tile_size;
        assert!(size <= crate::map::SIDE_MAX, "a footprint within a map");
        #[allow(clippy::cast_precision_loss, reason = "fild of a small footprint")]
        let scale = size as f32;
        assert!(scale >= 0.0, "a size");
        Some(scale)
    }

    /// The weapon mounts `unit`'s animation has (the count `+0x2e8` cycles through).
    pub(crate) fn mount_count(&self, unit: &Unit) -> u32 {
        let count = self
            .graphic_of(unit)
            .map_or(0, |(table, graphic, _)| table.mount_count(graphic, model_animation(unit)));
        assert!(count as usize <= MOUNTS_PER_ANIMATION_MAX, "a bounded count");
        count
    }

    /// After unit `index` fires (`UnitFireWeaponOnce_0061e11c`'s end): its weapon mount moves
    /// on to the next of its animation's, wrapping; 0 with none.
    pub(crate) fn next_mount(&mut self, index: u32) {
        assert!(crate::map::index(index) < self.units.len(), "a unit slot");
        let unit = self.units[crate::map::index(index)];
        let count = self.mount_count(&unit);
        let next = if count == 0 { 0 } else { (u32::from(unit.weapon_mount) + 1) % count };
        let next = u8::try_from(next).expect("fewer mounts than a byte holds");
        self.units[crate::map::index(index)].weapon_mount = next;
        assert!(count == 0 || u32::from(next) < count, "a mount of the animation");
    }

    /// `unit`'s physical model (`+0x130`): its animation's model at its frame, or for a
    /// foundation still to begin the construction graphic's base model at the unit's own frame
    /// ([`Table::base_body`]: `virtual_25` 005ed737 sets the model and leaves the frame),
    /// placed and scaled by the body's own scale (`+0x174`, [`Unit::scale`]). `None` without
    /// the models or the model.
    pub fn body_of(&self, unit: &Unit) -> Option<Body<'a>> {
        let (table, graphic, construction) = self.graphic_of(unit)?;
        let placed = self.placement(unit);
        let body = if construction {
            table.base_body(graphic, u32::from(unit.frame), placed, unit.scale)
        } else {
            let shown = (model_animation(unit), u32::from(unit.frame));
            // The model it was made with, where the class's changed in that tick.
            let graphic = if unit.made_graphic > 0 { unit.made_graphic } else { graphic };
            table.body(graphic, shown, placed, unit.scale)
        };
        assert!(body.is_none_or(|b| b.scale.to_bits() == unit.scale.to_bits()), "its own scale");
        assert!(body.is_none_or(|b| b.frame < b.model.frames), "a frame of the model");
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A body tipped both ways: the first row's outer elements are summed from the unstored
    /// product of the two sines (100472d3, 10047358 to 10047385), so each is the sum of double
    /// products rounded once. Over a spread of attitudes the row must equal that, and rounding
    /// the product first, as the port did, must be seen to give another number somewhere.
    #[test]
    fn a_body_tipped_both_ways_keeps_the_product_of_its_sines_unrounded() {
        use crate::scalar::{cos, sin};
        let mut apart = 0;
        for k in 1..200u16 {
            let k = f32::from(k);
            let (yaw, pitch, roll) = (k * 0.031, k * 0.0017, k * -0.0013);
            let [cy, sy, cp, sp, cr, sr] =
                [cos(yaw), sin(yaw), cos(pitch), sin(pitch), cos(roll), sin(roll)].map(f64::from);
            #[allow(clippy::cast_possible_truncation, reason = "stored as f32, as the original")]
            let stored = |v: f64| v as f32;
            let rows = oriented(yaw, pitch, roll, [1.0, 2.0, 3.0]);
            assert_eq!(rows[0], stored(sp * sy * sr + cr * cy), "at {yaw}");
            assert_eq!(rows[2], stored(sp * sy * cr - sr * cy), "at {yaw}");
            assert_eq!(rows[4], stored(f64::from(stored(-sp * cy)) * sr + cr * sy), "at {yaw}");
            assert_eq!((rows[1], rows[9]), (stored(-cp * sy), stored(sp)));
            assert_eq!((rows[3], rows[7], rows[11]), (1.0, 2.0, 3.0), "at its place");
            let early = f64::from(stored(sp * sy));
            let old = (stored(early * sr + cr * cy), stored(early * cr - sr * cy));
            apart += u32::from(old != (rows[0], rows[2]));
        }
        assert!(apart > 0, "the order of rounding shows");
    }

    /// A shared file (model 3, its variants 3 and 7) loaded by graphics 40 (variant 0) and
    /// 287 (variant 1): before any load the graphics' model stands; the first graphic to
    /// load settles the variant and a later one changes nothing; other models resolve to
    /// themselves; a graphic that loads no shared file settles nothing.
    #[test]
    fn the_first_graphic_to_load_a_shared_file_settles_it() {
        let shared = [Shared {
            variants: [3, 7, 0, 0],
            variant_count: 2,
            loaders: [(40, 0), (287, 1), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0)],
            loader_count: 2,
        }];
        let shared_of = [NO_SHARED, NO_SHARED, NO_SHARED, 0, NO_SHARED, NO_SHARED, NO_SHARED];
        let mut table = Table::new(&[], &[], &[]);
        (table.shared, table.shared_of) = (&shared, &shared_of);
        assert_eq!(table.resolve(3), 3, "none loaded yet: the table's own");
        assert_eq!(table.record_load(12), 0, "a graphic with no shared file");
        assert_eq!(table.record_load(287), 1, "the Stinger first");
        assert_eq!(table.resolve(3), 7, "its variant");
        assert_eq!(table.record_load(40), 0, "settled already");
        assert_eq!(table.resolve(3), 7);
        assert_eq!((table.resolve(2), table.resolve(9)), (2, 9), "other models as they are");
    }

    /// A file stays while any of its loaders is loaded, and is freed when none is, so the next
    /// graphic to load it picks again (`GEModel::Dereference` 10031758 removing it).
    #[test]
    fn a_file_freed_by_its_last_graphic_is_picked_again() {
        let shared = [Shared {
            variants: [3, 7, 0, 0],
            variant_count: 2,
            loaders: [(40, 0), (287, 1), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0)],
            loader_count: 2,
        }];
        let shared_of = [NO_SHARED, NO_SHARED, NO_SHARED, 0];
        let mut table = Table::new(&[], &[], &[]);
        (table.shared, table.shared_of) = (&shared, &shared_of);
        assert!(table.loads(287) && !table.loads(12), "the file's loaders only");
        table.record_load(287);
        assert_eq!(table.release(&|g| g == 40), 0, "the Bazooka still holds it");
        assert_eq!(table.resolve(3), 7, "kept");
        assert_eq!(table.release(&|_| false), 1, "nothing holds it");
        assert_eq!(table.resolve(3), 3, "free again");
        table.record_load(40);
        assert_eq!(table.resolve(3), 3, "the next load's variant");
    }

    /// Level, the orientation is the turn the turrets use; pitched, its forward column is
    /// the flier's forward step's.
    #[test]
    fn the_orientation_matches_the_level_turn() {
        for k in 0..64u16 {
            let yaw = f32::from(k) * 0.1 - 3.1;
            let rows = oriented(yaw, 0.0, 0.0, [1.0, 2.0, 3.0]);
            let level = crate::turrets::level(yaw, (1.0, 2.0));
            for i in [0, 1, 4, 5] {
                assert_eq!(rows[i].to_bits() & 0x7fff_ffff, level[i].to_bits() & 0x7fff_ffff);
            }
            assert_eq!(rows[11], 3.0);
            let pitched = oriented(yaw, 0.4, 0.0, [0.0; 3]);
            let forward = apply(&pitched, [0.0, 1.0, 0.0], false);
            assert_eq!(forward[2], crate::scalar::sin(0.4));
        }
    }

    /// The construction objects by footprint, the Airport's its own (`FUN_0062c5c3`; the
    /// user's dbobjects names them Foundation 1x1, 2x2, 3x3, 6x6 and Airport).
    #[test]
    fn a_foundation_shows_its_footprints_construction_object() {
        assert_eq!(construction_object(0x42, 4), 717);
        assert_eq!(construction_object(1, 1), 310);
        assert_eq!(construction_object(1, 2), 306);
        assert_eq!(construction_object(1, 3), 307);
        assert_eq!(construction_object(1, 4), 307);
        assert_eq!(construction_object(1, 6), 360);
        assert_eq!(construction_object(1, 0), 360);
    }

    /// A flier's transformation holds the pitch and roll it shows in flight (the end of 0054aa2b
    /// and of 0054c19d), not the ground's tilt beneath it, whose flags its class carries too.
    #[test]
    fn a_flier_is_placed_at_the_attitude_it_shows() {
        let mut fixture = crate::world::tests::Fixture::new();
        for (class, unit_class) in [(1, 3), (2, 7)] {
            fixture.classes[class].unit_class = unit_class;
            fixture.classes[class].tilts = (true, true);
            fixture.classes[class].flight.tilts_pitch = true;
            fixture.classes[class].flight.tilts_roll = true;
            fixture.classes[class].flight.bank = 0.8;
            fixture.classes[class].maximum_velocity = 4.0;
            fixture.classes[class].maximum_angular_velocity = 1.0;
        }
        let mut world = fixture.world(1);
        for class in [1, 2] {
            let id = world.spawn(1, class, 8.5, 8.5, None).unwrap();
            let index = world.index_of(id).unwrap();
            let unit = world.unit_mut(index);
            (unit.yaw, unit.z, unit.speed, unit.yaw_rate) = (0.4, 5.0, 2.0, 0.6);
            (unit.attitude.pitch, unit.action) = (-0.3, 1006);
            let unit = world.units()[crate::map::index(index)];
            let (pitch, roll) = crate::flight::shown_attitude(&unit, world.class_of(&unit));
            assert!(pitch < 0.0 && roll > 0.0, "diving and banked: {pitch} {roll}");
            let rows = world.placement(&unit);
            assert_eq!(rows, oriented(0.4, pitch, roll, [8.5, 8.5, 5.0]), "class {class}");
            assert!(rows[9] < 0.0, "a bomb's course starts downward");
        }
    }

    /// On ground rising half a tile per tile along y (30° over the ±0.65 samples), a unit facing
    /// up the slope is pitched by its climb and not rolled; turned to face -x it is rolled by
    /// the same angle (its right, +y, is the higher side) and not pitched; without the flags
    /// it stays level.
    #[test]
    fn the_ground_tilts_a_tilting_class() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].tilts = (true, true);
        let mut world = fixture.world(3);
        let row = world.map().side() + 1;
        for at in 0..row * row {
            #[allow(clippy::cast_precision_loss, reason = "a small map")]
            let height = (at / row) as f32 * 0.5;
            assert!(world.map_mut().restore_height(at, height));
        }
        let id = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let index = u32::try_from(world.units().iter().position(|u| u.id == id).unwrap()).unwrap();
        let up = world.units()[index as usize];
        let (pitch, roll) = world.ground_tilt(&up, (true, true));
        assert!((pitch - core::f32::consts::PI / 6.0).abs() < 1.0e-3, "30 degrees: {pitch}");
        assert!(roll.abs() < 1.0e-3, "level across: {roll}");
        world.unit_mut(index).yaw = core::f32::consts::FRAC_PI_2;
        let across = world.units()[index as usize];
        let (pitch, roll) = world.ground_tilt(&across, (true, true));
        assert!(pitch.abs() < 1.0e-3, "level along: {pitch}");
        assert!((roll - core::f32::consts::PI / 6.0).abs() < 1.0e-3, "rolled: {roll}");
        let rows = world.placement(&across);
        let level = crate::turrets::level(across.yaw, (across.x, across.y));
        assert!(rows[8] != level[8], "the tilted matrix differs");
        assert_eq!(world.ground_tilt(&across, (false, false)), (0.0, 0.0));
    }

    /// A tilted unit's side axis can pass 1 by a rounding, as one of a saved game's did
    /// (1.0000001): the rows made of yaws, pitches and rolls near level include some that do,
    /// none past [`AXIS_MAX`], and the ground under each still gives it a tilt.
    #[test]
    fn a_tilted_axis_past_one_by_a_rounding_still_samples_the_ground() {
        let mut fixture = crate::world::tests::Fixture::new();
        let world = fixture.world(5);
        let mut past = 0u32;
        for step in 0u16..20_000 {
            let small = f32::from(step) * 1.0e-6;
            let rows = oriented(small, 0.9, small * 0.7, [8.5, 8.5, 0.0]);
            assert!(rows[0].abs() <= AXIS_MAX, "{small}: {}", rows[0]);
            if rows[0].abs() > 1.0 {
                past += 1;
                let (_, pitch, roll) = world.aligned(&rows, (8.5, 8.5), (true, true));
                assert!(pitch.abs() < 1.0e-3 && roll.abs() < 1.0e-3, "level ground");
            }
        }
        assert!(past > 0, "some pass 1");
    }

    /// An axis a rounding step longer than 1, as a tilted unit's composed matrix can hold
    /// (-1.0000001 in Operation 'Sea Lion', a pushed unit), gives the tilt that the exact axis
    /// gives, and no panic.
    #[test]
    fn an_axis_a_rounding_step_past_one_still_tilts() {
        let mut fixture = crate::world::tests::Fixture::new();
        let world = fixture.world(3);
        let past = -f32::from_bits(1.0f32.to_bits() + 1);
        assert!(past < -1.0, "past one");
        let mut rows = crate::turrets::level(0.0, (5.5, 5.5));
        let exact = world.aligned(&rows, (5.5, 5.5), (true, true));
        (rows[0], rows[5]) = (past, -past);
        let rounded = world.aligned(&rows, (5.5, 5.5), (true, true));
        assert!((rounded.0 - exact.0).abs() < 1.0e-5, "the heading");
        assert!((rounded.1 - exact.1).abs() < 1.0e-5, "the pitch");
        assert!((rounded.2 - exact.2).abs() < 1.0e-5, "the roll");
    }

    /// A building levelling the ground beside a standing gun leaves the gun's tilt as it was
    /// (0061d80b writes the mesh alone); its next step takes the new ground's.
    #[test]
    fn levelled_ground_waits_for_a_step() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].tilts = (true, true);
        fixture.classes[2].unit_class = 2;
        fixture.classes[2].tile_size = 2;
        #[allow(clippy::cast_precision_loss, reason = "small vertex indices")]
        fixture.shape(|_, y| y as f32 * 0.5);
        let mut world = fixture.world(3);
        let gun = world.spawn(1, 1, 4.7, 5.5, None).unwrap();
        let before = world.land_tilt(world.unit(gun).unwrap());
        world.spawn(1, 2, 6.0, 5.0, None).unwrap();
        let standing = *world.unit(gun).unwrap();
        let ground = world.ground_tilt(&standing, (true, true));
        assert_ne!(ground, before, "the ground beside it was levelled");
        assert_eq!(world.land_tilt(&standing), before, "it stands as it did");
        let index = world.index_of(gun).unwrap();
        world.relocate(index, standing.x, standing.y);
        assert_eq!(world.land_tilt(world.unit(gun).unwrap()), ground, "until it steps");
    }

    /// Nature's first unit has id 0, and keeps its tilt too when a building levels the ground
    /// beside it: a game parted from NeoEE when an arrow missed such a walrus, tilted anew.
    #[test]
    fn the_unit_of_id_0_waits_for_a_step_too() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].tilts = (true, true);
        fixture.classes[2].unit_class = 2;
        fixture.classes[2].tile_size = 2;
        #[allow(clippy::cast_precision_loss, reason = "small vertex indices")]
        fixture.shape(|_, y| y as f32 * 0.5);
        let mut world = fixture.world(3);
        let animal = world.spawn(0, 1, 4.7, 5.5, None).unwrap();
        assert_eq!(animal, 0, "nature's first unit");
        let before = world.land_tilt(world.unit(animal).unwrap());
        world.spawn(1, 2, 6.0, 5.0, None).unwrap();
        let standing = *world.unit(animal).unwrap();
        let ground = world.ground_tilt(&standing, (true, true));
        assert_ne!(ground, before, "the ground beside it was levelled");
        assert_eq!(world.land_tilt(&standing), before, "it stands as it did");
    }

    /// A unit moved off a footprint keeps the tilt it stood with (0055b4ad and 004ad368 write
    /// the position alone); one set down afresh takes the ground's, and a trigger's facing at
    /// once takes the ground's along it.
    #[test]
    fn a_unit_moved_aside_keeps_its_tilt() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].tilts = (true, true);
        #[allow(clippy::cast_precision_loss, reason = "small vertex indices")]
        fixture.shape(|_, y| if y > 5 { (y - 5) as f32 * 0.5 } else { 0.0 });
        let mut world = fixture.world(3);
        let gun = world.spawn(1, 1, 5.5, 3.5, None).unwrap();
        let index = world.index_of(gun).unwrap();
        assert_eq!(world.land_tilt(world.unit(gun).unwrap()), (0.0, 0.0), "on flat ground");
        world.put_at(index, (5.5, 7.5), None);
        assert_eq!(world.land_tilt(world.unit(gun).unwrap()), (0.0, 0.0), "as it stood");
        world.set_down_at(index, (5.5, 7.5));
        let down = *world.unit(gun).unwrap();
        let ground = world.ground_tilt(&down, (true, true));
        assert!(ground.0.abs() > 0.1, "on the slope: {ground:?}");
        assert_eq!(world.land_tilt(&down), ground, "set down with the ground");
        world.put_at(index, (5.5, 3.5), None);
        assert_eq!(world.land_tilt(world.unit(gun).unwrap()), ground, "tilted on flat ground");
        assert!(world.face(gun, 0.0), "it turns");
        assert_eq!(world.land_tilt(world.unit(gun).unwrap()), (0.0, 0.0), "aligned again");
    }

    /// An aircraft's transformation is its flight's, whatever slope lies under it, though its
    /// class has the tilting flags (0054aa2b, 0054c19d): an airplane diving is pitched by its
    /// dive, and flying level it is level, over ground that would tilt a gun by 30°.
    #[test]
    fn the_ground_tilts_neither_an_aircraft_nor_a_building() {
        let mut fixture = crate::world::tests::Fixture::new();
        fixture.classes[1].tilts = (true, true);
        fixture.classes[2].tilts = (true, true);
        fixture.classes[2].unit_class = 3;
        fixture.classes[3].tilts = (true, true);
        fixture.classes[3].unit_class = 2;
        #[allow(clippy::cast_precision_loss, reason = "small vertex indices")]
        fixture.shape(|_, y| y as f32 * 0.5);
        let mut world = fixture.world(3);
        let gun = world.spawn(1, 1, 5.5, 5.5, None).unwrap();
        let plane = world.spawn(1, 2, 7.5, 5.5, None).unwrap();
        let tower = world.spawn(1, 3, 8.5, 3.5, None).unwrap();
        let mut plane = *world.unit(plane).unwrap();
        let up = |unit: &Unit| world.placement(unit)[9];
        assert!(up(world.unit(gun).unwrap()) > 0.4, "the gun leans back on the slope");
        assert_eq!(up(world.unit(tower).unwrap()), 0.0, "a building is made level (0061e99b)");
        plane.attitude.pitch = 0.0;
        assert!(up(&plane).abs() < 1.0e-5, "a level flight");
        plane.attitude.pitch = -0.5;
        assert!((up(&plane) + 0.5f32.sin()).abs() < 1.0e-3, "its own dive");
    }

    /// `SetModel_005f010d` for a Farm, finished or not (004e7782 to 004e78dd): its body scale is
    /// its class's tile size as a float; any other class keeps its own.
    #[test]
    fn a_farm_takes_its_tile_size() {
        let mut fixture = crate::world::tests::Fixture::new();
        while fixture.classes.len() <= usize::from(crate::units::FARM) {
            fixture.classes.push(fixture.classes[1]);
        }
        fixture.classes[usize::from(crate::units::FARM)].tile_size = 3;
        let mut world = fixture.world(3);
        let farm = world.spawn(1, crate::units::FARM, 5.5, 5.5, None).unwrap();
        let other = world.spawn(1, 1, 8.5, 5.5, None).unwrap();
        let finished = *world.unit(farm).unwrap();
        assert_eq!(world.farm_body_scale(&finished), Some(3.0), "the tile size");
        assert_eq!(world.farm_body_scale(world.unit(other).unwrap()), None, "not a Farm");
        let site = Unit { foundation: true, ..finished };
        assert_eq!(world.farm_body_scale(&site), Some(3.0), "a site's effect sets it too");
    }
}
