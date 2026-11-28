// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_EXTENSIONS_EXTENSION_ICONS_H_
#define LB_BROWSER_EXTENSIONS_EXTENSION_ICONS_H_

#include <set>
#include <string>
#include <vector>

namespace lb {

// Every extension's icon shows at the end of the address (docs/ux.md §2). Chromium pins a newly
// installed extension's icon by default; this pins, once per profile, those installed before
// that. Each of `actions` (the extensions with an icon), in the order given, that isn't in
// `pinned` is to be pinned, unless `done` (it has been done for the profile), so an icon the user
// unpins since stays unpinned.
std::vector<std::string> ExtensionIconsToPin(const std::vector<std::string>& actions,
                                             const std::set<std::string>& pinned,
                                             bool done);

}  // namespace lb

#endif  // LB_BROWSER_EXTENSIONS_EXTENSION_ICONS_H_
