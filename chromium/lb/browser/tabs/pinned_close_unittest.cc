// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/tabs/pinned_close.h"

#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

using Outcome = PinnedCloseOutcome;

// The user closes the awake pinned tab of an ordinary page.
PinnedCloseState Awake() {
  return PinnedCloseState();
}

PinnedCloseState WithUnsavedInput() {
  PinnedCloseState state;
  state.asks_before_leaving = true;
  state.had_user_edits = true;
  return state;
}

TEST(PinnedCloseTest, AwakePinnedTabSleeps) {
  EXPECT_EQ(DecidePinnedClose(Awake()), Outcome::kSleep);
}

// Many pages register a beforeunload handler and never ask: they must still unload, stay
// pinned and keep their place.
TEST(PinnedCloseTest, BeforeUnloadHandlerWithoutTypingSleeps) {
  PinnedCloseState state = Awake();
  state.asks_before_leaving = true;
  EXPECT_EQ(DecidePinnedClose(state), Outcome::kSleep);
}

// Typing alone, on a page that doesn't ask before it is left, doesn't keep it loaded.
TEST(PinnedCloseTest, TypingWithoutBeforeUnloadHandlerSleeps) {
  PinnedCloseState state = Awake();
  state.had_user_edits = true;
  EXPECT_EQ(DecidePinnedClose(state), Outcome::kSleep);
}

// The page is asked first, and then it sleeps too: no close deletes an awake pinned tab.
TEST(PinnedCloseTest, UnsavedInputIsAskedFirst) {
  EXPECT_EQ(DecidePinnedClose(WithUnsavedInput()), Outcome::kSleepAskingFirst);
}

// Once its page agrees, the tab sleeps; it closes only if it isn't pinned any more, or its window
// is closing.
TEST(PinnedCloseTest, APageThatAgreesSleeps) {
  PinnedCloseState state = WithUnsavedInput();
  state.page_agreed = true;
  EXPECT_EQ(DecidePinnedClose(state), Outcome::kSleep);

  PinnedCloseState asleep = state;
  asleep.asleep = true;
  EXPECT_EQ(DecidePinnedClose(asleep), Outcome::kAlreadySleeping);

  PinnedCloseState split = state;
  split.split = true;
  EXPECT_EQ(DecidePinnedClose(split), Outcome::kSleep);

  PinnedCloseState unpinned = state;
  unpinned.pinned = false;
  EXPECT_EQ(DecidePinnedClose(unpinned), Outcome::kClose);

  PinnedCloseState window = state;
  window.closing_all = true;
  EXPECT_EQ(DecidePinnedClose(window), Outcome::kClose);
}

TEST(PinnedCloseTest, AsleepPinnedTabCloses) {
  PinnedCloseState state = Awake();
  state.asleep = true;
  EXPECT_EQ(DecidePinnedClose(state), Outcome::kClose);
}

// The second click of a double click, before the sleep has run or right after.
TEST(PinnedCloseTest, ClosedAgainRightAwayDoesNothingMore) {
  PinnedCloseState state = Awake();
  state.closed_already = true;
  EXPECT_EQ(DecidePinnedClose(state), Outcome::kAlreadySleeping);
  state.asleep = true;
  EXPECT_EQ(DecidePinnedClose(state), Outcome::kAlreadySleeping);
  // The page isn't asked again.
  state = WithUnsavedInput();
  state.closed_already = true;
  EXPECT_EQ(DecidePinnedClose(state), Outcome::kAlreadySleeping);
}

TEST(PinnedCloseTest, ClosesThatArentTheUsersClose) {
  PinnedCloseState not_user = Awake();
  not_user.user_gesture = false;
  EXPECT_EQ(DecidePinnedClose(not_user), Outcome::kClose);

  PinnedCloseState window = Awake();
  window.closing_all = true;
  EXPECT_EQ(DecidePinnedClose(window), Outcome::kClose);

  PinnedCloseState unpinned = Awake();
  unpinned.pinned = false;
  EXPECT_EQ(DecidePinnedClose(unpinned), Outcome::kClose);

  PinnedCloseState split = Awake();
  split.split = true;
  EXPECT_EQ(DecidePinnedClose(split), Outcome::kClose);
}

TEST(PinnedCloseTest, UnpinnedTabWithUnsavedInputClosesAsUsual) {
  PinnedCloseState state = WithUnsavedInput();
  state.pinned = false;
  EXPECT_EQ(DecidePinnedClose(state), Outcome::kClose);
}

}  // namespace
}  // namespace lb
