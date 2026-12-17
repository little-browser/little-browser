// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_MEDIA_AUTO_PIP_H_
#define LB_BROWSER_MEDIA_AUTO_PIP_H_

#include <string_view>

class HostContentSettingsMap;
class PrefService;

namespace lb {

// Auto-PiP (docs/design.md §7.10): a video playing with sound pops out into picture-in-picture
// when the user switches away from its tab. Its setting is Chromium's "auto-picture-in-picture"
// content setting, on unless it is Block: Chromium's default, Ask, is what its Settings page calls
// "allowed", and we don't ask, so Ask counts as Allow (auto_pip_rules.h). Its question is asked once per profile
// (docs/ux.md §12): on a new profile's first window, and on the first window after the update that
// brought auto-PiP, since only the profile's own lb.auto_pip_asked pref gates it, never first run.

// Whether to ask the profile in directory `profile_dir` its auto-PiP question now: not in a
// private window, not once asked, and not in a profile sync made from another device's while
// Settings sync, since its setting comes from there. `profile_prefs` are the profile's prefs.
bool ShouldAskAutoPip(const PrefService& profile_prefs,
                      const PrefService& local_state,
                      std::string_view profile_dir,
                      bool off_the_record);

// Records the question as asked in the profile, whatever the answer.
void MarkAutoPipAsked(PrefService& profile_prefs);

// Whether auto-PiP is on in a profile with content settings `map`: its default isn't Block.
bool AutoPipOn(const HostContentSettingsMap& map);
// Turns it on (Chromium's default again) or off (Block) for every site not set on its own.
void SetAutoPipOn(HostContentSettingsMap& map, bool on);

}  // namespace lb

#endif  // LB_BROWSER_MEDIA_AUTO_PIP_H_
