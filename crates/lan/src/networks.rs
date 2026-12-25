//! The networks this machine is on, for a lobby's broadcasts and the address a host gives out.
//!
//! The original broadcasts to 255.255.255.255 alone (tcp:10002ec6). The system sends such a
//! datagram out of one adapter, the one it prefers: on a PC with a VPN or a virtual machine's
//! adapter that can be one nobody else is on, and then nobody finds the game. So where there is
//! more than one network the port also broadcasts to each by its own broadcast address
//! **[port]**; a browser or a host that hears the same thing twice only hears it again.

use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};

/// An adapter's network: its IPv4 address, its mask, and whether it is a network card (by cable
/// or wireless) rather than a VPN's tunnel or a modem's line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Network {
    pub address: Ipv4Addr,
    pub mask: Ipv4Addr,
    pub card: bool,
}

/// The most networks broadcast to.
const NETWORKS_MAX: usize = 16;

/// The broadcast addresses of `networks`, each once, at most [`NETWORKS_MAX`]: of every one with
/// an address and room for another machine.
pub fn broadcasts(networks: &[Network]) -> Vec<Ipv4Addr> {
    let mut found: Vec<Ipv4Addr> = Vec::new();
    for network in networks {
        let hosts = !u32::from(network.mask);
        let usable = !network.address.is_unspecified() && !network.address.is_loopback();
        // A mask of 31 or 32 ones leaves no broadcast address; one of none is no network.
        if !usable || hosts < 3 || hosts == u32::MAX {
            continue;
        }
        let everyone = Ipv4Addr::from(u32::from(network.address) | hosts);
        if !found.contains(&everyone) && found.len() < NETWORKS_MAX {
            found.push(everyone);
        }
    }
    assert!(found.len() <= NETWORKS_MAX, "bounded");
    assert!(found.len() <= networks.len(), "one a network at most");
    found
}

/// Broadcasts `datagram` to `port`: to 255.255.255.255, as the original does, and to each of
/// `networks` too when there is more than one or the first was not sent (no way out of this
/// network, as on a switch with no router). The result of the first, or of one that went out.
pub(crate) fn broadcast(
    socket: &UdpSocket,
    (datagram, port): (&[u8], u16),
    networks: &[Network],
) -> std::io::Result<usize> {
    assert!(!datagram.is_empty(), "something to say");
    assert!(datagram.len() < 1 << 16, "one datagram");
    let mut sent = socket.send_to(datagram, SocketAddrV4::new(Ipv4Addr::BROADCAST, port));
    let others = broadcasts(networks);
    if others.len() > 1 || sent.is_err() {
        for everyone in others {
            let also = socket.send_to(datagram, SocketAddrV4::new(everyone, port));
            if sent.is_err() && also.is_ok() {
                sent = also;
            }
        }
    }
    sent
}

/// This machine's address on the LAN: that of the route out (`routed`, [`crate::local_address`])
/// unless that is a tunnel's while a network card has one, as with a VPN that takes every
/// route; with no route out (a switch with no router), a card's. Cards on a private network
/// come first, then any card, then any address. None on no network.
pub fn own_address(routed: Option<Ipv4Addr>, networks: &[Network]) -> Option<Ipv4Addr> {
    let usable = |n: &&Network| !n.address.is_unspecified() && !n.address.is_loopback();
    let rank = |n: &Network| {
        (u8::from(!n.card), u8::from(!n.address.is_private()), u8::from(n.address.is_link_local()))
    };
    let of_route = networks.iter().find(|n| Some(n.address) == routed);
    let best = networks.iter().filter(usable).min_by_key(|n| rank(n));
    let found = match (routed, of_route, best) {
        // The route's own address, on a card or on an adapter the system did not list.
        (Some(address), Some(network), _) if network.card => Some(address),
        (Some(address), _, Some(best)) if !best.card => Some(address),
        (Some(address), None, _) => Some(address),
        (_, _, best) => best.map(|n| n.address).or(routed),
    };
    assert!(found.is_some() || routed.is_none(), "the route's address at least");
    assert!(found.is_none_or(|a| !a.is_unspecified()) || routed == found, "an address");
    found
}

#[cfg(test)]
mod tests {
    use super::{Network, broadcast, broadcasts, own_address};
    use std::net::{Ipv4Addr, UdpSocket};

    fn network(address: [u8; 4], mask: [u8; 4], card: bool) -> Network {
        Network { address: address.into(), mask: mask.into(), card }
    }

    const CLASS_C: [u8; 4] = [255, 255, 255, 0];

    /// Each network's broadcast address, once; none for an adapter with no address, the
    /// loopback, or a tunnel with room for one machine only.
    #[test]
    fn each_network_has_its_broadcast_address() {
        let networks = [
            network([192, 168, 1, 20], CLASS_C, true),
            network([192, 168, 1, 21], CLASS_C, true),
            network([0, 0, 0, 0], [0, 0, 0, 0], true),
            network([172, 23, 16, 1], [255, 255, 240, 0], true),
            network([100, 90, 1, 2], [255, 255, 255, 255], false),
            network([127, 0, 0, 1], [255, 0, 0, 0], false),
        ];
        let expected = [Ipv4Addr::new(192, 168, 1, 255), Ipv4Addr::new(172, 23, 31, 255)];
        assert_eq!(broadcasts(&networks), expected);
        assert_eq!(broadcasts(&[]), [] as [Ipv4Addr; 0]);
        let many: Vec<Network> = (0..40).map(|n| network([10, 0, n, 1], CLASS_C, true)).collect();
        assert_eq!(broadcasts(&many).len(), super::NETWORKS_MAX);
    }

    /// The route out decides, except a tunnel's while a card has an address; with no route out
    /// the card on a private network does, one that gave itself an address last.
    #[test]
    fn a_host_gives_out_its_address_on_the_lan() {
        let card = network([192, 168, 1, 20], CLASS_C, true);
        let tunnel = network([10, 8, 0, 2], CLASS_C, false);
        let virtual_machines = network([172, 23, 16, 1], [255, 255, 240, 0], true);
        let itself = network([169, 254, 3, 4], [255, 255, 0, 0], true);
        let all = [tunnel, itself, virtual_machines, card];
        assert_eq!(own_address(Some(card.address), &all), Some(card.address), "the route's");
        assert_eq!(own_address(Some(tunnel.address), &[tunnel, card]), Some(card.address));
        assert_eq!(own_address(Some(tunnel.address), &[tunnel]), Some(tunnel.address));
        assert_eq!(own_address(None, &[itself, card]), Some(card.address), "no router");
        assert_eq!(own_address(None, &[itself]), Some(itself.address), "a cable between two");
        let unlisted = Some(Ipv4Addr::new(192, 168, 7, 7));
        assert_eq!(own_address(unlisted, &[card]), unlisted, "not listed, believed");
        assert_eq!(own_address(unlisted, &[]), unlisted);
        assert_eq!(own_address(None, &[network([0; 4], [0; 4], true)]), None, "on no network");
    }

    /// A broadcast goes out over real sockets and, on more than one network, again on each:
    /// the listener on the machine's own networks hears it at least once a network it is on.
    /// Where the system has no network at all nothing is heard, and nothing fails.
    #[test]
    fn a_broadcast_is_heard_on_this_machine() {
        let listener = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).unwrap();
        listener.set_read_timeout(Some(std::time::Duration::from_millis(500))).unwrap();
        let port = listener.local_addr().unwrap().port();
        let sender = crate::bind_udp(0).unwrap();
        let Some(address) = crate::local_address() else {
            eprintln!("no route out; skipping");
            return;
        };
        let here = Network { address, mask: Ipv4Addr::new(255, 255, 255, 0), card: true };
        let other = network([203, 0, 113, 9], CLASS_C, true);
        let sent = broadcast(&sender, (b"here", port), &[here, other]);
        let mut buffer = [0u8; 16];
        match listener.recv_from(&mut buffer) {
            Ok((length, _)) => assert_eq!(&buffer[..length], b"here"),
            Err(error) => eprintln!("sent {sent:?}, nothing heard here: {error}"),
        }
    }
}
