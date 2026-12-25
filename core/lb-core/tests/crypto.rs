// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Sync's encryption with real primitives (RustCrypto): the standards' vectors, the format's own
//! vectors (which every platform's implementation must also give), and round trips. The unit
//! tests next to the code use a stand-in that protects nothing.

use std::cell::Cell;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::ChaCha20Poly1305;
use hkdf::Hkdf;
use lb_core::sync::clock::Stamp;
use lb_core::sync::crypto::{format_vectors, hex, known_answers, Crypto, Key};
use lb_core::sync::file::{open_file, seal_file, Content, FileError, SyncFile, HEADER_LEN};
use lb_core::sync::keys::{
    key_file, key_file_authentic, key_file_read_to, key_file_v3, key_file_v4, legacy_key_file,
    open, open_key_file, read_key_file, seal, DeviceKey, EpochKeys, KeyFileError,
};
use lb_core::sync::records::{Kind, RecordSet};
use serde_json::json;
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};

/// RustCrypto behind the trait. `fixed_random` makes "random" bytes a counter's SHA-256, for the
/// format vectors.
#[derive(Default)]
struct RustCrypto {
    fixed_random: Option<Cell<u64>>,
}

impl RustCrypto {
    fn fixed() -> Self {
        RustCrypto {
            fixed_random: Some(Cell::new(0)),
        }
    }
}

impl Crypto for RustCrypto {
    fn random(&self, out: &mut [u8]) {
        match &self.fixed_random {
            None => getrandom::getrandom(out).expect("system random"),
            Some(counter) => {
                for chunk in out.chunks_mut(32) {
                    counter.set(counter.get() + 1);
                    let block = Sha256::digest(counter.get().to_be_bytes());
                    chunk.copy_from_slice(&block[..chunk.len()]);
                }
            }
        }
    }

    fn sha256(&self, data: &[u8]) -> Key {
        Sha256::digest(data).into()
    }

    fn hkdf_sha256(&self, ikm: &[u8], salt: &[u8], info: &[u8], out: &mut [u8]) {
        Hkdf::<Sha256>::new(Some(salt), ikm)
            .expand(info, out)
            .expect("HKDF output length");
    }

    fn aead_seal(&self, key: &Key, nonce: &[u8; 12], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
        ChaCha20Poly1305::new(key.into())
            .encrypt(
                nonce.into(),
                Payload {
                    msg: plaintext,
                    aad,
                },
            )
            .expect("encrypt")
    }

    fn aead_open(&self, key: &Key, nonce: &[u8; 12], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
        ChaCha20Poly1305::new(key.into())
            .decrypt(nonce.into(), Payload { msg: sealed, aad })
            .ok()
    }

    fn x25519_public(&self, private: &Key) -> Key {
        PublicKey::from(&StaticSecret::from(*private)).to_bytes()
    }

    fn x25519(&self, private: &Key, peer_public: &Key) -> Option<Key> {
        let shared = StaticSecret::from(*private).diffie_hellman(&PublicKey::from(*peer_public));
        shared.was_contributory().then(|| shared.to_bytes())
    }
}

fn hex_of(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sample() -> SyncFile {
    let mut records = RecordSet::new();
    records.set(
        "b1",
        Kind::Bookmark,
        "title",
        json!("Example"),
        Stamp::new(1, 0, "dev-a"),
    );
    records.set(
        "b1",
        Kind::Bookmark,
        "url",
        json!("https://example.com/"),
        Stamp::new(1, 1, "dev-a"),
    );
    records.delete("b2", Kind::Bookmark, Stamp::new(2, 0, "dev-a"));
    SyncFile {
        device: "dev-a".into(),
        seq: 1,
        time: 1_700_000_000_000,
        content: Content::Change,
        records,
    }
}

#[test]
fn rustcrypto_passes_the_known_answers() {
    known_answers(&RustCrypto::default()).unwrap();
}

/// RustCrypto, but HKDF with an empty salt goes wrong: the kind of slip only a vector with an
/// empty salt (RFC 5869 test case 3, as every key derivation here uses) catches.
struct EmptySaltSlip(RustCrypto);

impl Crypto for EmptySaltSlip {
    fn random(&self, out: &mut [u8]) {
        self.0.random(out)
    }
    fn sha256(&self, data: &[u8]) -> Key {
        self.0.sha256(data)
    }
    fn hkdf_sha256(&self, ikm: &[u8], salt: &[u8], info: &[u8], out: &mut [u8]) {
        let salt: &[u8] = if salt.is_empty() { &[1] } else { salt };
        self.0.hkdf_sha256(ikm, salt, info, out)
    }
    fn aead_seal(&self, key: &Key, nonce: &[u8; 12], aad: &[u8], plaintext: &[u8]) -> Vec<u8> {
        self.0.aead_seal(key, nonce, aad, plaintext)
    }
    fn aead_open(&self, key: &Key, nonce: &[u8; 12], aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
        self.0.aead_open(key, nonce, aad, sealed)
    }
    fn x25519_public(&self, private: &Key) -> Key {
        self.0.x25519_public(private)
    }
    fn x25519(&self, private: &Key, peer_public: &Key) -> Option<Key> {
        self.0.x25519(private, peer_public)
    }
}

#[test]
fn known_answers_catch_hkdf_with_an_empty_salt() {
    let err = known_answers(&EmptySaltSlip(RustCrypto::default())).unwrap_err();
    assert!(err.starts_with("hkdf (empty salt and info)"), "{err}");
}

/// The format's own vectors: every platform's `Crypto` must derive the same keys and seal the
/// same file from the same random bytes. `format_vectors` gives them to every platform; these
/// are the same values, checked here directly.
#[test]
fn the_format_vectors() {
    let c = RustCrypto::fixed();
    let keys = EpochKeys::derive(&c, 1, [0x42; 32]);
    assert_eq!(
        hex_of(&keys.content_key),
        "a26409eb4516dd1065f1af5ae147cccb9b010dfd311d3bada58419be44983650",
        "content key"
    );
    let sealed = seal_file(&c, &keys, &sample());
    assert_eq!(sealed.len(), HEADER_LEN + 4096 + 16);
    assert_eq!(
        hex_of(&c.sha256(&sealed)),
        "5fef97f4151c88fd98c9024fc6ca8a9ba727e41f9373eb72ae2643195bb9fe71",
        "sealed file"
    );
    let next = EpochKeys::derive(&c, 2, [0x43; 32]);
    let device = DeviceKey::from_private(&c, [0x44; 32]);
    let bytes = legacy_key_file(&c, &keys, &next, &[device.public]);
    assert_eq!(
        hex_of(&c.sha256(&bytes)),
        "6bd341105f5a359cb55196005114f97aade4ae2d145fb4208fd04528abbd05cd",
        "key file"
    );
    // Its MAC is HMAC-SHA256 (HKDF's extract, the MAC key as salt) over the header and the
    // entries, expanded with the label, under a key HKDF derives from the epoch before's key.
    let info: &[u8] = b"little-browser sync key file mac";
    let mut mac_key = [0; 32];
    Hkdf::<Sha256>::new(Some(&[]), &keys.sync_key)
        .expand(info, &mut mac_key)
        .unwrap();
    let (signed, mac) = bytes.split_at(bytes.len() - 32);
    let (hmac, _) = Hkdf::<Sha256>::extract(Some(&mac_key), signed);
    let mut want = [0; 32];
    Hkdf::<Sha256>::from_prk(&hmac)
        .unwrap()
        .expand(info, &mut want)
        .unwrap();
    assert_eq!(mac, want);
    // Version 3, written by another device and sealed to both.
    let writer = DeviceKey::from_private(&c, [0x45; 32]);
    let v3 = key_file_v3(&c, &keys, &next, &writer, &[writer.public, device.public]);
    assert_eq!(
        hex_of(&c.sha256(&v3)),
        "cdd8436085599224f42f56ed08bd6685a2b5ef893615ce06a32752c47f36e711",
        "key file v3"
    );
    let v4 = key_file_v4(
        &c,
        &keys,
        &next,
        &writer,
        &[writer.public, device.public],
        42,
    );
    assert_eq!(
        hex_of(&c.sha256(&v4)),
        "6112f3ddec0bd2c025850bfbd29a86cb1b5d9b7520a2b78b04a85cd14fc0590b",
        "key file v4"
    );
    let v5 = key_file(
        &c,
        &keys,
        &next,
        &writer,
        &[writer.public, device.public],
        42,
    );
    assert_eq!(
        hex_of(&c.sha256(&v5)),
        "a4b4ea24ad0c27e74d4d365aabf364b80554944e5b9d68fcad15a1d70d1c684e",
        "key file v5"
    );
    assert_eq!(format_vectors(&RustCrypto::default()), Ok(()));
    let err = format_vectors(&EmptySaltSlip(RustCrypto::default())).unwrap_err();
    assert!(err.starts_with("content key"), "{err}");
}

#[test]
fn files_round_trip_and_refuse_other_keys() {
    let c = RustCrypto::default();
    let keys = EpochKeys::generate(&c, 1);
    let sealed = seal_file(&c, &keys, &sample());
    assert_eq!(open_file(&c, &keys, &sealed), Ok(sample()));
    let other = EpochKeys::generate(&c, 1);
    assert_eq!(open_file(&c, &other, &sealed), Err(FileError::Decrypt));
    let mut changed = sealed.clone();
    changed[HEADER_LEN + 3] ^= 0x80;
    assert_eq!(open_file(&c, &keys, &changed), Err(FileError::Decrypt));
}

#[test]
fn sealing_and_key_files_work_with_real_x25519() {
    let c = RustCrypto::default();
    let (laptop, phone, removed) = (
        DeviceKey::generate(&c),
        DeviceKey::generate(&c),
        DeviceKey::generate(&c),
    );
    let sealed = seal(&c, &phone.public, b"pairing", b"hello").unwrap();
    assert_eq!(open(&c, &phone, b"pairing", &sealed).unwrap(), b"hello");
    assert!(open(&c, &laptop, b"pairing", &sealed).is_none());
    // A small-order point gives no shared secret.
    assert!(seal(&c, &[0; 32], b"pairing", b"hello").is_none());

    let previous = EpochKeys::generate(&c, 3);
    let keys = EpochKeys::generate(&c, 4);
    let file = key_file_v4(
        &c,
        &previous,
        &keys,
        &laptop,
        &[laptop.public, phone.public],
        7,
    );
    assert_eq!(key_file_read_to(&file), Ok(Some(7)));
    // What the writer had read is under the MAC.
    let mut moved = file.clone();
    moved[45] ^= 1;
    assert!(!key_file_authentic(&c, &previous, &moved));
    assert!(key_file_authentic(&c, &previous, &file));
    assert!(!key_file_authentic(&c, &EpochKeys::generate(&c, 3), &file));
    let mut tampered = file.clone();
    *tampered.last_mut().unwrap() ^= 1;
    assert!(!key_file_authentic(&c, &previous, &tampered));
    assert_eq!(open_key_file(&c, &laptop, &file), Ok(keys.clone()));
    assert_eq!(open_key_file(&c, &phone, &file), Ok(keys.clone()));
    // The phone learns who wrote it and whom it went to; a file that claims another writer
    // opens for no one.
    let read = read_key_file(&c, &phone, None, &file).unwrap();
    assert_eq!(read.writer, Some(laptop.public));
    assert_eq!(read.recipients, Some(vec![laptop.public, phone.public]));
    let mut claimed = file.clone();
    claimed[6..38].copy_from_slice(&removed.public);
    assert_eq!(
        open_key_file(&c, &phone, &claimed),
        Err(KeyFileError::NotSealedToThisDevice)
    );
    let legacy = legacy_key_file(&c, &previous, &keys, &[phone.public]);
    assert_eq!(open_key_file(&c, &phone, &legacy), Ok(keys));
    assert_eq!(
        open_key_file(&c, &removed, &file),
        Err(KeyFileError::NotSealedToThisDevice)
    );
}

/// Version 5: every holder of the key checks each entry, and each recipient who wrote the file.
#[test]
fn version_5_key_files_work_with_real_x25519() {
    let c = RustCrypto::default();
    let (laptop, phone, removed) = (
        DeviceKey::generate(&c),
        DeviceKey::generate(&c),
        DeviceKey::generate(&c),
    );
    let previous = EpochKeys::generate(&c, 3);
    let keys = EpochKeys::generate(&c, 4);
    let to = [laptop.public, phone.public];
    let file = key_file(&c, &previous, &keys, &laptop, &to, 7);
    assert_eq!(key_file_read_to(&file), Ok(Some(7)));
    assert!(key_file_authentic(&c, &previous, &file));
    assert_eq!(open_key_file(&c, &phone, &file), Ok(keys.clone()));
    let read = read_key_file(&c, &phone, Some(&previous), &file).unwrap();
    assert!(read.firm && read.proven);
    assert_eq!(read.writer, Some(laptop.public));
    assert_eq!(read.recipients, Some(to.to_vec()));
    assert_eq!(
        open_key_file(&c, &removed, &file),
        Err(KeyFileError::NotSealedToThisDevice)
    );
    // Any changed byte shows, whoever reads it.
    for at in 0..file.len() {
        let mut changed = file.clone();
        changed[at] ^= 1;
        assert!(!key_file_authentic(&c, &previous, &changed), "byte {at}");
    }
}

#[test]
fn hex_helper_matches() {
    assert_eq!(hex_of(&hex("00ff10")), "00ff10");
}

/// BIP-39's own test vectors for 32 bytes of entropy (github.com/trezor/python-mnemonic,
/// vectors.json): the phrase's group id is the first half, its secret the second.
#[test]
fn recovery_phrases_match_bip39() {
    use lb_core::sync::recovery::RecoveryPhrase;
    let c = RustCrypto::default();
    let phrase = |byte: u8| RecoveryPhrase {
        group: [byte; 16],
        secret: [byte; 16],
    };
    let zero = phrase(0).words(&c).join(" ");
    assert_eq!(zero, format!("{}art", "abandon ".repeat(23)));
    let legal = "legal winner thank year wave sausage ";
    let expected = format!("{legal}worth useful {legal}worth useful {legal}worth title");
    assert_eq!(phrase(0x7f).words(&c).join(" "), expected);
    assert_eq!(RecoveryPhrase::parse(&c, &expected).unwrap(), phrase(0x7f));
    assert_eq!(
        phrase(0xff).words(&c).join(" "),
        format!("{}vote", "zoo ".repeat(23))
    );
}

#[test]
fn pairing_works_with_real_primitives() {
    use lb_core::sync::pairing::{GroupKey, Hello, KnownDevice, Pairing, Welcome};
    let c = RustCrypto::default();
    let phone = DeviceKey::generate(&c);
    let mut secret = [0; 32];
    c.random(&mut secret);
    let group_side = Pairing {
        secret,
        slot: [9; 32],
        expires: 1_700_000_600,
    };
    let new_side = group_side.clone();
    let hello = Hello {
        device: "phone".into(),
        name: "Pixel".into(),
        platform: "android".into(),
        public_key: phone.public,
        token: Some([5; 32]),
        reads: Some(4),
    };
    let got = group_side
        .open_hello(&c, &new_side.seal_hello(&c, &hello))
        .unwrap();
    assert_eq!(got, hello);
    let welcome = Welcome {
        group: [3; 16],
        route: "https://sync.littlebrowser.app".into(),
        incarnation: None,
        keys: vec![
            GroupKey {
                retired: Some(8),
                ..GroupKey::new(EpochKeys::generate(&c, 1))
            },
            GroupKey {
                to: Some(vec![phone.public]),
                ..GroupKey::new(EpochKeys::generate(&c, 2))
            },
        ],
        by: Some(phone.public),
        devices: vec![KnownDevice {
            id: "mac".into(),
            public_key: phone.public,
            token_hash: Some([6; 32]),
        }],
    };
    let answer = group_side
        .seal_welcome(&c, &got.public_key, &welcome)
        .unwrap();
    assert_eq!(new_side.open_welcome(&c, &phone, &answer), Ok(welcome));
}
