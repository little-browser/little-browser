// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The store's limits (docs/design.md §8.8), each settable by an environment variable.

const MIB: u64 = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Bytes stored per group. Also the largest file.
    pub group_bytes: u64,
    /// The largest file sent in the upload request itself; larger ones go through an upload
    /// address.
    pub inline_upload_bytes: u64,
    /// Files committed per group per clock hour.
    pub uploads_per_hour: u32,
    /// Bytes downloaded per group per UTC day.
    pub download_bytes_per_day: u64,
    /// Days after the last device connected that a group is deleted.
    pub retention_days: u64,
    /// Proof-of-work difficulty, in leading zero bits, to create a group.
    pub group_pow_bits: u8,
    /// … and a pairing slot: as much as a group, since the 1000 slots typed codes pick from are
    /// shared by every group on the store.
    pub pairing_pow_bits: u8,
    /// Pairing slots one client address may make in `pairing_address_seconds` (0: no limit).
    /// Counted in memory, or by a storage shared by several processes in itself.
    pub pairing_slots_per_address: u32,
    pub pairing_address_seconds: u64,
    /// How long a challenge can be solved for.
    pub challenge_seconds: u64,
    /// How long a pairing slot can be read after it was created.
    pub pairing_seconds: u64,
    pub pairing_bytes: u64,
    /// Write tokens per group: one per device and one for the recovery key.
    pub group_tokens: usize,
    /// How long a token that another let in stays when a device keeps only the tokens it names
    /// (`POST …/tokens/keep`) without naming it: time for the device being added to put its
    /// device record on the route.
    pub token_grace_seconds: u64,
    /// How long upload and download addresses work.
    pub address_seconds: u64,
    /// Most files in one file list.
    pub list_files: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            group_bytes: 200 * MIB,
            inline_upload_bytes: 4 * MIB,
            uploads_per_hour: 600,
            download_bytes_per_day: 1024 * MIB,
            retention_days: 365,
            // About 4 million hashes on average: a second or two on a phone, once per group and once
            // per pairing code.
            group_pow_bits: 22,
            pairing_pow_bits: 22,
            // A person pairs a few devices, each code trying at most 10 slots.
            pairing_slots_per_address: 30,
            pairing_address_seconds: 300,
            challenge_seconds: 600,
            pairing_seconds: 600,
            pairing_bytes: 4096,
            group_tokens: 16,
            token_grace_seconds: 86_400,
            address_seconds: 300,
            list_files: 1000,
        }
    }
}

impl Limits {
    /// The defaults, with any of these set: `SYNC_STORE_GROUP_BYTES`,
    /// `SYNC_STORE_INLINE_UPLOAD_BYTES`, `SYNC_STORE_UPLOADS_PER_HOUR`,
    /// `SYNC_STORE_DOWNLOAD_BYTES_PER_DAY`, `SYNC_STORE_RETENTION_DAYS`,
    /// `SYNC_STORE_GROUP_POW_BITS`, `SYNC_STORE_PAIRING_POW_BITS`,
    /// `SYNC_STORE_PAIRING_SLOTS_PER_ADDRESS`.
    pub fn from_env(var: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        fn set<T: std::str::FromStr>(
            var: &impl Fn(&str) -> Option<String>,
            name: &str,
            field: &mut T,
        ) -> Result<(), String> {
            if let Some(value) = var(name) {
                *field = value
                    .trim()
                    .parse()
                    .map_err(|_| format!("{name}: not a valid number"))?;
            }
            Ok(())
        }
        let mut limits = Self::default();
        set(&var, "SYNC_STORE_GROUP_BYTES", &mut limits.group_bytes)?;
        set(
            &var,
            "SYNC_STORE_INLINE_UPLOAD_BYTES",
            &mut limits.inline_upload_bytes,
        )?;
        set(
            &var,
            "SYNC_STORE_UPLOADS_PER_HOUR",
            &mut limits.uploads_per_hour,
        )?;
        set(
            &var,
            "SYNC_STORE_DOWNLOAD_BYTES_PER_DAY",
            &mut limits.download_bytes_per_day,
        )?;
        set(
            &var,
            "SYNC_STORE_RETENTION_DAYS",
            &mut limits.retention_days,
        )?;
        set(
            &var,
            "SYNC_STORE_GROUP_POW_BITS",
            &mut limits.group_pow_bits,
        )?;
        set(
            &var,
            "SYNC_STORE_PAIRING_POW_BITS",
            &mut limits.pairing_pow_bits,
        )?;
        set(
            &var,
            "SYNC_STORE_PAIRING_SLOTS_PER_ADDRESS",
            &mut limits.pairing_slots_per_address,
        )?;
        if limits.group_pow_bits > 32 || limits.pairing_pow_bits > 32 {
            return Err("proof-of-work bits: at most 32".into());
        }
        if limits.inline_upload_bytes > limits.group_bytes {
            return Err("SYNC_STORE_INLINE_UPLOAD_BYTES: more than SYNC_STORE_GROUP_BYTES".into());
        }
        Ok(limits)
    }

    pub fn retention_seconds(&self) -> u64 {
        self.retention_days * 86_400
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        move |name| map.get(name).cloned()
    }

    #[test]
    fn defaults_match_the_design() {
        let limits = Limits::from_env(env(&[])).unwrap();
        assert_eq!(limits, Limits::default());
        assert_eq!(limits.group_bytes, 200 * MIB);
        assert_eq!(limits.inline_upload_bytes, 4 * MIB);
        assert_eq!(limits.download_bytes_per_day, 1024 * MIB);
        assert_eq!(limits.retention_seconds(), 365 * 86_400);
        assert_eq!(limits.group_pow_bits, 22);
        assert_eq!(limits.pairing_pow_bits, 22);
        assert_eq!(limits.pairing_slots_per_address, 30);
        assert_eq!(limits.pairing_address_seconds, 300);
    }

    #[test]
    fn environment_overrides() {
        let limits = Limits::from_env(env(&[
            ("SYNC_STORE_GROUP_BYTES", "1000"),
            ("SYNC_STORE_INLINE_UPLOAD_BYTES", "100"),
            ("SYNC_STORE_UPLOADS_PER_HOUR", " 7 "),
            ("SYNC_STORE_DOWNLOAD_BYTES_PER_DAY", "5000"),
            ("SYNC_STORE_RETENTION_DAYS", "30"),
            ("SYNC_STORE_GROUP_POW_BITS", "4"),
            ("SYNC_STORE_PAIRING_POW_BITS", "2"),
            ("SYNC_STORE_PAIRING_SLOTS_PER_ADDRESS", "0"),
        ]))
        .unwrap();
        assert_eq!(limits.group_bytes, 1000);
        assert_eq!(limits.inline_upload_bytes, 100);
        assert_eq!(limits.uploads_per_hour, 7);
        assert_eq!(limits.download_bytes_per_day, 5000);
        assert_eq!(limits.retention_days, 30);
        assert_eq!(limits.group_pow_bits, 4);
        assert_eq!(limits.pairing_pow_bits, 2);
        assert_eq!(limits.pairing_slots_per_address, 0);
    }

    #[test]
    fn bad_values_are_errors() {
        let err = Limits::from_env(env(&[("SYNC_STORE_RETENTION_DAYS", "a year")])).unwrap_err();
        assert!(err.contains("SYNC_STORE_RETENTION_DAYS"));
        assert!(Limits::from_env(env(&[("SYNC_STORE_GROUP_POW_BITS", "33")])).is_err());
        assert!(Limits::from_env(env(&[("SYNC_STORE_PAIRING_POW_BITS", "40")])).is_err());
        assert!(Limits::from_env(env(&[("SYNC_STORE_PAIRING_SLOTS_PER_ADDRESS", "-1")])).is_err());
        assert!(Limits::from_env(env(&[("SYNC_STORE_INLINE_UPLOAD_BYTES", "999999999")])).is_err());
    }
}
