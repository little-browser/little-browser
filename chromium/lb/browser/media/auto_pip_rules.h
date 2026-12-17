// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_MEDIA_AUTO_PIP_RULES_H_
#define LB_BROWSER_MEDIA_AUTO_PIP_RULES_H_

#include <cstddef>
#include <cstdint>
#include <optional>

#include "base/containers/span.h"
#include "components/content_settings/core/common/content_settings.h"

// Auto-PiP's rules over Chromium's media session and its content setting (docs/design.md §7.10),
// for every Chromium platform. Their own target, //lb:media_rules, so that content's media session
// (chromium/patches/auto-pip.patch) can call them without depending on the rest of //lb.
namespace lb {

// One of a page's media players that Chromium's media session holds: each plays, or did, with
// unmuted audio.
struct AutoPipPlayer {
  bool in_top_frame = false;   // in the page's primary main frame
  bool paused = false;
  bool muted = false;          // muted itself, or its tab
  bool pip_available = false;  // a video that can go into picture-in-picture
  bool visible = false;        // shown large enough on the page (Chromium's visibility heuristic)
  int64_t video_area = 0;      // the video's natural width times height, 0 when unknown
};

// The player that pops out when the user switches away: one playing, unmuted, in the top frame that
// can go into picture-in-picture; of several, a visible one before one that isn't, then the largest
// video, then the first. None when no player can.
std::optional<size_t> ChooseAutoPipPlayer(base::span<const AutoPipPlayer> players);

// The auto-picture-in-picture setting as auto-PiP uses it, for a site whose setting is `setting`
// in an incognito (or guest) profile when `off_the_record`: Block there and when blocked, and
// otherwise Allow, so Ask (Chromium's default) counts as Allow: no "keep allowing?" question, and
// no media engagement needed.
ContentSetting EffectiveAutoPipSetting(ContentSetting setting, bool off_the_record);

// Whether a tab in no tab strip counts as its window's active tab for auto-PiP, when it did as
// `was_activated` before it left the strip: not once it is in no window at all (`known_tab` and
// not `in_a_window`), as a space switch leaves the tab it parks, so its video pops out; otherwise
// as it was (a tab in a window that isn't a browser window, such as the little window, or one
// Chromium no longer knows).
bool ActivatedOutsideAStrip(bool known_tab, bool in_a_window, bool was_activated);

// A tab leaving its window with its space (the window switching to another space), which parks it.
struct ParkingTab {
  bool shown = false;          // the tab the window showed
  bool in_picture_in_picture = false;  // its video or a window of its page is already popped out
  bool audible = false;        // it played sound just now (Chromium's "recently audible")
  bool playing_video = false;  // a video of it plays
  ContentSetting setting = CONTENT_SETTING_DEFAULT;  // its site's auto-picture-in-picture setting
  bool off_the_record = false;
};

// Whether a parking tab stays awake, its video popping out, instead of sleeping as parked tabs
// do: one already in picture-in-picture (its window keeps playing and can bring it back), and the
// shown tab playing a video with sound where auto-PiP is allowed, which pops out as it parks.
bool StaysAwakeForAutoPip(const ParkingTab& tab);

}  // namespace lb

#endif  // LB_BROWSER_MEDIA_AUTO_PIP_RULES_H_
