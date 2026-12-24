// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/unlock/lock_looks.h"

#include <optional>

#include "base/time/time.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

TEST(NextLookInTest, OnlyWhenSomethingCouldChange) {
  EXPECT_EQ(NextLookIn({.never = true}), std::nullopt);
  EXPECT_EQ(NextLookIn({.never = true, .locked = true, .in_front = true, .would_ask = true}),
            std::nullopt);
  // Locked: only to see someone come to a browser that locked in front.
  EXPECT_EQ(NextLookIn({.locked = true, .in_front = true, .would_ask = true}), base::Seconds(1));
  EXPECT_EQ(NextLookIn({.locked = true, .in_front = true}), std::nullopt);
  EXPECT_EQ(NextLookIn({.locked = true, .would_ask = true}), std::nullopt);
  // It never locks by time, but does once the computer has a password.
  EXPECT_EQ(NextLookIn({.only_start = true, .unlocked = true}), std::nullopt);
  EXPECT_EQ(NextLookIn({.only_start = true}), base::Seconds(15));
}

TEST(NextLookInTest, AsTheTimeIsUpButNotAllTheTime) {
  EXPECT_EQ(NextLookIn({.unlocked = true}), base::Seconds(15));
  EXPECT_EQ(NextLookIn({.unlocked = true, .due_in = base::Minutes(4)}), base::Seconds(15));
  EXPECT_EQ(NextLookIn({.unlocked = true, .due_in = base::Seconds(3)}), base::Seconds(3));
  EXPECT_EQ(NextLookIn({.unlocked = true, .due_in = base::TimeDelta()}), base::Milliseconds(100));
}

constexpr base::TimeDelta kNow = base::Hours(5);

TEST(UnlockAsksTest, OnceEachTimeItComesToTheFront) {
  UnlockAsks asks;
  asks.OnLocked();
  EXPECT_TRUE(asks.would_ask());
  EXPECT_TRUE(asks.OnFront(kNow));
  asks.OnAsked();
  EXPECT_FALSE(asks.would_ask());
  asks.OnEnded(kNow);
  EXPECT_FALSE(asks.OnFront(kNow + base::Hours(1)));
  asks.OnLeftFront();
  EXPECT_TRUE(asks.OnFront(kNow + base::Hours(2)));
  // Locked again, it is a new time.
  asks.OnAsked();
  asks.OnEnded(kNow);
  asks.OnLocked();
  EXPECT_TRUE(asks.would_ask());
}

// The dialog is a window of the system's: the browser isn't in front while it is up.
TEST(UnlockAsksTest, TheDialogsOwnComingAndGoingIsNone) {
  for (bool front_first : {false, true}) {
    UnlockAsks asks;
    asks.OnLocked();
    asks.OnAsked();
    asks.OnLeftFront();
    if (front_first) {
      EXPECT_FALSE(asks.OnFront(kNow));
      asks.OnEnded(kNow);
    } else {
      asks.OnEnded(kNow);
      EXPECT_FALSE(asks.OnFront(kNow + base::Milliseconds(300)));
    }
    EXPECT_FALSE(asks.would_ask()) << "closed, it stays closed";
    EXPECT_FALSE(asks.OnFront(kNow + base::Hours(1)));
  }
}

// Another app came to the front over the dialog, which ended there.
TEST(UnlockAsksTest, LeavingWithTheDialogUpIsLeaving) {
  UnlockAsks asks;
  asks.OnLocked();
  asks.OnAsked();
  asks.OnLeftFront();
  asks.OnEnded(kNow);
  EXPECT_TRUE(asks.OnFront(kNow + base::Seconds(10)));
  EXPECT_TRUE(asks.would_ask());
}

}  // namespace
}  // namespace lb
