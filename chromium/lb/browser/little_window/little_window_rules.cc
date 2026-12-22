// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/little_window/little_window_rules.h"

#include <algorithm>

#include "base/strings/utf_string_conversions.h"
#include "url/gurl.h"

namespace lb {

namespace {

// The gap kept from the screen's edges, and the step between little windows.
constexpr int kScreenMargin = 24;
constexpr int kCascadeStep = 28;

}  // namespace

gfx::Rect LittleWindowBounds(const gfx::Rect& work_area,
                             const std::optional<gfx::Rect>& parent,
                             const std::optional<gfx::Rect>& newest_little,
                             int chrome_height) {
  gfx::Rect base = parent ? gfx::IntersectRects(*parent, work_area) : work_area;
  if (base.IsEmpty()) {
    base = work_area;
  }
  const int width = std::max(
      0, std::min(static_cast<int>(base.width() * kLittleWindowShare),
                  work_area.width() - 2 * kScreenMargin));
  const int window_height = std::max(
      0, std::min(static_cast<int>(base.height() * kLittleWindowShare),
                  work_area.height() - 2 * kScreenMargin));
  const int height = std::max(0, window_height - chrome_height);
  if (newest_little) {
    const gfx::Rect cascaded(newest_little->x() + kCascadeStep, newest_little->y() + kCascadeStep,
                             width, window_height);
    if (work_area.Contains(cascaded)) {
      return gfx::Rect(cascaded.origin(), gfx::Size(width, height));
    }
  }
  // Centred on its parent, moved back onto the screen if that leaves it.
  gfx::Rect window(base.x() + (base.width() - width) / 2,
                   base.y() + (base.height() - window_height) / 2, width, window_height);
  window.AdjustToFit(work_area);
  return gfx::Rect(window.origin(), gfx::Size(width, height));
}

int LittleWindowRowHeight(int buttons_height, int toolbar_height) {
  return std::max({buttons_height, toolbar_height, 0});
}

gfx::Rect LittleWindowToolbarBounds(const gfx::Rect& area,
                                    int leading,
                                    int trailing,
                                    int buttons_height,
                                    int toolbar_height) {
  const int x = area.x() + std::clamp(leading, 0, area.width());
  const int right = std::max(x, area.right() - std::max(trailing, 0));
  return gfx::Rect(x, area.y(), right - x, LittleWindowRowHeight(buttons_height, toolbar_height));
}

std::u16string OpenInSpaceLabel(std::string_view space_name) {
  if (space_name.empty()) {
    return u"Open in a tab";
  }
  return u"Open in " + base::UTF8ToUTF16(space_name);
}

std::optional<SpaceKeyPlan> PlanSpaceKey(base::span<const SpaceWindow> windows,
                                         base::span<const std::string> space_profiles,
                                         const SpaceKey& key) {
  // The window the button names, and, if that is hidden, the one on screen in its place: used
  // since, so another profile's.
  std::optional<size_t> named;
  std::optional<size_t> in_its_place;
  for (size_t i = 0; i < windows.size() && !named; ++i) {
    if (windows[i].same_profile) {
      named = i;
    } else if (!in_its_place && !windows[i].hidden && !windows[i].is_private) {
      in_its_place = i;
    }
  }
  if (!named || windows[*named].is_private) {
    return std::nullopt;
  }
  const std::optional<size_t> space =
      SpaceForKey(key, windows[*named].active, space_profiles.size());
  if (!space) {
    return std::nullopt;
  }
  const bool hidden = windows[*named].hidden;
  const std::string& profile = space_profiles[*space];
  if (profile == windows[*named].profile) {
    if (!hidden) {
      return SpaceKeyPlan{.window = *named, .space = *space};
    }
    return SpaceKeyPlan{.window = *named,
                        .space = *space,
                        .comes_back = true,
                        .in_place_of = in_its_place,
                        .front = SpaceKeyPlan::Front::kLittleWindow};
  }
  // From the window on screen, so the other profile's comes up in its place.
  const size_t from = hidden ? in_its_place.value_or(*named) : *named;
  return SpaceKeyPlan{.window = from,
                      .space = *space,
                      .front = windows[from].profile == profile ? SpaceKeyPlan::Front::kWindow
                                                                : SpaceKeyPlan::Front::kAsSwitched};
}

bool OpensCommandLineInLittleWindows(const CommandLineLinks& links) {
  return links.links > 0 && links.little_window_links == links.links && !links.app_launch &&
         links.can_open_window;
}

bool OpensFromOtherAppInLittleWindow(const GURL& url, bool untrusted_launch) {
  return !untrusted_launch && url.is_valid() && (url.SchemeIsHTTPOrHTTPS() || url.SchemeIsFile());
}

}  // namespace lb
