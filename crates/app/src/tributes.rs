//! The diplomacy form's tributes as the original pays them (`notes/players.md` 5): each click
//! on a tribute button changes its amount (`EEUIEDSTributeLClick` 005c5737,
//! `EEUIEDSTributeRClick` 005c5879) and at once takes the change from the person, or gives it
//! back, through an ordered `EEMAddRemoveResources` (`AddTribute` 005c5672); the form's own
//! stock labels follow each change, and a left click never adds more than the label can pay
//! (`GetTributeLimit` 005c52e3). The person pays a tax on top (`player+0xa38`, 0.4 until a tech
//! lowers it, `World::tribute_tax`), which the receiver never sees. Cancel (005c5dfa) and Clear
//! Tributes (`EEUIEDSClearTribute` 005c5ca8) give every amount back (`RefundTributes` 005c53a4);
//! OK pays them (`EEMPayTribute`, which only gives). No world here: the actions go through the
//! selection, as the person's other commands do.

use rts_engine::scalar::X87;
use std::collections::BTreeMap;

/// The most a tribute button holds (five digits).
pub const AMOUNT_MAX: u32 = 99_999;
/// A click's step, and the step with the modifier held (`(state < 1) - 1 & 400` plus 100).
pub const STEP: u32 = 100;
pub const STEP_HELD: u32 = 500;
/// The diplomacy form's Clear Tributes button.
pub const CLEAR: u32 = 2888;
/// The resources a row's buttons pay, food to iron (`GetTributeResource` 005c5369).
const RESOURCES: core::ops::Range<u8> = 2..7;

/// The terms the clicks and the limit add to the amount and to the tax (0x827ac0, 0x830ac8).
const NUDGE: f32 = 0.0001;
const WHOLE: f32 = 1.0001;

/// What a stock label can pay with the tax on top (`GetTributeLimit`, 005c534e to 005c5362).
fn limit(label: i32, tax: f32) -> i32 {
    assert!(tax >= 0.0, "a tax");
    let most = ((X87::load_double(f64::from(label)) + NUDGE) / (X87::load(tax) + WHOLE)).truncate();
    assert!(most.unsigned_abs() <= label.unsigned_abs(), "no more than the label");
    most
}

/// What a click that gives `back` (below 0 when it takes) moves the stock by, the tax with it
/// (005c5832 to 005c5845).
fn taxed(back: i32, tax: f32) -> i32 {
    assert!(tax >= 0.0, "a tax");
    let moved = ((X87::load_double(f64::from(back)) + NUDGE) * (X87::load(tax) + WHOLE)).truncate();
    assert!(back == 0 || moved.signum() == back.signum(), "the same way");
    moved
}

/// What a refund of `total` gives back (005c5584 to 005c5592): the tax truncated by itself and
/// without the clicks' terms, so it can differ by one from what they took.
fn refunded(total: u32, tax: f32) -> u32 {
    assert!(tax >= 0.0, "a tax");
    let tax = (X87::load(tax) * X87::load_double(f64::from(total))).truncate();
    total + u32::try_from(tax).expect("a tax on a few amounts")
}

/// The tributes set while the form is open: each amount by other player and resource, and the
/// form's stock labels (`D Player's Food Label` and the four after), by resource, from the
/// person's stockpile as the form opened (`EEUIEDSOpen` 005c3a3a sets them from
/// `player+0xaf8..+0xb08`) moved by each change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tributes {
    pub amounts: BTreeMap<(u8, u8), u32>,
    pub stock: Option<[i32; 5]>,
}

/// A left click's new amount: `old` raised by `step` and held to [`AMOUNT_MAX`] and to `old` plus
/// the `limit` the label can pay, which a label below 0 can make less than `old` (the disassembly
/// at 005c57c4: `min(old + step, 99999)`, unless `old + limit` is less).
pub fn raised(old: u32, step: u32, limit: i32) -> u32 {
    let wanted = i64::from(old + step).min(i64::from(AMOUNT_MAX));
    let room = i64::from(old) + i64::from(limit);
    let new = if room < wanted { room.max(0) } else { wanted };
    let new = u32::try_from(new).expect("between 0 and the cap");
    assert!(new <= AMOUNT_MAX, "five digits");
    assert!(new <= old + step, "a step at most");
    new
}

/// A right click's new amount: `old` less `step`, at least 0.
pub fn lowered(old: u32, step: u32) -> u32 {
    let new = old.saturating_sub(step);
    assert!(new <= old, "never more");
    assert!(old - new <= step, "a step at most");
    new
}

impl Tributes {
    /// The stock label of `resource`, the stockpile's when the form opened it.
    fn label(&self, resource: u8) -> i32 {
        let index = usize::from(resource - RESOURCES.start);
        self.stock.map_or(0, |s| s[index])
    }

    /// Opens the labels on `stockpile` (slots 2 to 6), unless the form has them already.
    pub fn open(&mut self, stockpile: &[i32]) {
        if self.stock.is_none() {
            let mut stock = [0i32; 5];
            for (label, resource) in stock.iter_mut().zip(RESOURCES) {
                *label = stockpile.get(usize::from(resource)).copied().unwrap_or(0);
            }
            self.stock = Some(stock);
        }
        assert!(self.stock.is_some(), "the labels shown");
        assert!(stockpile.len() < 64, "a stockpile's slots");
    }

    /// A click on `other`'s `resource` button: the new amount, and the change for the person's
    /// stockpile, `(amount, add)` (`AddTribute`: the label moves by `old - new` with the `tax`,
    /// and the message adds that much when it is above 0, else takes it). `None` when the
    /// amount stays.
    pub fn click(
        &mut self,
        (other, resource): (u8, u8),
        (more, held): (bool, bool),
        tax: f32,
    ) -> Option<(u32, bool)> {
        assert!(RESOURCES.contains(&resource), "food to iron");
        let step = if held { STEP_HELD } else { STEP };
        let old = self.amounts.get(&(other, resource)).copied().unwrap_or(0);
        let room = limit(self.label(resource), tax);
        let new = if more { raised(old, step, room) } else { lowered(old, step) };
        if new == old {
            return None;
        }
        if new == 0 {
            self.amounts.remove(&(other, resource));
        } else {
            self.amounts.insert((other, resource), new);
        }
        let back = i64::from(old) - i64::from(new);
        let back = taxed(i32::try_from(back).expect("five digits"), tax);
        if let Some(stock) = self.stock.as_mut() {
            let label = &mut stock[usize::from(resource - RESOURCES.start)];
            *label = label.wrapping_add(back);
        }
        assert!(new <= AMOUNT_MAX, "five digits");
        assert!(back != 0, "a change");
        Some((back.unsigned_abs(), back > 0))
    }

    /// Every amount given back (`RefundTributes`): for each resource the amounts' total, when
    /// above 0, returned with its `tax` to the label and as one change that adds, food to iron;
    /// the amounts are cleared. Returns the changes, `(resource, amount)`.
    pub fn refund(&mut self, tax: f32) -> Vec<(u8, u32)> {
        let mut changes = Vec::new();
        for resource in RESOURCES {
            let total: u32 =
                self.amounts.iter().filter(|((_, r), _)| *r == resource).map(|(_, a)| *a).sum();
            if total == 0 {
                continue;
            }
            let total = refunded(total, tax);
            if let Some(stock) = self.stock.as_mut() {
                let label = &mut stock[usize::from(resource - RESOURCES.start)];
                *label = label.wrapping_add(i32::try_from(total).unwrap_or(i32::MAX));
            }
            changes.push((resource, total));
        }
        self.amounts.clear();
        assert!(self.amounts.is_empty(), "nothing left set");
        assert!(changes.len() <= 5, "a change a resource at most");
        changes
    }
}

#[cfg(test)]
mod tests {
    use super::{AMOUNT_MAX, Tributes, limit, lowered, raised, refunded, taxed};

    /// The left click's cap as disassembled: the step, the five digits, and the label's room
    /// over the amount set; the right click stops at 0.
    #[test]
    fn clicks_step_as_the_original_does() {
        assert_eq!(raised(0, 100, 1000), 100);
        assert_eq!(raised(0, 500, 120), 120, "no more than the label pays");
        assert_eq!(raised(200, 100, 0), 200, "nothing left to give");
        assert_eq!(raised(99_950, 100, 1_000_000), AMOUNT_MAX);
        assert_eq!(raised(300, 100, -100), 200, "a label below 0 lowers it");
        assert_eq!(lowered(150, 500), 0);
        assert_eq!(lowered(700, 500), 200);
    }

    /// The tax by the original's three formulas, worked by hand: at 0.4, 100 costs
    /// 99.9999 × 1.4001 = 140.01 and gives 100.0001 × 1.4001 = 140.01 back; a label of 250 pays
    /// 250.0001 / 1.4001 = 178.56; a refund of 78 is 78 and 31.2. At a tech's 0.25, 100 costs
    /// 125.01.
    #[test]
    fn the_tax_is_the_originals() {
        assert_eq!((taxed(-100, 0.4), taxed(100, 0.4), taxed(-100, 0.25)), (-140, 140, -125));
        assert_eq!((limit(250, 0.4), limit(140, 0.4), limit(0, 0.4)), (178, 99, 0));
        assert_eq!((refunded(78, 0.4), refunded(100, 0.25)), (109, 125));
    }

    /// Each click is paid at once from the labels and the person's stockpile, the tax of 0.4
    /// with it, and a refund gives every amount back as one change a resource.
    #[test]
    fn tributes_are_paid_as_they_are_set_and_refunded() {
        let mut tributes = Tributes::default();
        tributes.open(&[0, 0, 250, 0, 0, 40, 0]);
        let all = tributes.click((2, 2), (true, true), 0.4);
        assert_eq!(all, Some((249, false)), "178, all the food pays for");
        assert_eq!(tributes.click((3, 2), (true, false), 0.4), None, "one left pays for none");
        assert_eq!(tributes.click((3, 5), (true, false), 0.4), Some((39, false)), "28");
        assert_eq!(tributes.click((2, 2), (false, false), 0.4), Some((140, true)), "some back");
        assert_eq!(tributes.stock, Some([141, 0, 0, 1, 0]));
        assert_eq!(tributes.amounts.values().copied().collect::<Vec<_>>(), [78, 28]);
        assert_eq!(tributes.refund(0.4), [(2, 109), (5, 39)]);
        assert_eq!(tributes.stock, Some([250, 0, 0, 40, 0]), "the labels as they opened");
        assert!(tributes.amounts.is_empty());
    }
}
