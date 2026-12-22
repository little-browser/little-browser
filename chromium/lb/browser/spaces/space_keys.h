// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SPACES_SPACE_KEYS_H_
#define LB_BROWSER_SPACES_SPACE_KEYS_H_

#include <cstddef>
#include <optional>
#include <vector>

#include "build/build_config.h"
#include "ui/base/accelerators/accelerator.h"

namespace lb {

// The keys that switch spaces (docs/ux.md §5): a modifier set with 1…9, and one with ← and →, as
// ui::EventFlags. macOS: Ctrl+1…9 and Ctrl+Option+←/→ (plain Ctrl+arrows belong to macOS Spaces).
// Linux: Ctrl+Shift+1…9, since Chromium takes Ctrl+1…9 and Alt+1…9 for tabs there, and
// Alt+Shift+←/→, since GNOME, Xfce and Cinnamon take Ctrl+Alt+←/→ to switch workspaces and
// Ctrl+Shift+Alt+←/→ to move the window to another.
int SpaceNumberModifiers(bool mac = BUILDFLAG(IS_MAC));
int SpaceArrowModifiers(bool mac = BUILDFLAG(IS_MAC));

// What one of those keys asks for: the space at `index` (from 0: key 1 is the first space), or
// `step` spaces on from the shown one (← and →: -1 and 1).
struct SpaceKey {
  std::optional<size_t> index;
  int step = 0;
  bool operator==(const SpaceKey&) const = default;
};

// All of those keys, for a window to register: 1…9, then ← and →.
std::vector<ui::Accelerator> SpaceKeyAccelerators(bool mac = BUILDFLAG(IS_MAC));

// What `accelerator` asks for; null for any other key.
std::optional<SpaceKey> SpaceKeyFor(const ui::Accelerator& accelerator,
                                    bool mac = BUILDFLAG(IS_MAC));

// The space `key` switches to, of `count` with the one at `active` shown: ← and → wrap around.
// Null if there is no such space. It may be the one at `active`: whether that is really shown is
// the window's to say (sync may have deleted the space it shows, and `active` is the first one
// then).
std::optional<size_t> SpaceForKey(const SpaceKey& key, size_t active, size_t count);

}  // namespace lb

#endif  // LB_BROWSER_SPACES_SPACE_KEYS_H_
