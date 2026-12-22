// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/send_to_device.h"

#include <string>
#include <vector>

#include "testing/gtest/include/gtest/gtest.h"
#include "url/gurl.h"

namespace lb {
namespace {

Space SpaceOf(const std::string& id, const std::string& profile) {
  Space space;
  space.id = id;
  space.profile = profile;
  return space;
}

TEST(SendToDeviceTest, ASentPageOpensInItsSpaceElseTheShownOne) {
  const std::vector<Space> spaces = {SpaceOf("w", "Profile 1"), SpaceOf("p", "Default"),
                                     SpaceOf("q", "Default")};
  EXPECT_EQ(SentTabSpace(spaces, "q", "w", "Default"), "q");
  // A space only other devices have: the shown one.
  EXPECT_EQ(SentTabSpace(spaces, "elsewhere", "w", "Default"), "w");
  EXPECT_EQ(SentTabSpace(spaces, "", "w", "Default"), "w");
}

TEST(SendToDeviceTest, ASentPageWithNoWindowGoesToTheFirstProfilesFirstSpace) {
  // No window open (normal on a Mac): the page isn't dropped after its record was taken.
  const std::vector<Space> spaces = {SpaceOf("w", "Profile 1"), SpaceOf("p", "Default")};
  EXPECT_EQ(SentTabSpace(spaces, "elsewhere", "", "Default"), "p");
  EXPECT_EQ(SentTabSpace(spaces, "elsewhere", "gone", "Default"), "p");
  EXPECT_EQ(SentTabSpace({SpaceOf("w", "Profile 1")}, "", "", "Default"), "w");
  EXPECT_EQ(SentTabSpace({}, "x", "", "Default"), "");
}

TEST(SendToDeviceTest, OnlyWebPagesGo) {
  EXPECT_TRUE(CanSendToDevice(GURL("https://example.com/a?b#c")));
  EXPECT_TRUE(CanSendToDevice(GURL("http://192.168.1.2:8080/")));
  EXPECT_FALSE(CanSendToDevice(GURL("chrome://newtab/")));
  EXPECT_FALSE(CanSendToDevice(GURL("about:blank")));
  EXPECT_FALSE(CanSendToDevice(GURL("file:///Users/me/a.html")));
  EXPECT_FALSE(CanSendToDevice(GURL()));
}

// The tab it was sent from comes up only when this device has it showing that page; otherwise
// the page opens in a tab of its own.
TEST(SendToDeviceTest, OnlyAMirrorShowingThePageIsItsTab) {
  const GURL sent("https://example.com/a");
  EXPECT_TRUE(SentPageHasItsTab(GURL("https://example.com/a"), sent));
  EXPECT_FALSE(SentPageHasItsTab(GURL("https://example.org/"), sent));
  EXPECT_FALSE(SentPageHasItsTab(GURL("https://example.com/a#b"), sent));
  EXPECT_FALSE(SentPageHasItsTab(std::nullopt, sent));
}

// The notice shows the tab the page opened in, else the sender's tab mirrored here on the page.
TEST(SendToDeviceTest, TheNoticeShowsThePagesTabThenTheSendersOnThePage) {
  const GURL sent("https://example.com/a");
  EXPECT_EQ(SentNoticeTabs("t1", "s1", sent, sent), (std::vector<std::string>{"t1", "s1"}));
  EXPECT_EQ(SentNoticeTabs("t1", "s1", GURL("https://example.org/"), sent),
            (std::vector<std::string>{"t1"}));
  EXPECT_EQ(SentNoticeTabs("t1", "s1", std::nullopt, sent), (std::vector<std::string>{"t1"}));
  EXPECT_EQ(SentNoticeTabs("t1", "", sent, sent), (std::vector<std::string>{"t1"}));
  EXPECT_EQ(SentNoticeTabs("t1", "t1", sent, sent), (std::vector<std::string>{"t1"}));
}

TEST(SendToDeviceTest, TheMenuNamesTheDevice) {
  EXPECT_EQ(SendToDeviceLabel("Pixel 9"), u"Send to Pixel 9");
  EXPECT_EQ(SendToDeviceLabel("Ева’s Mac"), u"Send to Ева’s Mac");
}

TEST(SendToDeviceTest, TheNoticeNamesTheSenderOrAnotherDevice) {
  EXPECT_EQ(SentFromNotice("MacBook"), u"From MacBook");
  EXPECT_EQ(SentFromNotice(""), u"From another device");
  EXPECT_EQ(SentFromNotice("  "), u"From another device");
}

}  // namespace
}  // namespace lb
