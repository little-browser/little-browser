// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The encrypted sync file (docs/design.md §8.4, §8.5): what a device uploads, as a change file,
//! a snapshot or its read marker. The route sees none of that: it is inside the encryption.
//!
//! ```text
//! header   version (1 byte) ‖ epoch (4 bytes, big-endian) ‖ salt (32 random bytes)
//! body     ChaCha20-Poly1305 under HKDF(content key, salt), zero nonce, the header as AAD, of:
//!          length (4 bytes, big-endian) ‖ content ‖ zeros up to the size bucket
//! ```
//!
//! The content is the JSON in version 1 and the JSON compressed with raw deflate in version 2
//! ([`COMPRESSED_FILE_VERSION`]), which makes a file several times smaller. A device writes
//! version 2 only once every device of the group reads it (the device record's `reads`,
//! `Engine`), since an older one can't read it. Size buckets are powers of two from 4 KB, so a
//! route sees only the padded size. The JSON:
//!
//! ```text
//! {"type": "change", "device": "<id>", "seq": <n>, "time": <millis>, "records": [
//!   {"id": "<id>", "kind": "bookmark", "deleted": [<millis>, <counter>, "<device>"],
//!    "fields": {"title": [<value>, [<millis>, <counter>, "<device>"]], …}}, …]}
//! {"type": "snapshot", …, "covers": {"<device>": <seq>, …}}
//! {"type": "marker", …, "merged": {"<device>": <seq>, …}, "records": []}
//! ```
//!
//! `deleted` is left out for a live record. Readers ignore keys they don't know, so later
//! versions can add some, and keep a type they don't know as [`Content::Other`].

use std::collections::BTreeMap;
use std::io::{Read, Write};

use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use flate2::Compression;
use serde_json::{json, Map, Value};

use super::clock::Stamp;
use super::crypto::Crypto;
use super::keys::{EpochKeys, ZERO_NONCE};
use super::records::{Field, Kind, Record, RecordSet};

/// The file format's version whose content is plain JSON.
pub const FILE_VERSION: u8 = 1;
/// The file format's version whose content is the JSON compressed with raw deflate.
pub const COMPRESSED_FILE_VERSION: u8 = 2;
/// What a device's record says it reads: 2, compressed files; 3, those and key files of version
/// 3; 4, key files of version 4 too ([`super::keys::KEY_FILE_VERSION`]).
pub const READS_FILE_VERSION: u8 = super::keys::KEY_FILE_VERSION;
/// The most a compressed file's JSON may take once decompressed: past the store's largest file
/// (200 MiB), so a file that decompresses to more isn't one of ours.
pub const MAX_FILE_JSON: u64 = 256 * 1024 * 1024;
/// The header's length: version, epoch, salt.
pub const HEADER_LEN: usize = 1 + 4 + 32;
/// The smallest size bucket.
pub const MIN_BUCKET: usize = 4096;

/// The smallest sync file's size: the header, the smallest bucket and the tag.
pub const MIN_FILE_LEN: usize = HEADER_LEN + MIN_BUCKET + 16;

const FILE_KEY_INFO: &[u8] = b"little-browser sync file";

/// Per device id, a change file number.
pub type Seqs = BTreeMap<String, u64>;

/// What kind of sync file it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// The records its device changed since its previous change file; `seq` numbers it.
    Change,
    /// The whole merged state, which includes every change file up to `covers` of each device.
    Snapshot { covers: Seqs },
    /// Its device's read marker: up to which change file of each device it has merged. No
    /// records.
    Marker { merged: Seqs },
    /// A type a newer version made.
    Other(String),
}

/// A sync file: who wrote it and when, what kind it is, and its records. For a change file `seq`
/// is its number in its device's sequence, from 1; for the other kinds, the device's latest
/// change file when it wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncFile {
    pub device: String,
    pub seq: u64,
    /// Wall-clock milliseconds when it was written.
    pub time: u64,
    pub content: Content,
    pub records: RecordSet,
}

/// Why a file couldn't be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileError {
    /// Shorter than a header and a tag.
    Truncated,
    /// Made by a newer version.
    Version(u8),
    /// Encrypted under another epoch than the keys given: open it with that epoch's keys.
    Epoch(u32),
    /// Its tag didn't match: changed, or not ours.
    Decrypt,
    /// It decrypted, but what is inside isn't a sync file.
    Format(String),
}

/// The padded size of a plaintext of `n` bytes: the next power of two from [`MIN_BUCKET`].
pub fn bucket(n: usize) -> usize {
    n.max(MIN_BUCKET).next_power_of_two()
}

pub(crate) fn stamp_json(s: &Stamp) -> Value {
    json!([s.millis, s.counter, s.device])
}

pub(crate) fn record_json(r: &Record) -> Value {
    let fields: Map<String, Value> = r
        .fields
        .iter()
        .map(|(name, f)| (name.clone(), json!([f.value, stamp_json(&f.stamp)])))
        .collect();
    let mut out = json!({"id": r.id, "kind": r.kind.name(), "fields": fields});
    if let Some(deleted) = &r.deleted {
        out["deleted"] = stamp_json(deleted);
    }
    out
}

fn format_error(what: &str) -> FileError {
    FileError::Format(what.to_string())
}

pub(crate) fn parse_stamp(v: &Value) -> Result<Stamp, FileError> {
    let bad = || format_error("bad stamp");
    match v.as_array().map(Vec::as_slice) {
        Some([millis, counter, device]) => Ok(Stamp {
            millis: millis.as_u64().ok_or_else(bad)?,
            counter: counter
                .as_u64()
                .and_then(|c| u32::try_from(c).ok())
                .ok_or_else(bad)?,
            device: device.as_str().ok_or_else(bad)?.to_string(),
        }),
        _ => Err(bad()),
    }
}

pub(crate) fn parse_record(v: &Value) -> Result<Record, FileError> {
    let id = v["id"].as_str().ok_or_else(|| format_error("record id"))?;
    let kind = v["kind"]
        .as_str()
        .ok_or_else(|| format_error("record kind"))?;
    let mut record = Record::new(id, Kind::from_name(kind));
    if let Some(fields) = v.get("fields") {
        let fields = fields
            .as_object()
            .ok_or_else(|| format_error("record fields"))?;
        for (name, field) in fields {
            match field.as_array().map(Vec::as_slice) {
                Some([value, stamp]) => {
                    let field = Field {
                        value: value.clone(),
                        stamp: parse_stamp(stamp)?,
                    };
                    record.fields.insert(name.clone(), field);
                }
                _ => return Err(format_error("bad field")),
            }
        }
    }
    if let Some(deleted) = v.get("deleted") {
        record.deleted = Some(parse_stamp(deleted)?);
    }
    Ok(record)
}

pub(crate) fn seqs_json(seqs: &Seqs) -> Value {
    Value::Object(seqs.iter().map(|(d, n)| (d.clone(), json!(n))).collect())
}

/// The largest number a file may have: far beyond any real one, and far below where the numbers
/// after it would run out. (It is also the largest every JSON reader keeps exact.)
pub(crate) const MAX_SEQ: u64 = 1 << 53;

/// Reads [`seqs_json`]'s format. A number no device can have reached makes it malformed.
pub(crate) fn parse_seqs(v: &Value, what: &str) -> Result<Seqs, FileError> {
    v.as_object()
        .ok_or_else(|| format_error(what))?
        .iter()
        .map(|(d, n)| Ok((d.clone(), parse_seq(n).ok_or_else(|| format_error(what))?)))
        .collect()
}

/// A file's number, or none for one past [`MAX_SEQ`].
pub(crate) fn parse_seq(v: &Value) -> Option<u64> {
    v.as_u64().filter(|n| *n <= MAX_SEQ)
}

fn to_json(file: &SyncFile) -> Vec<u8> {
    let records: Vec<Value> = file.records.records().map(record_json).collect();
    let mut v = json!({"device": file.device, "seq": file.seq, "time": file.time,
                       "records": records});
    v["type"] = match &file.content {
        Content::Change => json!("change"),
        Content::Snapshot { covers } => {
            v["covers"] = seqs_json(covers);
            json!("snapshot")
        }
        Content::Marker { merged } => {
            v["merged"] = seqs_json(merged);
            json!("marker")
        }
        Content::Other(name) => json!(name),
    };
    v.to_string().into_bytes()
}

fn from_json(bytes: &[u8]) -> Result<SyncFile, FileError> {
    let v: Value = serde_json::from_slice(bytes).map_err(|_| format_error("not JSON"))?;
    let device = v["device"].as_str().ok_or_else(|| format_error("device"))?;
    let seq = parse_seq(&v["seq"]).ok_or_else(|| format_error("seq"))?;
    let time = v["time"].as_u64().ok_or_else(|| format_error("time"))?;
    let content = match v["type"].as_str().ok_or_else(|| format_error("type"))? {
        "change" => Content::Change,
        "snapshot" => Content::Snapshot {
            covers: parse_seqs(&v["covers"], "covers")?,
        },
        "marker" => Content::Marker {
            merged: parse_seqs(&v["merged"], "merged")?,
        },
        other => Content::Other(other.to_string()),
    };
    let mut records = RecordSet::new();
    for r in v["records"]
        .as_array()
        .ok_or_else(|| format_error("records"))?
    {
        records.merge(&parse_record(r)?);
    }
    Ok(SyncFile {
        device: device.to_string(),
        seq,
        time,
        content,
        records,
    })
}

fn file_key(crypto: &dyn Crypto, keys: &EpochKeys, salt: &[u8]) -> [u8; 32] {
    let mut key = [0; 32];
    crypto.hkdf_sha256(&keys.content_key, salt, FILE_KEY_INFO, &mut key);
    key
}

/// Encrypts `file` under `keys` as plain JSON (version 1), padded to its size bucket.
pub fn seal_file(crypto: &dyn Crypto, keys: &EpochKeys, file: &SyncFile) -> Vec<u8> {
    seal(crypto, keys, FILE_VERSION, to_json(file))
}

/// Encrypts `file` under `keys` with its JSON compressed (version 2), padded to its size bucket:
/// only for a group whose every device reads version 2.
pub fn seal_file_compressed(crypto: &dyn Crypto, keys: &EpochKeys, file: &SyncFile) -> Vec<u8> {
    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(&to_json(file))
        .expect("compressing into memory");
    let compressed = encoder.finish().expect("compressing into memory");
    seal(crypto, keys, COMPRESSED_FILE_VERSION, compressed)
}

fn seal(crypto: &dyn Crypto, keys: &EpochKeys, version: u8, content: Vec<u8>) -> Vec<u8> {
    let len = u32::try_from(content.len()).expect("a sync file under 4 GB");
    let mut plaintext = Vec::with_capacity(bucket(content.len() + 4));
    plaintext.extend(len.to_be_bytes());
    plaintext.extend(content);
    plaintext.resize(bucket(plaintext.len()), 0);

    let mut header = vec![version];
    header.extend(keys.epoch.to_be_bytes());
    let mut salt = [0; 32];
    crypto.random(&mut salt);
    header.extend(salt);

    let key = file_key(crypto, keys, &salt);
    let body = crypto.aead_seal(&key, &ZERO_NONCE, &header, &plaintext);
    [header, body].concat()
}

/// The epoch a file is encrypted under, so the caller can find that epoch's keys.
pub fn file_epoch(bytes: &[u8]) -> Result<u32, FileError> {
    if bytes.len() < HEADER_LEN + 16 {
        return Err(FileError::Truncated);
    }
    if bytes[0] != FILE_VERSION && bytes[0] != COMPRESSED_FILE_VERSION {
        return Err(FileError::Version(bytes[0]));
    }
    Ok(u32::from_be_bytes(bytes[1..5].try_into().expect("4 bytes")))
}

/// Decrypts and reads a file with its epoch's keys.
pub fn open_file(
    crypto: &dyn Crypto,
    keys: &EpochKeys,
    bytes: &[u8],
) -> Result<SyncFile, FileError> {
    let epoch = file_epoch(bytes)?;
    if epoch != keys.epoch {
        return Err(FileError::Epoch(epoch));
    }
    let (header, body) = bytes.split_at(HEADER_LEN);
    let key = file_key(crypto, keys, &header[5..]);
    let plaintext = crypto
        .aead_open(&key, &ZERO_NONCE, header, body)
        .ok_or(FileError::Decrypt)?;
    let len = plaintext
        .get(..4)
        .map(|b| u32::from_be_bytes(b.try_into().expect("4 bytes")) as usize)
        .ok_or_else(|| format_error("no length"))?;
    let content = plaintext
        .get(4..4 + len)
        .ok_or_else(|| format_error("length past the end"))?;
    if header[0] == COMPRESSED_FILE_VERSION {
        from_json(&decompress(content)?)
    } else {
        from_json(content)
    }
}

/// A compressed file's JSON, up to [`MAX_FILE_JSON`].
fn decompress(content: &[u8]) -> Result<Vec<u8>, FileError> {
    decompress_at_most(content, MAX_FILE_JSON)
}

fn decompress_at_most(content: &[u8], most: u64) -> Result<Vec<u8>, FileError> {
    let mut json = Vec::new();
    DeflateDecoder::new(content)
        .take(most + 1)
        .read_to_end(&mut json)
        .map_err(|_| format_error("bad compression"))?;
    if json.len() as u64 > most {
        return Err(format_error("too large once decompressed"));
    }
    Ok(json)
}

#[cfg(test)]
mod tests {
    use super::super::crypto::fake::FakeCrypto;
    use super::*;

    fn st(millis: u64, device: &str) -> Stamp {
        Stamp::new(millis, 2, device)
    }

    fn sample() -> SyncFile {
        let mut records = RecordSet::new();
        records.set(
            "b1",
            Kind::Bookmark,
            "title",
            json!("Ünïcode \"quoted\""),
            st(5, "a"),
        );
        records.set(
            "b1",
            Kind::Bookmark,
            "url",
            json!("https://example.com/"),
            st(6, "a"),
        );
        records.set(
            "s1",
            Kind::Setting,
            "value",
            json!({"nested": [1, true, null]}),
            st(7, "b"),
        );
        records.delete("b2", Kind::BookmarkFolder, st(8, "a"));
        records.set(
            "n1",
            Kind::from_name("future_kind"),
            "x",
            json!(1),
            st(9, "c"),
        );
        SyncFile {
            device: "a".into(),
            seq: 42,
            time: 1_700_000_000_000,
            content: Content::Change,
            records,
        }
    }

    fn keys(c: &FakeCrypto, epoch: u32) -> EpochKeys {
        EpochKeys::derive(c, epoch, [9; 32])
    }

    #[test]
    fn a_file_round_trips_with_every_kind_of_value() {
        let c = FakeCrypto::default();
        let k = keys(&c, 1);
        let sealed = seal_file(&c, &k, &sample());
        assert_eq!(file_epoch(&sealed), Ok(1));
        assert_eq!(open_file(&c, &k, &sealed), Ok(sample()));
    }

    #[test]
    fn every_type_round_trips() {
        let c = FakeCrypto::default();
        let k = keys(&c, 1);
        let seqs: Seqs = [("a".to_string(), 3), ("b".to_string(), 0)].into();
        for content in [
            Content::Snapshot {
                covers: seqs.clone(),
            },
            Content::Marker {
                merged: seqs.clone(),
            },
            Content::Marker {
                merged: Seqs::new(),
            },
            Content::Other("later".into()),
        ] {
            let file = SyncFile {
                content,
                ..sample()
            };
            assert_eq!(open_file(&c, &k, &seal_file(&c, &k, &file)), Ok(file));
        }
    }

    #[test]
    fn files_are_padded_to_their_bucket() {
        assert_eq!(bucket(0), 4096);
        assert_eq!(bucket(4096), 4096);
        assert_eq!(bucket(4097), 8192);
        let c = FakeCrypto::default();
        let small = seal_file(&c, &keys(&c, 1), &sample());
        assert_eq!(small.len(), HEADER_LEN + 4096 + 16);
        let mut big = sample();
        for i in 0..100 {
            big.records.set(
                &format!("v{i}"),
                Kind::HistoryVisit,
                "url",
                json!("u"),
                st(1, "a"),
            );
        }
        let big = seal_file(&c, &keys(&c, 1), &big);
        let padded = big.len() - HEADER_LEN - 16;
        assert!(padded > 4096 && padded.is_power_of_two(), "{padded}");
    }

    #[test]
    fn the_same_file_encrypts_differently_each_time() {
        let c = FakeCrypto::default();
        let k = keys(&c, 1);
        assert_ne!(seal_file(&c, &k, &sample()), seal_file(&c, &k, &sample()));
    }

    #[test]
    fn a_file_of_another_epoch_names_its_epoch() {
        let c = FakeCrypto::default();
        let sealed = seal_file(&c, &keys(&c, 2), &sample());
        assert_eq!(
            open_file(&c, &keys(&c, 1), &sealed),
            Err(FileError::Epoch(2))
        );
    }

    #[test]
    fn changed_bytes_or_wrong_keys_fail_to_decrypt() {
        let c = FakeCrypto::default();
        let k = keys(&c, 1);
        let sealed = seal_file(&c, &k, &sample());
        for at in [5, HEADER_LEN, sealed.len() - 1] {
            let mut changed = sealed.clone();
            changed[at] ^= 1;
            assert_eq!(
                open_file(&c, &k, &changed),
                Err(FileError::Decrypt),
                "byte {at}"
            );
        }
        let other = EpochKeys::derive(&c, 1, [8; 32]);
        assert_eq!(open_file(&c, &other, &sealed), Err(FileError::Decrypt));
    }

    #[test]
    fn short_and_newer_files_are_refused() {
        assert_eq!(file_epoch(&[1; HEADER_LEN + 15]), Err(FileError::Truncated));
        let mut newer = vec![2; HEADER_LEN + 16];
        newer[0] = READS_FILE_VERSION + 1;
        assert_eq!(
            file_epoch(&newer),
            Err(FileError::Version(READS_FILE_VERSION + 1))
        );
    }

    /// Seals arbitrary plaintext as a file, to test what the reader makes of it.
    fn seal_plaintext(c: &FakeCrypto, k: &EpochKeys, plaintext: &[u8]) -> Vec<u8> {
        let mut header = vec![FILE_VERSION];
        header.extend(k.epoch.to_be_bytes());
        header.extend([3; 32]);
        let body = c.aead_seal(&file_key(c, k, &[3; 32]), &ZERO_NONCE, &header, plaintext);
        [header, body].concat()
    }

    fn read_json(json: &str) -> Result<SyncFile, FileError> {
        let c = FakeCrypto::default();
        let k = keys(&c, 1);
        let mut plaintext = (json.len() as u32).to_be_bytes().to_vec();
        plaintext.extend(json.as_bytes());
        open_file(&c, &k, &seal_plaintext(&c, &k, &plaintext))
    }

    #[test]
    fn bad_lengths_are_format_errors() {
        let c = FakeCrypto::default();
        let k = keys(&c, 1);
        assert_eq!(
            open_file(&c, &k, &seal_plaintext(&c, &k, &[0, 0])),
            Err(FileError::Format("no length".into()))
        );
        assert_eq!(
            open_file(&c, &k, &seal_plaintext(&c, &k, &[0, 0, 0, 9, b'{'])),
            Err(FileError::Format("length past the end".into()))
        );
    }

    #[test]
    fn readers_ignore_unknown_keys_and_accept_records_without_fields() {
        let file = read_json(
            r#"{"type": "change", "device": "d", "seq": 1, "time": 0, "later": true,
                "records": [{"id": "r", "kind": "space", "extra": 1}]}"#,
        )
        .unwrap();
        assert_eq!(file.records.get("r").unwrap().kind, Kind::Space);
    }

    #[test]
    fn malformed_contents_are_format_errors() {
        let cases = [
            ("nope", "not JSON"),
            (
                r#"{"type": "change", "seq": 1, "time": 0, "records": []}"#,
                "device",
            ),
            (
                r#"{"type": "change", "device": "d", "seq": -1, "time": 0, "records": []}"#,
                "seq",
            ),
            (
                r#"{"type": "change", "device": "d", "seq": 1, "time": 0}"#,
                "records",
            ),
            (
                r#"{"type": "change", "device": "d", "seq": 1, "records": []}"#,
                "time",
            ),
            (
                r#"{"device": "d", "seq": 1, "time": 0, "records": []}"#,
                "type",
            ),
            (
                r#"{"type": "snapshot", "device": "d", "seq": 1, "time": 0, "records": []}"#,
                "covers",
            ),
            (
                r#"{"type": "marker", "device": "d", "seq": 1, "time": 0, "records": [], "merged": {"a": "x"}}"#,
                "merged",
            ),
            (
                r#"{"type": "change", "device": "d", "seq": 1, "time": 0, "records": [{"kind": "space"}]}"#,
                "record id",
            ),
            (
                r#"{"type": "change", "device": "d", "seq": 1, "time": 0, "records": [{"id": "r"}]}"#,
                "record kind",
            ),
            (
                r#"{"type": "change", "device": "d", "seq": 1, "time": 0, "records": [{"id": "r", "kind": "space", "fields": []}]}"#,
                "record fields",
            ),
            (
                r#"{"type": "change", "device": "d", "seq": 1, "time": 0, "records": [{"id": "r", "kind": "space", "fields": {"a": [1]}}]}"#,
                "bad field",
            ),
            (
                r#"{"type": "change", "device": "d", "seq": 1, "time": 0, "records": [{"id": "r", "kind": "space", "fields": {"a": [1, [1, 4294967296, "d"]]}}]}"#,
                "bad stamp",
            ),
            (
                r#"{"type": "change", "device": "d", "seq": 1, "time": 0, "records": [{"id": "r", "kind": "space", "deleted": [1, 2]}]}"#,
                "bad stamp",
            ),
        ];
        for (json, why) in cases {
            assert_eq!(
                read_json(json),
                Err(FileError::Format(why.into())),
                "{json}"
            );
        }
    }

    #[test]
    fn a_compressed_file_round_trips_every_type() {
        let c = FakeCrypto::default();
        let k = keys(&c, 1);
        let seqs: Seqs = [("a".to_string(), 3)].into();
        for content in [
            Content::Change,
            Content::Snapshot {
                covers: seqs.clone(),
            },
            Content::Marker { merged: seqs },
            Content::Other("later".into()),
        ] {
            let file = SyncFile {
                content,
                ..sample()
            };
            let sealed = seal_file_compressed(&c, &k, &file);
            assert_eq!(sealed[0], COMPRESSED_FILE_VERSION);
            assert_eq!(file_epoch(&sealed), Ok(1));
            assert_eq!(open_file(&c, &k, &sealed), Ok(file));
        }
    }

    #[test]
    fn compressing_makes_a_large_file_several_times_smaller() {
        let c = FakeCrypto::default();
        let k = keys(&c, 1);
        let mut big = sample();
        for i in 0..2000 {
            big.records.set(
                &format!("v{i}"),
                Kind::HistoryVisit,
                "url",
                json!(format!("https://example.com/page/{i}")),
                st(i, "a"),
            );
        }
        let plain = seal_file(&c, &k, &big).len();
        let compressed = seal_file_compressed(&c, &k, &big).len();
        assert!(compressed * 4 <= plain, "{compressed} of {plain}");
        assert_eq!(
            open_file(&c, &k, &seal_file_compressed(&c, &k, &big)),
            Ok(big)
        );
    }

    /// Seals `content` as a compressed file's, to test what the reader makes of it.
    fn seal_compressed_content(c: &FakeCrypto, k: &EpochKeys, content: &[u8]) -> Vec<u8> {
        seal(c, k, COMPRESSED_FILE_VERSION, content.to_vec())
    }

    #[test]
    fn bad_compression_is_a_format_error() {
        let c = FakeCrypto::default();
        let k = keys(&c, 1);
        let sealed = seal_compressed_content(&c, &k, &[0xff; 64]);
        assert_eq!(
            open_file(&c, &k, &sealed),
            Err(FileError::Format("bad compression".into()))
        );
    }

    #[test]
    fn compressed_content_past_the_limit_is_refused() {
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder.write_all(&[b' '; 2048]).unwrap();
        let bomb = encoder.finish().unwrap();
        assert_eq!(decompress_at_most(&bomb, 2048).map(|j| j.len()), Ok(2048));
        assert_eq!(
            decompress_at_most(&bomb, 2047),
            Err(FileError::Format("too large once decompressed".into()))
        );
    }

    #[test]
    fn a_plain_file_reads_with_a_compressed_header_only_if_it_was_compressed() {
        // The version is in the authenticated header: changing it fails to decrypt.
        let c = FakeCrypto::default();
        let k = keys(&c, 1);
        let mut sealed = seal_file(&c, &k, &sample());
        sealed[0] = COMPRESSED_FILE_VERSION;
        assert_eq!(open_file(&c, &k, &sealed), Err(FileError::Decrypt));
    }
}
