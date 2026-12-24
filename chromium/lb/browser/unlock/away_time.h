// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UNLOCK_AWAY_TIME_H_
#define LB_BROWSER_UNLOCK_AWAY_TIME_H_

#include <optional>

#include "base/time/time.h"

namespace lb {

// Since when nobody has been at the computer, for the browser lock (docs/ux.md "Device unlock"):
// from the last input in any app. Unit tested in away_time_unittest.cc.
class AwayTime {
 public:
  // The computer at one look.
  struct Look {
    // Now, on a clock that runs on through sleep (boot_clock.h), and how long ago the last key or
    // pointer input was.
    base::TimeDelta now;
    base::TimeDelta idle;
    // Its own lock screen is up, or it is going to sleep.
    bool paused = false;
    // The browser keeps the display on, as a playing video does: it is being watched.
    bool display_kept_on = false;
  };

  // Since when they are away, as of `look`: the last input, or the last look at a video if that was
  // later. While the computer is paused, and at the first look after, it is still the time from
  // before: what is typed to come back is no use of the browser.
  base::TimeDelta Since(const Look& look);

 private:
  // None before the first look.
  std::optional<base::TimeDelta> since_;
  bool paused_ = false;
};

}  // namespace lb

#endif  // LB_BROWSER_UNLOCK_AWAY_TIME_H_
