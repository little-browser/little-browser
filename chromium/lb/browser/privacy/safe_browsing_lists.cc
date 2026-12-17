// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/privacy/safe_browsing_lists.h"

namespace lb {

using safe_browsing::SBThreatType;

bool DownloadsSafeBrowsingList(bool chromium_downloads, SBThreatType threat_type, bool android) {
  switch (threat_type) {
    case SBThreatType::SB_THREAT_TYPE_URL_PHISHING:
    case SBThreatType::SB_THREAT_TYPE_URL_MALWARE:
    case SBThreatType::SB_THREAT_TYPE_URL_UNWANTED:
      return chromium_downloads;
    case SBThreatType::SB_THREAT_TYPE_EXTENSION:
    case SBThreatType::SB_THREAT_TYPE_CSD_DOWNLOAD_ALLOWLIST:
      return chromium_downloads && !android;
    default:
      // Any other list, one Chromium adds included, until it is known that Google gives a key it.
      return false;
  }
}

}  // namespace lb
