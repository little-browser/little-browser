// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/sync_start.h"

namespace lb {

bool SyncStart::Update(bool ready) {
  if (!ready) {
    started_ = false;
    return false;
  }
  if (started_) {
    return false;
  }
  started_ = true;
  return true;
}

MirrorTargets::MirrorTargets() = default;
MirrorTargets::~MirrorTargets() = default;

void MirrorTargets::Exported(const std::string& mirror) {
  ++exports_[mirror];
}

void MirrorTargets::Deleted() {
  ++deletes_;
}

int MirrorTargets::Asked(const std::string& mirror) const {
  const auto it = exports_.find(mirror);
  return deletes_ + (it == exports_.end() ? 0 : it->second);
}

bool MirrorTargets::Current(const std::string& mirror, int asked) const {
  return Asked(mirror) == asked;
}

}  // namespace lb
