// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/unlock/device_unlock.h"

#include <memory>
#include <optional>
#include <type_traits>
#include <utility>
#include <vector>

#include "base/functional/bind.h"
#include "base/run_loop.h"
#include "base/test/bind.h"
#include "base/test/task_environment.h"
#include "components/device_reauth/mock_device_authenticator.h"
#include "testing/gmock/include/gmock/gmock.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

using device_reauth::DeviceAuthenticator;
using device_reauth::MockDeviceAuthenticator;
using testing::_;

// No page can make a proof, nor use one twice.
static_assert(!std::is_default_constructible_v<UnlockProof>);
static_assert(!std::is_copy_constructible_v<UnlockProof>);
static_assert(!std::is_copy_assignable_v<UnlockProof>);

class FakeSystem : public UnlockSystem {
 public:
  bool CanAsk() override { return can_ask; }
  std::unique_ptr<DeviceAuthenticator> NewAuthenticator() override {
    ++made;
    if (!has_authenticator) {
      return nullptr;
    }
    auto authenticator = std::make_unique<testing::NiceMock<MockDeviceAuthenticator>>();
    ON_CALL(*authenticator, AuthenticateWithMessage(_, _))
        .WillByDefault([this](const std::u16string& message,
                              DeviceAuthenticator::AuthenticateCallback callback) {
          messages.push_back(message);
          answers.push_back(std::move(callback));
        });
    ON_CALL(*authenticator, Cancel()).WillByDefault([this] { ++cancelled; });
    return authenticator;
  }

  bool can_ask = true;
  bool has_authenticator = true;
  int made = 0;
  int cancelled = 0;
  std::vector<std::u16string> messages;
  std::vector<DeviceAuthenticator::AuthenticateCallback> answers;
};

class DeviceUnlockTest : public testing::Test {
 protected:
  // Asks, and keeps in `results` whether there was a proof.
  void Ask(UnlockReason reason = UnlockReason::kAddDevice) {
    unlock_.Ask(reason, base::BindLambdaForTesting([this](std::optional<UnlockProof> proof) {
                  results_.push_back(proof.has_value());
                }));
  }

  base::test::TaskEnvironment tasks_;
  FakeSystem system_;
  DeviceUnlock unlock_{system_};
  std::vector<bool> results_;
};

// What asked it can ask again at once: the new question is its own.
TEST_F(DeviceUnlockTest, AskingAgainFromTheAnswerIsANewQuestion) {
  unlock_.Ask(UnlockReason::kAddDevice,
              base::BindLambdaForTesting([this](std::optional<UnlockProof> proof) {
                EXPECT_FALSE(proof);
                Ask();
              }));
  unlock_.Cancel();
  tasks_.RunUntilIdle();
  ASSERT_EQ(system_.answers.size(), 2u);
  std::move(system_.answers[1]).Run(true);
  tasks_.RunUntilIdle();
  EXPECT_EQ(results_, std::vector<bool>({true}));
}

// The lock goes by it: a device with nothing to ask for proves nobody.
TEST_F(DeviceUnlockTest, AProofSaysWhetherAnyoneWasAsked) {
  std::optional<bool> asked;
  const auto ask = [&] {
    unlock_.Ask(UnlockReason::kOpenBrowser,
                base::BindLambdaForTesting(
                    [&](std::optional<UnlockProof> proof) { asked = proof->asked(); }));
  };
  ask();
  std::move(system_.answers[0]).Run(true);
  tasks_.RunUntilIdle();
  EXPECT_EQ(asked, true);
  system_.can_ask = false;
  ask();
  tasks_.RunUntilIdle();
  EXPECT_EQ(asked, false);
}

TEST_F(DeviceUnlockTest, UnlockingGivesAProof) {
  Ask(UnlockReason::kMakePhrase);
  EXPECT_TRUE(unlock_.asking());
  ASSERT_EQ(system_.answers.size(), 1u);
  EXPECT_EQ(system_.messages[0], u"make a recovery phrase");
  std::move(system_.answers[0]).Run(true);
  EXPECT_TRUE(results_.empty()) << "never from inside the system's answer";
  tasks_.RunUntilIdle();
  EXPECT_EQ(results_, std::vector<bool>({true}));
  EXPECT_FALSE(unlock_.asking());
}

TEST_F(DeviceUnlockTest, ClosingOrFailingGivesNone) {
  Ask();
  std::move(system_.answers[0]).Run(false);
  tasks_.RunUntilIdle();
  EXPECT_EQ(results_, std::vector<bool>({false}));
}

TEST_F(DeviceUnlockTest, EveryQuestionIsAskedAnew) {
  for (int i = 0; i < 2; ++i) {
    Ask();
    ASSERT_EQ(system_.answers.size(), static_cast<size_t>(i + 1));
    std::move(system_.answers[i]).Run(true);
    tasks_.RunUntilIdle();
  }
  EXPECT_EQ(system_.made, 2);
  EXPECT_EQ(results_, std::vector<bool>({true, true}));
}

TEST_F(DeviceUnlockTest, ADeviceWithNothingToAskForNeedsNoUnlock) {
  system_.can_ask = false;
  EXPECT_FALSE(unlock_.CanAsk());
  Ask();
  EXPECT_TRUE(results_.empty());
  tasks_.RunUntilIdle();
  EXPECT_EQ(results_, std::vector<bool>({true}));
  EXPECT_EQ(system_.made, 0);
}

// The device has a lock, but nothing can ask for it now: that is no reason to let anyone in.
TEST_F(DeviceUnlockTest, ALockThatCannotBeAskedForGivesNone) {
  system_.has_authenticator = false;
  Ask();
  tasks_.RunUntilIdle();
  EXPECT_EQ(results_, std::vector<bool>({false}));
}

TEST_F(DeviceUnlockTest, ANewQuestionEndsTheOneThatIsUp) {
  Ask();
  Ask();
  EXPECT_EQ(system_.cancelled, 1);
  EXPECT_TRUE(results_.empty()) << "never from inside the new question";
  tasks_.RunUntilIdle();
  EXPECT_EQ(results_, std::vector<bool>({false}));
  // The first one's answer, late, isn't the second's.
  std::move(system_.answers[0]).Run(true);
  tasks_.RunUntilIdle();
  EXPECT_EQ(results_, std::vector<bool>({false}));
  EXPECT_TRUE(unlock_.asking());
  std::move(system_.answers[1]).Run(true);
  tasks_.RunUntilIdle();
  EXPECT_EQ(results_, std::vector<bool>({false, true}));
}

TEST_F(DeviceUnlockTest, CancellingGivesNone) {
  unlock_.Cancel();
  Ask();
  unlock_.Cancel();
  EXPECT_FALSE(unlock_.asking());
  EXPECT_TRUE(results_.empty()) << "never from in there";
  tasks_.RunUntilIdle();
  EXPECT_EQ(results_, std::vector<bool>({false}));
  // Nor does the way past a device with no lock go on after it.
  system_.can_ask = false;
  Ask();
  unlock_.Cancel();
  tasks_.RunUntilIdle();
  EXPECT_EQ(results_, std::vector<bool>({false, false}));
}

TEST_F(DeviceUnlockTest, EachReasonSaysWhatItIsFor) {
  EXPECT_EQ(UnlockMessage(UnlockReason::kMakePhrase), u"make a recovery phrase");
  EXPECT_EQ(UnlockMessage(UnlockReason::kShowPhrase), u"show your recovery phrase");
  EXPECT_EQ(UnlockMessage(UnlockReason::kAddDevice), u"add a device to sync");
  EXPECT_EQ(UnlockMessage(UnlockReason::kJoinGroup), u"sync this device's data");
  EXPECT_EQ(UnlockMessage(UnlockReason::kOpenBrowser), u"unlock the browser");
  EXPECT_EQ(UnlockMessage(UnlockReason::kChangeLock), u"change when it locks");
}

}  // namespace

// A proof for other tests: of someone who passed the device's unlock, or (`asked` false) from a
// device that has none.
std::optional<UnlockProof> ProofForTesting(bool asked) {
  FakeSystem system;
  system.can_ask = asked;
  DeviceUnlock unlock(system);
  std::optional<UnlockProof> got;
  base::RunLoop loop;
  unlock.Ask(UnlockReason::kOpenBrowser,
             base::BindLambdaForTesting([&](std::optional<UnlockProof> proof) {
               got = std::move(proof);
               loop.Quit();
             }));
  if (asked) {
    std::move(system.answers[0]).Run(true);
  }
  loop.Run();
  return got;
}

}  // namespace lb
