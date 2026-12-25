//! The Set AI Attribute effect's slider groups (`EESETSETSetAIAttribute::ShowAttributeRanges`
//! 0057d409), shown when an attribute is chosen from the combo box.
//!
//! **The original [sure].** The attribute's `dbcpbehavior` record (copied from `008cfa80 +
//! attribute * 0x38`) has three ranges: `+0x8/+0xc`, `+0x14/+0x18` and `+0x24/+0x28`. Each
//! group of four controls (a slider, its range label, its value label and its caption) is
//! hidden when its two bounds are equal. Otherwise the range label reads `"%d:%d"` (`008ad9d0`),
//! the slider takes the bounds and is put at the minimum, and the group's four controls take the
//! help string `0x6f54 + attribute`. The third group's value label is the slider's position
//! over the record's divisor (`+0x2c`, 0 taken as 1), printed as `"%g"` (`008ad9cc`) from a
//! double; `ReadControls` (0057c8e6) stores that same quotient as the effect's float at
//! `+0x110`, and the first two sliders' value labels as whole numbers at `+0x114` and `+0x118`.

/// The first string of the attributes' help texts (`0x6f54`); attribute `n` is `0x6f54 + n`.
pub(super) const HELP_FIRST: u32 = 0x6f54;
/// The attributes the table has (`0x81`).
pub(super) const ATTRIBUTE_COUNT: u32 = 0x81;

/// One visible slider group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Group {
    pub minimum: i32,
    pub maximum: i32,
    /// The range label, `"%d:%d"`.
    pub label: String,
    /// The help string's id on all four controls.
    pub help_string: u32,
    /// The help string's text, if the table has it.
    pub help: String,
}

/// The three groups of one attribute, `None` where the original hides them, and the divisor of
/// the third.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Ranges {
    pub attribute: u32,
    pub groups: [Option<Group>; 3],
    /// The record's `+0x2c` with 0 taken as 1.
    pub divisor: i32,
}

impl Ranges {
    /// The groups of `attribute`'s `record` (its fourteen words, as the original copies them).
    pub(super) fn new(attribute: u32, record: &[i32; 14], help: &str) -> Ranges {
        assert!(attribute < ATTRIBUTE_COUNT, "an attribute of the table");
        let group = |at: usize| {
            let (minimum, maximum) = (record[at], record[at + 1]);
            (minimum != maximum).then(|| Group {
                minimum,
                maximum,
                label: format!("{minimum}:{maximum}"),
                help_string: HELP_FIRST + attribute,
                help: help.to_owned(),
            })
        };
        let divisor = if record[11] == 0 { 1 } else { record[11] };
        let ranges = Ranges { attribute, groups: [group(2), group(5), group(9)], divisor };
        assert!(ranges.groups.iter().flatten().all(|g| g.minimum != g.maximum), "bounds differ");
        ranges
    }

    /// The third slider's value label at `position`: `position / divisor` as a double, `%g`.
    pub(super) fn third_label(&self, position: i32) -> String {
        let quotient = f64::from(position as f32 / self.divisor as f32);
        let text = format_g(quotient);
        assert!(!text.is_empty(), "a label");
        text
    }

    /// The third slider's position for the effect's stored fraction, held to its range.
    pub(super) fn third_position(&self, fraction: f32) -> Option<i32> {
        let group = self.groups[2].as_ref()?;
        let position = (fraction * self.divisor as f32).round();
        #[allow(clippy::cast_possible_truncation, reason = "held to the range next")]
        let position = (position as i32)
            .clamp(group.minimum.min(group.maximum), group.maximum.max(group.minimum));
        assert!(position >= group.minimum.min(group.maximum), "not below the range");
        assert!(position <= group.maximum.max(group.minimum), "not above it");
        Some(position)
    }
}

/// C's `%g` of `value`: six significant digits, trailing zeros dropped, an exponent form for
/// very large or small values.
pub(super) fn format_g(value: f64) -> String {
    if value == 0.0 {
        return "0".to_owned();
    }
    if !value.is_finite() {
        return if value.is_nan() {
            "nan".to_owned()
        } else if value > 0.0 {
            "inf".to_owned()
        } else {
            "-inf".to_owned()
        };
    }
    let exponent = format!("{value:.5e}");
    let (mantissa, power) = exponent.split_once('e').unwrap_or((&exponent, "0"));
    let power: i32 = power.parse().unwrap_or(0);
    if !(-4..6).contains(&power) {
        let mantissa = trim_zeros(mantissa);
        let sign = if power < 0 { '-' } else { '+' };
        return format!("{mantissa}e{sign}{:02}", power.abs());
    }
    let places = usize::try_from(5 - power).unwrap_or(0);
    assert!(places <= 9, "six digits, the first at worst in the fourth place");
    trim_zeros(&format!("{value:.places$}"))
}

fn trim_zeros(text: &str) -> String {
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::{Ranges, format_g};

    fn record(first: (i32, i32), second: (i32, i32), third: (i32, i32), divisor: i32) -> [i32; 14] {
        let mut words = [0; 14];
        (words[2], words[3]) = first;
        (words[5], words[6]) = second;
        (words[9], words[10]) = third;
        words[11] = divisor;
        words
    }

    /// A group whose bounds are equal is hidden (`0057d409`'s `local_58[2] == local_58[3]` and
    /// the two like it); the others show `"%d:%d"` and the attribute's help string.
    #[test]
    fn equal_bounds_hide_a_group() {
        let ranges = Ranges::new(7, &record((0, 0), (1, 5), (-3, 100), 10), "Speed");
        assert!(ranges.groups[0].is_none(), "equal bounds hide the first");
        let second = ranges.groups[1].as_ref().expect("the second shows");
        assert_eq!((second.label.as_str(), second.help_string), ("1:5", 0x6f54 + 7));
        assert_eq!(second.help, "Speed");
        assert_eq!(ranges.groups[2].as_ref().expect("the third shows").label, "-3:100");
    }

    /// The third value label divides by the record's divisor, 0 taken as 1, and prints `%g`.
    #[test]
    fn the_third_label_divides_by_the_divisor() {
        let ranges = Ranges::new(3, &record((0, 0), (0, 0), (0, 100), 100), "");
        assert_eq!(ranges.third_label(50), "0.5");
        assert_eq!(ranges.third_label(100), "1");
        let zero = Ranges::new(3, &record((0, 0), (0, 0), (0, 100), 0), "");
        assert_eq!(zero.divisor, 1, "0 is taken as 1");
        assert_eq!(zero.third_label(7), "7");
        assert_eq!(ranges.third_position(0.25), Some(25), "the stored fraction as a position");
    }

    /// `%g`: six significant digits, no trailing zeros, exponent form outside 1e-4 to 1e6.
    #[test]
    fn percent_g_matches_c() {
        assert_eq!(format_g(0.0), "0");
        assert_eq!(format_g(100000.0), "100000");
        assert_eq!(format_g(1234567.0), "1.23457e+06");
        assert_eq!(format_g(0.0001), "0.0001");
        assert_eq!(format_g(0.00001), "1e-05");
        assert_eq!(format_g(1.0 / 3.0), "0.333333");
        assert_eq!(format_g(-2.5), "-2.5");
    }
}
