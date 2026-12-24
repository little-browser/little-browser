// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/unlock/away_time.h"

#include <algorithm>
#include <utility>

namespace lb {

base::TimeDelta AwayTime::Since(const Look& look) {
  const bool still_paused = std::exchange(paused_, look.paused);
  if (!still_paused || !since_) {
    const base::TimeDelta used =
        look.display_kept_on && !look.paused ? look.now : look.now - look.idle;
    since_ = std::max(since_.value_or(used), used);
  }
  return *since_;
}

}  // namespace lb
