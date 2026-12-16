// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_VIEWS_FRAME_CONTENTS_CARD_H_
#define LB_BROWSER_UI_VIEWS_FRAME_CONTENTS_CARD_H_

#include "base/containers/span.h"
#include "ui/gfx/geometry/point.h"
#include "ui/gfx/geometry/rect.h"
#include "ui/gfx/geometry/rounded_corners_f.h"

namespace lb {

// The page as a card next to the sidebar (docs/ux.md §2: inset 8 px, rounded corners).
// Used by Chromium's tabbed browser layout (desktop/patches/lb/contents-card.patch) when
// vertical tabs are shown and the window is not fullscreen.
inline constexpr int kContentsCardInset = 8;
inline constexpr float kContentsCardRadius = 10.0f;

// Leaves the window's background visible to the right of and below the page. (Left: the
// sidebar already pads itself.) Above it too when the toolbar is in the sidebar (`toolbar_above`
// false, lb::ToolbarPlace::kSidebar): nothing else is there. Otherwise the toolbar sits on it.
inline gfx::Rect ContentsCardBounds(const gfx::Rect& bounds, bool toolbar_above = true) {
  gfx::Rect card = bounds;
  card.Inset(gfx::Insets::TLBR(toolbar_above ? 0 : kContentsCardInset, 0, kContentsCardInset,
                               kContentsCardInset));
  return card;
}

// Its rounded corners: the bottom ones, and the top ones too with no toolbar on it.
inline gfx::RoundedCornersF ContentsCardRadii(bool toolbar_above = true) {
  const float top = toolbar_above ? 0 : kContentsCardRadius;
  return gfx::RoundedCornersF(top, top, kContentsCardRadius, kContentsCardRadius);
}

// Whether `point` is in the window's margin above the card `card` (both in one view's
// coordinates): over the page's width and the margin right of it, up to the window's top. With
// the toolbar in the sidebar that margin is the window's title bar too (docs/ux.md §2), so a
// press there drags the window. `bars` are what Chromium lays out there (an infobar, the bookmarks
// bar), in the same coordinates: a press on one is that bar's.
inline bool IsAboveContentsCard(const gfx::Rect& card,
                                const gfx::Point& point,
                                base::span<const gfx::Rect> bars = {}) {
  if (point.y() >= card.y() || point.x() < card.x() ||
      point.x() >= card.right() + kContentsCardInset) {
    return false;
  }
  for (const gfx::Rect& bar : bars) {
    if (bar.Contains(point)) {
      return false;
    }
  }
  return true;
}

}  // namespace lb

#endif  // LB_BROWSER_UI_VIEWS_FRAME_CONTENTS_CARD_H_
