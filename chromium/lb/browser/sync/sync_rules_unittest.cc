// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/sync_rules.h"

#include <string>
#include <utility>
#include <vector>

#include "net/base/net_errors.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

TEST(SyncRulesTest, ContentLengthAndHostAreLeftToTheNetworkStack) {
  // A presigned upload names its length; the network stack sets it from the body, and refuses a
  // request that sets it itself.
  EXPECT_EQ(UseOfRequestHeader("content-length", "5000000"), RequestHeaderUse::kLeave);
  EXPECT_EQ(UseOfRequestHeader("Content-Length", "1"), RequestHeaderUse::kLeave);
  EXPECT_EQ(UseOfRequestHeader("host", "store.example"), RequestHeaderUse::kLeave);
}

TEST(SyncRulesTest, OrdinaryHeadersGo) {
  EXPECT_EQ(UseOfRequestHeader("authorization", "Bearer abc"), RequestHeaderUse::kSend);
  EXPECT_EQ(UseOfRequestHeader("x-amz-date", "20261210T000000Z"), RequestHeaderUse::kSend);
  EXPECT_EQ(UseOfRequestHeader("if-match", "\"etag\""), RequestHeaderUse::kSend);
}

TEST(SyncRulesTest, HeadersTheNetworkStackCantSendStopTheRequest) {
  // A value with a line break would hit a CHECK in HttpRequestHeaders::SetHeader.
  EXPECT_EQ(UseOfRequestHeader("x-a", "one\r\nx-b: two"), RequestHeaderUse::kRefuse);
  EXPECT_EQ(UseOfRequestHeader("bad name", "v"), RequestHeaderUse::kRefuse);
  EXPECT_EQ(UseOfRequestHeader("", "v"), RequestHeaderUse::kRefuse);
  EXPECT_EQ(UseOfRequestHeader("transfer-encoding", "chunked"), RequestHeaderUse::kRefuse);
  EXPECT_EQ(UseOfRequestHeader("upgrade", "websocket"), RequestHeaderUse::kRefuse);
}

TEST(SyncRulesTest, AnAnswerCutOffIsNoAnswer) {
  EXPECT_EQ(AnswerStatus(true, 200, true, net::OK), 200);
  EXPECT_EQ(AnswerStatus(true, 404, true, net::OK), 404);
  // Headers came, then the body was cut off (a timeout or a reset): not an empty 200.
  EXPECT_EQ(AnswerStatus(true, 200, false, net::ERR_TIMED_OUT), 0);
  EXPECT_EQ(AnswerStatus(true, 200, false, net::OK), 0);
  EXPECT_EQ(AnswerStatus(true, 200, true, net::ERR_CONNECTION_RESET), 0);
  EXPECT_EQ(AnswerStatus(false, 0, false, net::ERR_NAME_NOT_RESOLVED), 0);
  EXPECT_EQ(AnswerStatus(true, 0, true, net::OK), 0);
}

TEST(RequestProgressTest, ASmallRequestWithNoAnswerGivesUpAfterTwoMinutes) {
  const base::TimeTicks start = base::TimeTicks() + base::Seconds(1);
  RequestProgress progress(start);
  EXPECT_FALSE(progress.TimedOut(start + base::Seconds(119)));
  EXPECT_TRUE(progress.TimedOut(start + base::Seconds(121)));
}

TEST(RequestProgressTest, ALargeTransferGoesOnWhileBytesMove) {
  // A snapshot taking ten minutes on a slow link isn't cut off at 2.
  const base::TimeTicks start = base::TimeTicks() + base::Seconds(1);
  RequestProgress progress(start);
  for (int minute = 1; minute <= 10; ++minute) {
    progress.Progressed(0, static_cast<uint64_t>(minute) * 1000000,
                        start + base::Minutes(minute));
    EXPECT_FALSE(progress.TimedOut(start + base::Minutes(minute) + base::Seconds(90)));
  }
  // Uploads count too.
  progress.Progressed(5, 10000000, start + base::Minutes(11));
  EXPECT_FALSE(progress.TimedOut(start + base::Minutes(12)));
  // The same counts again aren't progress.
  progress.Progressed(5, 10000000, start + base::Minutes(13));
  EXPECT_TRUE(progress.TimedOut(start + base::Minutes(13) + base::Seconds(30)));
}

TEST(RequestProgressTest, NothingTakesMoreThanAnHour) {
  const base::TimeTicks start = base::TimeTicks() + base::Seconds(1);
  RequestProgress progress(start);
  uint64_t received = 0;
  for (int minute = 1; minute <= 61; ++minute) {
    progress.Progressed(0, ++received, start + base::Minutes(minute));
  }
  EXPECT_TRUE(progress.TimedOut(start + base::Minutes(61)));
}

TEST(SyncRulesTest, HeadersLbCoreCantReadAreLeftOut) {
  std::vector<std::pair<std::string, std::string>> headers = {
      {"etag", "\"a\""}, {"x-bad", std::string("\xff\xfe", 2)}, {"x-ok", "fine"}};
  EXPECT_EQ(Utf8Headers(std::move(headers)),
            (std::vector<std::pair<std::string, std::string>>{{"etag", "\"a\""},
                                                              {"x-ok", "fine"}}));
}

TEST(SyncRulesTest, AStateFileThatIsntUtf8DoesntLoad) {
  EXPECT_TRUE(LoadableSyncState("{\"device\":\"é\"}"));
  EXPECT_FALSE(LoadableSyncState(std::string("{\"a\":\"\xc3\x28\"}", 10)));
}

TEST(SyncRulesTest, TurningOnARemovedDeviceForgetsItsOldGroupFirst) {
  EXPECT_EQ(TurnOnFrom(SyncState::kOff), TurnOnStep::kStart);
  EXPECT_EQ(TurnOnFrom(SyncState::kRemoved), TurnOnStep::kForgetFirst);
  EXPECT_EQ(TurnOnFrom(SyncState::kGroupGone), TurnOnStep::kForgetFirst);
  EXPECT_EQ(TurnOnFrom(SyncState::kOn), TurnOnStep::kRefuse);
  EXPECT_EQ(TurnOnFrom(SyncState::kLoading), TurnOnStep::kRefuse);
}

TEST(SyncRulesTest, AGroupFoundGoneStaysStoppedAfterARestart) {
  EXPECT_EQ(LoadedStepFor(/*group_gone=*/true, /*turning_off=*/false), LoadedStep::kStop);
  EXPECT_EQ(LoadedStepFor(/*group_gone=*/false, /*turning_off=*/false), LoadedStep::kSync);
}

TEST(SyncRulesTest, StoppingWhileTurningOffForgetsTheGroup) {
  for (SyncState stopped : {SyncState::kRemoved, SyncState::kGroupGone}) {
    EXPECT_EQ(StateAfterStopping(stopped, /*turning_off=*/true), std::nullopt);
    EXPECT_EQ(StateAfterStopping(stopped, /*turning_off=*/false), stopped);
  }
}

TEST(SyncRulesTest, TurningOffGoesOnAfterARestart) {
  EXPECT_EQ(LoadedStepFor(/*group_gone=*/false, /*turning_off=*/true), LoadedStep::kTurnOff);
  EXPECT_EQ(LoadedStepFor(/*group_gone=*/true, /*turning_off=*/true), LoadedStep::kForget);
}

TEST(SyncRulesTest, ProfilesTakingTheGroupsCopyApplyItBeforeSendingUp) {
  EXPECT_EQ(ProfilesStartFor(true), ProfilesStart::kSendThenApply);
  EXPECT_EQ(ProfilesStartFor(false), ProfilesStart::kApplyThenSend);
}

TEST(SyncChecksTest, OneCheckAtATimeAndAnotherAfterIt) {
  SyncChecks checks;
  const std::optional<int> first = checks.Start();
  ASSERT_TRUE(first);
  EXPECT_FALSE(checks.Start());
  EXPECT_EQ(checks.Ended(*first, SyncCheckNote::kNone), SyncChecks::Next::kCheckAgain);
  const std::optional<int> second = checks.Start();
  ASSERT_TRUE(second);
  EXPECT_NE(*first, *second);
  EXPECT_EQ(checks.Ended(*second, SyncCheckNote::kNone), SyncChecks::Next::kWait);
  EXPECT_FALSE(checks.AgainIfRunning());
}

TEST(SyncChecksTest, ALocalChangeDuringACheckChecksAgain) {
  SyncChecks checks;
  const int check = *checks.Start();
  EXPECT_TRUE(checks.AgainIfRunning());
  EXPECT_EQ(checks.Ended(check, SyncCheckNote::kNone), SyncChecks::Next::kCheckAgain);
}

TEST(SyncChecksTest, TurningOffLeavesAfterTheCheck) {
  SyncChecks checks;
  checks.TurnOff();
  const int check = *checks.Start();
  EXPECT_EQ(checks.Ended(check, SyncCheckNote::kNone), SyncChecks::Next::kLeave);
  EXPECT_FALSE(checks.turning_off());
}

TEST(SyncChecksTest, TurningOffDuringACheckChecksOnceMoreBeforeLeaving) {
  // The check that was running may not take the leaving up: the token goes only after one that
  // started after it.
  SyncChecks checks;
  const int running = *checks.Start();
  checks.TurnOff();
  EXPECT_FALSE(checks.Start());
  EXPECT_EQ(checks.Ended(running, SyncCheckNote::kNone), SyncChecks::Next::kCheckAgain);
  EXPECT_TRUE(checks.turning_off());
  const int next = *checks.Start();
  EXPECT_EQ(checks.Ended(next, SyncCheckNote::kNone), SyncChecks::Next::kLeave);
}

TEST(SyncChecksTest, TurningOffTriesOnceMoreWhenTheStoreWasntReached) {
  SyncChecks checks;
  checks.TurnOff();
  const int first = *checks.Start();
  EXPECT_EQ(checks.Ended(first, SyncCheckNote::kUnreachable), SyncChecks::Next::kCheckAgain);
  const int second = *checks.Start();
  EXPECT_EQ(checks.Ended(second, SyncCheckNote::kUnreachable), SyncChecks::Next::kLeave);
}

TEST(SyncChecksTest, TurningOffTriesOnceMoreWhenTheGroupHadNoRoom) {
  // The check freed what it could: the leaving may fit the next time.
  SyncChecks checks;
  checks.TurnOff();
  const int first = *checks.Start();
  EXPECT_EQ(checks.Ended(first, SyncCheckNote::kFull), SyncChecks::Next::kCheckAgain);
  const int second = *checks.Start();
  EXPECT_EQ(checks.Ended(second, SyncCheckNote::kFull), SyncChecks::Next::kLeave);
}

TEST(SyncChecksTest, TheLastCheckSaysHowItEnded) {
  SyncChecks checks;
  EXPECT_EQ(checks.last(), SyncCheckNote::kNone);
  int check = *checks.Start();
  checks.Ended(check, SyncCheckNote::kFull);
  EXPECT_EQ(checks.last(), SyncCheckNote::kFull);
  check = *checks.Start();
  checks.Ended(check, SyncCheckNote::kUnreachable);
  EXPECT_EQ(checks.last(), SyncCheckNote::kUnreachable);
  // A dropped check says nothing of the group's.
  const int stale = *checks.Start();
  checks.Reset();
  EXPECT_EQ(checks.last(), SyncCheckNote::kNone);
  checks.Ended(stale, SyncCheckNote::kFull);
  EXPECT_EQ(checks.last(), SyncCheckNote::kNone);
  check = *checks.Start();
  checks.Ended(check, SyncCheckNote::kNone);
  EXPECT_EQ(checks.last(), SyncCheckNote::kNone);
}

TEST(SyncChecksTest, ForgettingTheGroupForgetsHowItsLastCheckEnded) {
  // A new group, or one joined, doesn't show the note of the group before.
  SyncChecks checks;
  checks.Ended(*checks.Start(), SyncCheckNote::kFull);
  EXPECT_FALSE(checks.Reset());
  EXPECT_EQ(checks.last(), SyncCheckNote::kNone);
}

TEST(SyncChecksTest, ACheckEndsWithWhatLbCoreSaid) {
  EXPECT_EQ(CheckNoteOf(/*unreachable=*/false, /*full=*/false), SyncCheckNote::kNone);
  EXPECT_EQ(CheckNoteOf(/*unreachable=*/true, /*full=*/false), SyncCheckNote::kUnreachable);
  // A full group was reached: it isn't called unreachable.
  EXPECT_EQ(CheckNoteOf(/*unreachable=*/false, /*full=*/true), SyncCheckNote::kFull);
  EXPECT_EQ(CheckNoteOf(/*unreachable=*/true, /*full=*/true), SyncCheckNote::kUnreachable);
}

TEST(SyncChecksTest, ForgettingTheGroupEndsTurningOffAndWhatWasAsked) {
  // A device removed while turning off: the next group must not leave after its first check.
  SyncChecks checks;
  const int running = *checks.Start();
  checks.TurnOff();
  checks.AgainIfRunning();
  EXPECT_TRUE(checks.Reset());
  EXPECT_FALSE(checks.turning_off());
  EXPECT_FALSE(checks.checking());
  const int check = *checks.Start();
  EXPECT_NE(check, running);
  EXPECT_EQ(checks.Ended(check, SyncCheckNote::kNone), SyncChecks::Next::kWait);
  EXPECT_FALSE(checks.Reset());
}

TEST(SyncChecksTest, ACheckThatOutlivesTheGroupIsDropped) {
  SyncChecks checks;
  const int stale = *checks.Start();
  checks.Reset();
  EXPECT_FALSE(checks.Current(stale));
  EXPECT_EQ(checks.Ended(stale, SyncCheckNote::kNone), SyncChecks::Next::kDropped);
  // A check of the next group runs meanwhile; the old one's end doesn't end it.
  const int check = *checks.Start();
  EXPECT_EQ(checks.Ended(stale, SyncCheckNote::kNone), SyncChecks::Next::kDropped);
  EXPECT_TRUE(checks.Current(check));
  EXPECT_TRUE(checks.checking());
}

TEST(SyncFlowTest, ACancelledFlowsAnswersAreDropped) {
  SyncFlow flow;
  EXPECT_FALSE(flow.running());
  const int first = flow.Start();
  EXPECT_TRUE(flow.Current(first));
  flow.End();
  EXPECT_FALSE(flow.Current(first));
  const int second = flow.Start();
  EXPECT_FALSE(flow.Current(first));
  EXPECT_TRUE(flow.Current(second));
  EXPECT_EQ(flow.id(), second);
}

TEST(JoinReplaceTest, TheAnswerHoldsForTheNextJoinOnly) {
  JoinReplace replace;
  replace.Set(true);
  EXPECT_TRUE(replace.TakeForJoin());
  EXPECT_FALSE(replace.TakeForJoin());
}

TEST(JoinReplaceTest, CancellingDropsTheAnswer) {
  JoinReplace replace;
  replace.Set(true);
  replace.Cancel();
  EXPECT_FALSE(replace.TakeForJoin());
}

TEST(JoinReplaceTest, RestoringNeverReplaces) {
  JoinReplace replace;
  replace.Set(true);
  EXPECT_FALSE(replace.TakeForRestore());
  EXPECT_FALSE(replace.TakeForJoin());
}

TEST(PendingPhraseTest, WordsStayUntilShown) {
  PendingPhrase pending;
  EXPECT_TRUE(pending.words().empty());
  pending.Made({"abandon", "ability"});
  EXPECT_EQ(pending.words(), (std::vector<std::string>{"abandon", "ability"}));
  EXPECT_EQ(pending.words().size(), 2u);  // reading doesn't take them
  pending.Made({"zoo"});
  EXPECT_EQ(pending.words(), std::vector<std::string>{"zoo"});
  pending.Clear();
  EXPECT_TRUE(pending.words().empty());
}

TEST(PendingPhraseTest, WordsOfAPhraseThatEndedGoButNotNewerOnes) {
  PendingPhrase pending;
  pending.Made({"abandon", "ability"});
  const std::vector<std::string> asked = pending.words();
  // A new phrase is made while the service looks at the first.
  pending.Made({"zoo"});
  pending.Ended(asked);
  EXPECT_EQ(pending.words(), std::vector<std::string>{"zoo"});
  pending.Ended({});
  EXPECT_EQ(pending.words(), std::vector<std::string>{"zoo"});
  pending.Ended({"zoo"});
  EXPECT_TRUE(pending.words().empty());
}

TEST(SyncRulesTest, AMirrorTargetCountsOnlyForTheGroupItWasAskedOf) {
  EXPECT_TRUE(KeepsMirrorTarget(SyncState::kOn, 3, 3));
  EXPECT_FALSE(KeepsMirrorTarget(SyncState::kOff, 3, 3));
  EXPECT_FALSE(KeepsMirrorTarget(SyncState::kRemoved, 3, 3));
  EXPECT_FALSE(KeepsMirrorTarget(SyncState::kGroupGone, 3, 3));
  // Forgotten and on again (a new group) meanwhile: the old answer is no group's.
  EXPECT_FALSE(KeepsMirrorTarget(SyncState::kOn, 3, 4));
}

// A device removed from its group, or whose group went while it was away for over a year, stopped
// syncing and keeps its data; one that turned sync off, or still syncs, didn't stop.
TEST(SyncRulesTest, SyncStoppedWhenRemovedOrItsGroupIsGone) {
  EXPECT_TRUE(SyncStopped(SyncState::kRemoved));
  EXPECT_TRUE(SyncStopped(SyncState::kGroupGone));
  EXPECT_FALSE(SyncStopped(SyncState::kOff));
  EXPECT_FALSE(SyncStopped(SyncState::kLoading));
  EXPECT_FALSE(SyncStopped(SyncState::kOn));
}

}  // namespace
}  // namespace lb
