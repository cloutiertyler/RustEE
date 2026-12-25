//! The machine's network adapters, as the original lists them (`NPIMEnumerateNetworkAdapters`
//! 10001ce0 in `TCP Protocol.dll`): `GetAdaptersInfo`'s adapters in order, at most
//! [`ADAPTERS_MAX`] of them, each by its description. The settings screen's Network Adapter
//! combo shows them after its first line. macOS and Linux have no such call: they list the interfaces that
//! are up and have an IPv4 address, loopback excepted (what `GetAdaptersInfo` reports), by
//! name. [`interfaces`] gives every one of them with its network, for a LAN game's broadcasts
//! and the address a host gives out.

use std::net::Ipv4Addr;

/// An adapter with its first IPv4 address (0.0.0.0 while it has none), its network's mask, and
/// whether it is a network card, by cable or wireless, rather than a tunnel (a VPN's, a modem's).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Interface {
    pub name: String,
    pub address: Ipv4Addr,
    pub mask: Ipv4Addr,
    pub card: bool,
}

/// The most adapters looked at; a machine with virtual machines and VPNs has a dozen or two.
const INTERFACES_MAX: usize = 64;

/// Every adapter in the system's order, at most [`INTERFACES_MAX`].
pub fn interfaces() -> Vec<Interface> {
    let mut found = system();
    found.truncate(INTERFACES_MAX);
    assert!(found.len() <= INTERFACES_MAX, "bounded");
    assert!(found.iter().all(|i| !i.name.is_empty()), "named");
    found
}

/// The most adapters the original lists (its loop stops at ten).
pub const ADAPTERS_MAX: usize = 10;

/// The adapters' names in the system's order, at most [`ADAPTERS_MAX`], none repeated.
pub fn list() -> Vec<String> {
    let mut found = system();
    found.truncate(ADAPTERS_MAX);
    assert!(found.len() <= ADAPTERS_MAX, "at most ten");
    assert!(found.iter().all(|i| !i.name.is_empty()), "named");
    found.into_iter().map(|i| i.name).collect()
}

/// The first IPv4 address of each adapter of [`list`], in the same order: what
/// `NPIMGetLocalAddress` (10001d52) reports for the adapter chosen. An adapter with no address
/// yet has 0.0.0.0, as `GetAdaptersInfo` gives it.
pub fn addresses() -> Vec<Ipv4Addr> {
    let mut found = system();
    found.truncate(ADAPTERS_MAX);
    assert!(found.len() <= ADAPTERS_MAX, "at most ten");
    assert!(found.iter().all(|i| !i.name.is_empty()), "named");
    found.into_iter().map(|i| i.address).collect()
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn system() -> Vec<Interface> {
    #[repr(C)]
    struct Ifaddrs {
        next: *mut Ifaddrs,
        name: *const core::ffi::c_char,
        flags: u32,
        address: *const SockaddrHead,
        mask: *const SockaddrHead,
    }
    /// The start of a `sockaddr`: its length and family (on Linux the family alone, in both
    /// bytes), and for IPv4 (a `sockaddr_in`) the port and the address.
    #[repr(C)]
    struct SockaddrHead {
        length_family: [u8; 2],
        port: [u8; 2],
        ipv4: [u8; 4],
    }
    unsafe extern "C" {
        fn getifaddrs(list: *mut *mut Ifaddrs) -> i32;
        fn freeifaddrs(list: *mut Ifaddrs);
    }
    const AF_INET: u16 = 2;
    let linux = cfg!(target_os = "linux");
    let family = |h: [u8; 2]| if linux { u16::from_ne_bytes(h) } else { u16::from(h[1]) };
    // A whole `sockaddr_in`'s 16 bytes, where the system does not cut a mask short.
    let length = |h: [u8; 2]| if linux { 16 } else { h[0] };
    const IFF_UP: u32 = 0x1;
    const IFF_LOOPBACK: u32 = 0x8;
    assert_eq!(size_of::<*mut Ifaddrs>(), size_of::<usize>(), "a pointer");
    let mut head: *mut Ifaddrs = core::ptr::null_mut();
    assert!(head.is_null(), "no list yet");
    // SAFETY: `getifaddrs` fills `head` with a list it owns, which `freeifaddrs` frees once;
    // the list is only read while it is alive.
    if unsafe { getifaddrs(&mut head) } != 0 {
        return Vec::new();
    }
    let mut names: Vec<Interface> = Vec::new();
    let mut at = head;
    for _ in 0..4096 {
        if at.is_null() {
            break;
        }
        // SAFETY: `at` is a node of the list `getifaddrs` made, live until `freeifaddrs`; its
        // name is a NUL-terminated string and its address null or a `sockaddr`.
        let node = unsafe { &*at };
        let address_family = if node.address.is_null() {
            0
        } else {
            // SAFETY: a non-null address of a node of the live list points at a `sockaddr`.
            family(unsafe { (*node.address).length_family })
        };
        let ipv4 =
            address_family == AF_INET && node.flags & IFF_UP != 0 && node.flags & IFF_LOOPBACK == 0;
        if ipv4 && !node.name.is_null() {
            // SAFETY: a NUL-terminated name, as above.
            let name = unsafe { core::ffi::CStr::from_ptr(node.name) }.to_string_lossy();
            if !names.iter().any(|i| i.name == name) {
                // SAFETY: the family says the non-null address is a `sockaddr_in`, 16 bytes.
                let address = unsafe { (*node.address).ipv4 };
                let mask = if node.mask.is_null() {
                    [255; 4]
                } else {
                    // SAFETY: an IPv4 address's non-null mask is a `sockaddr_in` too, cut
                    // after its last byte that is not 0: those past its length are 0.
                    let (length, mask) =
                        unsafe { (length((*node.mask).length_family), (*node.mask).ipv4) };
                    std::array::from_fn(|i| if i + 4 < usize::from(length) { mask[i] } else { 0 })
                };
                let card = !["utun", "ppp", "ipsec", "tun", "wg", "tailscale"]
                    .iter()
                    .any(|t| name.starts_with(t));
                names.push(Interface {
                    name: name.into_owned(),
                    address: address.into(),
                    mask: mask.into(),
                    card,
                });
            }
        }
        at = node.next;
    }
    // SAFETY: `head` came from `getifaddrs` and is freed once, after the last read.
    unsafe { freeifaddrs(head) };
    assert!(names.iter().all(|i| !i.name.is_empty()), "named interfaces");
    assert!(names.len() <= 4096, "bounded by the walk");
    names
}

#[cfg(target_os = "windows")]
fn system() -> Vec<Interface> {
    /// The head of an `IP_ADAPTER_INFO`: the next one, the combo index, the name (260 bytes),
    /// the description (132 bytes, at `0x10c` in a 32-bit build, as the original reads it), the
    /// hardware address and the first `IP_ADDR_STRING`, whose address and mask are dotted text.
    #[repr(C)]
    struct AdapterInfo {
        next: *mut AdapterInfo,
        combo_index: u32,
        adapter_name: [u8; 260],
        description: [u8; 132],
        hardware_length: u32,
        hardware: [u8; 8],
        index: u32,
        kind: u32,
        dhcp: u32,
        current: *mut u8,
        next_address: *mut u8,
        address: [u8; 16],
        mask: [u8; 16],
    }
    /// `ERROR_BUFFER_OVERFLOW`, which says the size needed; and the kinds of a cable's and a
    /// wireless card's adapter (`MIB_IF_TYPE_ETHERNET`, `IF_TYPE_IEEE80211`).
    const ERROR_BUFFER_OVERFLOW: u32 = 111;
    const CARDS: [u32; 2] = [6, 71];
    const BYTES_MAX: u32 = 1 << 20;
    #[link(name = "iphlpapi")]
    unsafe extern "system" {
        fn GetAdaptersInfo(info: *mut AdapterInfo, size: *mut u32) -> u32;
    }
    // The original's buffer holds 0x1900 bytes, ten adapters. A machine with more (virtual
    // machines, VPNs) makes the call fail and say how much it needs, which is given.
    let mut size: u32 = 0x1900;
    assert!(size as usize / ADAPTERS_MAX >= size_of::<AdapterInfo>(), "room for ten");
    assert_eq!(align_of::<AdapterInfo>() % 4, 0, "word aligned");
    // Words, so that the buffer is aligned for the struct.
    let mut buffer = Vec::new();
    let mut status = ERROR_BUFFER_OVERFLOW;
    for _ in 0..4 {
        buffer = vec![0u64; size as usize / 8 + 1];
        // SAFETY: the buffer has `size` writable bytes, which `GetAdaptersInfo` fills with a
        // linked list living inside them.
        status = unsafe { GetAdaptersInfo(buffer.as_mut_ptr().cast(), &raw mut size) };
        if status != ERROR_BUFFER_OVERFLOW || size > BYTES_MAX {
            break;
        }
    }
    if status != 0 {
        return Vec::new();
    }
    let first = buffer.as_mut_ptr().cast::<AdapterInfo>();
    let text = |bytes: &[u8]| {
        let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
        String::from_utf8_lossy(&bytes[..end]).into_owned()
    };
    let number = |bytes: &[u8]| text(bytes).parse().unwrap_or(Ipv4Addr::UNSPECIFIED);
    let mut names = Vec::new();
    let mut at = first;
    for _ in 0..INTERFACES_MAX {
        if at.is_null() {
            break;
        }
        // SAFETY: `at` is a node inside `buffer`, which outlives the loop.
        let node = unsafe { &*at };
        let name = text(&node.description);
        if !name.is_empty() {
            let (address, mask) = (number(&node.address), number(&node.mask));
            let card = CARDS.contains(&node.kind);
            names.push(Interface { name, address, mask, card });
        }
        at = node.next;
    }
    assert!(names.len() <= INTERFACES_MAX, "bounded");
    names
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn system() -> Vec<Interface> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    /// The list holds at most ten names, each non-empty and none twice, on any machine (a
    /// machine with no network lists none).
    #[test]
    fn the_list_is_bounded_and_named() {
        let adapters = super::list();
        assert!(adapters.len() <= super::ADAPTERS_MAX);
        assert!(adapters.iter().all(|n| !n.is_empty()));
        let mut sorted = adapters.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), adapters.len(), "none twice");
        let addresses = super::addresses();
        assert!(addresses.len() <= super::ADAPTERS_MAX);
        assert!(addresses.iter().all(|a| !a.is_loopback()), "{addresses:?}");
        let interfaces = super::interfaces();
        assert!(interfaces.len() >= adapters.len(), "the same ones, and any past ten");
        assert!(interfaces.iter().zip(&adapters).all(|(i, name)| i.name == *name));
        // An address has a mask with it, its ones from the top.
        for found in interfaces.iter().filter(|i| !i.address.is_unspecified()) {
            let mask = u32::from(found.mask);
            assert_eq!(mask.leading_ones() + mask.trailing_zeros(), 32, "{found:?}");
        }
    }
}
