// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Pairing slots made per client address (docs/design.md §8.8), for the standalone store. The
//! 1000 slots that typed codes pick from are shared by every group, so without it one machine
//! could keep them all busy. A storage shared by several processes (Little Browser's, on
//! DynamoDB) counts them itself instead, in fixed windows, under a keyed hash of the address
//! (`Storage::count_pairing_address`).
//!
//! The counts here are kept in memory for one window and never written anywhere.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;

/// The address a request came from, as the front end saw it. The standalone server puts it in
/// a request's extensions, Little Browser's Lambda function the one CloudFront names; requests
/// without one aren't counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClientAddress(pub IpAddr);

/// Addresses counted at once. More than this (each made a slot, with a proof of work, in the
/// last window) and new addresses are refused until the window passes.
const MAX_ADDRESSES: usize = 65_536;

#[derive(Clone, Copy)]
struct Window {
    start: u64,
    count: u32,
}

/// At most `max` slots per address in each window of `seconds`, counted from an address's
/// first slot. `max` 0 turns it off.
pub struct AddressLimiter {
    max: u32,
    seconds: u64,
    windows: Mutex<HashMap<[u8; 16], Window>>,
}

impl AddressLimiter {
    pub fn new(max: u32, seconds: u64) -> Self {
        Self {
            max,
            seconds,
            windows: Mutex::new(HashMap::new()),
        }
    }

    /// Counts one more slot for `address` at `now` (Unix seconds), or, over the limit, refuses
    /// it with the seconds until the address may make one again.
    pub fn take(&self, address: IpAddr, now: u64) -> Result<(), u64> {
        let Some(key) = address_key(address) else {
            return Ok(());
        };
        if self.max == 0 {
            return Ok(());
        }
        let mut windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        if windows.len() >= MAX_ADDRESSES && !windows.contains_key(&key) {
            let seconds = self.seconds;
            windows.retain(|_, w| now < w.start + seconds);
            if windows.len() >= MAX_ADDRESSES {
                return Err(seconds);
            }
        }
        let window = windows.entry(key).or_insert(Window {
            start: now,
            count: 0,
        });
        if now >= window.start + self.seconds {
            *window = Window {
                start: now,
                count: 0,
            };
        }
        if window.count >= self.max {
            return Err(window.start + self.seconds - now);
        }
        window.count += 1;
        Ok(())
    }
}

/// What an address is counted as: an IPv6 address by its /64, which one subscriber usually
/// has whole. `None` for an address of this machine or its private network, which is a proxy
/// in front of the store (whose clients it can't tell apart) or a client nearby.
pub fn address_key(address: IpAddr) -> Option<[u8; 16]> {
    let address = address.to_canonical();
    match address {
        IpAddr::V4(v4) => {
            if v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified() {
                return None;
            }
            Some(v4.to_ipv6_mapped().octets())
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            let unique_local = first & 0xfe00 == 0xfc00;
            let link_local = first & 0xffc0 == 0xfe80;
            if v6.is_loopback() || v6.is_unspecified() || unique_local || link_local {
                return None;
            }
            let mut octets = v6.octets();
            octets[8..].fill(0);
            Some(octets)
        }
    }
}

/// The client's address: the peer's, or, when the store is told a proxy in front of it names
/// the client in a header (`SYNC_STORE_ADDRESS_HEADER`), that header's last address, which is
/// the one the proxy added. A header that is missing or isn't an address leaves the peer's.
pub fn client_address(
    peer: IpAddr,
    headers: &http::HeaderMap,
    header: Option<&http::HeaderName>,
) -> IpAddr {
    header
        .and_then(|name| headers.get_all(name).iter().next_back())
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.rsplit(',').next())
        .and_then(|last| parse_address(last.trim()))
        .unwrap_or(peer)
}

/// `192.0.2.1`, `2001:db8::1`, and either with a port (`[2001:db8::1]:443`).
fn parse_address(text: &str) -> Option<IpAddr> {
    text.parse::<IpAddr>()
        .ok()
        .or_else(|| text.parse::<std::net::SocketAddr>().ok().map(|a| a.ip()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::{HeaderMap, HeaderName, HeaderValue};

    const NOW: u64 = 1_800_000_000;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn refuses_over_the_limit_until_the_window_passes() {
        let limiter = AddressLimiter::new(3, 300);
        let a = ip("203.0.113.7");
        for second in 0..3 {
            assert_eq!(limiter.take(a, NOW + second), Ok(()));
        }
        assert_eq!(limiter.take(a, NOW + 10), Err(290));
        // Refusals aren't counted: the address isn't held off for longer by asking again.
        assert_eq!(limiter.take(a, NOW + 299), Err(1));
        assert_eq!(limiter.take(a, NOW + 300), Ok(()));
        assert_eq!(limiter.take(a, NOW + 301), Ok(()));
        assert_eq!(limiter.take(a, NOW + 302), Ok(()));
        assert_eq!(limiter.take(a, NOW + 303), Err(297));
    }

    #[test]
    fn addresses_are_counted_apart() {
        let limiter = AddressLimiter::new(1, 300);
        assert_eq!(limiter.take(ip("203.0.113.7"), NOW), Ok(()));
        assert!(limiter.take(ip("203.0.113.7"), NOW).is_err());
        assert_eq!(limiter.take(ip("203.0.113.8"), NOW), Ok(()));
        assert_eq!(limiter.take(ip("2001:db8:0:1::1"), NOW), Ok(()));
        assert_eq!(limiter.take(ip("2001:db8:0:2::1"), NOW), Ok(()));
        // IPv4 seen over IPv6 is the same address.
        assert!(limiter.take(ip("::ffff:203.0.113.8"), NOW).is_err());
    }

    #[test]
    fn an_ipv6_address_counts_by_its_64() {
        let limiter = AddressLimiter::new(2, 300);
        assert_eq!(limiter.take(ip("2001:db8:0:1::1"), NOW), Ok(()));
        assert_eq!(limiter.take(ip("2001:db8:0:1:ffff::2"), NOW), Ok(()));
        assert!(limiter.take(ip("2001:db8:0:1::3"), NOW).is_err());
    }

    #[test]
    fn this_machine_and_its_network_are_not_counted() {
        let limiter = AddressLimiter::new(1, 300);
        for text in [
            "127.0.0.1",
            "::1",
            "::ffff:127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.0.1",
            "fd00::1",
            "fe80::1",
            "0.0.0.0",
        ] {
            for _ in 0..3 {
                assert_eq!(limiter.take(ip(text), NOW), Ok(()), "{text}");
            }
        }
    }

    #[test]
    fn zero_turns_it_off() {
        let limiter = AddressLimiter::new(0, 300);
        for _ in 0..100 {
            assert_eq!(limiter.take(ip("203.0.113.7"), NOW), Ok(()));
        }
    }

    #[test]
    fn the_table_is_bounded() {
        let limiter = AddressLimiter::new(1, 300);
        let nth = |n: u32| {
            IpAddr::V6(std::net::Ipv6Addr::from(
                (0x2001_0db8_u128 << 96) | (u128::from(n) << 64),
            ))
        };
        for n in 0..MAX_ADDRESSES as u32 {
            assert_eq!(limiter.take(nth(n), NOW), Ok(()));
        }
        // Full of live windows: a new address waits, one already there is still counted.
        assert_eq!(limiter.take(nth(u32::MAX), NOW + 1), Err(300));
        assert!(limiter.take(nth(0), NOW + 1).is_err());
        // Once they have passed, room is made.
        assert_eq!(limiter.take(nth(u32::MAX), NOW + 300), Ok(()));
        assert_eq!(limiter.windows.lock().unwrap().len(), 1);
    }

    #[test]
    fn the_client_address_comes_from_the_header_only_when_told_to() {
        let peer = ip("127.0.0.1");
        let name = HeaderName::from_static("x-forwarded-for");
        let mut headers = HeaderMap::new();
        headers.insert(&name, HeaderValue::from_static("198.51.100.1, 203.0.113.7"));
        assert_eq!(client_address(peer, &headers, None), peer);
        assert_eq!(
            client_address(peer, &headers, Some(&name)),
            ip("203.0.113.7")
        );
        // The last of several headers, which the proxy added.
        headers.append(&name, HeaderValue::from_static("[2001:db8::1]:443"));
        assert_eq!(
            client_address(peer, &headers, Some(&name)),
            ip("2001:db8::1")
        );
        let other = HeaderName::from_static("x-real-ip");
        assert_eq!(client_address(peer, &headers, Some(&other)), peer);
        headers.insert(&other, HeaderValue::from_static("not an address"));
        assert_eq!(client_address(peer, &headers, Some(&other)), peer);
    }
}
