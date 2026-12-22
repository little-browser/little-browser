// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Ids for what a platform makes (docs/design.md §8.3, Ids): a profile, a space, a bookmark, a
//! tab, a group. Each is a UUID in lower case, made here for every platform, so ids made by
//! different platforms, or by an import, have one form. A kept profile's new id is a UUID too,
//! made from a hash of the old one ([`derived`]), so two devices that keep the same profile give
//! it the same new id, and a platform that keys its own data by a profile's UUID can use it.

use super::crypto::Crypto;

/// Formats 16 bytes as a lower-case UUID of `version` (RFC 9562's variant).
fn uuid(mut bytes: [u8; 16], version: u8) -> String {
    bytes[6] = (bytes[6] & 0x0f) | (version << 4);
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

/// A new random id (a version 4 UUID).
pub fn new_id(crypto: &dyn Crypto) -> String {
    let mut bytes = [0u8; 16];
    crypto.random(&mut bytes);
    uuid(bytes, 4)
}

/// The id a profile kept under a new id takes: a version 8 UUID from a hash of `old`, the same on
/// every device.
pub fn derived(crypto: &dyn Crypto, old: &str) -> String {
    let hash = crypto.sha256(format!("lb renewed profile\n{old}").as_bytes());
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&hash[..16]);
    uuid(bytes, 8)
}

/// Whether `id` is a lower-case UUID, as [`new_id`] and [`derived`] make.
pub fn is_id(id: &str) -> bool {
    id.len() == 36
        && id.char_indices().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_digit() || ('a'..='f').contains(&c),
        })
}

#[cfg(test)]
mod tests {
    use super::super::crypto::fake::FakeCrypto;
    use super::*;

    #[test]
    fn new_ids_are_lower_case_uuids_and_differ() {
        let c = FakeCrypto::default();
        let (a, b) = (new_id(&c), new_id(&c));
        assert!(is_id(&a) && is_id(&b), "{a} {b}");
        assert_ne!(a, b);
        assert_eq!(&a[14..15], "4");
        assert!("89ab".contains(&a[19..20]));
    }

    #[test]
    fn a_derived_id_is_the_same_everywhere_and_differs_from_the_old() {
        let c = FakeCrypto::default();
        let old = "6f1c4b6e-2b7a-4c55-9d5e-1a2b3c4d5e6f";
        let d = derived(&c, old);
        assert!(is_id(&d));
        assert_eq!(d, derived(&FakeCrypto::default(), old));
        assert_ne!(d, old);
        assert_ne!(derived(&c, &d), d);
        assert_eq!(&d[14..15], "8");
    }

    #[test]
    fn only_lower_case_uuids_are_ids() {
        assert!(is_id("00000000-0000-4000-8000-000000000000"));
        for bad in [
            "",
            "00000000-0000-4000-8000-00000000000",
            "00000000-0000-4000-8000-0000000000000",
            "00000000-0000-4000-8000-00000000000A",
            "00000000x0000-4000-8000-000000000000",
            "0000000g-0000-4000-8000-000000000000",
            "0123456789abcdef0123456789abcdef",
        ] {
            assert!(!is_id(bad), "{bad}");
        }
    }
}
