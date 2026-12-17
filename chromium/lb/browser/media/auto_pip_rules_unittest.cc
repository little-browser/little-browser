// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/media/auto_pip_rules.h"

#include <vector>

#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

AutoPipPlayer Playing(int64_t area = 640 * 360, bool visible = true) {
  return {.in_top_frame = true,
          .paused = false,
          .pip_available = true,
          .visible = visible,
          .video_area = area};
}

std::optional<size_t> Choose(const std::vector<AutoPipPlayer>& players) {
  return ChooseAutoPipPlayer(players);
}

TEST(AutoPipRulesTest, OnePlayingVideoPopsOut) {
  EXPECT_EQ(Choose({Playing()}), 0u);
  EXPECT_EQ(Choose({}), std::nullopt);
}

// A player that can't pop out is passed over: paused, in a frame (an embedded ad, say), or with no
// video to show (audio only, or a video PiP can't take).
TEST(AutoPipRulesTest, OnlyAPlayingTopFrameVideoCan) {
  AutoPipPlayer paused = Playing();
  paused.paused = true;
  AutoPipPlayer framed = Playing();
  framed.in_top_frame = false;
  AutoPipPlayer no_video = Playing();
  no_video.pip_available = false;
  // Muted (the video, or its tab) a moment ago, it still counts as having had sound: muted is
  // what keeps it in.
  AutoPipPlayer muted = Playing();
  muted.muted = true;
  EXPECT_EQ(Choose({paused}), std::nullopt);
  EXPECT_EQ(Choose({framed}), std::nullopt);
  EXPECT_EQ(Choose({no_video}), std::nullopt);
  EXPECT_EQ(Choose({muted}), std::nullopt);
  EXPECT_EQ(Choose({paused, framed, no_video, muted, Playing()}), 4u);
}

// Of several, one shown on the page before one scrolled away or tiny, then the largest video.
TEST(AutoPipRulesTest, TheVisibleThenLargestOfSeveral) {
  EXPECT_EQ(Choose({Playing(320 * 180), Playing(1280 * 720), Playing(640 * 360)}), 1u);
  EXPECT_EQ(Choose({Playing(1920 * 1080, /*visible=*/false), Playing(320 * 180)}), 1u);
  // Without a size yet, still one of them: the first.
  EXPECT_EQ(Choose({Playing(0), Playing(0)}), 0u);
}

// Ask, Chromium's default, counts as Allow; Block stays; incognito never.
TEST(AutoPipRulesTest, AskCountsAsAllowAndIncognitoNever) {
  EXPECT_EQ(EffectiveAutoPipSetting(CONTENT_SETTING_ASK, false), CONTENT_SETTING_ALLOW);
  EXPECT_EQ(EffectiveAutoPipSetting(CONTENT_SETTING_ALLOW, false), CONTENT_SETTING_ALLOW);
  EXPECT_EQ(EffectiveAutoPipSetting(CONTENT_SETTING_BLOCK, false), CONTENT_SETTING_BLOCK);
  EXPECT_EQ(EffectiveAutoPipSetting(CONTENT_SETTING_ASK, true), CONTENT_SETTING_BLOCK);
  EXPECT_EQ(EffectiveAutoPipSetting(CONTENT_SETTING_ALLOW, true), CONTENT_SETTING_BLOCK);
  EXPECT_EQ(EffectiveAutoPipSetting(CONTENT_SETTING_BLOCK, true), CONTENT_SETTING_BLOCK);
}

// A tab parked with its space is in no window: it counts as switched away from, so its video
// pops out, whether it was the active tab or not.
TEST(AutoPipRulesTest, ATabInNoWindowIsSwitchedAwayFrom) {
  EXPECT_FALSE(ActivatedOutsideAStrip(/*known_tab=*/true, /*in_a_window=*/false, true));
  EXPECT_FALSE(ActivatedOutsideAStrip(/*known_tab=*/true, /*in_a_window=*/false, false));
}

// Any other tab out of a strip stays as it was: one in the little window, or one Chromium no
// longer knows as a tab.
TEST(AutoPipRulesTest, OtherTabsOutOfAStripStayAsTheyWere) {
  EXPECT_TRUE(ActivatedOutsideAStrip(/*known_tab=*/true, /*in_a_window=*/true, true));
  EXPECT_FALSE(ActivatedOutsideAStrip(/*known_tab=*/true, /*in_a_window=*/true, false));
  EXPECT_TRUE(ActivatedOutsideAStrip(/*known_tab=*/false, /*in_a_window=*/false, true));
  EXPECT_FALSE(ActivatedOutsideAStrip(/*known_tab=*/false, /*in_a_window=*/false, false));
}

ParkingTab PlayingShownTab() {
  return {.shown = true, .audible = true, .playing_video = true, .setting = CONTENT_SETTING_ASK};
}

// The shown tab playing a video with sound stays awake, its video popping out.
TEST(AutoPipRulesTest, TheShownTabPlayingAVideoWithSoundStaysAwake) {
  EXPECT_TRUE(StaysAwakeForAutoPip(PlayingShownTab()));
  ParkingTab allowed = PlayingShownTab();
  allowed.setting = CONTENT_SETTING_ALLOW;
  EXPECT_TRUE(StaysAwakeForAutoPip(allowed));
}

// A tab already in picture-in-picture stays awake, shown or not, silent, paused, blocked or in
// incognito: its window keeps playing it, and its "back to tab" brings it back.
TEST(AutoPipRulesTest, ATabAlreadyInPictureInPictureStaysAwake) {
  EXPECT_TRUE(StaysAwakeForAutoPip({.in_picture_in_picture = true}));
  EXPECT_TRUE(StaysAwakeForAutoPip({.in_picture_in_picture = true,
                                    .setting = CONTENT_SETTING_BLOCK,
                                    .off_the_record = true}));
}

// Any other tab sleeps, as parked tabs do.
TEST(AutoPipRulesTest, OtherParkingTabsSleep) {
  ParkingTab hidden = PlayingShownTab();
  hidden.shown = false;
  ParkingTab silent = PlayingShownTab();
  silent.audible = false;
  ParkingTab sound_only = PlayingShownTab();
  sound_only.playing_video = false;
  ParkingTab blocked = PlayingShownTab();
  blocked.setting = CONTENT_SETTING_BLOCK;
  ParkingTab incognito = PlayingShownTab();
  incognito.off_the_record = true;
  EXPECT_FALSE(StaysAwakeForAutoPip(hidden));
  EXPECT_FALSE(StaysAwakeForAutoPip(silent));
  EXPECT_FALSE(StaysAwakeForAutoPip(sound_only));
  EXPECT_FALSE(StaysAwakeForAutoPip(blocked));
  EXPECT_FALSE(StaysAwakeForAutoPip(incognito));
  EXPECT_FALSE(StaysAwakeForAutoPip(ParkingTab()));
}

// Leaving the app takes it into picture-in-picture only for the shown tab's video playing with
// sound that auto-PiP would pop out: not for a video call, nor a tab out of sight.
TEST(AutoPipRulesTest, LeavingTheAppPopsOutOnlyTheShownVideoWithSound) {
  EXPECT_TRUE(
      PopsOutWhenAppLeaves({.shown = true, .eligible = true, .video_with_sound = true}));
  EXPECT_FALSE(
      PopsOutWhenAppLeaves({.shown = true, .eligible = true, .video_with_sound = false}));
  EXPECT_FALSE(
      PopsOutWhenAppLeaves({.shown = true, .eligible = false, .video_with_sound = true}));
  EXPECT_FALSE(
      PopsOutWhenAppLeaves({.shown = false, .eligible = true, .video_with_sound = true}));
}

UrlCheckAhead PlayingShownPage() {
  return {.shown = true, .playing = true, .can_pop_out = true};
}

// The shown tab playing where it could pop out is checked ahead, once.
TEST(AutoPipRulesTest, APlayingShownPageIsCheckedAheadOnce) {
  EXPECT_TRUE(ChecksUrlAhead(PlayingShownPage()));
  UrlCheckAhead answered = PlayingShownPage();
  answered.answered = true;
  UrlCheckAhead checking = PlayingShownPage();
  checking.checking = true;
  EXPECT_FALSE(ChecksUrlAhead(answered));
  EXPECT_FALSE(ChecksUrlAhead(checking));
}

// Nothing is checked where nothing could pop out: hidden, paused, already out, or where the page
// can't (blocked, incognito, no auto-PiP offered).
TEST(AutoPipRulesTest, NothingIsCheckedAheadWhereNothingPopsOut) {
  UrlCheckAhead hidden = PlayingShownPage();
  hidden.shown = false;
  UrlCheckAhead paused = PlayingShownPage();
  paused.playing = false;
  UrlCheckAhead out = PlayingShownPage();
  out.in_picture_in_picture = true;
  UrlCheckAhead blocked = PlayingShownPage();
  blocked.can_pop_out = false;
  EXPECT_FALSE(ChecksUrlAhead(hidden));
  EXPECT_FALSE(ChecksUrlAhead(paused));
  EXPECT_FALSE(ChecksUrlAhead(out));
  EXPECT_FALSE(ChecksUrlAhead(blocked));
}

// An answer for the shown tab is kept for leaving the app; one for a hidden tab acts as Chromium's.
TEST(AutoPipRulesTest, AnAnswerForTheShownTabIsOnlyKept) {
  EXPECT_TRUE(OnlyKeepsUrlAnswer(/*shown=*/true));
  EXPECT_FALSE(OnlyKeepsUrlAnswer(/*shown=*/false));
}

// The page changing its own address forgets the answer, as a new page does; a frame's, an
// uncommitted one, a new page (Chromium's) or one in picture-in-picture doesn't.
TEST(AutoPipRulesTest, ThePageChangingItsAddressForgetsTheAnswer) {
  EXPECT_TRUE(ForgetsUrlAnswer(true, true, true, false));
  EXPECT_FALSE(ForgetsUrlAnswer(false, true, true, false));
  EXPECT_FALSE(ForgetsUrlAnswer(true, false, true, false));
  EXPECT_FALSE(ForgetsUrlAnswer(true, true, false, false));
  EXPECT_FALSE(ForgetsUrlAnswer(true, true, true, true));
}

}  // namespace
}  // namespace lb
