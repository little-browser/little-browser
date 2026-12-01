// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/tabs/load_progress.h"

#include "lb/core_bridge/tabs.rs.h"

namespace lb {

namespace {

core::PageLoad ToCore(const PageLoad& load) {
  return core::PageLoad{.loading = load.loading, .progress = load.progress};
}

core::LoadProgressLine ToCore(const LoadProgressLine& line) {
  return core::LoadProgressLine{
      .visible = line.visible, .fraction = line.fraction, .finishing = line.finishing};
}

LoadProgressLine FromCore(const core::LoadProgressLine& line) {
  return {.visible = line.visible, .fraction = line.fraction, .finishing = line.finishing};
}

}  // namespace

int LoadProgressHeight() {
  return core::load_progress_height();
}

base::TimeDelta LoadProgressGrowDuration() {
  return base::Milliseconds(core::load_progress_grow_ms());
}

base::TimeDelta LoadProgressFadeDuration() {
  return base::Milliseconds(core::load_progress_fade_ms());
}

void LoadProgress::Reset(const PageLoad& load) {
  line_ = FromCore(core::load_progress_reset(ToCore(load)));
}

void LoadProgress::Update(const PageLoad& load) {
  line_ = FromCore(core::load_progress_update(ToCore(line_), ToCore(load)));
}

void LoadProgress::FadedOut() {
  line_ = FromCore(core::load_progress_faded_out(ToCore(line_)));
}

}  // namespace lb
