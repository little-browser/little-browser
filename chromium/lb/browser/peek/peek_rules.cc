// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/peek/peek_rules.h"

#include <algorithm>

#include "chrome/app/chrome_command_ids.h"
#include "components/url_formatter/elide_url.h"
#include "components/url_formatter/url_formatter.h"
#include "lb/core_bridge/tabs.rs.h"
#include "url/gurl.h"

namespace lb {

namespace {

// The gap on each side of the card: a share of the page's width, with room for the buttons.
constexpr float kSideShare = 0.085f;
constexpr int kMinSide = kPeekControlSize + 24;

// The card's margin above, inside the window, with the site label in it.
constexpr int kLabelGap = 6;
constexpr int kCardTopMargin = kPeekLabelHeight + 2 * kLabelGap;

// The card's top to its first button.
constexpr int kControlsTop = 12;

// The share of the card's size it grows from.
constexpr float kStartShare = 0.15f;

}  // namespace

bool OpensInPeek(const LinkOpen& open) {
  return open.disposition == WindowOpenDisposition::kNewWindow && open.renderer_initiated &&
         open.user_gesture && !open.untrusted_event && open.window != WindowKind::kOther;
}

bool AnnouncesBackgroundTab(const LinkOpen& open) {
  return open.disposition == WindowOpenDisposition::kNewBackgroundTab && open.renderer_initiated &&
         open.user_gesture && !open.untrusted_event && open.window != WindowKind::kOther;
}

PeekLinkAction ActionForLinkInPeek(const LinkOpen& open) {
  if (open.disposition == WindowOpenDisposition::kCurrentTab) {
    return PeekLinkAction::kLoadInPeek;
  }
  return OpensInPeek(open) ? PeekLinkAction::kReplacePeek : PeekLinkAction::kOpenInWindow;
}

bool PromotesPeekBeforeOpening(WindowOpenDisposition disposition, WindowKind window) {
  if (window != WindowKind::kNormal) {
    return false;  // its tabs open in the space's window: the Peek stays
  }
  switch (disposition) {
    case WindowOpenDisposition::kNewForegroundTab:
    case WindowOpenDisposition::kSingletonTab:
    case WindowOpenDisposition::kSwitchToTab:
    case WindowOpenDisposition::kNewSplitView:
      return true;
    default:
      return false;
  }
}

OpenAsTabTarget TargetForOpenAsTab(WindowKind window) {
  return window == WindowKind::kNormal ? OpenAsTabTarget::kThisWindow
                                       : OpenAsTabTarget::kSpaceWindow;
}

// The rule is lb-core's (lb_core::tabs::peek_tab_action), which Android's Peek follows too.
PeekTabAction PeekTabActionFor(bool tab_in_window, bool tab_shown, bool peek_shown) {
  switch (core::peek_tab_action(tab_in_window, tab_shown, peek_shown)) {
    case core::PeekTabAction::None:
      return PeekTabAction::kNone;
    case core::PeekTabAction::Hide:
      return PeekTabAction::kHide;
    case core::PeekTabAction::Show:
      return PeekTabAction::kShow;
    case core::PeekTabAction::Close:
      return PeekTabAction::kClose;
  }
  return PeekTabAction::kNone;
}

bool CanOpenPeekInSplitView(WindowKind window, bool page_in_split_view) {
  return window == WindowKind::kNormal && !page_in_split_view;
}

PeekEscapeAction PeekEscapeActionFor(bool find_open) {
  return find_open ? PeekEscapeAction::kCloseFind : PeekEscapeAction::kClosePeek;
}

bool PeekPageTakesOverlay(const PeekPageState& state) {
  return state.has_page && !state.leaving && !state.crashed && !state.dialog_over_page;
}

PeekFocus PeekFocusWhenShownAgain(bool dialog_over_page, bool find_open, bool find_had_keyboard) {
  if (dialog_over_page) {
    return PeekFocus::kDialog;
  }
  return find_open && find_had_keyboard ? PeekFocus::kFindBar : PeekFocus::kPage;
}

std::u16string PeekReloadTooltip(const std::u16string& shortcut) {
  return shortcut.empty() ? u"Reload" : u"Reload (" + shortcut + u")";
}

bool PeekTakesKeyBeforePage(const PeekKeyPress& key) {
  return key.key_down && (key.space_key || (key.escape && !key.modified));
}

PeekCommandAction PeekCommandActionFor(int command_id) {
  switch (command_id) {
    case IDC_CLOSE_TAB:
      return PeekCommandAction::kClosePeek;
    case IDC_CLOSE_FIND_OR_STOP:
      return PeekCommandAction::kEscape;
    case IDC_RELOAD:
    case IDC_RELOAD_BYPASSING_CACHE:
    case IDC_RELOAD_CLEARING_CACHE:
    case IDC_STOP:
    case IDC_BACK:
    case IDC_FORWARD:
    case IDC_ZOOM_PLUS:
    case IDC_ZOOM_MINUS:
    case IDC_ZOOM_NORMAL:
    case IDC_FIND:
    case IDC_FIND_NEXT:
    case IDC_FIND_PREVIOUS:
    case IDC_COPY_URL:
    case IDC_PRINT:
    case IDC_BASIC_PRINT:
      return PeekCommandAction::kForPeekPage;
    case IDC_HOME:
    case IDC_SAVE_PAGE:
    case IDC_EMAIL_PAGE_LOCATION:
    case IDC_VIEW_SOURCE:
    case IDC_DEV_TOOLS:
    case IDC_DEV_TOOLS_CONSOLE:
    case IDC_DEV_TOOLS_DEVICES:
    case IDC_DEV_TOOLS_INSPECT:
    case IDC_DEV_TOOLS_TOGGLE:
    case IDC_FOCUS_LOCATION:
    case IDC_FOCUS_SEARCH:
    case IDC_BOOKMARK_THIS_TAB:
    case IDC_DUPLICATE_TAB:
    case IDC_PIN_TARGET_TAB:
    case IDC_SHOW_TRANSLATE:
    case IDC_ROUTE_MEDIA:
    case IDC_QRCODE_GENERATOR:
    case IDC_SEND_TAB_TO_SELF:
    case IDC_SHARING_HUB:
      return PeekCommandAction::kIgnore;
    default:
      return PeekCommandAction::kPass;
  }
}

gfx::Rect PeekCardBounds(const gfx::Rect& page, const gfx::Rect& window) {
  const int side = std::max(kMinSide, static_cast<int>(page.width() * kSideShare));
  const int width = std::max(0, page.width() - 2 * side);
  const int height = std::max(0, window.height() - kCardTopMargin);
  return gfx::Rect(page.x() + (page.width() - width) / 2, window.y() + kCardTopMargin, width,
                   height);
}

gfx::Rect PeekLabelBounds(const gfx::Rect& card) {
  return gfx::Rect(card.x(), card.y() - kLabelGap - kPeekLabelHeight, card.width(),
                   kPeekLabelHeight);
}

gfx::Rect PeekControlBounds(const gfx::Rect& page, const gfx::Rect& card, int index) {
  const int gap = page.right() - card.right();
  return gfx::Rect(card.right() + (gap - kPeekControlSize) / 2,
                   card.y() + kControlsTop + index * (kPeekControlSize + kPeekControlSpacing),
                   kPeekControlSize, kPeekControlSize);
}

gfx::Rect PeekSplitBounds(const gfx::Rect& page) {
  const int left = page.width() / 2;
  return gfx::Rect(page.x() + left, page.y(), page.width() - left, page.height());
}

gfx::Rect BackgroundTabNoticeBounds(const gfx::Rect& page,
                                    const gfx::Size& size,
                                    const gfx::Rect& avoid) {
  constexpr int kMargin = 16;
  gfx::Rect notice(std::max(page.x(), page.right() - kMargin - size.width()), page.y() + kMargin,
                   size.width(), size.height());
  if (!avoid.IsEmpty() && notice.Intersects(avoid)) {
    notice.set_x(std::max(page.x(), avoid.x() - kMargin - size.width()));
  }
  return notice;
}

gfx::Rect PeekStartBounds(const gfx::Rect& page, const gfx::Rect& card, const gfx::Point& pointer) {
  const int width = std::max(1, static_cast<int>(card.width() * kStartShare));
  const int height = std::max(1, static_cast<int>(card.height() * kStartShare));
  const gfx::Point centre = page.Contains(pointer) ? pointer : page.CenterPoint();
  gfx::Rect start(centre.x() - width / 2, centre.y() - height / 2, width, height);
  start.AdjustToFit(page);
  return start;
}

PeekSiteLabel PeekSiteLabelFor(const GURL& url, security_state::SecurityLevel level) {
  PeekSiteLabel label;
  switch (level) {
    case security_state::WARNING:
      label.warning = PeekSiteWarning::kNotSecure;
      break;
    case security_state::DANGEROUS:
      label.warning = PeekSiteWarning::kDangerous;
      break;
    default:
      break;
  }
  const std::u16string site =
      url_formatter::FormatUrlForDisplayOmitSchemePathAndTrivialSubdomains(url);
  switch (label.warning) {
    case PeekSiteWarning::kNone:
      label.text = site;
      break;
    case PeekSiteWarning::kNotSecure:
      label.text = u"Not secure · " + site;
      break;
    case PeekSiteWarning::kDangerous:
      label.text = u"Dangerous · " + site;
      break;
  }
  label.tooltip = url_formatter::FormatUrl(url);
  return label;
}

PeekSidebarEdge PeekSidebarEdgeFor(bool vertical_tabs, bool hidden, int strip_x, int window_x) {
  if (!vertical_tabs || !hidden) {
    return PeekSidebarEdge::kNone;
  }
  return strip_x <= window_x ? PeekSidebarEdge::kLeft : PeekSidebarEdge::kRight;
}

PeekWindowGrab PeekWindowGrabAt(const gfx::Point& point,
                                const gfx::Size& window,
                                bool fullscreen,
                                PeekSidebarEdge sidebar_edge) {
  PeekWindowGrab grab;
  if (fullscreen) {
    return grab;
  }
  // The hidden sidebar's edge is the sidebar's: no resizing from it, nor from its corners.
  const bool left_free = sidebar_edge != PeekSidebarEdge::kLeft;
  const bool right_free = sidebar_edge != PeekSidebarEdge::kRight;
  const bool near_left = left_free && point.x() < kPeekResizeEdge;
  const bool near_right = right_free && point.x() >= window.width() - kPeekResizeEdge;
  const bool near_top = point.y() < kPeekResizeEdge;
  const bool near_bottom = point.y() >= window.height() - kPeekResizeEdge;
  // Along an edge near a corner, the corner's other edge too.
  const bool corner_left = left_free && point.x() < kPeekResizeCorner;
  const bool corner_right = right_free && point.x() >= window.width() - kPeekResizeCorner;
  const bool corner_top = point.y() < kPeekResizeCorner;
  const bool corner_bottom = point.y() >= window.height() - kPeekResizeCorner;
  const bool on_vertical_edge = near_left || near_right;
  const bool on_horizontal_edge = near_top || near_bottom;
  grab.left = near_left || (on_horizontal_edge && corner_left);
  grab.right = !grab.left && (near_right || (on_horizontal_edge && corner_right));
  grab.top = near_top || (on_vertical_edge && corner_top);
  grab.bottom = !grab.top && (near_bottom || (on_vertical_edge && corner_bottom));
  grab.move = !grab.resizes();
  return grab;
}

gfx::Rect PeekDraggedWindowBounds(const gfx::Rect& start,
                                  const PeekWindowGrab& grab,
                                  const gfx::Vector2d& delta,
                                  const gfx::Size& minimum) {
  if (grab.move) {
    return start + delta;
  }
  int left = start.x();
  int top = start.y();
  int right = start.right();
  int bottom = start.bottom();
  if (grab.left) {
    left = std::min(left + delta.x(), right - minimum.width());
  } else if (grab.right) {
    right = std::max(right + delta.x(), left + minimum.width());
  }
  if (grab.top) {
    top = std::min(top + delta.y(), bottom - minimum.height());
  } else if (grab.bottom) {
    bottom = std::max(bottom + delta.y(), top + minimum.height());
  }
  return gfx::Rect(left, top, right - left, bottom - top);
}

bool SlidesSidebarInUnderPeek(const gfx::Point& pointer, const gfx::Rect& strip, bool peek_open) {
  return peek_open && strip.Contains(pointer);
}

gfx::Rect PeekWidgetBounds(const gfx::Rect& window, const gfx::Rect& sidebar_over_page) {
  if (sidebar_over_page.IsEmpty()) {
    return window;
  }
  gfx::Rect bounds = window;
  if (sidebar_over_page.CenterPoint().x() <= window.CenterPoint().x()) {
    // The sidebar on the window's left: the Peek right of it.
    const int left = std::clamp(sidebar_over_page.right(), window.x(), window.right());
    bounds = gfx::Rect(left, window.y(), window.right() - left, window.height());
  } else {
    // On the right (a right-to-left UI): the Peek left of it.
    const int right = std::clamp(sidebar_over_page.x(), window.x(), window.right());
    bounds = gfx::Rect(window.x(), window.y(), right - window.x(), window.height());
  }
  return bounds.IsEmpty() ? window : bounds;
}

bool PeekBackdropDragStarts(const PeekWindowGrab& grab, bool exceeded_drag_threshold) {
  return (grab.move || grab.resizes()) && exceeded_drag_threshold;
}

bool PeekBackdropReleaseCloses(const PeekBackdropRelease& release) {
  return release.left_button && !release.on_card && !release.worked_window &&
         !release.exceeded_drag_threshold;
}

bool HiddenPeekAllows(PeekLinkAction action) {
  return action == PeekLinkAction::kLoadInPeek;
}

bool PeekBlocksPopup(const LinkOpen& open, bool site_allows_popups) {
  // The dispositions Chromium considers for popup blocking
  // (blocked_content::ConsiderForPopupBlocking, which needs //content, so not called here).
  bool new_window = false;
  switch (open.disposition) {
    case WindowOpenDisposition::kNewPopup:
    case WindowOpenDisposition::kNewForegroundTab:
    case WindowOpenDisposition::kNewBackgroundTab:
    case WindowOpenDisposition::kNewWindow:
    case WindowOpenDisposition::kNewPictureInPicture:
    case WindowOpenDisposition::kNewSplitView:
      new_window = true;
      break;
    case WindowOpenDisposition::kUnknown:
    case WindowOpenDisposition::kCurrentTab:
    case WindowOpenDisposition::kSingletonTab:
    case WindowOpenDisposition::kOffTheRecord:
    case WindowOpenDisposition::kSaveToDisk:
    case WindowOpenDisposition::kIgnoreAction:
    case WindowOpenDisposition::kSwitchToTab:
      break;
  }
  return new_window && open.renderer_initiated && !open.user_gesture && !site_allows_popups;
}

}  // namespace lb
