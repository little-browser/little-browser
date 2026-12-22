// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Little Browser's sync store (docs/design.md §8.8): end-to-end-encrypted sync files and
//! pairing slots, kept for the devices of each sync group. It can read none of them.
//!
//! - `service`: the protocol, one request at a time, over a `storage::Storage`.
//! - `releases`: the published releases, which checks are counted by.
//! - `fs`: storage in a folder, for the standalone store (`src/main.rs`, `server`).
//! - The AWS storage and Lambda functions are the `sync-store-aws` crate.

pub mod fs;
pub mod ids;
pub mod limits;
pub mod rate;
pub mod releases;
pub mod server;
pub mod service;
pub mod signed;
pub mod storage;

#[cfg(any(test, feature = "conformance"))]
pub mod conformance;

#[cfg(test)]
mod service_tests;
