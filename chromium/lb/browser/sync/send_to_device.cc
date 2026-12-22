// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/send_to_device.h"

#include <string>

#include "base/strings/string_util.h"
#include "base/strings/utf_string_conversions.h"
#include "url/gurl.h"

namespace lb {

bool CanSendToDevice(const GURL& url) {
  return url.is_valid() && url.SchemeIsHTTPOrHTTPS();
}

bool SentPageHasItsTab(const std::optional<GURL>& mirror, const GURL& sent) {
  return mirror.has_value() && *mirror == sent;
}

std::vector<std::string> SentNoticeTabs(std::string_view opened_in,
                                        std::string_view sender,
                                        const std::optional<GURL>& sender_mirror,
                                        const GURL& sent) {
  std::vector<std::string> tabs = {std::string(opened_in)};
  if (!sender.empty() && sender != opened_in && SentPageHasItsTab(sender_mirror, sent)) {
    tabs.emplace_back(sender);
  }
  return tabs;
}

std::u16string SendToDeviceLabel(std::string_view name) {
  return u"Send to " + base::UTF8ToUTF16(name);
}

std::u16string SentFromNotice(std::string_view from) {
  const std::string_view name = base::TrimWhitespaceASCII(from, base::TRIM_ALL);
  return name.empty() ? u"From another device" : u"From " + base::UTF8ToUTF16(name);
}

std::string SentTabSpace(const std::vector<Space>& spaces,
                         std::string_view sent_space,
                         std::string_view shown_space,
                         std::string_view first_profile) {
  for (std::string_view wanted : {sent_space, shown_space}) {
    if (wanted.empty()) {
      continue;
    }
    for (const Space& space : spaces) {
      if (space.id == wanted) {
        return space.id;
      }
    }
  }
  for (const Space& space : spaces) {
    if (space.profile == first_profile) {
      return space.id;
    }
  }
  return spaces.empty() ? std::string() : spaces.front().id;
}

}  // namespace lb
