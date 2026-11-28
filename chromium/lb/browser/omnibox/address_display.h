// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_OMNIBOX_ADDRESS_DISPLAY_H_
#define LB_BROWSER_OMNIBOX_ADDRESS_DISPLAY_H_

class GURL;

namespace lb {

// Whether the address shows only `url`'s domain, as in Arc (docs/ux.md §2): a web page's (http
// and https) is cut after its host; browser pages, files and other schemes keep their paths. The
// location bar model asks (desktop/patches/lb/address-domain-only.patch); "Always show full URLs"
// still shows it all.
bool AddressShowsDomainOnly(const GURL& url);

}  // namespace lb

#endif  // LB_BROWSER_OMNIBOX_ADDRESS_DISPLAY_H_
