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

// Leaving the app on Android (Home, or another app) takes the whole app into picture-in-picture
// for the shown tab's video, since Android lets no app open the video-only window once the user
// has left it. Chromium checks a page with Safe Browsing only once its tab is hidden, too late
// then, so the shown tab's auto-PiP helper checks it ahead.

// The shown tab's auto-PiP helper, as leaving the app finds it.
struct AppLeaving {
  bool shown = false;             // the tab the window shows
  bool eligible = false;          // auto-PiP would pop it out (Chromium's checks, the page's too)
  bool video_with_sound = false;  // what pops out is a video playing with sound, not a call
};

// Whether leaving the app takes it into picture-in-picture for that tab.
bool PopsOutWhenAppLeaves(const AppLeaving& tab);

// The shown tab's auto-PiP helper, deciding whether to check its page with Safe Browsing ahead.
struct UrlCheckAhead {
  bool shown = false;
  bool playing = false;
  bool in_picture_in_picture = false;  // checked again once it is back
  bool can_pop_out = false;            // the page offers auto-PiP and its site doesn't block it
  bool answered = false;               // the page's current address was checked already
  bool checking = false;               // a check is under way
};

// Whether to check the page now: shown and playing, out of picture-in-picture, where it could pop
// out, and not already answered or being checked (a new check would cancel that one).
bool ChecksUrlAhead(const UrlCheckAhead& tab);

// Whether a Safe Browsing answer for the shown tab's page is only kept, for leaving the app,
// rather than acted on as Chromium acts on one for a tab switched away from.
bool OnlyKeepsUrlAnswer(bool shown);

// Whether a navigation of the shown tab forgets the page's Safe Browsing answer: one in the page
// itself (same document, such as pushState) that changed its address, out of picture-in-picture.
// Chromium forgets it on a new page, and checked the address only on hiding the tab.
bool ForgetsUrlAnswer(bool committed, bool same_document, bool primary_main_frame,
                      bool in_picture_in_picture);

}  // namespace lb

#endif  // LB_BROWSER_MEDIA_AUTO_PIP_RULES_H_
