// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/unlock/browser_lock.h"

#include <memory>
#include <optional>
#include <set>
#include <string>
#include <vector>

#include "base/test/bind.h"
#include "base/test/task_environment.h"
#include "components/prefs/testing_pref_service.h"
#include "components/prefs/testing_pref_store.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "lb/browser/unlock/away_time.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {

std::optional<UnlockProof> ProofForTesting(bool asked = true);  // device_unlock_unittest.cc

namespace {

constexpr int kRightAway = 1;
constexpr int kFiveMinutes = 3;

class BrowserLockTest : public testing::Test, public BrowserLock::Observer {
 protected:
  BrowserLockTest() { RegisterLocalStatePrefs(prefs_.registry()); }
  ~BrowserLockTest() override { Stop(); }

  void OnBrowserLockChanged() override { ++changes_; }
  void OnBrowserLockSettingChanged() override { ++setting_changes_; }

  void Stop() {
    if (lock_) {
      lock_->RemoveObserver(this);
      lock_.reset();
    }
  }

  // The browser starts with `setting` saved.
  BrowserLock& Start(int setting) {
    Stop();
    prefs_.SetInteger(kBrowserLockPref, setting);
    lock_ = std::make_unique<BrowserLock>(
        prefs_, base::BindLambdaForTesting([this] { return can_ask_; }),
        base::BindLambdaForTesting([this] { return now_; }));
    lock_->AddObserver(this);
    changes_ = 0;
    return *lock_;
  }

  BrowserLock& StartUnlocked(int setting) {
    Start(setting).Unlock(*ProofForTesting());
    changes_ = 0;
    return *lock_;
  }

  base::test::TaskEnvironment tasks_;
  TestingPrefServiceSimple prefs_;
  bool can_ask_ = true;
  base::TimeDelta now_ = base::Hours(10);
  std::unique_ptr<BrowserLock> lock_;
  int changes_ = 0;
  int setting_changes_ = 0;
};

// A browser killed right after still locks when it starts again.
TEST_F(BrowserLockTest, TheSettingAndItsAnswerAreWrittenAtOnce) {
  BrowserLock& lock = StartUnlocked(BrowserLock::kNever);
  EXPECT_FALSE(prefs_.user_prefs_store()->committed());
  lock.Set(kFiveMinutes, *ProofForTesting());
  EXPECT_TRUE(prefs_.user_prefs_store()->committed());
  prefs_.user_prefs_store()->SetInteger("other", 1);
  EXPECT_FALSE(prefs_.user_prefs_store()->committed());
  lock.MarkAsked();
  EXPECT_TRUE(prefs_.user_prefs_store()->committed());
}

// Each choice says the time lb-core locks after.
TEST_F(BrowserLockTest, EveryChoiceHasItsWords) {
  std::set<std::u16string> labels;
  for (bool phone : {false, true}) {
    for (int choice : BrowserLock::Choices(phone)) {
      labels.insert(BrowserLock::ChoiceLabel(choice));
    }
  }
  EXPECT_EQ(labels.size(), 7u);
  EXPECT_EQ(BrowserLock::Offered(), kFiveMinutes);
  const struct {
    int setting;
    const char16_t* label;
    std::optional<base::TimeDelta> after;
  } kChoices[] = {
      {BrowserLock::kNever, u"Don't lock", std::nullopt},
      {kRightAway, u"Right away", base::TimeDelta()},
      {2, u"After 1 minute", base::Minutes(1)},
      {kFiveMinutes, u"After 5 minutes", base::Minutes(5)},
      {4, u"After 15 minutes", base::Minutes(15)},
      {5, u"After 1 hour", base::Hours(1)},
      {BrowserLock::kOnlyStart, u"Only when it starts", std::nullopt},
  };
  for (const auto& choice : kChoices) {
    EXPECT_EQ(BrowserLock::ChoiceLabel(choice.setting), choice.label);
    BrowserLock& lock = StartUnlocked(choice.setting);
    lock.WentAway();
    if (choice.after && choice.after->is_zero()) {
      EXPECT_TRUE(lock.locked());
    } else {
      EXPECT_EQ(lock.DueIn(), choice.after) << choice.setting;
    }
  }
}

// Whoever unlocks it is here, whatever the shell last saw of them.
TEST_F(BrowserLockTest, TheUnlockIsTheLastUse) {
  BrowserLock& lock = StartUnlocked(kFiveMinutes);
  const base::TimeDelta left = now_;
  now_ += base::Minutes(5);
  lock.AwaySince(left);
  ASSERT_TRUE(lock.locked());
  now_ += base::Minutes(30);
  lock.Unlock(*ProofForTesting());
  EXPECT_FALSE(lock.locked());
  EXPECT_FALSE(lock.DueIn());
  now_ += base::Seconds(15);
  lock.AwaySince(left);
  EXPECT_FALSE(lock.locked());
  EXPECT_EQ(lock.DueIn(), base::Minutes(5) - base::Seconds(15));
  lock.CameBack();
  lock.WentAway(left);
  EXPECT_FALSE(lock.locked());
}

// The browser locks while the computer's own lock screen is up, as it does overnight.
TEST_F(BrowserLockTest, ItStaysOpenAfterBothUnlocks) {
  BrowserLock& lock = StartUnlocked(kFiveMinutes);
  AwayTime away;
  const auto look = [&](base::TimeDelta idle, bool paused) {
    lock.AwaySince(away.Since({.now = now_, .idle = idle, .paused = paused}));
  };
  look(base::TimeDelta(), false);
  now_ += base::Minutes(2);
  look(base::Minutes(2), true);
  now_ += base::Minutes(3);
  look(base::Minutes(5), true);
  ASSERT_TRUE(lock.locked());
  // The next morning; nobody looks while it is locked.
  now_ += base::Hours(9);
  lock.Unlock(*ProofForTesting());
  for (int i = 0; i < 3; ++i) {
    now_ += base::Seconds(15);
    look(base::Seconds(1), false);
    EXPECT_FALSE(lock.locked()) << i;
  }
}

// It was open because the device had nothing to ask for, which nobody unlocked.
TEST_F(BrowserLockTest, ADeviceWithNoLockUnlocksNothing) {
  can_ask_ = false;
  BrowserLock& lock = Start(BrowserLock::kOnlyStart);
  lock.Unlock(*ProofForTesting(/*asked=*/false));
  EXPECT_FALSE(lock.locked());
  EXPECT_FALSE(lock.unlocked());
  can_ask_ = true;
  lock.Update();
  EXPECT_TRUE(lock.locked());
  lock.Unlock(*ProofForTesting());
  EXPECT_FALSE(lock.locked());
  EXPECT_TRUE(lock.unlocked());
}

// macOS: each look says since when, and a later input starts the time again.
TEST_F(BrowserLockTest, AwaySinceTheLastInput) {
  BrowserLock& lock = StartUnlocked(kFiveMinutes);
  now_ += base::Hours(1);
  lock.AwaySince(now_ - base::Minutes(4));
  EXPECT_FALSE(lock.locked());
  EXPECT_EQ(lock.DueIn(), base::Minutes(1));
  now_ += base::Minutes(3);
  lock.AwaySince(now_ - base::Seconds(1));
  EXPECT_FALSE(lock.locked());
  EXPECT_EQ(lock.DueIn(), base::Minutes(5) - base::Seconds(1));
  // A time to come is no time away.
  lock.AwaySince(now_ + base::Hours(1));
  EXPECT_EQ(lock.DueIn(), base::Minutes(5));
  lock.AwaySince(now_ - base::Minutes(5));
  EXPECT_TRUE(lock.locked());
  // Input doesn't open it: only the unlock does.
  lock.AwaySince(now_);
  EXPECT_TRUE(lock.locked());
  EXPECT_EQ(changes_, 1);
}

TEST_F(BrowserLockTest, ItIsOffUntilTheUserTurnsItOn) {
  EXPECT_EQ(prefs_.GetInteger(kBrowserLockPref), BrowserLock::kNever);
  EXPECT_FALSE(Start(BrowserLock::kNever).locked());
  lock_->WentAway();
  now_ += base::Days(9);
  lock_->CameBack();
  EXPECT_FALSE(lock_->locked());
  EXPECT_FALSE(lock_->DueIn());

  // Whoever turned it on has just unlocked the device.
  lock_->Set(kFiveMinutes, *ProofForTesting());
  EXPECT_EQ(lock_->setting(), kFiveMinutes);
  EXPECT_EQ(prefs_.GetInteger(kBrowserLockPref), kFiveMinutes);
  EXPECT_EQ(setting_changes_, 1);
  EXPECT_FALSE(lock_->locked());
}

TEST_F(BrowserLockTest, StartingLocksUntilUnlocked) {
  for (int setting : {kRightAway, kFiveMinutes, BrowserLock::kOnlyStart}) {
    EXPECT_TRUE(Start(setting).locked()) << setting;
    lock_->CameBack();
    EXPECT_TRUE(lock_->locked()) << setting;
    lock_->Unlock(*ProofForTesting());
    EXPECT_FALSE(lock_->locked()) << setting;
    EXPECT_EQ(changes_, 1) << setting;
  }
}

TEST_F(BrowserLockTest, ItLocksOnceTheTimeAwayIsUp) {
  StartUnlocked(kFiveMinutes);
  EXPECT_FALSE(lock_->DueIn()) << "they are here";
  lock_->WentAway();
  EXPECT_EQ(lock_->DueIn(), base::Minutes(5));
  now_ += base::Minutes(4);
  lock_->Update();
  EXPECT_FALSE(lock_->locked());
  // Away already: the first time counts.
  lock_->WentAway();
  EXPECT_EQ(lock_->DueIn(), base::Minutes(1));
  now_ += base::Minutes(1);
  EXPECT_EQ(lock_->DueIn(), base::TimeDelta());
  EXPECT_FALSE(lock_->locked()) << "until the shell looks";
  lock_->Update();
  EXPECT_TRUE(lock_->locked());
  EXPECT_FALSE(lock_->DueIn());
  // Back, it stays locked.
  lock_->CameBack();
  lock_->Update();
  EXPECT_TRUE(lock_->locked());
  EXPECT_EQ(changes_, 1);
}

TEST_F(BrowserLockTest, ComingBackInTimeStartsOver) {
  StartUnlocked(kFiveMinutes);
  for (int i = 0; i < 3; ++i) {
    lock_->WentAway();
    now_ += base::Minutes(4);
    lock_->CameBack();
    EXPECT_FALSE(lock_->locked());
  }
  // Too late, with no look meanwhile (the device slept).
  lock_->WentAway();
  now_ += base::Hours(8);
  lock_->CameBack();
  EXPECT_TRUE(lock_->locked());
}

TEST_F(BrowserLockTest, AwayCanHaveBegunBefore) {
  StartUnlocked(kFiveMinutes);
  now_ += base::Hours(1);
  lock_->WentAway(now_ - base::Minutes(3));
  EXPECT_EQ(lock_->DueIn(), base::Minutes(2));
  lock_->CameBack();
  // Never in the future: that would give more time.
  lock_->WentAway(now_ + base::Hours(1));
  EXPECT_EQ(lock_->DueIn(), base::Minutes(5));
  lock_->CameBack();
  lock_->WentAway(now_ - base::Minutes(6));
  EXPECT_TRUE(lock_->locked());
}

TEST_F(BrowserLockTest, RightAwayLocksOnLeaving) {
  StartUnlocked(kRightAway);
  lock_->WentAway();
  EXPECT_TRUE(lock_->locked());
}

TEST_F(BrowserLockTest, OnlyAtTheStartNeverLocksLater) {
  StartUnlocked(BrowserLock::kOnlyStart);
  lock_->WentAway();
  EXPECT_FALSE(lock_->DueIn());
  now_ += base::Days(30);
  lock_->CameBack();
  EXPECT_FALSE(lock_->locked());
}

TEST_F(BrowserLockTest, ADeviceWithNoLockLeavesItOpen) {
  can_ask_ = false;
  EXPECT_FALSE(Start(kFiveMinutes).locked());
  // Nor is there a time to look at.
  lock_->WentAway();
  now_ += base::Hours(1);
  lock_->Update();
  EXPECT_FALSE(lock_->locked());
  EXPECT_FALSE(lock_->DueIn());
  lock_->CameBack();
  // The device got a lock.
  can_ask_ = true;
  lock_->Update();
  EXPECT_TRUE(lock_->locked());
  // And lost it while the browser was locked: nothing could unlock it.
  can_ask_ = false;
  lock_->Update();
  EXPECT_FALSE(lock_->locked());
}

TEST_F(BrowserLockTest, ChangingTheSettingUnlocksToo) {
  Start(kFiveMinutes);
  EXPECT_TRUE(lock_->locked());
  lock_->Set(BrowserLock::kNever, *ProofForTesting());
  EXPECT_FALSE(lock_->locked());
  lock_->Set(99, *ProofForTesting());
  EXPECT_EQ(lock_->setting(), BrowserLock::Offered()) << "one it doesn't know is a lock";
}

TEST_F(BrowserLockTest, TheQuestionIsAskedOnce) {
  Start(BrowserLock::kNever);
  EXPECT_FALSE(lock_->ShouldAskQuestion(/*off_the_record=*/true));
  can_ask_ = false;
  EXPECT_FALSE(lock_->ShouldAskQuestion(false)) << "not before the device has a lock";
  can_ask_ = true;
  EXPECT_TRUE(lock_->ShouldAskQuestion(false));
  // Until it is answered, after a restart too; an updated install asks as a new one does, since
  // nothing but its own pref says so.
  EXPECT_TRUE(Start(BrowserLock::kNever).ShouldAskQuestion(false));
  // Set in Settings meanwhile, it is answered.
  lock_->Set(kFiveMinutes, *ProofForTesting());
  EXPECT_FALSE(lock_->ShouldAskQuestion(false));
  prefs_.SetBoolean(kBrowserLockAskedPref, false);
  EXPECT_TRUE(lock_->ShouldAskQuestion(false));
  lock_->MarkAsked();
  EXPECT_FALSE(lock_->ShouldAskQuestion(false));
  EXPECT_FALSE(Start(BrowserLock::kNever).ShouldAskQuestion(false));
}

TEST_F(BrowserLockTest, EachPlatformHasItsChoices) {
  EXPECT_EQ(BrowserLock::Choices(/*phone=*/true), std::vector<int>({0, 1, 2, 3, 4, 5}));
  EXPECT_EQ(BrowserLock::Choices(/*phone=*/false), std::vector<int>({0, 2, 3, 4, 5, 6}));
  EXPECT_EQ(BrowserLock::Offered(), kFiveMinutes);
}

}  // namespace
}  // namespace lb
