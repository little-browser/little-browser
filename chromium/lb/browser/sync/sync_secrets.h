// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_SYNC_SECRETS_H_
#define LB_BROWSER_SYNC_SYNC_SECRETS_H_

#include <optional>
#include <string>

#include "lb/core_bridge/sync.rs.h"

namespace lb {

// A sync session's secrets (the device's private key, its store token, every epoch's key and, for
// a while, the key of a recovery phrase made here) as the plaintext sync_service.cc encrypts with
// Chromium's OS crypt: JSON with base64 values.
std::string SerializeSyncSecrets(const core::SyncSecrets& secrets);

// The secrets back; nullopt for anything that isn't what SerializeSyncSecrets writes.
std::optional<core::SyncSecrets> ParseSyncSecrets(const std::string& text);

}  // namespace lb

#endif  // LB_BROWSER_SYNC_SYNC_SECRETS_H_
