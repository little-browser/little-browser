// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_TABS_SIDEBAR_WIDTH_H_
#define LB_BROWSER_TABS_SIDEBAR_WIDTH_H_

#include <optional>

namespace gfx {
class Point;
class Rect;
}  // namespace gfx

namespace lb {

// A hidden sidebar (docs/ux.md §2) is Chromium's collapsed vertical strip, which Chromium keeps
// as a column of icons beside the page. Ours is only a band this wide at the window's left edge:
// the page leaves it, so the window's background shows there as it does right of and below the
// page (as wide as that margin, lb::kContentsCardInset), and the pointer on it slides the sidebar
// in (Chromium's expand on hover). With expand on hover turned off nothing would slide it in, so
// it stays Chromium's column of icons.
inline constexpr int kHiddenSidebarEdgeWidth = 8;

// The pointer also slides it in from just outside the window: up to this far left of the window's
// left edge, within the window's height, on the window's own display (docs/ux.md §2). Where the
// window touches its display's left edge there is no zone, also with another display beside it,
// and the edge band alone does.
inline constexpr int kSidebarOutsideReach = 60;
// Whether the pointer at `pointer` is in that zone left of `window` on `display` (the bounds of
// the display the window is on; all in screen coordinates). The window itself isn't in it: there
// the strip takes the pointer.
bool InSidebarOutsideZone(const gfx::Point& pointer,
                          const gfx::Rect& window,
                          const gfx::Rect& display);

// Where Chromium's layout has the strip, as it would draw it.
struct ChromiumSidebarWidths {
  // The strip's width beside the page: `collapsed` when hidden, `uncollapsed` when shown, in
  // between while it animates from one to the other (the sidebar toggle).
  int strip = 0;
  // Chromium's width of a collapsed strip, and the width the user gave the shown sidebar.
  int collapsed = 0;
  int uncollapsed = 0;
  // How far a hidden sidebar has slid in over the page, 0 to 1 (Chromium's expand on hover).
  double slide_in = 0;
  // Chromium shows the strip and isn't animating it: its width is the strip's, also when a
  // narrow window gives it less than `uncollapsed`.
  bool shown = false;
  // Expand on hover is on, so a hidden sidebar can slide in.
  bool slides_in = true;
  // The page is an inset card (lb::ContentsCardBounds, not in fullscreen): a hidden sidebar's band
  // shows beside it as the window's background, as the card's other margins do. Without the card
  // the page takes the whole width and the band lies, invisible, over it.
  bool page_is_card = true;
};

// Where Little Browser lays the strip out instead.
struct SidebarWidths {
  // How much of the window's width beside the page the strip takes: the edge band while hidden
  // (none when the page isn't a card).
  int page_inset = 0;
  // The strip's own width: the page inset, at least the edge band, and slid in over the page to
  // the user's width.
  int strip = 0;
  // Whether the strip is drawn: not while it is only the edge band (the window's background).
  bool drawn = false;
  // Whether the strip runs the window's full height, over the toolbar row too: while it is only
  // the edge band (so the whole edge slides it in) and while it is slid in over the page. Beside
  // the page (shown, or Chromium's column of icons), Chromium places its top.
  bool full_height = false;
  // Whether the strip lies over the page: a hidden sidebar slid in (or sliding), wider than the
  // room the page leaves it and than the edge band. A Peek over the window leaves it above
  // (lb::PeekWidgetBounds); it changes only together with the strip's width, which the Peek
  // watches.
  bool over_page = false;
};

// The strip's widths as Little Browser lays them out. Hiding and showing keep Chromium's
// animation, mapped so that the page leaves only the edge band once the strip is hidden; sliding in
// goes to the width the user gave the sidebar, not Chromium's default. Showing a sidebar that is
// slid in keeps it at that width while the page makes room beside it.
SidebarWidths LayOutSidebar(const ChromiumSidebarWidths& chromium);

// The strip's resize area: whether it shows, and whether it is the full width (or Chromium's
// narrow one on a collapsed strip). It shows on a shown sidebar, on a slid-in one, on Chromium's
// column of icons (expand on hover off) and during a drag; `slid_in` is Chromium's expand on
// hover state.
struct SidebarResizeArea {
  bool visible = false;
  bool wide = false;
  bool operator==(const SidebarResizeArea&) const = default;
};
SidebarResizeArea SidebarResizeAreaFor(bool collapsed, bool slides_in, bool slid_in, bool resizing);

// Whether a drag of the strip's edge that starts now resizes a slid-in hidden sidebar (in place,
// staying hidden) rather than the shown one. Decided once, when the drag starts: the strip can
// collapse or slide in under the pointer while it goes on.
bool ResizesSlidInSidebar(bool collapsed, bool slid_in);

// Whether a sidebar's top row (the sidebar toggle and Tab Search) is a slid-in hidden sidebar's:
// one row of buttons, as on a shown sidebar, starting right of the window controls, since the
// slid-in strip runs the window's full height under them. Chromium sees a collapsed strip and would
// stack the buttons in a column. Slid in means collapsed, sliding in (expand on hover on) and, on
// the way, already at least `snap_width` wide (Chromium's collapse snap width); narrower, the
// buttons are still Chromium's column, as while the shown sidebar animates.
bool SlidInTopRow(bool collapsed, bool slides_in, int width, int snap_width);

// The width a sidebar slid in over the page takes when the user drags its edge to `proposed`:
// between Chromium's `min` and `max`. Unlike the shown sidebar, it never snaps to hidden (it
// already is), so a drag to the left stops at `min`.
int SlidInSidebarWidth(int proposed, int min, int max);

// Whether pinned tabs show as a list (rows with titles, under their pinned groups' headers)
// rather than as Chromium's icon tiles: on a shown sidebar, and on a collapsed one that is wider
// than `collapsed_width` (Chromium's collapsed width, less its padding), that is slid in over the
// page or on its way there. Chromium still calls a slid-in strip collapsed.
bool PinnedTabsAsList(bool collapsed, int width, int collapsed_width);

// Whether a split view's two tabs share one row, side by side (docs/ux.md §6), rather than one
// above the other: when the row is at least `min_tab_width` wide for each tab, or has no width
// limit yet. That holds in a hidden sidebar slid in over the page too, which Chromium still calls
// collapsed and where it would stack them; Chromium's collapsed column of icons is narrower, so
// they stack there.
bool SplitTabsSideBySide(std::optional<int> width, int min_tab_width);

// Whether a split view is drawn as one outlined tile holding both its tabs, as Chromium draws a
// pinned one, rather than as two tabs each drawn on its own: only a pinned split view where pinned
// tabs are tiles (PinnedTabsAsList). In the list, pinned or not, a split view is two tabs drawn
// apart with a small gap between them (docs/ux.md §6).
bool SplitTabsAsOneTile(bool pinned, bool collapsed, int width, int collapsed_width);

// Whether a window has pinned groups (their headers, Pin Group, grouping pinned tabs into one):
// with vertical tabs, while the sidebar is shown or hidden but slides in over the page, where it
// shows them. With tabs on top, or a collapsed strip that stays Chromium's column of icons (expand
// on hover off), a pinned group's tabs are ordinary pinned tabs.
bool PinnedGroupsShownFor(bool vertical, bool collapsed, bool expands_on_hover);

// How tall a section's heading is (docs/ux.md §2): `height` for "Pinned" and "Tabs" in the
// sidebar; in the collapsed strip (`compact`) "Pinned" takes none and "Tabs" only `compact_gap`,
// the gap under the divider where a drag's pin line goes.
int SectionHeadingHeight(bool pinned_section, bool compact, int height, int compact_gap);

}  // namespace lb

#endif  // LB_BROWSER_TABS_SIDEBAR_WIDTH_H_
