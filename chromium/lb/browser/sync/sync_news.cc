// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/sync_news.h"

#include <algorithm>
#include <set>
#include <string_view>

#include "base/i18n/icubridge/date_time_formatter.h"
#include "base/i18n/icubridge/icu_bridge.h"
#include "base/strings/strcat.h"
#include "base/strings/string_number_conversions.h"
#include "base/strings/utf_string_conversions.h"
#include "base/time/time.h"
#include "lb/core_bridge/sync.rs.h"

namespace lb {
namespace {

// "24 December 2026", in the order the user's language has them; or "24 December", for one of the
// same year as `now`.
std::u16string DateOf(const SyncCame& came, std::optional<base::Time> now = std::nullopt) {
  if (!came.at_ms) {
    return std::u16string();
  }
  const base::Time at = base::Time::FromMillisecondsSinceUnixEpoch(*came.at_ms);
  const auto year = [](base::Time time) {
    base::Time::Exploded exploded;
    time.LocalExplode(&exploded);
    return exploded.year;
  };
  const bool with_year = !now || year(at) != year(*now);
  const auto& formatter = base::i18n::IcuBridge::GetInstance().date_time_formatter();
  return with_year ? formatter.Format(at, base::i18n::datetime_options::YMD::Long())
                   : formatter.Format(at, base::i18n::datetime_options::MD::Long());
}

// "<verb> on Pixel 9, 24 December 2026", with what is known of the two.
std::u16string CameLine(std::u16string_view verb, const SyncCame& came) {
  std::u16string where;
  switch (came.by) {
    case SyncCame::By::kUnknown:
      break;
    case SyncCame::By::kThisDevice:
      where = u" on this device";
      break;
    case SyncCame::By::kDevice:
      where = base::StrCat({u" on ", came.device});
      break;
    case SyncCame::By::kPhrase:
      where = u" with the recovery phrase";
      break;
  }
  const std::u16string date = DateOf(came);
  if (where.empty() && date.empty()) {
    return std::u16string();
  }
  return base::StrCat({verb, where, date.empty() ? u"" : where.empty() ? u" " : u", ", date});
}

// " on Pixel 9 on 24 December", with what is known of the two.
std::u16string WhereAndWhen(const SyncCame& came, base::Time now) {
  const std::u16string date = DateOf(came, now);
  return base::StrCat({came.by == SyncCame::By::kDevice ? u" on " : u"",
                       came.by == SyncCame::By::kDevice ? came.device : std::u16string(),
                       date.empty() ? u"" : u" on ", date});
}

// "<what> If Pixel 9 was lost or stolen, remove it here too.": a device still in the group could
// do it again.
std::u16string RemovedLine(std::u16string_view what, const SyncCame& came) {
  if (came.by != SyncCame::By::kDevice || !came.still_here) {
    return std::u16string(what);
  }
  return base::StrCat({what, u" If ", came.device, u" was lost or stolen, remove it here too."});
}

SyncNotice PhraseNotice(const SyncPhraseInfo& phrase, base::Time now) {
  SyncNotice notice;
  notice.kind = SyncNotice::Kind::kPhrase;
  notice.phrase = phrase.key;
  notice.title = u"A recovery phrase was made";
  const std::u16string where = WhereAndWhen(phrase.made, now);
  if (!where.empty()) {
    notice.text = base::StrCat({u"It was made", where, u". "});
  }
  notice.text +=
      u"Anyone who has its 24 words can read what you sync. If it wasn't you, remove it.";
  notice.removed = RemovedLine(u"The phrase is removed.", phrase.made);
  return notice;
}

// A device's name to show: its record can say anything.
std::u16string NameOf(const SyncDeviceInfo& device) {
  const std::string name(core::sync_clean_device_name(device.name));
  return name.empty() ? u"A device" : base::UTF8ToUTF16(name);
}

SyncNotice DeviceNotice(const SyncDeviceInfo& device, base::Time now) {
  SyncNotice notice;
  notice.kind = SyncNotice::Kind::kDevice;
  notice.devices = {device.id};
  const std::u16string name = NameOf(device);
  notice.name = name;
  notice.title = base::StrCat({name, u" was added to sync"});
  if (device.added.by == SyncCame::By::kDevice || device.added.by == SyncCame::By::kPhrase) {
    notice.text = base::StrCat(
        {u"It was added",
         device.added.by == SyncCame::By::kPhrase ? u" with your recovery phrase" : u"",
         WhereAndWhen(device.added, now), u", and gets everything you sync."});
  } else {
    notice.text = u"It gets everything you sync.";
  }
  notice.text += u" If it wasn't you, remove it.";
  notice.removed = RemovedLine(base::StrCat({name, u" is removed."}), device.added);
  return notice;
}

SyncNotice DevicesNotice(const std::vector<const SyncDeviceInfo*>& devices) {
  SyncNotice notice;
  notice.kind = SyncNotice::Kind::kDevices;
  notice.title =
      base::StrCat({base::NumberToString16(devices.size()), u" devices were added to sync"});
  notice.text = u"They get everything you sync. If it wasn't you, remove them.";
  for (const SyncDeviceInfo* device : devices) {
    notice.devices.push_back(device->id);
    notice.rows.emplace_back(NameOf(*device), DeviceAddedLine(device->added));
  }
  return notice;
}

}  // namespace

SyncDeviceInfo::SyncDeviceInfo() = default;
SyncDeviceInfo::SyncDeviceInfo(const SyncDeviceInfo&) = default;
SyncDeviceInfo::SyncDeviceInfo(SyncDeviceInfo&&) = default;
SyncDeviceInfo& SyncDeviceInfo::operator=(const SyncDeviceInfo&) = default;
SyncDeviceInfo& SyncDeviceInfo::operator=(SyncDeviceInfo&&) = default;
SyncDeviceInfo::~SyncDeviceInfo() = default;

SyncNews::SyncNews() = default;
SyncNews::SyncNews(SyncNews&&) = default;
SyncNews& SyncNews::operator=(SyncNews&&) = default;
SyncNews::~SyncNews() = default;

SyncNotice::SyncNotice() = default;
SyncNotice::SyncNotice(const SyncNotice&) = default;
SyncNotice::SyncNotice(SyncNotice&&) = default;
SyncNotice& SyncNotice::operator=(const SyncNotice&) = default;
SyncNotice& SyncNotice::operator=(SyncNotice&&) = default;
SyncNotice::~SyncNotice() = default;

std::u16string PhraseMadeLine(const SyncCame& made) {
  return CameLine(u"Made", made);
}

std::u16string DeviceAddedLine(const SyncCame& added) {
  return CameLine(u"Added", added);
}

std::u16string RemoveDeviceQuestion(const std::u16string& name) {
  return base::StrCat(
      {u"Remove ", name,
       u"? It keeps what it already synced but gets nothing new. If it was lost or stolen, erase it "
       u"with Find My or Find My Device. If you have a recovery phrase, it stops working: make a new "
       u"one afterwards."});
}

SyncNotices::SyncNotices() = default;
SyncNotices::~SyncNotices() = default;

bool IsStillNews(const SyncNotice& notice, const SyncNews& news) {
  if (!notice.phrase.empty() && (!news.phrase || news.phrase->key != notice.phrase)) {
    return false;
  }
  return std::ranges::all_of(notice.devices, [&news](const std::string& id) {
    return std::ranges::contains(news.devices, id, &SyncDeviceInfo::id);
  });
}

SyncNotice SyncNotices::Next(const SyncNews& news, base::Time now) {
  std::erase_if(put_off_phrases_, [&news](const std::string& key) {
    return !news.phrase || news.phrase->key != key;
  });
  std::erase_if(put_off_devices_, [&news](const std::string& id) {
    return !std::ranges::contains(news.devices, id, &SyncDeviceInfo::id);
  });
  if (news.phrase && !put_off_phrases_.contains(news.phrase->key)) {
    return PhraseNotice(*news.phrase, now);
  }
  std::vector<const SyncDeviceInfo*> devices;
  for (const SyncDeviceInfo& device : news.devices) {
    if (!put_off_devices_.contains(device.id)) {
      devices.push_back(&device);
    }
  }
  if (devices.empty()) {
    return SyncNotice();
  }
  return devices.size() == 1 ? DeviceNotice(*devices[0], now) : DevicesNotice(devices);
}

void SyncNotices::PutOff(const SyncNotice& notice) {
  if (!notice.phrase.empty()) {
    put_off_phrases_.insert(notice.phrase);
  }
  put_off_devices_.insert(notice.devices.begin(), notice.devices.end());
}

}  // namespace lb
