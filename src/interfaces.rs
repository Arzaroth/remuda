use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Every address other machines could reach this one at, with its interface.
/// Link-local IPv6 needs a zone no URL carries, so it is left out.
pub fn here() -> Vec<(String, IpAddr)> {
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    // SAFETY: getifaddrs fills `list`, which freeifaddrs releases below.
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return Vec::new();
    }
    let mut out: Vec<(String, IpAddr)> = Vec::new();
    let mut next = list;
    while !next.is_null() {
        // SAFETY: `next` is a node of the list, valid until freeifaddrs.
        let entry = unsafe { &*next };
        next = entry.ifa_next;
        if entry.ifa_addr.is_null() || entry.ifa_flags & libc::IFF_UP as libc::c_uint == 0 {
            continue;
        }
        // SAFETY: the family says which sockaddr `ifa_addr` points at, and
        // `ifa_name` is a C string for as long as the list lives.
        let (ip, name) = unsafe {
            let ip = match libc::c_int::from((*entry.ifa_addr).sa_family) {
                libc::AF_INET => {
                    let a = entry.ifa_addr.cast::<libc::sockaddr_in>().read_unaligned();
                    IpAddr::V4(Ipv4Addr::from(u32::from_be(a.sin_addr.s_addr)))
                }
                libc::AF_INET6 => {
                    let a = entry.ifa_addr.cast::<libc::sockaddr_in6>().read_unaligned();
                    IpAddr::V6(Ipv6Addr::from(a.sin6_addr.s6_addr))
                }
                _ => continue,
            };
            (ip, std::ffi::CStr::from_ptr(entry.ifa_name))
        };
        let link_local = matches!(ip, IpAddr::V6(v6) if v6.is_unicast_link_local());
        let found = (name.to_string_lossy().into_owned(), ip);
        if !ip.is_loopback() && !link_local && !out.contains(&found) {
            out.push(found);
        }
    }
    // SAFETY: `list` came from getifaddrs and nothing borrows from it now.
    unsafe { libc::freeifaddrs(list) };
    out
}

pub fn of(here: &[(String, IpAddr)], ip: IpAddr) -> Option<&str> {
    here.iter()
        .find(|(_, a)| *a == ip)
        .map(|(name, _)| name.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_machines_own_addresses_are_listed_without_loopback() {
        let here = here();
        assert!(
            here.iter()
                .all(|(name, ip)| !name.is_empty() && !ip.is_loopback())
        );
        if let Some(lan) = crate::proxy::lan_address() {
            assert!(of(&here, lan).is_some(), "{lan} is not in {here:?}");
        }
        assert_eq!(of(&here, "192.0.2.1".parse().unwrap()), None);
    }
}
