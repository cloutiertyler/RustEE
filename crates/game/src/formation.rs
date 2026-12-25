//! A group's shared pace (`notes/movement.md` 4.2): the speed every member of a group moving
//! together keeps to.
//!
//! The formations' layouts (the lines, `EEFLine::virtual_2` 004d79d9; the wedges,
//! `EEFWedge::LayoutPositions` 004d8079; the circles, `EEFCircle::LayoutPositions` 004d7235)
//! are `crate::group_move`'s, read from the code with the engine's transformations: a circle's
//! ring is built by `SetOrientationYPR(2π/n, 0, 0)` and `Rotate` by the same step per member, so
//! `(0, r, 0)` turns counter-clockwise to `(−r·sin a, r·cos a)` (`m01 = −sin yaw`,
//! `m11 = cos yaw`, `lle` 100472d3), and the ring is not turned to the group's facing.

use rts_engine::scalar;

/// How far a group's averaged speed may exceed its slowest member's (`dbworld` row 49, 2.0 in
/// the user's install; `EEActiveGroup::virtual_19`).
pub const GROUP_SPEED_FACTOR: f32 = 2.0;

/// The most group members to average.
pub const GROUP_MEMBERS_MAX: usize = 1024;

/// A group's shared pace, in hundredths of a tile a second (`notes/movement.md` 4.2): the mean
/// of its members' top speeds, held to [`GROUP_SPEED_FACTOR`] times the slowest's. Members that
/// cannot move are left out; 0 (no pace) for fewer than two that can.
pub fn group_pace(speeds: &[f32]) -> u16 {
    assert!(speeds.len() <= GROUP_MEMBERS_MAX, "a bounded group");
    let (mut sum, mut count, mut slowest) = (0.0f32, 0u16, f32::INFINITY);
    for &speed in speeds.iter().filter(|s| s.is_finite() && **s > 0.0) {
        sum += speed;
        count += 1;
        slowest = slowest.min(speed);
    }
    if count < 2 {
        return 0;
    }
    let mean = (sum / f32::from(count)).min(slowest * GROUP_SPEED_FACTOR);
    assert!(mean >= slowest, "the mean is at least the slowest");
    let pace = scalar::ceiling((mean * 100.0).clamp(1.0, 65_535.0));
    assert!((1..=65_535).contains(&pace), "a pace in range");
    u16::try_from(pace).expect("clamped")
}

#[cfg(test)]
mod tests {
    /// Speeds 1, 1 and 7 average 3, held to twice the slowest (2): a pace of 200. A building
    /// (speed 0) is left out, and a lone mover keeps its own speed (no pace).
    #[test]
    fn groups_share_a_held_pace() {
        assert_eq!(super::group_pace(&[1.0, 1.0, 7.0, 0.0]), 200);
        assert_eq!(super::group_pace(&[1.0, 2.0]), 150, "the mean, under the cap");
        assert_eq!(super::group_pace(&[3.0, 0.0]), 0, "one mover");
    }
}
