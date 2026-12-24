// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Sync (docs/design.md §8): local-first and end-to-end encrypted, through Little Browser's sync
//! store, which holds only ciphertext, or the user's own storage. The core is sans-IO: it
//! builds and reads the files and decides what to send; the shell moves the bytes and keeps the
//! time.
//!
//! The data itself (§8.3): [`records`] holds records whose fields carry [`clock`] stamps and
//! merges them; [`tree`] reads parents and order from them; [`position`] makes the order keys.
//! Encryption (§8.5): [`crypto`] is the platform's primitives, [`keys`] the sync and device keys
//! and the epoch's key file, [`keyring`] which of its keys the group goes by, [`file`] the
//! encrypted file a device uploads. Over a route (§8.4):
//! [`engine`] is one device's side of it, [`schedule`] when it checks again, [`store`] the
//! client of Little Browser's sync store (§8.8), [`driver`] a whole check of it, request by
//! request, and [`status`] what Settings → Sync says of it. [`pairing`] adds a device to a
//! group (§8.6) by a code [`typed`] on the new device,
//! [`join`] is the new device's side of it through the sync store, and [`recovery`] is the
//! recovery phrase (§8.7). [`told`] is what a device's user knows of the phrase and the devices.

pub mod clock;
pub mod crypto;
pub mod driver;
pub mod engine;
#[cfg(test)]
pub(crate) mod fake_store;
pub mod file;
pub mod history;
pub mod ids;
pub mod join;
pub mod keyed;
mod keyring;
pub mod keys;
pub mod mirror;
pub mod own_copy;
pub mod pairing;
pub mod pinned;
pub mod position;
pub mod profiles;
pub mod records;
pub mod recovery;
pub mod restore;
pub mod schedule;
pub mod sent;
pub mod settings;
pub mod spaces;
pub mod status;
pub mod store;
pub mod tabs;
pub mod today;
pub mod told;
pub mod tree;
pub mod typed;
