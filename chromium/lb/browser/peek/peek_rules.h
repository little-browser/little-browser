// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_PEEK_PEEK_RULES_H_
#define LB_BROWSER_PEEK_PEEK_RULES_H_

#include <string>

#include "base/time/time.h"
#include "components/security_state/core/security_state.h"
#include "ui/base/window_open_disposition.h"
#include "ui/gfx/geometry/point.h"
#include "ui/gfx/geometry/rect.h"
#include "ui/gfx/geometry/size.h"
#include "ui/gfx/geometry/vector2d.h"

class GURL;

namespace lb {

// Peek (docs/ux.md section 7): Shift+click a link to open it in a card over the page.

// The kind of browser window a link is clicked in.
enum class WindowKind {
  kNormal,  // a window with tabs (and our sidebar)
  kLittle,  // a little window (docs/ux.md section 8): Chromium's popup window
  kOther,   // apps, DevTools, Picture-in-Picture
};

// A request to open a link somewhere other than the page it was clicked on.
struct LinkOpen {
  WindowOpenDisposition disposition = WindowOpenDisposition::kCurrentTab;
  // The page asked for it (a click or a script), not the browser (a menu, the command bar).
  bool renderer_initiated = false;
  bool user_gesture = false;
  WindowKind window = WindowKind::kNormal;
  // The click was dispatched by a script (`a.dispatchEvent(new MouseEvent(..., {shiftKey}))`),
  // not made by the user. Blink counts a script's click that passes on the user's own click (the
  // same new window or tab) as the user's (desktop/patches/lb/peek-shift-click-from-page.patch).
  bool untrusted_event = false;
};

// Whether the link opens in Peek instead: the user's Shift+click (which Chromium opens in a new
// window) on a page in a normal or little window. Chromium's "Open Link in New Window" menu item
// still opens a window, and a script can't open a Peek, with or without a click.
bool OpensInPeek(const LinkOpen& open);

// Whether opening the link shows the "Opened in a new tab" notice: the user's Cmd+click (or
// middle click), which opens the link in a tab behind the page, out of sight (docs/ux.md §6).
// Not for the browser's own background tabs (a menu, a restore) or a script's.
bool AnnouncesBackgroundTab(const LinkOpen& open);

// What a link opened from the page in the Peek does.
enum class PeekLinkAction {
  kLoadInPeek,    // the same page: the Peek navigates
  kReplacePeek,   // the user's Shift+click: the Peek shows the new page instead
  kOpenInWindow,  // a new tab or window, a download, the link menu: the window handles it
};
PeekLinkAction ActionForLinkInPeek(const LinkOpen& open);

// Whether a link from the Peek's page that the window handles first turns the Peek's page into a
// tab: when it opens a tab in front in this window, which would otherwise hide the Peek behind
// that tab, leaving the page that opened it (`window.opener`) out of sight. The page then stays,
// as a tab next to it.
bool PromotesPeekBeforeOpening(WindowOpenDisposition disposition, WindowKind window);

// Where "Open as tab" puts the page: the window under the Peek if it has tabs, otherwise the
// profile's window with tabs (as a little window's "Open in <space>" does).
enum class OpenAsTabTarget { kThisWindow, kSpaceWindow };
OpenAsTabTarget TargetForOpenAsTab(WindowKind window);

// What a change in the window's tabs does to its Peek, which belongs to the tab it was opened
// over: showing another tab hides it, showing its tab again brings it back as it was, and it goes
// with its tab (closed, or moved to another window or space).
enum class PeekTabAction {
  kNone,
  kHide,
  kShow,
  kClose,
};
// `tab_in_window`: the Peek's tab is still one of the window's; `tab_shown`: it is the tab the
// window shows; `peek_shown`: the Peek is showing.
PeekTabAction PeekTabActionFor(bool tab_in_window, bool tab_shown, bool peek_shown);

// Whether the Peek offers "Open in split view" (its page as a tab beside the one under it): only
// in a window with tabs, and only if the page under it isn't in a split view already.
bool CanOpenPeekInSplitView(WindowKind window, bool page_in_split_view);

// What a browser command (chrome/app/chrome_command_ids.h, our lb_command_ids.h) does while the
// window shows a Peek: the window's commands still act on the window, but those for "the page"
// must not reach the dimmed page under the Peek.
enum class PeekCommandAction {
  kPass,         // not about the page (new tab, switch tab, settings, ...): as usual
  kClosePeek,    // Cmd+W: the Peek goes, the tab stays
  kEscape,       // Esc: its find bar goes if it is open, else the Peek (PeekEscapeActionFor)
  kForPeekPage,  // reload, stop, back, forward, zoom, find, copy URL, print: on the Peek's page
  kIgnore,       // view source, DevTools, the address, ...: nothing, until it is a tab
};
PeekCommandAction PeekCommandActionFor(int command_id);

// What Esc does in a Peek, wherever its keyboard focus is: its find bar, when open, goes first,
// and the next Esc closes the Peek.
enum class PeekEscapeAction { kCloseFind, kClosePeek };
PeekEscapeAction PeekEscapeActionFor(bool find_open);

// The Peek's page, for what opens over it: the find bar and print preview.
struct PeekPageState {
  bool leaving = false;           // the Peek is closing, or its page becoming a tab
  bool has_page = false;          // it has a page
  bool crashed = false;           // whose renderer is gone
  bool dialog_over_page = false;  // and which has a dialog over it (print preview, a question)
};
// Whether they may open. As for a tab, not while a dialog is over the page.
bool PeekPageTakesOverlay(const PeekPageState& state);

// What gets the keyboard when a Peek hidden behind another tab shows again: the dialog over its
// page, which takes no keys itself then; its find bar, if that had the keyboard; else the page.
enum class PeekFocus { kDialog, kFindBar, kPage };
PeekFocus PeekFocusWhenShownAgain(bool dialog_over_page, bool find_open, bool find_had_keyboard);

// A key pressed while the Peek's page has the keyboard, as the window sees it before the page
// does. Keys an input method takes (Esc that cancels a composition) never get here.
struct PeekKeyPress {
  bool escape = false;    // the Esc key
  bool space_key = false;  // one that switches spaces (lb::SpaceKeyFor), its modifiers held
  bool modified = false;  // with Shift, Control, Option or Command
  bool key_down = false;  // going down, not coming up
};
// Whether the Peek takes the key before its page sees it, as it goes down: Esc alone, which closes
// its find bar or the Peek (PeekEscapeActionFor), so a page that handles Esc itself (to close its
// own menu or dialog) can't keep the Peek open; and the keys that switch spaces, which a tab's page
// doesn't get either.
bool PeekTakesKeyBeforePage(const PeekKeyPress& key);

// How long the card takes to grow open, and to expand into a tab (docs/ux.md section 11).
inline constexpr base::TimeDelta kPeekOpenDuration = base::Milliseconds(200);
inline constexpr base::TimeDelta kPeekExpandDuration = base::Milliseconds(240);

// The card's buttons: round, in a column to the right of the card, from its top.
inline constexpr int kPeekControlSize = 32;
inline constexpr int kPeekControlSpacing = 8;

// The Reload button's tooltip: what it does, and the shortcut that does the same (`shortcut` as
// the platform writes it, "⌘R"; empty for none).
std::u16string PeekReloadTooltip(const std::u16string& shortcut);

// The site label above the card: the page's host, so a page can't pass for the one under it.
inline constexpr int kPeekLabelHeight = 20;

// The card, in the same coordinates as `page` (the area the page is shown in) and `window` (the
// browser window): from a margin at the top, room for the site label, down to the window's bottom
// edge, and a little narrower than the page, centred on it, leaving room on the right for the
// buttons.
gfx::Rect PeekCardBounds(const gfx::Rect& page, const gfx::Rect& window);

// The site label, in the margin above `card`, as wide as the card.
gfx::Rect PeekLabelBounds(const gfx::Rect& card);

// The `index`th button (from the top) beside `card`, centred in the gap between the card and the
// page's right edge.
gfx::Rect PeekControlBounds(const gfx::Rect& page, const gfx::Rect& card, int index);

// Where "Open in split view" puts the page while the card moves there: the right half of the page.
gfx::Rect PeekSplitBounds(const gfx::Rect& page);

// Where the "Opened in a new tab" notice, `size` big, shows over `page`: at its top right, a
// margin in from both edges, where macOS shows its notifications; never past the page's left.
// Where it would cover `avoid` (an open Peek's buttons), it moves left of it.
gfx::Rect BackgroundTabNoticeBounds(const gfx::Rect& page,
                                    const gfx::Size& size,
                                    const gfx::Rect& avoid = gfx::Rect());

// Where the card grows from: a small rectangle with the same proportions as `card`, centred on
// `pointer` (the mouse pointer, where the link was clicked) when it is over `page`, otherwise on
// the page's centre, and kept inside `page`.
gfx::Rect PeekStartBounds(const gfx::Rect& page, const gfx::Rect& card, const gfx::Point& pointer);

// The window stays the user's while a Peek dims it: a drag on the backdrop moves it, and one that
// starts within kPeekResizeEdge of the window's edge resizes it from that edge, or from both edges
// within kPeekResizeCorner of a corner. Nothing while the window is fullscreen.
inline constexpr int kPeekResizeEdge = 5;
inline constexpr int kPeekResizeCorner = 16;

struct PeekWindowGrab {
  bool move = false;  // a drag moves the window
  // A drag resizes the window from these edges.
  bool left = false;
  bool top = false;
  bool right = false;
  bool bottom = false;
  bool resizes() const { return left || top || right || bottom; }
  bool operator==(const PeekWindowGrab&) const = default;
};

// The window edge a hidden sidebar's band lies along (the left, or the right in a right-to-left
// UI), if the sidebar is hidden and slides in: the pointer there slides it in over the Peek, so
// that edge doesn't resize the window.
enum class PeekSidebarEdge { kNone, kLeft, kRight };
// That edge for a window: none unless it has the sidebar (vertical tabs, not tabs on top) and the
// sidebar is hidden; then the side the strip's middle `strip_x` is on, against the window's
// middle `window_x` (screen coordinates).
PeekSidebarEdge PeekSidebarEdgeFor(bool vertical_tabs, bool hidden, int strip_x, int window_x);

// What a press at `point` on the backdrop grabs of the window, `window` big; `point` is in the
// window's coordinates.
PeekWindowGrab PeekWindowGrabAt(const gfx::Point& point,
                                const gfx::Size& window,
                                bool fullscreen,
                                PeekSidebarEdge sidebar_edge = PeekSidebarEdge::kNone);

// Whether a drag on the backdrop starts working the window: once it passes the drag threshold,
// moving or resizing alike, so a click with a little jitter stays a click.
bool PeekBackdropDragStarts(const PeekWindowGrab& grab, bool exceeded_drag_threshold);

// A release on the Peek's backdrop.
struct PeekBackdropRelease {
  bool left_button = false;
  bool on_card = false;
  // The press moved or resized the window.
  bool worked_window = false;
  bool exceeded_drag_threshold = false;
};
// Whether it closes the Peek: a left-button click off the card, near the window's edges too, that
// didn't move or resize the window.
bool PeekBackdropReleaseCloses(const PeekBackdropRelease& release);

// The window's bounds after a drag by `delta` that started with them at `start`: moved, or
// resized from the grabbed edges, the other edges staying where they were, and never smaller than
// `minimum`.
gfx::Rect PeekDraggedWindowBounds(const gfx::Rect& start,
                                  const PeekWindowGrab& grab,
                                  const gfx::Vector2d& delta,
                                  const gfx::Size& minimum);

// A hidden sidebar slides in over a Peek, as it does over the page (docs/ux.md §2): the Peek (a
// window of its own over the browser window) takes the pointer's moves, so the pointer over the
// strip, under the Peek, slides it in as hovering it does.
bool SlidesSidebarInUnderPeek(const gfx::Point& pointer, const gfx::Rect& strip, bool peek_open);

// Where the Peek's own window lies over the browser `window`: all of it, but while a hidden sidebar
// is slid in over the page (`sidebar_over_page`, in the same coordinates; empty otherwise) only
// beside it, on the window's other side (right of it, or left of it in a right-to-left UI), so the
// sidebar shows above the Peek and gets the pointer. Never empty: a sidebar covering the whole
// window leaves the Peek all of it.
gfx::Rect PeekWidgetBounds(const gfx::Rect& window, const gfx::Rect& sidebar_over_page);

// What the site label above the card warns about. A secure page gets no icon: the label can't be
// clicked, and a page that is secure needs nothing pointed out.
enum class PeekSiteWarning { kNone, kNotSecure, kDangerous };

struct PeekSiteLabel {
  std::u16string text;     // "kp.ru", or "Not secure · example.com"
  std::u16string tooltip;  // the full URL
  PeekSiteWarning warning = PeekSiteWarning::kNone;
};

// The label for a page at `url` whose address bar would show `level`: the site without its
// scheme, path or "www." (as Chromium shows a site for a permission prompt, with a safe IDN), led
// by "Not secure" or "Dangerous" when the address bar would warn.
PeekSiteLabel PeekSiteLabelFor(const GURL& url, security_state::SecurityLevel level);

// Whether a page in a Peek opening `open` is a popup the popup blocker blocks: one it opens itself
// into a new tab, window or popup without a user gesture, on a site that isn't allowed popups
// (`site_allows_popups`, its content setting). Chromium's own blocker only blocks in tabs (its
// PopupBlockerTabHelper is a tab's, from TabFeatures), and a page in a Peek isn't one yet.
bool PeekBlocksPopup(const LinkOpen& open, bool site_allows_popups);

// Whether a Peek hidden while another tab shows (docs/ux.md §7) lets its page do `action`: only
// navigate itself. Nobody sees the page asking, so it opens no tab or window (a promote would put
// its page beside the tab shown now) and doesn't replace or show the Peek.
bool HiddenPeekAllows(PeekLinkAction action);

}  // namespace lb

#endif  // LB_BROWSER_PEEK_PEEK_RULES_H_
