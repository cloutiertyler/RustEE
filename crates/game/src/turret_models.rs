//! A graphic's turrets from its base model (`crate::turrets`): the edge reads each graphic's
//! model and hands the bytes over, and this finds the turret parts (`model::turret_parts`, as
//! `EEGraphicObject::CollectParts` gathers them) and gives them to the graphic in the table.

use crate::turrets::{TURRETS_MAX, Table, Turret};

/// Why a graphic's turrets could not be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The model file does not parse.
    Model(model::Error),
    /// The table refused the turrets.
    Table(crate::turrets::Error),
}

/// Reads the base model `bytes` of `graphic` (a `dbgraphics` position) and gives the graphic
/// its turrets in `table`. Returns how many it has; a model without turrets adds nothing.
pub fn add(table: &mut Table, graphic: u32, bytes: &[u8]) -> Result<u32, Error> {
    let (root, _) = model::Model::parse(bytes).map_err(Error::Model)?;
    let mut parts = [model::TurretPart::default(); TURRETS_MAX + 1];
    let count = model::turret_parts(&root, &mut parts);
    if count == 0 {
        return Ok(0);
    }
    if crate::map::index(count) > TURRETS_MAX {
        return Err(Error::Table(crate::turrets::Error::TooMany));
    }
    let mut turrets = [Turret::default(); TURRETS_MAX];
    for (turret, part) in turrets.iter_mut().zip(&parts[..crate::map::index(count)]) {
        *turret = Turret { point: part.point, rotation: part.rotation };
    }
    table.add(graphic, &turrets[..crate::map::index(count)]).map_err(Error::Table)?;
    assert!(count <= u32::try_from(TURRETS_MAX).expect("small"), "a bounded graphic");
    assert_eq!(
        table.of(i32::try_from(graphic).expect("a graphic")).len(),
        crate::map::index(count)
    );
    Ok(count)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use std::vec::Vec;

    fn words(out: &mut Vec<u8>, values: &[u32]) {
        values.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
    }

    fn floats(out: &mut Vec<u8>, values: &[f32]) {
        values.iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
    }

    /// A version-2 model named `name`, one triangle, placed by `transform` in its parent, with
    /// `children` children that follow it.
    fn part(name: &[u8], transform: [f32; 16], children: u32) -> Vec<u8> {
        let mut out = Vec::from(*b"SSMF");
        out.extend_from_slice(&[2, 0, 0, 0]);
        words(&mut out, &[1, 3, 0, 1, 1, children, 1]);
        words(&mut out, &[u32::try_from(name.len() + 1).unwrap()]);
        out.extend_from_slice(name);
        out.push(0);
        floats(&mut out, &[0.0; 3]);
        words(&mut out, &[1, 0, 1, 2]);
        words(&mut out, &[5]);
        out.extend_from_slice(b"Skin\0");
        words(&mut out, &[0, 0, 1, 0, 0]);
        words(&mut out, &[8]);
        out.extend_from_slice(b"tex.sst\0");
        floats(&mut out, &[0.5]);
        for v in 0..3u8 {
            floats(&mut out, &[f32::from(v), 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
        }
        floats(&mut out, &transform);
        floats(&mut out, &[0.0; 6]);
        out
    }

    fn moved(x: f32, y: f32, z: f32) -> [f32; 16] {
        [1.0, 0.0, 0.0, x, 0.0, 1.0, 0.0, y, 0.0, 0.0, 1.0, z, 0.0, 0.0, 0.0, 1.0]
    }

    /// A hull with a turret placed on it and a second turret placed on a child of a child: both
    /// are found in order, each at its accumulated origin; a turret's own rotation (half a turn,
    /// mounted backward) is kept; a model without one adds nothing.
    #[test]
    fn turrets_come_from_the_model() {
        let mut half_turn = moved(0.0, -0.5, 0.25);
        (half_turn[0], half_turn[5]) = (-1.0, -1.0);
        let mut file = part(b"hull", moved(0.0, 0.0, 0.1), 2);
        file.extend(part(b"turret_front", moved(0.0, 0.5, 0.2), 0));
        file.extend(part(b"deck", moved(0.0, 0.0, 0.0), 1));
        file.extend(part(b"turret_rear", half_turn, 0));
        let mut table = crate::turrets::Table::new();
        assert_eq!(super::add(&mut table, 3, &file), Ok(2));
        let turrets = table.of(3);
        assert_eq!(turrets[0].point, [0.0, 0.5, 0.3]);
        assert_eq!(turrets[1].point, [0.0, -0.5, 0.35]);
        assert_eq!(turrets[1].rotation[0], -1.0);
        assert_eq!(turrets[0].rotation, [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
        let plain = part(b"hull", moved(0.0, 0.0, 0.0), 0);
        assert_eq!(super::add(&mut table, 4, &plain), Ok(0));
        assert!(table.of(4).is_empty());
        assert!(matches!(super::add(&mut table, 5, &plain[..10]), Err(super::Error::Model(_))));
    }
}
