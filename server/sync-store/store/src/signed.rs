// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the store signs so it needs to remember nothing until it is used: proof-of-work
//! challenges, and the upload addresses of a store whose storage has none of its own.
//!
//! Both are HMAC-SHA256 under keys derived from the store's one secret.

use crate::ids::{BlobKey, GroupId, b64, random, sha256, unb64, unhex};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;

type HmacSha256 = Hmac<Sha256>;

fn hmac(key: &[u8; 32], parts: &[&[u8]]) -> [u8; 32] {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC takes any key length");
    for part in parts {
        mac.update(part);
    }
    mac.finalize().into_bytes().into()
}

/// The store's secret (32 bytes): Little Browser's store keeps it in SSM, the standalone store
/// in its data folder. Only signing keys derived from it are used.
#[derive(Clone)]
pub struct Secret {
    pow: [u8; 32],
    upload: [u8; 32],
    address: [u8; 32],
}

impl Secret {
    pub fn new(secret: &[u8; 32]) -> Self {
        Self {
            pow: hmac(secret, &[b"lb-sync-store pow v1"]),
            upload: hmac(secret, &[b"lb-sync-store upload v1"]),
            address: hmac(secret, &[b"lb-sync-store address v1"]),
        }
    }

    /// What a client address (`rate::address_key`'s 16 bytes) is counted under in `window`:
    /// a keyed hash, so a stored count names no address, and a new one each window, so counts
    /// from different windows can't be linked.
    pub fn address_key(&self, address: &[u8; 16], window: u64) -> [u8; 16] {
        let mac = hmac(&self.address, &[&window.to_be_bytes(), address]);
        mac[..16].try_into().expect("16 of 32 bytes")
    }

    /// From 64 hex digits, as the secret is stored.
    pub fn from_hex(text: &str) -> Option<Self> {
        unhex(text.trim()).map(|bytes| Self::new(&bytes))
    }
}

/// What a proof of work pays for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Purpose {
    Group = 1,
    Pairing = 2,
}

impl Purpose {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "group" => Some(Self::Group),
            "pairing" => Some(Self::Pairing),
            _ => None,
        }
    }
}

const CHALLENGE_VERSION: u8 = 1;
/// version, purpose, difficulty, expiry (8), id (16), MAC (16).
const CHALLENGE_LEN: usize = 1 + 1 + 1 + 8 + 16 + 16;

/// A challenge the store issued and a client solved.
#[derive(Debug, PartialEq, Eq)]
pub struct Solved {
    /// Marks the challenge as spent, so each solution works once.
    pub id: [u8; 16],
    pub expires: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PowError {
    /// Not a challenge this store issued, or for another purpose.
    Invalid,
    Expired,
    /// The nonce doesn't give enough leading zero bits.
    Unsolved,
}

/// Issues a challenge: base64url of the version, purpose, difficulty in bits, expiry (Unix
/// seconds, big-endian), a random id and a MAC over all of them.
pub fn issue_challenge(secret: &Secret, purpose: Purpose, bits: u8, expires: u64) -> String {
    let mut bytes = Vec::with_capacity(CHALLENGE_LEN);
    bytes.extend_from_slice(&[CHALLENGE_VERSION, purpose as u8, bits]);
    bytes.extend_from_slice(&expires.to_be_bytes());
    bytes.extend_from_slice(&random::<16>());
    let mac = hmac(&secret.pow, &[&bytes]);
    bytes.extend_from_slice(&mac[..16]);
    b64(&bytes)
}

/// The leading zero bits of `SHA-256(challenge bytes ‖ nonce as 8 bytes big-endian)`.
pub fn work(challenge: &[u8], nonce: u64) -> u32 {
    let mut data = Vec::with_capacity(challenge.len() + 8);
    data.extend_from_slice(challenge);
    data.extend_from_slice(&nonce.to_be_bytes());
    let hash = sha256(&data);
    let mut bits = 0;
    for byte in hash {
        if byte == 0 {
            bits += 8;
        } else {
            bits += byte.leading_zeros();
            break;
        }
    }
    bits
}

/// Checks a solution. It doesn't mark the challenge spent; the caller does, with the id.
pub fn verify_challenge(
    secret: &Secret,
    challenge: &str,
    nonce: u64,
    purpose: Purpose,
    now: u64,
) -> Result<Solved, PowError> {
    let bytes: [u8; CHALLENGE_LEN] = unb64(challenge).ok_or(PowError::Invalid)?;
    let (body, mac) = bytes.split_at(CHALLENGE_LEN - 16);
    let expected = hmac(&secret.pow, &[body]);
    if !bool::from(expected[..16].ct_eq(mac)) {
        return Err(PowError::Invalid);
    }
    if body[0] != CHALLENGE_VERSION || body[1] != purpose as u8 {
        return Err(PowError::Invalid);
    }
    let bits = body[2];
    let expires = u64::from_be_bytes(body[3..11].try_into().unwrap());
    if now >= expires {
        return Err(PowError::Expired);
    }
    if work(&bytes, nonce) < u32::from(bits) {
        return Err(PowError::Unsolved);
    }
    Ok(Solved {
        id: body[11..27].try_into().unwrap(),
        expires,
    })
}

/// Finds a nonce for a challenge: what a client does. The reference for client code, and used
/// by the tests.
pub fn solve(challenge: &str) -> Option<u64> {
    let bytes: [u8; CHALLENGE_LEN] = unb64(challenge)?;
    let bits = u32::from(bytes[2]);
    (0..u64::MAX).find(|&nonce| work(&bytes, nonce) >= bits)
}

const TICKET_LEN: usize = 16 + 16 + 8 + 8 + 16;

/// Permission to upload one pending file body: group, blob key, size, expiry and a MAC. It is
/// the upload address of a store whose storage can't make its own (S3 makes presigned URLs).
#[derive(Debug, PartialEq, Eq)]
pub struct Ticket {
    pub group: GroupId,
    pub key: BlobKey,
    pub size: u64,
    pub expires: u64,
}

impl Ticket {
    pub fn sign(&self, secret: &Secret) -> String {
        let mut bytes = Vec::with_capacity(TICKET_LEN);
        bytes.extend_from_slice(self.group.as_bytes());
        bytes.extend_from_slice(self.key.as_bytes());
        bytes.extend_from_slice(&self.size.to_be_bytes());
        bytes.extend_from_slice(&self.expires.to_be_bytes());
        let mac = hmac(&secret.upload, &[&bytes]);
        bytes.extend_from_slice(&mac[..16]);
        b64(&bytes)
    }

    /// A ticket this store signed that hasn't expired.
    pub fn verify(secret: &Secret, text: &str, now: u64) -> Option<Self> {
        let bytes: [u8; TICKET_LEN] = unb64(text)?;
        let (body, mac) = bytes.split_at(TICKET_LEN - 16);
        let expected = hmac(&secret.upload, &[body]);
        if !bool::from(expected[..16].ct_eq(mac)) {
            return None;
        }
        let ticket = Self {
            group: GroupId(body[0..16].try_into().unwrap()),
            key: BlobKey(body[16..32].try_into().unwrap()),
            size: u64::from_be_bytes(body[32..40].try_into().unwrap()),
            expires: u64::from_be_bytes(body[40..48].try_into().unwrap()),
        };
        (now < ticket.expires).then_some(ticket)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret() -> Secret {
        Secret::new(&[1; 32])
    }

    #[test]
    fn address_keys() {
        let a = [7; 16];
        let b = [8; 16];
        let key = secret().address_key(&a, 5);
        assert_eq!(key, secret().address_key(&a, 5));
        assert_ne!(key, a);
        // Another address, another window or another store's secret: another key.
        assert_ne!(key, secret().address_key(&b, 5));
        assert_ne!(key, secret().address_key(&a, 6));
        assert_ne!(key, Secret::new(&[2; 32]).address_key(&a, 5));
    }

    #[test]
    fn secret_from_hex() {
        let hex = "01".repeat(32);
        let a = Secret::from_hex(&format!("{hex}\n")).unwrap();
        let challenge = issue_challenge(&a, Purpose::Group, 1, 100);
        let nonce = solve(&challenge).unwrap();
        assert!(verify_challenge(&secret(), &challenge, nonce, Purpose::Group, 0).is_ok());
        assert!(Secret::from_hex("01").is_none());
        assert!(Secret::from_hex(&"zz".repeat(32)).is_none());
        assert!(Secret::from_hex(&"é".repeat(32)).is_none());
    }

    #[test]
    fn purposes() {
        assert_eq!(Purpose::parse("group"), Some(Purpose::Group));
        assert_eq!(Purpose::parse("pairing"), Some(Purpose::Pairing));
        assert_eq!(Purpose::parse("other"), None);
    }

    #[test]
    fn a_solved_challenge_verifies_once_per_id() {
        let challenge = issue_challenge(&secret(), Purpose::Group, 8, 1_000);
        let nonce = solve(&challenge).unwrap();
        let solved = verify_challenge(&secret(), &challenge, nonce, Purpose::Group, 999).unwrap();
        assert_eq!(solved.expires, 1_000);
        // Each challenge has its own id, which the store marks spent.
        let other = issue_challenge(&secret(), Purpose::Group, 8, 1_000);
        let other_nonce = solve(&other).unwrap();
        let other_solved =
            verify_challenge(&secret(), &other, other_nonce, Purpose::Group, 0).unwrap();
        assert_ne!(solved.id, other_solved.id);
    }

    #[test]
    fn refusals() {
        let challenge = issue_challenge(&secret(), Purpose::Group, 12, 1_000);
        let nonce = solve(&challenge).unwrap();
        let check = |c: &str, n, p, now| verify_challenge(&secret(), c, n, p, now);
        assert_eq!(
            check(&challenge, nonce, Purpose::Group, 1_000),
            Err(PowError::Expired)
        );
        assert_eq!(
            check(&challenge, nonce, Purpose::Pairing, 0),
            Err(PowError::Invalid)
        );
        assert_eq!(
            check("short", nonce, Purpose::Group, 0),
            Err(PowError::Invalid)
        );
        // Another store's secret.
        assert_eq!(
            verify_challenge(&Secret::new(&[2; 32]), &challenge, nonce, Purpose::Group, 0),
            Err(PowError::Invalid)
        );
        // A changed difficulty breaks the MAC.
        let mut bytes: [u8; CHALLENGE_LEN] = unb64(&challenge).unwrap();
        bytes[2] = 0;
        assert_eq!(
            check(&b64(&bytes), nonce, Purpose::Group, 0),
            Err(PowError::Invalid)
        );
        // A nonce that doesn't solve it (12 bits: most nonces fail).
        let wrong = (0..).find(|&n| work(&unb64::<CHALLENGE_LEN>(&challenge).unwrap(), n) < 12);
        assert_eq!(
            check(&challenge, wrong.unwrap(), Purpose::Group, 0),
            Err(PowError::Unsolved)
        );
    }

    #[test]
    fn unknown_version_is_invalid() {
        // A well-formed MAC over a version this store doesn't know.
        let mut body = vec![9, Purpose::Group as u8, 0];
        body.extend_from_slice(&1_000u64.to_be_bytes());
        body.extend_from_slice(&[0; 16]);
        let mac = hmac(&secret().pow, &[&body]);
        body.extend_from_slice(&mac[..16]);
        assert_eq!(
            verify_challenge(&secret(), &b64(&body), 0, Purpose::Group, 0),
            Err(PowError::Invalid)
        );
    }

    #[test]
    fn work_counts_leading_zero_bits() {
        // Find nonces with known hashes rather than hard-coding them.
        let challenge = [0u8; 4];
        let n = (0..).find(|&n| work(&challenge, n) >= 9).unwrap();
        let mut data = challenge.to_vec();
        data.extend_from_slice(&n.to_be_bytes());
        let hash = sha256(&data);
        assert_eq!(hash[0], 0);
        assert!(hash[1] < 0x80);
        assert_eq!(solve("bad"), None);
    }

    #[test]
    fn tickets() {
        let ticket = Ticket {
            group: GroupId([3; 16]),
            key: BlobKey([4; 16]),
            size: 5_000_000,
            expires: 500,
        };
        let text = ticket.sign(&secret());
        assert_eq!(Ticket::verify(&secret(), &text, 499), Some(ticket));
        assert_eq!(Ticket::verify(&secret(), &text, 500), None);
        assert_eq!(Ticket::verify(&Secret::new(&[2; 32]), &text, 0), None);
        assert_eq!(Ticket::verify(&secret(), "x", 0), None);
        // Signed with the upload key, so a challenge MAC can't stand in for it.
        let mut bytes: [u8; TICKET_LEN] = unb64(&text).unwrap();
        bytes[40] ^= 1;
        assert_eq!(Ticket::verify(&secret(), &b64(&bytes), 0), None);
    }
}
