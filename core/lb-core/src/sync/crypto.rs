// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The cryptography sync needs (docs/design.md §8.5), which each platform supplies: BoringSSL on
//! desktop and Android, CryptoKit on iOS, RustCrypto in lb-core's own tests. lb-core never
//! implements a primitive itself. [`known_answers`] is the one set of test vectors every
//! implementation runs.

/// A 256-bit key (or a 32-byte secret, salt or X25519 key).
pub type Key = [u8; 32];

/// The primitives sync is built on.
pub trait Crypto {
    /// Fills `out` from the system's secure random generator.
    fn random(&self, out: &mut [u8]);
    /// SHA-256 of `data`.
    fn sha256(&self, data: &[u8]) -> Key;
    /// HKDF-SHA256 (RFC 5869): extracts from `ikm` with `salt`, then expands with `info` to fill
    /// `out` (at most 255 × 32 bytes).
    fn hkdf_sha256(&self, ikm: &[u8], salt: &[u8], info: &[u8], out: &mut [u8]);
    /// ChaCha20-Poly1305 (RFC 8439, 96-bit nonce): the ciphertext followed by the 16-byte tag.
    fn aead_seal(&self, key: &Key, nonce: &[u8; 12], aad: &[u8], plaintext: &[u8]) -> Vec<u8>;
    /// Opens what [`Crypto::aead_seal`] made; `None` when the tag doesn't match.
    fn aead_open(&self, key: &Key, nonce: &[u8; 12], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>>;
    /// The X25519 public key of a private key (RFC 7748).
    fn x25519_public(&self, private: &Key) -> Key;
    /// The X25519 shared secret of a private key and a peer's public key; `None` when it is all
    /// zeros (the peer sent a small-order point).
    fn x25519(&self, private: &Key, peer_public: &Key) -> Option<Key>;
    /// One side of CPace (draft-irtf-cfrg-cpace, CPACE-X25519-SHA512), a password-authenticated
    /// key exchange: two devices that know the same short password agree on a key that nobody
    /// watching them can get, and a wrong guess costs a whole exchange. The initiator and the
    /// responder each send their [`Pake::message`]; `channel` binds the exchange to its use.
    /// `None` where the platform has none (iOS's CryptoKit): it can't pair by a typed code.
    fn pake(&self, initiator: bool, password: &[u8], channel: &[u8]) -> Option<Box<dyn Pake>> {
        let _ = (initiator, password, channel);
        None
    }
}

/// One side of an exchange from [`Crypto::pake`].
pub trait Pake {
    /// This side's message, for the other side.
    fn message(&self) -> Vec<u8>;
    /// The shared key, from the other side's message; `None` when that isn't a valid message.
    /// Sides with different passwords get different keys.
    fn finish(self: Box<Self>, peer: &[u8]) -> Option<Vec<u8>>;
}

impl std::fmt::Debug for dyn Pake {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Pake")
    }
}

/// Parses hex digits; panics on anything else (only for the constants below and tests).
pub fn hex(s: &str) -> Vec<u8> {
    try_hex(s).unwrap_or_else(|e| panic!("{e}"))
}

/// Parses lowercase hex digits, skipping whitespace; says what is wrong with anything else.
fn try_hex(s: &str) -> Result<Vec<u8>, String> {
    let digits = s
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .map(|c| match c {
            '0'..='9' | 'a'..='f' => Ok(c.to_digit(16).expect("a hex digit") as u8),
            _ => Err(format!("not a lowercase hex digit: {c:?}")),
        })
        .collect::<Result<Vec<u8>, String>>()?;
    if !digits.len().is_multiple_of(2) {
        return Err("odd number of hex digits".to_owned());
    }
    Ok(digits.chunks(2).map(|p| (p[0] << 4) | p[1]).collect())
}

fn key(s: &str) -> Key {
    hex(s).try_into().expect("32 bytes")
}

fn expect(what: &str, got: &[u8], want: &[u8]) -> Result<(), String> {
    if got == want {
        Ok(())
    } else {
        Err(format!("{what}: got {got:02x?}, want {want:02x?}"))
    }
}

/// Checks an implementation against the standards' own test vectors (FIPS 180-2, RFC 5869
/// test cases 1 and 3, RFC 8439 §2.8.2, RFC 7748 §6.1) and the properties the format relies on.
/// Every platform's implementation runs this in its tests.
pub fn known_answers(crypto: &dyn Crypto) -> Result<(), String> {
    expect(
        "sha256(abc)",
        &crypto.sha256(b"abc"),
        &hex("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"),
    )?;

    let mut okm = [0u8; 42];
    crypto.hkdf_sha256(
        &[0x0b; 22],
        &hex("000102030405060708090a0b0c"),
        &hex("f0f1f2f3f4f5f6f7f8f9"),
        &mut okm,
    );
    expect(
        "hkdf",
        &okm,
        &hex(
            "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf
             34007208d5b887185865",
        ),
    )?;
    // Every key derivation here has an empty salt.
    crypto.hkdf_sha256(&[0x0b; 22], &[], &[], &mut okm);
    expect(
        "hkdf (empty salt and info)",
        &okm,
        &hex(
            "8da4e775a563c18f715f802a063c5a31b8a11f5c5ee1879ec3454e5f3c738d2d
             9d201395faa4b61a96c8",
        ),
    )?;

    let aead_key = key("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f");
    let nonce: [u8; 12] = hex("070000004041424344454647")
        .try_into()
        .expect("12 bytes");
    let aad = hex("50515253c0c1c2c3c4c5c6c7");
    let plaintext: &[u8] = b"Ladies and Gentlemen of the class of '99: If I could offer you only \
        one tip for the future, sunscreen would be it.";
    let sealed = crypto.aead_seal(&aead_key, &nonce, &aad, plaintext);
    expect(
        "chacha20-poly1305",
        &sealed,
        &hex(
            "d31a8d34648e60db7b86afbc53ef7ec2a4aded51296e08fea9e2b5a736ee62d6
             3dbea45e8ca9671282fafb69da92728b1a71de0a9e060b2905d6a5b67ecd3b36
             92ddbd7f2d778b8c9803aee328091b58fab324e4fad675945585808b4831d7bc
             3ff4def08e4b7a9de576d26586cec64b6116
             1ae10b594f09e26a7e902ecbd0600691",
        ),
    )?;
    expect(
        "chacha20-poly1305 open",
        &crypto
            .aead_open(&aead_key, &nonce, &aad, &sealed)
            .ok_or("chacha20-poly1305 open: rejected a valid message")?,
        plaintext,
    )?;
    let mut tampered = sealed.clone();
    tampered[0] ^= 1;
    if crypto
        .aead_open(&aead_key, &nonce, &aad, &tampered)
        .is_some()
    {
        return Err("chacha20-poly1305 open: accepted a changed message".into());
    }
    if crypto
        .aead_open(&aead_key, &nonce, b"other", &sealed)
        .is_some()
    {
        return Err("chacha20-poly1305 open: accepted other associated data".into());
    }
    if crypto
        .aead_open(&aead_key, &nonce, &aad, &sealed[..15])
        .is_some()
    {
        return Err("chacha20-poly1305 open: accepted a message shorter than a tag".into());
    }

    let alice = key("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
    let bob = key("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb");
    let alice_public = crypto.x25519_public(&alice);
    let bob_public = crypto.x25519_public(&bob);
    expect(
        "x25519 public (alice)",
        &alice_public,
        &hex("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a"),
    )?;
    expect(
        "x25519 public (bob)",
        &bob_public,
        &hex("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f"),
    )?;
    let from_alice = crypto
        .x25519(&alice, &bob_public)
        .ok_or("x25519: no shared secret")?;
    let from_bob = crypto
        .x25519(&bob, &alice_public)
        .ok_or("x25519: no shared secret")?;
    expect(
        "x25519 shared",
        &from_alice,
        &hex("4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742"),
    )?;
    expect("x25519 shared (bob)", &from_bob, &from_alice)?;
    if crypto.x25519(&alice, &[0; 32]).is_some() {
        return Err("x25519: accepted a small-order point".into());
    }

    let (mut a, mut b) = ([0u8; 32], [0u8; 32]);
    crypto.random(&mut a);
    crypto.random(&mut b);
    if a == b || a == [0; 32] {
        return Err("random: repeated or all-zero output".into());
    }
    Ok(())
}

/// `crypto`, but its random bytes are a counter's SHA-256 (one per 32 bytes), so a sealed file
/// comes out the same on every platform.
struct Counted<'a> {
    crypto: &'a dyn Crypto,
    counter: std::cell::Cell<u64>,
}

impl Crypto for Counted<'_> {
    fn random(&self, out: &mut [u8]) {
        for chunk in out.chunks_mut(32) {
            self.counter.set(self.counter.get() + 1);
            let block = self.crypto.sha256(&self.counter.get().to_be_bytes());
            chunk.copy_from_slice(&block[..chunk.len()]);
        }
    }
    fn sha256(&self, data: &[u8]) -> Key {
        self.crypto.sha256(data)
    }
    fn hkdf_sha256(&self, ikm: &[u8], salt: &[u8], info: &[u8], out: &mut [u8]) {
        self.crypto.hkdf_sha256(ikm, salt, info, out)
    }
    fn aead_seal(&self, key: &Key, nonce: &[u8; 12], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
        self.crypto.aead_seal(key, nonce, aad, plaintext)
    }
    fn aead_open(&self, key: &Key, nonce: &[u8; 12], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
        self.crypto.aead_open(key, nonce, aad, sealed)
    }
    fn x25519_public(&self, private: &Key) -> Key {
        self.crypto.x25519_public(private)
    }
    fn x25519(&self, private: &Key, peer_public: &Key) -> Option<Key> {
        self.crypto.x25519(private, peer_public)
    }
}

/// The format's own vectors (docs/design.md §8.5): from the same sync key and the same random
/// bytes, every platform's implementation derives the same content key, seals the same file and
/// writes the same key file.
/// Every platform runs this in its tests, after [`known_answers`].
pub fn format_vectors(crypto: &dyn Crypto) -> Result<(), String> {
    use super::clock::Stamp;
    use super::file::{seal_file, Content, SyncFile};
    use super::keys::{
        key_file, key_file_authentic, key_file_v3, key_file_v4, legacy_key_file, open_key_file,
        read_key_file, DeviceKey, EpochKeys,
    };
    use super::records::{Kind, RecordSet};
    use serde_json::json;

    let c = Counted {
        crypto,
        counter: std::cell::Cell::new(0),
    };
    let keys = EpochKeys::derive(&c, 1, [0x42; 32]);
    expect(
        "content key",
        &keys.content_key,
        &hex("a26409eb4516dd1065f1af5ae147cccb9b010dfd311d3bada58419be44983650"),
    )?;
    let mut records = RecordSet::new();
    let a = |millis, counter| Stamp::new(millis, counter, "dev-a");
    records.set("b1", Kind::Bookmark, "title", json!("Example"), a(1, 0));
    records.set(
        "b1",
        Kind::Bookmark,
        "url",
        json!("https://example.com/"),
        a(1, 1),
    );
    records.delete("b2", Kind::Bookmark, a(2, 0));
    let file = SyncFile {
        device: "dev-a".into(),
        seq: 1,
        time: 1_700_000_000_000,
        content: Content::Change,
        records,
    };
    expect(
        "sealed file",
        &c.sha256(&seal_file(&c, &keys, &file)),
        &hex("5fef97f4151c88fd98c9024fc6ca8a9ba727e41f9373eb72ae2643195bb9fe71"),
    )?;
    // The next epoch's key file in the version before, sealed to one device and authenticated
    // by this epoch.
    let next = EpochKeys::derive(&c, 2, [0x43; 32]);
    let device = DeviceKey::from_private(&c, [0x44; 32]);
    let bytes = legacy_key_file(&c, &keys, &next, &[device.public]);
    expect(
        "key file",
        &c.sha256(&bytes),
        &hex("6bd341105f5a359cb55196005114f97aade4ae2d145fb4208fd04528abbd05cd"),
    )?;
    if !key_file_authentic(&c, &keys, &bytes)
        || open_key_file(&c, &device, &bytes) != Ok(next.clone())
    {
        return Err("key file: doesn't open or authenticate".into());
    }
    // The same in version 3, written by another device and sealed to both.
    let writer = DeviceKey::from_private(&c, [0x45; 32]);
    let bytes = key_file_v3(&c, &keys, &next, &writer, &[writer.public, device.public]);
    expect(
        "key file v3",
        &c.sha256(&bytes),
        &hex("cdd8436085599224f42f56ed08bd6685a2b5ef893615ce06a32752c47f36e711"),
    )?;
    let read =
        read_key_file(&c, &device, None, &bytes).map_err(|e| format!("key file v3: {e:?}"))?;
    if !key_file_authentic(&c, &keys, &bytes)
        || read.keys.as_ref() != Some(&next)
        || read.writer != Some(writer.public)
        || read.recipients != Some(vec![writer.public, device.public])
    {
        return Err("key file v3: doesn't open or authenticate".into());
    }
    // And in versions 4 and 5, with what its writer had read; in version 5 the device sees, too,
    // that the writer wrote it.
    let to = [writer.public, device.public];
    let v4 = key_file_v4(&c, &keys, &next, &writer, &to, 42);
    let v5 = key_file(&c, &keys, &next, &writer, &to, 42);
    for (what, bytes, hash, firm) in [
        (
            "key file v4",
            v4,
            "6112f3ddec0bd2c025850bfbd29a86cb1b5d9b7520a2b78b04a85cd14fc0590b",
            false,
        ),
        (
            "key file v5",
            v5,
            "a4b4ea24ad0c27e74d4d365aabf364b80554944e5b9d68fcad15a1d70d1c684e",
            true,
        ),
    ] {
        expect(what, &c.sha256(&bytes), &hex(hash))?;
        let read = read_key_file(&c, &device, Some(&keys), &bytes)
            .map_err(|e| format!("{what}: {e:?}"))?;
        if !key_file_authentic(&c, &keys, &bytes)
            || read.keys.as_ref() != Some(&next)
            || read.writer != Some(writer.public)
            || read.recipients.as_deref() != Some(&to[..])
            || (read.firm, read.proven) != (firm, true)
        {
            return Err(format!("{what}: doesn't open or authenticate"));
        }
    }
    Ok(())
}

/// A stand-in for real cryptography in lb-core's unit tests, which the Chromium build also runs
/// with no RustCrypto crates. It keeps the shapes and the failure cases (wrong key, changed
/// bytes, wrong associated data) but protects nothing. The real primitives are tested in
/// `tests/crypto.rs`.
#[cfg(test)]
pub(crate) mod fake {
    use super::{Crypto, Key, Pake};
    use std::cell::Cell;

    /// FNV-1a over the parts, stretched to `n` bytes.
    fn mix(parts: &[&[u8]], n: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(n);
        let mut block = 0u64;
        while out.len() < n {
            let mut h: u64 = 0xcbf29ce484222325 ^ block;
            for part in parts {
                for &b in part.iter().chain(&(part.len() as u64).to_be_bytes()) {
                    h ^= u64::from(b);
                    h = h.wrapping_mul(0x100000001b3);
                }
            }
            out.extend_from_slice(&h.to_be_bytes());
            block += 1;
        }
        out.truncate(n);
        out
    }

    #[derive(Default)]
    pub struct FakeCrypto {
        counter: Cell<u64>,
    }

    impl Crypto for FakeCrypto {
        fn random(&self, out: &mut [u8]) {
            let n = self.counter.get() + 1;
            self.counter.set(n);
            out.copy_from_slice(&mix(&[b"random", &n.to_be_bytes()], out.len()));
        }

        fn sha256(&self, data: &[u8]) -> Key {
            mix(&[b"sha256", data], 32).try_into().unwrap()
        }

        fn hkdf_sha256(&self, ikm: &[u8], salt: &[u8], info: &[u8], out: &mut [u8]) {
            out.copy_from_slice(&mix(&[b"hkdf", ikm, salt, info], out.len()));
        }

        fn aead_seal(&self, key: &Key, nonce: &[u8; 12], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
            let stream = mix(&[b"stream", key, nonce], plaintext.len());
            let mut out: Vec<u8> = plaintext.iter().zip(stream).map(|(p, s)| p ^ s).collect();
            let tag = mix(&[b"tag", key, nonce, aad, &out], 16);
            out.extend(tag);
            out
        }

        fn aead_open(
            &self,
            key: &Key,
            nonce: &[u8; 12],
            aad: &[u8],
            sealed: &[u8],
        ) -> Option<Vec<u8>> {
            let body_len = sealed.len().checked_sub(16)?;
            let (body, tag) = sealed.split_at(body_len);
            if mix(&[b"tag", key, nonce, aad, body], 16) != tag {
                return None;
            }
            let stream = mix(&[b"stream", key, nonce], body.len());
            Some(body.iter().zip(stream).map(|(c, s)| c ^ s).collect())
        }

        fn x25519_public(&self, private: &Key) -> Key {
            // The "public" key is the private one, so a shared secret can be symmetric.
            *private
        }

        fn x25519(&self, private: &Key, peer_public: &Key) -> Option<Key> {
            let shared: Vec<u8> = private
                .iter()
                .zip(peer_public)
                .map(|(a, b)| a ^ b)
                .collect();
            if peer_public == &[0; 32] {
                return None;
            }
            Some(mix(&[b"x25519", &shared], 32).try_into().unwrap())
        }

        fn pake(&self, initiator: bool, password: &[u8], channel: &[u8]) -> Option<Box<dyn Pake>> {
            let mut message = vec![0; 32];
            self.random(&mut message);
            Some(Box::new(FakePake {
                initiator,
                secret: mix(&[b"pake", password, channel], 32),
                message,
            }))
        }
    }

    /// Both sides' messages and the password, mixed: the same key for the same password.
    struct FakePake {
        initiator: bool,
        secret: Vec<u8>,
        message: Vec<u8>,
    }

    impl Pake for FakePake {
        fn message(&self) -> Vec<u8> {
            self.message.clone()
        }

        fn finish(self: Box<Self>, peer: &[u8]) -> Option<Vec<u8>> {
            if peer.len() != 32 {
                return None;
            }
            let (a, b) = if self.initiator {
                (self.message.as_slice(), peer)
            } else {
                (peer, self.message.as_slice())
            };
            Some(mix(&[b"pake key", &self.secret, a, b], 64))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::FakeCrypto;
    use super::*;

    #[test]
    fn hex_parses_and_skips_whitespace() {
        assert_eq!(hex("00ff 10\n0a"), [0, 255, 16, 10]);
        assert!(hex("").is_empty());
    }

    // Chromium's official builds compile Rust with panic=immediate-abort, where a #[should_panic]
    // test can't pass, so the rejections are tested through try_hex.
    #[test]
    fn hex_rejects_other_characters() {
        assert_eq!(try_hex("0G").unwrap_err(), "not a lowercase hex digit: 'G'");
        assert!(try_hex("0A").is_err());
        assert_eq!(try_hex("0é").unwrap_err(), "not a lowercase hex digit: 'é'");
    }

    #[test]
    fn hex_rejects_an_odd_length() {
        assert_eq!(try_hex("abc").unwrap_err(), "odd number of hex digits");
        assert_eq!(try_hex("ab c d").unwrap(), [0xab, 0xcd]);
    }

    #[test]
    fn known_answers_reject_a_wrong_implementation() {
        let err = known_answers(&FakeCrypto::default()).unwrap_err();
        assert!(err.starts_with("sha256(abc)"), "{err}");
    }

    #[test]
    fn format_vectors_reject_a_wrong_implementation() {
        let err = format_vectors(&FakeCrypto::default()).unwrap_err();
        assert!(err.starts_with("content key"), "{err}");
    }

    #[test]
    fn the_fake_keeps_the_failure_cases() {
        let c = FakeCrypto::default();
        let k = [7; 32];
        let n = [0; 12];
        let sealed = c.aead_seal(&k, &n, b"aad", b"hello");
        assert_eq!(c.aead_open(&k, &n, b"aad", &sealed).unwrap(), b"hello");
        assert!(c.aead_open(&[8; 32], &n, b"aad", &sealed).is_none());
        assert!(c.aead_open(&k, &n, b"other", &sealed).is_none());
        assert!(c.aead_open(&k, &n, b"aad", &sealed[..3]).is_none());
        let (a, b) = ([1; 32], [2; 32]);
        assert_eq!(
            c.x25519(&a, &c.x25519_public(&b)),
            c.x25519(&b, &c.x25519_public(&a))
        );
        assert!(c.x25519(&a, &[0; 32]).is_none());
    }
}
