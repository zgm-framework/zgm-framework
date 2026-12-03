//! Which addresses are inside a network rather than in the internet, and the resolver of names
//! that refuses a name pointing at one.
//!
//! An address of the internet is anything but the blocks below. The client checks an address
//! written in the request itself, which reaches no resolver, and every address a name resolves
//! to; it connects only to the addresses the resolver gave back, so a name cannot point
//! elsewhere between the check and the connection.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use reqwest::dns::{Addrs, Name, Resolve, Resolving};

/// The blocks of IPv4 that are not of the internet: the first address and the length of the
/// prefix.
const INSIDE_V4: [(Ipv4Addr, u8); 15] = [
    // "This network".
    (Ipv4Addr::new(0, 0, 0, 0), 8),
    // A private network.
    (Ipv4Addr::new(10, 0, 0, 0), 8),
    // Shared by operators inside their networks, e.g. by Tailscale.
    (Ipv4Addr::new(100, 64, 0, 0), 10),
    // This server.
    (Ipv4Addr::new(127, 0, 0, 0), 8),
    // A link, with the keys of a server in a cloud at 169.254.169.254.
    (Ipv4Addr::new(169, 254, 0, 0), 16),
    // A private network.
    (Ipv4Addr::new(172, 16, 0, 0), 12),
    // Assigned to protocols.
    (Ipv4Addr::new(192, 0, 0, 0), 24),
    // For documentation.
    (Ipv4Addr::new(192, 0, 2, 0), 24),
    // The old relays of 6to4.
    (Ipv4Addr::new(192, 88, 99, 0), 24),
    // A private network.
    (Ipv4Addr::new(192, 168, 0, 0), 16),
    // For measuring networks.
    (Ipv4Addr::new(198, 18, 0, 0), 15),
    // For documentation.
    (Ipv4Addr::new(198, 51, 100, 0), 24),
    // For documentation.
    (Ipv4Addr::new(203, 0, 113, 0), 24),
    // Multicast.
    (Ipv4Addr::new(224, 0, 0, 0), 4),
    // Reserved, with the broadcast 255.255.255.255.
    (Ipv4Addr::new(240, 0, 0, 0), 4),
];

/// The global block of IPv6, `2000::/3`, the only one of the internet.
const GLOBAL_V6: (u128, u8) = (0x2000 << 112, 3);

/// The blocks inside the global one of IPv6 that are not of the internet.
const INSIDE_GLOBAL_V6: [(u128, u8); 3] = [
    // Assigned to protocols, e.g. Teredo.
    (0x2001_0000 << 96, 23),
    // For documentation.
    (0x2001_0db8 << 96, 32),
    // For documentation.
    (0x3fff_0000 << 96, 20),
];

/// Whether an address is inside a network: anything but an address of the internet.
pub(crate) fn is_inside(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => is_inside_v4(address),
        IpAddr::V6(address) => is_inside_v6(address),
    }
}

fn is_inside_v4(address: Ipv4Addr) -> bool {
    let bits = u32::from(address);
    INSIDE_V4.iter().any(|&(first, length)| {
        let mask = u32::MAX << (32 - u32::from(length));
        bits & mask == u32::from(first)
    })
}

fn is_inside_v6(address: Ipv6Addr) -> bool {
    // An address of IPv4 carried in one of IPv6 is judged by itself.
    if let Some(carried) = carried_v4(address) {
        return is_inside_v4(carried);
    }
    let bits = u128::from(address);
    !in_block_v6(bits, GLOBAL_V6)
        || INSIDE_GLOBAL_V6
            .iter()
            .any(|&block| in_block_v6(bits, block))
}

/// The address of IPv4 an address of IPv6 carries: `::ffff:a.b.c.d`, of NAT64
/// `64:ff9b::a.b.c.d`, or of 6to4 `2002:aabb:ccdd::`.
fn carried_v4(address: Ipv6Addr) -> Option<Ipv4Addr> {
    let bits = u128::from(address);
    let last = Ipv4Addr::from(bits as u32);
    if in_block_v6(bits, (0xffff << 32, 96)) || in_block_v6(bits, (0x0064_ff9b << 96, 96)) {
        Some(last)
    } else if in_block_v6(bits, (0x2002 << 112, 16)) {
        Some(Ipv4Addr::from((bits >> 80) as u32))
    } else {
        None
    }
}

fn in_block_v6(bits: u128, (first, length): (u128, u8)) -> bool {
    let mask = u128::MAX << (128 - u32::from(length));
    bits & mask == first
}

/// The addresses a name resolved to, unless one of them is inside a network: then the whole
/// name is refused.
pub(crate) fn outside_only(addresses: Vec<SocketAddr>) -> Result<Vec<SocketAddr>, PointsInside> {
    if addresses.iter().any(|address| is_inside(address.ip())) {
        Err(PointsInside)
    } else {
        Ok(addresses)
    }
}

/// The error of a name that points inside a network. It says neither the name nor its
/// addresses.
#[derive(Debug)]
pub(crate) struct PointsInside;

impl fmt::Display for PointsInside {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the name points inside a network")
    }
}

impl std::error::Error for PointsInside {}

/// Resolves a name with the system, as `reqwest` does by default, and refuses it when one of
/// its addresses is inside a network.
pub(crate) struct OutsideOnly;

impl Resolve for OutsideOnly {
    fn resolve(&self, name: Name) -> Resolving {
        let name = name.as_str().to_owned();
        Box::pin(async move {
            let addresses = tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            let addresses = outside_only(addresses)?;
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}
