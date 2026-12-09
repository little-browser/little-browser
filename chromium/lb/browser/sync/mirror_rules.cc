// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/mirror_rules.h"

#include <optional>
#include <utility>

#include "base/json/json_reader.h"

namespace lb {

std::vector<std::string> AddedKeys(std::string_view known_json, std::string_view local_json) {
  const std::optional<base::Value> known = base::JSONReader::Read(known_json, base::JSON_PARSE_RFC);
  const std::optional<base::Value> local = base::JSONReader::Read(local_json, base::JSON_PARSE_RFC);
  std::vector<std::string> added;
  if (!local || !local->is_dict()) {
    return added;
  }
  const base::DictValue* had = known && known->is_dict() ? &known->GetDict() : nullptr;
  for (const auto [key, value] : local->GetDict()) {
    if (!had || !had->contains(key)) {
      added.push_back(key);
    }
  }
  return added;
}

HistoryVisits::HistoryVisits() = default;
HistoryVisits::~HistoryVisits() = default;

bool HistoryVisits::Read(int started, base::DictValue visits) {
  if (started != edits_) {
    return false;
  }
  visits_ = std::move(visits);
  loaded_ = true;
  return true;
}

bool HistoryVisits::Set(const std::string& key, base::Value value) {
  const bool added = !visits_.contains(key);
  visits_.Set(key, std::move(value));
  ++edits_;
  return added;
}

void HistoryVisits::Remove(const std::string& key) {
  visits_.Remove(key);
  ++edits_;
}

AppliedItems::AppliedItems() = default;
AppliedItems::~AppliedItems() = default;

void AppliedItems::Set(const std::string& key, base::Value value, base::Time now) {
  items_[key] = Item{std::move(value), now};
}

void AppliedItems::Removed(const std::string& key, base::Time now) {
  items_[key] = Item{std::nullopt, now};
}

base::DictValue AppliedItems::Overlay(base::DictValue model, base::Time now) {
  for (auto it = items_.begin(); it != items_.end();) {
    const base::Value* has = model.Find(it->first);
    const bool arrived = it->second.value ? has && *has == *it->second.value : !has;
    if (arrived || now - it->second.at > kHeldFor) {
      it = items_.erase(it);
      continue;
    }
    if (it->second.value) {
      model.Set(it->first, it->second.value->Clone());
    } else {
      model.Remove(it->first);
    }
    ++it;
  }
  return model;
}

ExtensionInstalls::ExtensionInstalls() = default;
ExtensionInstalls::~ExtensionInstalls() = default;

bool ExtensionInstalls::Start(const std::string& id, const std::string& name) {
  if (installing_.contains(id)) {
    return false;
  }
  installing_.insert(id);
  failed_.erase(id);
  listed_[id] = name;
  return true;
}

void ExtensionInstalls::Ended(const std::string& id, bool installed) {
  if (!installing_.erase(id)) {
    return;  // forgotten meanwhile
  }
  if (installed) {
    listed_.erase(id);
  } else {
    failed_[id] = listed_[id];
  }
}

void ExtensionInstalls::Forget(const std::string& id) {
  listed_.erase(id);
  installing_.erase(id);
  failed_.erase(id);
}

std::map<std::string, std::string> ExtensionInstalls::TakeFailed() {
  return std::exchange(failed_, {});
}

}  // namespace lb
