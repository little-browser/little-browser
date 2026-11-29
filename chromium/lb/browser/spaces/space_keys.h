// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SPACES_SPACE_KEYS_H_
#define LB_BROWSER_SPACES_SPACE_KEYS_H_

#include "build/build_config.h"

namespace lb {

// The keys that switch spaces (docs/ux.md §5): a modifier set with 1…9, and one with ← and →, as
// ui::EventFlags. macOS: Ctrl+1…9 and Ctrl+Option+←/→ (plain Ctrl+arrows belong to macOS Spaces).
// Linux: Ctrl+Shift+1…9, since Chromium takes Ctrl+1…9 and Alt+1…9 for tabs there, and
// Alt+Shift+←/→, since GNOME, Xfce and Cinnamon take Ctrl+Alt+←/→ to switch workspaces and
// Ctrl+Shift+Alt+←/→ to move the window to another.
int SpaceNumberModifiers(bool mac = BUILDFLAG(IS_MAC));
int SpaceArrowModifiers(bool mac = BUILDFLAG(IS_MAC));

}  // namespace lb

#endif  // LB_BROWSER_SPACES_SPACE_KEYS_H_
