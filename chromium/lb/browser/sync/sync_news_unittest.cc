// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/sync_news.h"

#include <string>
#include <utility>
#include <vector>

#include "base/test/icu_test_util.h"
#include "base/time/time.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

class SyncNewsTest : public testing::Test {
 protected:
  static int64_t At() {
    base::Time at;
    EXPECT_TRUE(base::Time::FromString("24 Dec 2026 12:00:00 GMT", &at));
    return at.InMillisecondsSinceUnixEpoch();
  }

  static base::Time Now() {
    return base::Time::FromMillisecondsSinceUnixEpoch(At()) + base::Days(2);
  }
  SyncNotice Next(const SyncNews& news) { return notices_.Next(news, Now()); }

  static SyncCame OnPixel(bool still_here = true) {
    return {SyncCame::By::kDevice, u"Pixel 9", still_here, At()};
  }

  static SyncDeviceInfo Device(std::string id, std::string name, SyncCame added) {
    SyncDeviceInfo device;
    device.id = std::move(id);
    device.name = std::move(name);
    device.added = std::move(added);
    return device;
  }

  static SyncNews PhraseNews(SyncCame made) {
    SyncNews news;
    news.phrase = SyncPhraseInfo{"key", std::move(made)};
    return news;
  }

  static SyncNews DeviceNews(SyncCame added) {
    SyncNews news;
    news.devices.push_back(Device("s30", "Galaxy S30", std::move(added)));
    return news;
  }

  base::test::ScopedRestoreICUDefaultLocale locale_{"en_GB"};
  base::test::ScopedRestoreDefaultTimezone zone_{"Europe/London"};
  SyncNotices notices_;
};

TEST_F(SyncNewsTest, WhereAPhraseWasMade) {
  EXPECT_EQ(PhraseMadeLine(OnPixel()), u"Made on Pixel 9, 24 December 2026");
  EXPECT_EQ(PhraseMadeLine({SyncCame::By::kThisDevice, u"", true, At()}),
            u"Made on this device, 24 December 2026");
  EXPECT_EQ(PhraseMadeLine({SyncCame::By::kUnknown, u"", false, At()}), u"Made 24 December 2026");
  EXPECT_EQ(PhraseMadeLine({SyncCame::By::kDevice, u"Pixel 9", true, std::nullopt}),
            u"Made on Pixel 9");
  EXPECT_EQ(PhraseMadeLine({}), u"");
}

TEST_F(SyncNewsTest, WhereADeviceWasAdded) {
  EXPECT_EQ(DeviceAddedLine(OnPixel()), u"Added on Pixel 9, 24 December 2026");
  EXPECT_EQ(DeviceAddedLine({SyncCame::By::kPhrase, u"", false, At()}),
            u"Added with the recovery phrase, 24 December 2026");
  EXPECT_EQ(DeviceAddedLine({}), u"");
}

TEST_F(SyncNewsTest, ThePhrasesNotice) {
  const SyncNotice notice = Next(PhraseNews(OnPixel()));
  EXPECT_EQ(notice.kind, SyncNotice::Kind::kPhrase);
  EXPECT_EQ(notice.phrase, "key");
  EXPECT_TRUE(notice.devices.empty());
  EXPECT_EQ(notice.title, u"A recovery phrase was made");
  EXPECT_EQ(notice.text,
            u"It was made on Pixel 9 on 24 December. Anyone who has its 24 words can read what "
            u"you sync. If it wasn't you, remove it.");
  EXPECT_EQ(notice.removed,
            u"The phrase is removed. If Pixel 9 was lost or stolen, remove it here too.");

  // Its maker left since: there is nothing to remove but the phrase.
  EXPECT_EQ(Next(PhraseNews(OnPixel(false))).removed, u"The phrase is removed.");
  const SyncNotice unknown = Next(PhraseNews({}));
  EXPECT_EQ(unknown.text,
            u"Anyone who has its 24 words can read what you sync. If it wasn't you, remove it.");
  EXPECT_EQ(unknown.removed, u"The phrase is removed.");
  EXPECT_TRUE(Next(PhraseNews({SyncCame::By::kUnknown, u"", false, At()}))
                  .text.starts_with(u"It was made on 24 December. Anyone"));
}

TEST_F(SyncNewsTest, ADevicesNotice) {
  const SyncNotice notice = Next(DeviceNews(OnPixel()));
  EXPECT_EQ(notice.kind, SyncNotice::Kind::kDevice);
  EXPECT_EQ(notice.devices, std::vector<std::string>({"s30"}));
  EXPECT_EQ(notice.title, u"Galaxy S30 was added to sync");
  EXPECT_EQ(notice.name, u"Galaxy S30");
  EXPECT_EQ(notice.text,
            u"It was added on Pixel 9 on 24 December, and gets everything you sync. If it wasn't "
            u"you, remove it.");
  EXPECT_EQ(notice.removed,
            u"Galaxy S30 is removed. If Pixel 9 was lost or stolen, remove it here too.");

  const SyncNotice restored =
      Next(DeviceNews({SyncCame::By::kPhrase, u"", false, At()}));
  EXPECT_EQ(restored.text,
            u"It was added with your recovery phrase on 24 December, and gets everything you "
            u"sync. If it wasn't you, remove it.");
  EXPECT_EQ(restored.removed, u"Galaxy S30 is removed.");

  EXPECT_EQ(Next(DeviceNews({SyncCame::By::kUnknown, u"", false, At()})).text,
            u"It gets everything you sync. If it wasn't you, remove it.");
}

// Two days later it is still the same year; ten later it isn't.
TEST_F(SyncNewsTest, WhatCameInAnotherYearSaysWhich) {
  EXPECT_TRUE(notices_.Next(PhraseNews(OnPixel()), Now() + base::Days(10))
                  .text.starts_with(u"It was made on Pixel 9 on 24 December 2026. Anyone"));
}

TEST_F(SyncNewsTest, ANoticeGoesWithWhatItIsAbout) {
  const SyncNotice phrase = Next(PhraseNews(OnPixel()));
  EXPECT_TRUE(IsStillNews(phrase, PhraseNews(OnPixel())));
  EXPECT_FALSE(IsStillNews(phrase, SyncNews()));
  SyncNews news = PhraseNews(OnPixel());
  news.phrase->key = "newer";
  EXPECT_FALSE(IsStillNews(phrase, news));

  news = DeviceNews(OnPixel());
  news.devices.push_back(Device("x", "Old Mac", {}));
  const SyncNotice both = Next(news);
  EXPECT_TRUE(IsStillNews(both, news));
  // More came since: this one still holds.
  news.devices.push_back(Device("y", "ThinkPad", {}));
  EXPECT_TRUE(IsStillNews(both, news));
  // One of them is gone.
  EXPECT_FALSE(IsStillNews(both, DeviceNews(OnPixel())));
}

// It left and came again: that is news of its own.
TEST_F(SyncNewsTest, WhatWasPutOffIsForgottenOnceGone) {
  notices_.PutOff(Next(DeviceNews(OnPixel())));
  notices_.PutOff(Next(PhraseNews(OnPixel())));
  EXPECT_EQ(Next(PhraseNews(OnPixel())).kind, SyncNotice::Kind::kNone);
  EXPECT_EQ(Next(DeviceNews(OnPixel())).kind, SyncNotice::Kind::kDevice);
  EXPECT_EQ(Next(PhraseNews(OnPixel())).kind, SyncNotice::Kind::kPhrase);
}

// A device's record can say anything as its name.
TEST_F(SyncNewsTest, ANameIsCleaned) {
  SyncNews news;
  news.devices.push_back(Device("a", " My\n\u202E phone ", {}));
  EXPECT_EQ(Next(news).title, u"My phone was added to sync");
  news.devices[0].name = std::string(500, 'x');
  EXPECT_LT(Next(news).title.size(), 80u);
  news.devices[0].name = " \n";
  EXPECT_EQ(Next(news).title, u"A device was added to sync");
}

TEST_F(SyncNewsTest, RemovingADeviceSaysThePhraseEnds) {
  const std::u16string question = RemoveDeviceQuestion(u"Galaxy S30");
  EXPECT_TRUE(question.starts_with(u"Remove Galaxy S30? It keeps"));
  EXPECT_NE(question.find(u"If you have a recovery phrase, it stops working"),
            std::u16string::npos);
}

TEST_F(SyncNewsTest, SeveralDevicesShareOne) {
  SyncNews news = DeviceNews(OnPixel());
  news.devices.push_back(Device("x", "Old Mac", {}));
  news.devices.push_back(Device("y", "ThinkPad", {SyncCame::By::kPhrase, u"", false, At()}));
  const SyncNotice notice = Next(news);
  EXPECT_EQ(notice.kind, SyncNotice::Kind::kDevices);
  EXPECT_EQ(notice.title, u"3 devices were added to sync");
  EXPECT_EQ(notice.devices, std::vector<std::string>({"s30", "x", "y"}));
  ASSERT_EQ(notice.rows.size(), 3u);
  EXPECT_EQ(notice.rows[0].first, u"Galaxy S30");
  EXPECT_EQ(notice.rows[0].second, u"Added on Pixel 9, 24 December 2026");
  EXPECT_EQ(notice.rows[1].second, u"");
  EXPECT_EQ(notice.rows[2].second, u"Added with the recovery phrase, 24 December 2026");
}

TEST_F(SyncNewsTest, ThePhraseComesFirstAndOnePutOffWaits) {
  EXPECT_EQ(Next(SyncNews()).kind, SyncNotice::Kind::kNone);
  SyncNews news = PhraseNews(OnPixel());
  news.devices.push_back(Device("s30", "Galaxy S30", OnPixel()));
  const SyncNotice phrase = Next(news);
  EXPECT_EQ(phrase.kind, SyncNotice::Kind::kPhrase);
  notices_.PutOff(phrase);
  const SyncNotice device = Next(news);
  EXPECT_EQ(device.kind, SyncNotice::Kind::kDevice);
  notices_.PutOff(device);
  EXPECT_EQ(Next(news).kind, SyncNotice::Kind::kNone);
  notices_.PutOff(SyncNotice());

  // What comes after is news of its own: a newer phrase, another device.
  news.devices.push_back(Device("x", "Old Mac", {}));
  EXPECT_EQ(Next(news).devices, std::vector<std::string>({"x"}));
  news.phrase->key = "newer";
  EXPECT_EQ(Next(news).phrase, "newer");

  // The browser starts again.
  EXPECT_EQ(SyncNotices().Next(news, Now()).kind, SyncNotice::Kind::kPhrase);
}

}  // namespace
}  // namespace lb
