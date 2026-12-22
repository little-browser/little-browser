// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_SEND_TO_DEVICE_H_
#define LB_BROWSER_SYNC_SEND_TO_DEVICE_H_

#include <optional>
#include <string>
#include <string_view>
#include <vector>

#include "lb/browser/spaces/space_model.h"
#include "url/gurl.h"

namespace lb {

// Send to device (docs/ux.md section 15; sent_tabs.h): which pages go, and its words for shells
// without string resources of their own (Android's are in its strings.xml).

// Whether a tab showing `url` can be sent: a web page (http or https), not a new tab page or one
// of the browser's own.
bool CanSendToDevice(const GURL& url);

// Whether a page sent here only needs its notice: this device has the tab it was sent from (it
// mirrors open tabs) and that tab shows the sent page. `mirror` is the page that tab shows, if
// this device has it. Open tabs sync leaves the page each device's tab shows alone, so a mirror
// showing another page doesn't do: the page opens in a tab of its own.
bool SentPageHasItsTab(const std::optional<GURL>& mirror, const GURL& sent);

// The tabs the notice of a page sent here shows, in order: the first this device has. The tab the
// page opened in (`opened_in`, its sync id); then, as that tab may have taken over the sender's
// tab mirrored here on the same page (sync's tabs::ids, as the sender's tab came after the page),
// the sender's (`sender`, its sync id, "" for none), if it shows the page (`sender_mirror`, the
// page it shows here, if this device has it).
std::vector<std::string> SentNoticeTabs(std::string_view opened_in,
                                        std::string_view sender,
                                        const std::optional<GURL>& sender_mirror,
                                        const GURL& sent);

// The space a page sent here opens in (sent_tabs.h): the one it was sent from (`sent_space`), if
// this device has it; else the one shown (`shown_space`, "" for no window); else the first space
// of the first profile (`first_profile`, chrome::kInitialProfile), else the first space. "" only
// when there are no spaces: a page is never dropped for want of a window.
std::string SentTabSpace(const std::vector<Space>& spaces,
                         std::string_view sent_space,
                         std::string_view shown_space,
                         std::string_view first_profile);

// A menu item or command that sends a page to the device `name`: "Send to ‹name›".
std::u16string SendToDeviceLabel(std::string_view name);

// The notice for a page the device `from` sent: "From ‹from›", or "From another device" for a
// sender without a name.
std::u16string SentFromNotice(std::string_view from);

}  // namespace lb

#endif  // LB_BROWSER_SYNC_SEND_TO_DEVICE_H_
