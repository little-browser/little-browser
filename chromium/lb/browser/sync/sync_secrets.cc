// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/sync_secrets.h"

#include <cstdint>
#include <optional>
#include <string>
#include <vector>

#include "base/base64.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/values.h"

namespace lb {
namespace {

std::string Encode(const rust::Vec<uint8_t>& bytes) {
  return base::Base64Encode(std::string(bytes.begin(), bytes.end()));
}

std::optional<rust::Vec<uint8_t>> Decode(const std::string* text) {
  if (!text) {
    return std::nullopt;
  }
  std::optional<std::vector<uint8_t>> bytes = base::Base64Decode(*text);
  if (!bytes) {
    return std::nullopt;
  }
  rust::Vec<uint8_t> out;
  for (uint8_t b : *bytes) {
    out.push_back(b);
  }
  return out;
}

}  // namespace

std::string SerializeSyncSecrets(const core::SyncSecrets& secrets) {
  base::ListValue keys;
  for (const core::SyncEpochKey& k : secrets.keys) {
    keys.Append(base::ListValue().Append(static_cast<int>(k.epoch)).Append(Encode(k.sync_key)));
  }
  base::DictValue dict;
  dict.Set("device_private_key", Encode(secrets.device_private_key));
  dict.Set("token", Encode(secrets.token));
  dict.Set("keys", std::move(keys));
  if (!secrets.phrase_key.empty()) {
    dict.Set("phrase_key", Encode(secrets.phrase_key));
  }
  return base::WriteJson(dict).value_or(std::string());
}

std::optional<core::SyncSecrets> ParseSyncSecrets(const std::string& text) {
  std::optional<base::Value> value = base::JSONReader::Read(text, base::JSON_PARSE_RFC);
  if (!value || !value->is_dict()) {
    return std::nullopt;
  }
  const base::DictValue& dict = value->GetDict();
  std::optional<rust::Vec<uint8_t>> device_private_key =
      Decode(dict.FindString("device_private_key"));
  std::optional<rust::Vec<uint8_t>> token = Decode(dict.FindString("token"));
  const base::ListValue* keys = dict.FindList("keys");
  if (!device_private_key || !token || !keys) {
    return std::nullopt;
  }
  core::SyncSecrets secrets;
  secrets.device_private_key = std::move(*device_private_key);
  secrets.token = std::move(*token);
  // Only while a recovery phrase made here still needs it.
  if (const base::Value* phrase = dict.Find("phrase_key")) {
    std::optional<rust::Vec<uint8_t>> phrase_key = Decode(phrase->GetIfString());
    if (!phrase_key) {
      return std::nullopt;
    }
    secrets.phrase_key = std::move(*phrase_key);
  }
  for (const base::Value& key : *keys) {
    const base::ListValue* pair = key.GetIfList();
    if (!pair || pair->size() != 2 || !(*pair)[0].is_int() || (*pair)[0].GetInt() < 0) {
      return std::nullopt;
    }
    std::optional<rust::Vec<uint8_t>> sync_key = Decode((*pair)[1].GetIfString());
    if (!sync_key) {
      return std::nullopt;
    }
    secrets.keys.push_back(
        core::SyncEpochKey{static_cast<uint32_t>((*pair)[0].GetInt()), std::move(*sync_key)});
  }
  return secrets;
}

}  // namespace lb
