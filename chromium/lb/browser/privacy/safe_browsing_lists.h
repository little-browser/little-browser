// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_PRIVACY_SAFE_BROWSING_LISTS_H_
#define LB_BROWSER_PRIVACY_SAFE_BROWSING_LISTS_H_

#include "components/safe_browsing/core/browser/db/sb_protocol_manager_util.h"

namespace lb {

// Which threat lists Safe Browsing's local database downloads, on every Chromium platform
// (chromium/patches/safe-browsing-public-lists.patch, docs/design.md §5).
//
// Google's Safe Browsing API gives an API key the page lists, but refuses others, such as the
// malicious-binary and billing lists ("ThreatType is not accessible"), and one refused list fails
// the whole update. So only the lists known to be given are downloaded, when Chromium would:
// phishing, malware and unwanted software, and on desktop the extension-malware and
// download-allowlist lists (on Android the database is for pages only). Any other list, one
// Chromium adds included, is never downloaded, and a list that isn't matches no URL, as with the
// lists Chromium leaves off: a check against it finds nothing (downloads aren't checked against
// malicious binaries), and its allowlist allows nothing. `chromium_downloads` is Chromium's
// choice for the list.
bool DownloadsSafeBrowsingList(bool chromium_downloads,
                               safe_browsing::SBThreatType threat_type,
                               bool android);

}  // namespace lb

#endif  // LB_BROWSER_PRIVACY_SAFE_BROWSING_LISTS_H_
