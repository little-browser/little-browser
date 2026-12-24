// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/unlock/away_time.h"

#include "base/time/time.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

constexpr base::TimeDelta kNow = base::Hours(5);

TEST(AwayTimeTest, FromTheLastInput) {
  AwayTime away;
  EXPECT_EQ(away.Since({.now = kNow, .idle = base::Minutes(3)}), kNow - base::Minutes(3));
  EXPECT_EQ(away.Since({.now = kNow + base::Minutes(1), .idle = base::Seconds(2)}),
            kNow + base::Seconds(58));
}

TEST(AwayTimeTest, AVideoCountsAsUse) {
  AwayTime away;
  EXPECT_EQ(away.Since({.now = kNow, .idle = base::Hours(1), .display_kept_on = true}), kNow);
  // It ends: whoever watched it was there until then.
  EXPECT_EQ(away.Since({.now = kNow + base::Seconds(15), .idle = base::Hours(1)}), kNow);
  EXPECT_EQ(away.Since({.now = kNow + base::Minutes(9), .idle = base::Hours(1)}), kNow);
  // The next input is later still.
  EXPECT_EQ(away.Since({.now = kNow + base::Minutes(9), .idle = base::Seconds(1)}),
            kNow + base::Minutes(9) - base::Seconds(1));
}

// The password typed on the Mac's lock screen is input too, but not a use of the browser.
TEST(AwayTimeTest, TheMacsOwnLockScreenDoesntStartItAgain) {
  AwayTime away;
  const base::TimeDelta left = kNow - base::Seconds(10);
  EXPECT_EQ(away.Since({.now = kNow, .idle = base::Seconds(10), .paused = true}), left);
  EXPECT_EQ(away.Since({.now = kNow + base::Hours(1), .idle = base::Seconds(1), .paused = true}),
            left);
  // The first look after says how long it was; from the next on, it is the last input again.
  EXPECT_EQ(away.Since({.now = kNow + base::Hours(2), .idle = base::Seconds(1)}), left);
  EXPECT_EQ(away.Since({.now = kNow + base::Hours(2), .idle = base::Seconds(1)}),
            kNow + base::Hours(2) - base::Seconds(1));
}

// Whatever keeps the display on, a Mac put to sleep isn't watched.
TEST(AwayTimeTest, AVideoDoesntCountOnceItIsPaused) {
  AwayTime away;
  EXPECT_EQ(away.Since({.now = kNow,
                        .idle = base::Minutes(20),
                        .paused = true,
                        .display_kept_on = true}),
            kNow - base::Minutes(20));
}

}  // namespace
}  // namespace lb
