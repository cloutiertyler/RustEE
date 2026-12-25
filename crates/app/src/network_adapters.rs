//! The settings screen's Network Adapter combo (`dbuicontrols` 3372, "GS Adaptor Seletion Combo
//! Box", form index 109, on the interface tab). `FillSettingsFormFromOptions_005c8026` adds
//! string `0x802d` first, then each adapter `NPIMEnumerateNetworkAdapters` lists (ten at most,
//! by description: `platform::network_adapters`), and selects the option's index, put back to
//! the first line when it is past the adapters' number. OK reads the combo's selection into
//! `DAT_00919420` and the option `Network Adapter` (`FUN_005c76a2`). The networking engine takes the
//! adapter by that index (`DAT_10007478` in `TCP Protocol.dll`), 0 meaning none in particular.
//! It picks only which of the machine's addresses `NPIMGetLocalAddress` (10001d52) reports:
//! every socket binds the wildcard address whatever it is (`FUN_10002269`, `NPIMConnect`
//! 1000169a, `NPIMPublish` 10001f9a, read in the decompilation), so a game is heard on every
//! adapter, in the port as there.

use crate::registry_options::Extra;
use view::interface::Canvas;

/// The combo's control.
pub const COMBO: u32 = 3372;
/// The first line, the language DLL's string 0x802d.
pub const FIRST_STRING: u32 = 0x802d;
/// The option keeping the choice.
pub const OPTION: &str = "Network Adapter";
/// The interface tab's group (`crate::preferences::TAB_GROUPS`).
const INTERFACE_TAB: i32 = 3;

/// The combo's lines: the first string, then the `adapters`' names, at most
/// [`platform::ADAPTERS_MAX`] of them.
pub fn lines(strings: Option<&[u8]>, adapters: &[String]) -> Vec<String> {
    let mut lines = vec![crate::message_box::string(strings, FIRST_STRING)];
    lines.extend(adapters.iter().take(platform::ADAPTERS_MAX).cloned());
    assert!(lines.len() <= platform::ADAPTERS_MAX + 1, "the first line and ten");
    assert!(!lines.is_empty(), "a first line");
    lines
}

/// The line selected: the option's, or the first when it is past the adapters (the filler's
/// `if (count < option) option = 0`).
pub fn selected(extra: &Extra, adapters: usize) -> u32 {
    let kept = extra.number(OPTION);
    let chosen = if (kept as usize) > adapters.min(platform::ADAPTERS_MAX) { 0 } else { kept };
    assert!(chosen as usize <= platform::ADAPTERS_MAX, "a line of the list");
    chosen
}

/// The machine's networks, as the LAN lobby takes them.
pub fn networks() -> Vec<lan::networks::Network> {
    let found: Vec<lan::networks::Network> = platform::network_interfaces()
        .into_iter()
        .map(|i| lan::networks::Network { address: i.address, mask: i.mask, card: i.card })
        .collect();
    assert!(found.len() <= 64, "a machine's adapters");
    assert!(found.iter().all(|n| !n.address.is_multicast()), "a machine's addresses");
    found
}

/// The address this machine gives out as a LAN game's host: the chosen adapter's, as
/// `NPIMGetLocalAddress` (10001d52) reports it, when the options under `here` choose one that has
/// an address; else the one on the LAN ([`lan::networks::own_address`]), or the loopback's.
pub fn own_address(here: &std::path::Path) -> std::net::Ipv4Addr {
    let kept = crate::preferences::Preferences::load(here).extra;
    let addresses = platform::network_addresses();
    let found = chosen_address(&kept, &addresses)
        .or_else(|| lan::networks::own_address(lan::local_address(), &networks()))
        .unwrap_or(std::net::Ipv4Addr::LOCALHOST);
    assert!(!found.is_unspecified(), "an address to come to");
    assert!(!found.is_multicast(), "one machine's");
    found
}

/// The address among the adapters' `addresses` of the one the option chooses, if it chooses one
/// and that has an address.
fn chosen_address(extra: &Extra, addresses: &[std::net::Ipv4Addr]) -> Option<std::net::Ipv4Addr> {
    let line = selected(extra, addresses.len()) as usize;
    let found = line.checked_sub(1).and_then(|at| addresses.get(at)).copied();
    assert!(line <= addresses.len(), "an adapter there is");
    assert!(line != 0 || found.is_none(), "the first line chooses none");
    found.filter(|a| !a.is_unspecified())
}

/// Whether the combo shows: the interface tab is up and the form has the combo's record.
fn shown(form: &crate::hud::Hud, lines: &[String]) -> bool {
    form.tab_shown() == Some(INTERFACE_TAB) && form.combo_known(COMBO) && !lines.is_empty()
}

/// A frame's clicks on the combo: its row opens or closes the list, and a click on a line
/// chooses it (kept in `extra`).
pub fn click(
    form: &crate::hud::Hud,
    extra: &mut Extra,
    lines: &[String],
    (events, size): (&[platform::Event], (u32, u32)),
) {
    if !shown(form, lines) {
        return;
    }
    let count = u32::try_from(lines.len()).unwrap_or(1);
    assert!(count > 0, "a combo shown has lines");
    if let Some(chosen) = form.combo_events(COMBO, count, events, size) {
        extra.set_number(OPTION, chosen);
    }
    assert!(extra.number(OPTION) as usize <= platform::ADAPTERS_MAX, "a line of the list");
}

/// Draws the combo over the form with the line `extra` selects. Returns whether it drew.
pub fn draw(
    form: &crate::hud::Hud,
    extra: &Extra,
    lines: &[String],
    size: (u32, u32),
    pixels: &mut Canvas<'_>,
) -> bool {
    if !shown(form, lines) {
        return false;
    }
    let count = u32::try_from(lines.len()).unwrap_or(1);
    let line = selected(extra, lines.len() - 1).min(count - 1);
    let drawn = form.draw_combo(COMBO, (lines, line), size, pixels);
    assert!(line < count, "a line shown");
    drawn
}

#[cfg(test)]
mod tests {
    use super::{OPTION, chosen_address, lines, selected};
    use crate::registry_options::Extra;
    use std::net::Ipv4Addr;

    /// The address given out is the chosen adapter's; none is chosen by the first line, by an
    /// adapter with no address, or by one that is gone.
    #[test]
    fn the_chosen_adapter_gives_its_address() {
        let addresses = [Ipv4Addr::new(192, 168, 1, 20), Ipv4Addr::UNSPECIFIED];
        let mut extra = Extra::default();
        assert_eq!(chosen_address(&extra, &addresses), None);
        extra.set_number(OPTION, 1);
        assert_eq!(chosen_address(&extra, &addresses), Some(addresses[0]));
        extra.set_number(OPTION, 2);
        assert_eq!(chosen_address(&extra, &addresses), None, "it has none");
        extra.set_number(OPTION, 3);
        assert_eq!(chosen_address(&extra, &addresses), None, "gone");
        let nowhere = std::path::Path::new("no such folder");
        assert!(!super::own_address(nowhere).is_unspecified());
    }

    /// The combo lists its first line and the adapters (ten at most), and keeps the option's
    /// index unless it is past the adapters, as the filler does.
    #[test]
    fn the_combo_lists_the_adapters_after_its_first_line() {
        let adapters: Vec<String> = (0..12).map(|n| format!("en{n}")).collect();
        let listed = lines(None, &adapters);
        assert_eq!(listed.len(), 11, "the first line and ten adapters");
        assert_eq!(listed[1], "en0");
        assert_eq!(lines(None, &[]).len(), 1, "no adapters, the first line only");
        let mut extra = Extra::default();
        assert_eq!(selected(&extra, 3), 0, "the default is the first line");
        extra.set_number(OPTION, 3);
        assert_eq!(selected(&extra, 3), 3, "the last adapter's line");
        extra.set_number(OPTION, 4);
        assert_eq!(selected(&extra, 3), 0, "past the adapters, the first line");
    }
}
