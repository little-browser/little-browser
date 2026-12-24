// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_SYNC_NEWS_H_
#define LB_BROWSER_SYNC_SYNC_NEWS_H_

#include <cstdint>
#include <optional>
#include <set>
#include <string>
#include <utility>
#include <vector>

#include "base/time/time.h"

namespace lb {

// Where a sync group's recovery phrase and devices came from, and the notices a device shows of
// those that came from elsewhere (docs/ux.md "Device unlock", docs/design.md §8.7): lb-core
// (sync/told.rs) says what the user hasn't been told of; the notices and their words, the same on
// every platform, are here. Unit tested in sync_news_unittest.cc.

// Who made a phrase, or let a device in, and when, as that device's records say.
struct SyncCame {
  enum class By {
    kUnknown,
    kThisDevice,
    kDevice,  // `device`
    kPhrase,  // restored from the recovery phrase
  };
  By by = By::kUnknown;
  // Its name, and whether it is still in the group.
  std::u16string device;
  bool still_here = false;
  std::optional<int64_t> at_ms;

  bool operator==(const SyncCame&) const = default;
};

struct SyncDeviceInfo {
  SyncDeviceInfo();
  SyncDeviceInfo(const SyncDeviceInfo&);
  SyncDeviceInfo(SyncDeviceInfo&&);
  SyncDeviceInfo& operator=(const SyncDeviceInfo&);
  SyncDeviceInfo& operator=(SyncDeviceInfo&&);
  ~SyncDeviceInfo();

  std::string id;
  std::string name;
  std::string platform;
  bool this_device = false;
  std::optional<int64_t> last_synced_ms;
  bool inactive = false;
  bool wrong_clock = false;
  SyncCame added;
};

struct SyncPhraseInfo {
  // Its public key: which phrase it is.
  std::string key;
  SyncCame made;
};

// What this device's user hasn't been told of.
struct SyncNews {
  SyncNews();
  SyncNews(SyncNews&&);
  SyncNews& operator=(SyncNews&&);
  ~SyncNews();

  std::optional<SyncPhraseInfo> phrase;
  std::vector<SyncDeviceInfo> devices;
};

// The line under a recovery phrase's card, "Made on Pixel 9, 24 December 2026", and under a
// device's row, "Added on Pixel 9, 24 December 2026" or "Added with the recovery phrase, …"; ""
// when its record doesn't say.
std::u16string PhraseMadeLine(const SyncCame& made);
std::u16string DeviceAddedLine(const SyncCame& added);
// What Remove asks first, for the device called `name`: from its row, and from its notice.
std::u16string RemoveDeviceQuestion(const std::u16string& name);

// A notice: a dialog with a title, its text, and two buttons. Android's Sync.java has the kinds'
// numbers.
struct SyncNotice {
  enum class Kind {
    kNone = 0,
    kPhrase = 1,   // "It was me", "Remove the phrase"
    kDevice = 2,   // "It was me", "Remove…"
    kDevices = 3,  // several at once: "It was me", "See devices"
  };

  SyncNotice();
  SyncNotice(const SyncNotice&);
  SyncNotice(SyncNotice&&);
  SyncNotice& operator=(const SyncNotice&);
  SyncNotice& operator=(SyncNotice&&);
  ~SyncNotice();

  Kind kind = Kind::kNone;
  // What it is about: the phrase's key, or the devices' ids.
  std::string phrase;
  std::vector<std::string> devices;
  // kDevice: its name.
  std::u16string name;
  std::u16string title;
  std::u16string text;
  // kDevices: each device's name, and where and when it was added ("" when that isn't known).
  std::vector<std::pair<std::u16string, std::u16string>> rows;
  // What Settings → Sync's Devices says once the phrase or the device was removed from here.
  std::u16string removed;
};

// Whether all that `notice` is about is still news: a phrase replaced or removed, or a device
// removed or gone, takes its notice with it.
bool IsStillNews(const SyncNotice& notice, const SyncNews& news);

// Which notice is due: the phrase's first, then the devices'. One closed without an answer waits
// for the browser's next start, or until what it was about is news again.
class SyncNotices {
 public:
  SyncNotices();
  ~SyncNotices();

  // At `now`: what came in another year says which.
  SyncNotice Next(const SyncNews& news, base::Time now = base::Time::Now());
  void PutOff(const SyncNotice& notice);

 private:
  std::set<std::string> put_off_phrases_;
  std::set<std::string> put_off_devices_;
};

}  // namespace lb

#endif  // LB_BROWSER_SYNC_SYNC_NEWS_H_
