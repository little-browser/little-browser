# Desktop UI — the sidebar on Chromium's Views

How the desktop browser's sidebar is built. The behaviour it implements is in [ux.md](ux.md) §2–§6;
the file map and developer switches are in [chromium/lb/README.md](../chromium/lb/README.md).

## Approach

The sidebar is **native Views code on top of Chromium's own vertical tabs**. Our code lives in
`chromium/lb/` and thin patches in `desktop/patches/lb/` hook it in. There is no WebUI sidebar and no
custom window frame, so the 4-weekly Chromium rebase touches as little as possible.

| Piece | Where |
|---|---|
| Vertical tabs on by default | `patches/lb/vertical-tabs-default.patch` |
| Tab Search always in the strip: no Pin/Unpin in its button's menu or the window menu, no Settings switch, the toggle command does nothing, and a stored "unpinned" (an older profile) cleared when a window opens | `patches/lb/tab-search-always.patch`, `lb::SidebarController` |
| Sidebar header (the space name, under the toolbar) in the vertical tab strip | `lb/browser/ui/views/sidebar/sidebar_header_view.*`, hooked by `patches/lb/sidebar-hooks.patch` |
| Settings › Spaces, and every profile on Settings › Profiles | `chrome/browser/resources/settings/lb_spaces/*` (`spaces-settings-ui.patch`), `lb/browser/ui/webui/spaces_settings_handler.*` |
| Settings › Sync: the menu item and chrome://settings/syncSetup open the sync dialog | `sync-settings-row-ui.patch`, `lb/browser/ui/webui/spaces_settings_handler.*`, `lb/browser/ui/views/sync/sync_dialog.*` |
| Spaces menu: the macOS menu bar's (in place of Profiles) and the ⋮ menu's submenu (in place of Profile); its entries are `lb/browser/spaces/spaces_menu.*` | `lb/browser/ui/views/sidebar/spaces_menu_model.*`, `spaces_menu_mac.*`; `spaces-menu.patch`, `spaces-menu-mac.patch` |
| Footer: space switcher (drag an icon to reorder the spaces) and the "+" menu (new space; new tab, split view, tab group), below the strip | `lb/browser/ui/views/sidebar/sidebar_footer_view.*` |
| The "Pinned" and "Tabs" headings above the pinned and today's tabs, shown even when a section is empty, with the divider always above "Tabs"; Chromium's new-tab button hidden | `lb/browser/ui/views/sidebar/section_heading_view.*`, in slots added by `patches/lb/section-headings.patch` |
| Pinned tabs as list rows | `patches/lb/pinned-list.patch` (`tab_view.cc`, `tab_view_vertical_layout.cc`, `pinned_tab_container_view.cc`, `pinned_tab_container_view_vertical_layout.cc`) |
| Pinned groups: header rows, indents, colour lines, session data, Add to New Group, Pin Group | `lb/browser/ui/tabs/pinned_group_tracker.*`, `lb/browser/ui/views/sidebar/pinned_group_layout.*`, `patches/lb/pinned-groups.patch` |
| The page as an inset card with rounded corners | `lb/browser/ui/views/frame/contents_card.h`, `patches/lb/contents-card.patch` |
| Command bar | `lb/browser/ui/views/command_bar/`, `patches/lb/command-hooks.patch` |
| Spaces, saved tabs | `lb/browser/ui/views/sidebar/sidebar_controller.*`, `lb/browser/spaces/` |

Upstream's vertical tab strip already provides collapse and expand, expand on hover, resizing, tab
groups, split views, drag and drop, keyboard focus and a two-finger swipe controller. We add views
around it instead of forking it: the header goes in at index 0 of the strip's flex layout, the
footer at the end, and the section headings in slots of the tab list's vertical layout: "Pinned"
at its top, and "Tabs" under Chromium's own pinned/unpinned separator, which shows always. Each
heading's height comes from the width it is given, so in the collapsed strip "Pinned" takes none
and "Tabs" is a gap under the separator.
Chromium's new-tab button is hidden; its bottom container stays, because it is what fills the
space between the tabs and the footer. The header, footer and headings switch to their compact,
icons-only form (`lb::IsSidebarCompact`) while the strip is collapsed and not expanded on hover;
an expanded strip dragged narrow keeps the full form, as its tabs do.

**Hidden sidebar.** Hiding the sidebar is Chromium's collapse, but where Chromium keeps a column
of icons beside the page, ours takes only an edge band (`patches/lb/hidden-sidebar-ui.patch`). The
tabbed layout asks `lb::LayOutSidebar` (`lb/browser/tabs/sidebar_width.h`) for the strip's widths:
the page's inset follows Chromium's collapse animation down to `kHiddenSidebarEdgeWidth` (8 px,
the page card's margin on its right and below it), so the window's background shows there as a
border where the pointer goes, and a collapsed strip is that band, whose layer has opacity 0, so
it is not drawn but still takes the pointer. The band and the slid-in strip run the window's full
height (`SidebarWidths::full_height`: the strip's top is the window's, not Chromium's
`top_offset` below the toolbar). Chromium lays a collapsed strip's top buttons out as a column;
slid in, `lb::SlidInTopRow` has the top container lay them out as the shown sidebar's one row,
right of the window's buttons. The pointer up to `kSidebarOutsideReach` (60 pt) left of the
window, within its height, counts as hovering the strip (`lb::InSidebarOutsideZone`, read live
from the cursor in `VerticalTabStripRegionView::LbPointerNearEdge`). The window gets no pointer
events out there, so `lb::SidebarEdgeWatcher` (macOS: a global `NSEvent` monitor for pointer
moves, which only observes and needs no Accessibility permission; Linux under X11: XInput2's raw
pointer moves on an X connection of its own, as Chromium's `XUserInputMonitor` has; Wayland gives
none, so there only the margin counts) has the strip re-check on each move; Chromium's own rule then slides it in once the pointer slows
down, only in the active window (no row has any width inside it). Chromium's expand on hover
then slides it in over the page, to the user's width instead of Chromium's default; showing the
sidebar while it is slid in keeps the strip at that width while the page's inset grows. Expand on
hover is always on (`patches/lb/always-slide-in.patch`; `always-slide-in-ui.patch` takes its
toggle out of the toggle's right-click menu, the window's menu and Settings), so a hidden sidebar
never stays Chromium's column of icons. The resize area follows `lb::SidebarResizeAreaFor`: it also shows, full width, while the
strip is slid in, including after a resize (setting the width notifies a collapse change). Whether
a drag of the edge resizes a slid-in sidebar is decided once, when it starts
(`lb::ResizesSlidInSidebar`); such a drag starts from the sidebar's width, holds a keep-expanded
lock, never uncollapses the strip, and on letting go saves the width as the sidebar's
(`lb::SlidInSidebarWidth`, never narrower than Chromium's minimum); if the sidebar is shown
meanwhile, the drag ends there. So the compact form and the collapsed strip's icon tiles only show
for an instant while the strip animates. Chromium still calls a
slid-in strip collapsed, so where it decides by that, the width decides instead: pinned tabs are
rows (`lb::PinnedTabsAsList`, `patches/lb/slid-in-pinned-list-ui.patch`) and a split view's two
tabs share a row (`lb::SplitTabsSideBySide`, `patches/lb/slid-in-split-row-ui.patch`, which the
hover card's anchor and a link drop's arrow follow too), as on the shown sidebar; and a pinned
split view is two tabs, not one outlined tile (`lb::SplitTabsAsOneTile`,
`patches/lb/pinned-split-two-tabs-ui.patch`).

**Load progress line.** `lb::AddLoadProgressLine` (`lb/browser/ui/views/frame/load_progress_line.*`,
hooked into `ToolbarView::Init` by `patches/lb/load-progress-ui.patch`) adds a line to the
toolbar's parent, the top container, along the toolbar's bottom edge and as wide as the page card
(`multi_contents_view`). With the toolbar in the sidebar, `lb::MoveLoadProgressLine` moves it into
the BrowserView, in the card's top margin right above the card, or along the card's top edge in
fullscreen, where the card has no margin. The toolbar starts right of the window's buttons while the sidebar is
hidden, so the line can't live in it, and it isn't drawn over the page, which on macOS could cover
it; the slid-in sidebar covers it. It follows the active tab's `ShouldShowLoadingUI()` and
`GetLoadProgress()` through `lb::LoadProgress` (`lb/browser/tabs/load_progress.h` in `//lb:engine`,
over lb-core's `load_progress.rs`, which Android shares; unit tested in both):
it never shrinks during a load, a new load starts over, and a finished one fills and fades. Its
colour is the theme's primary colour, which the window's space tint sets.

**Tab names and pinned links.** A tab's name and a pinned tab's link (`lb::TabCustom`, rules in
`lb/browser/tabs/tab_names.h`) are kept by the tab, in a map by its `TabHandle`
(`lb/browser/ui/tabs/tab_custom_data.h`), not with its page: a sleeping tab is discarded, which on
desktop gives it a new WebContents. `patches/lb/tab-names.patch` hooks them in: `TabData` takes the
row's title from `lb::TabRowTitle` (a pinned tab asleep away from its link shows its link's title, `TabCustom::pinned_title`,
taken from the page whenever the tab is on its link, `lb::TakePinnedTitle`; no "Loading…" title
for a tab with a title of its own); `TabMenuModel` gets the
items of `lb::TabNameMenuItems` after Pin/Unpin, with command ids from 900 (below the menu's
submenu ranges; `tabs::TabContextMenuCommand` gets a fixed underlying type so they are valid
values), which `TabStripModel` hands to `lb::IsTabNameCommandEnabled` and
`lb::ExecuteTabNameCommand`; a menu counts the right-clicked tab's split view, always selected
whole, as one tab (`lb::TabMenuTargets`); the session saves them as tab extra data `lb_tab`, also
in its rebuilt file and in tab restore's records, and `lb::OnTabRestored` brings them back. A tab
that gets a new page writes them to the session again, as the session knows the new page as a new
tab. `patches/lb/tab-names-ui.patch` gives the row's accessible name the same title. A rename
notifies `TabUIHelper` as a page's new title does, so the row redraws. Rename Tab… and Edit Link…
open the command bar in `kRenameTab` or `kEditPinnedUrl` for that tab
(`SidebarController::ShowCommandBarForTab`); a typed link is read as the bar reads an address. A
tab's link settles (`lb::SettleTabLink`) when it is pinned or unpinned and whenever it changes
(`SidebarController::OnTabPinnedStateChanged` and `OnTabChangedAt`): a pinned tab without one takes
the page it has committed unless that is blank, and an unpinned tab has none. A tab drag pins and
unpins tabs as they cross the "Tabs" heading, so during one links wait, and settle when it ends
(`lb::OnTabDragEnded`). The space's saved tabs carry both too (`SavedTab::custom`,
written and read by the same `lb::WriteTabCustom` and `lb::ReadTabCustom` as the session's data).

**New Tab Group** runs `IDC_CREATE_NEW_TAB_GROUP` through `SidebarController::NewTabGroup()`, which
remembers the blank tab the group starts with. When another tab joins that group the controller
closes the placeholder, but not while a tab drag is under way (a dragged tab passes through groups).
Clicking the placeholder opens the command bar in `kOpenHere` mode, so the chosen page opens in the
placeholder, inside its group; like the little window's bar it offers only pages, no open tabs or
commands (lb-core's `offers_result`): `patches/lb/tab-click-hook.patch` reports every tab row click to
`lb::OnTabClicked`, also on the tab already active, which sends no tab strip notification.
Placeholders work in private windows too.

**Group colour and closing.** A group the user or an extension makes gets its colour in
`SidebarController::OnTabGroupAdded`, which Chromium sends only for brand-new groups: the window's
space hue, mapped to the nearest Chromium group colour by `TabGroupColorForHue` in the model.
Restored groups and groups moved between windows keep their own colour. Chromium keeps every group
as a saved group (`TabGroupSyncService`); Little Browser shows none of them. The group menu is
Chromium's editor bubble built as if saved groups were off (`patches/lb/one-group-close.patch`), so
it has one close item, labelled Delete group (it is Chromium's Close group), and no separate Delete
group; the app menu has no Tab groups submenu (`patches/lb/no-app-menu-tab-groups.patch`). That
close item is the one way a group ends that Chromium
keeps as a closed saved group, so `SidebarController::OnTabGroupWillBeRemoved` deletes that group's
saved copy; groups that end otherwise (last tab closed, ungrouped) are deleted by Chromium, and
groups closed with their window stay with their space. `lb::RegisterDesktopProfilePrefs` turns off
Chromium's "delete this saved group?" questions (the `kTabGroupsDeletionSkipDialogOn*` prefs).

**No reopening.** Reopen Closed Tab (File menu and the window's right-click menu), Cmd+Shift+T, and
the recently closed lists in the History menu, the app menu's History submenu and Tab Search are
removed (`patches/lb/no-reopen-closed.patch`).

**Auto-archive.** `SidebarController::ArchiveUnusedTabs` runs every 10 minutes and on each space
switch. It first archives the spaces no window shows or keeps parked, from their saved tabs
(`ArchiveSavedTabs`, `spaces/archive_store.h`: a tab with no known last use is stamped with now
and kept); a parked space waits until it is shown. Then, unless the window's space is shown in a
second window too, it gathers the window's today tabs with `WebContents::GetLastActiveTime()`,
counting the active tab, its split partner and audible tabs as in use, asks lb-core which go
(`TodayTabsToArchive`, a group only whole), adds them to the `lb.archive` Local State list and
closes them without history. Saved tabs carry their last use (`"used"`), and restoring a tab or a
session passes it back to `AddRestoredTab`, so a restart doesn't make old tabs look fresh.
`RestoreArchived` switches to the archived tab's space if this profile has it, reopens the tabs
(a group as the group) stamped as used now, and removes them from the archive. The list is
`views/archive/archived_tabs_dialog.*`, a browser-modal dialog that follows `lb.archive`; the
first-run question is in the same file, asked once per browser (`lb.auto_archive_asked`) between
the search engine and password manager questions. `--lb-sidebar-demo=archive` checks archiving,
the list and restoring a group.

The footer's "+" menu runs Chromium's own commands: `IDC_NEW_TAB` (the command bar),
`chrome::NewSplitTab` and `IDC_CREATE_NEW_TAB_GROUP`. The tabs scroll as a whole
(`patches/lb/sidebar-one-scroll-ui.patch`): `VerticalTabStripRegionView::AddTabStripView` puts one
`views::ScrollView` around Chromium's whole `TabStripView` (the headings, pinned tabs, today's tabs);
with no height limit Chromium's vertical layout makes each list as tall as it needs, and the lists'
own scroll views (`LbListScrollView`) pass the wheel, the trackpad and gestures on to it. It has the
strip's own scroll bar (`VerticalTabStripScrollBar`) and viewport margins clear of its overflow fade,
and takes over the strip's layer. Chromium's hooks that look for the scroll view around a tab use
the outermost one (`GetOutermostScrollView` in `tab_strip_utils`): drags clamp to it, within their
own list, and scroll it near its edges, with the dragged views laid out at their clamped bounds
(`DraggedTabsContainer::GetDraggingViewsBoundsClamped`); its scrolling is synchronized during a
drag, hides the hover card and closes a group's editor bubble; a touch swipe scrolls it. Showing a
tab scrolls its row into sight in it from its own post-layout callback. A tab dropped onto another tab's middle
after a hold makes a split view (`patches/lb/tab-drop-split-ui.patch`, in Chromium's
`DraggedTabsContainer`, with its rules in `lb/browser/tabs/tab_drop_split.*`). In a column of rows
(`DragAxes::kVerticalOnly`; a horizontal strip only reorders), `lb::TabDropZoneFor` says whether the
dragged tab's middle is over another tab's middle (split), its near edge (stay on the side it came
from, `TabDropWaitPlacementFor`: after that tab from below, before it from above, which puts a tab
into a group's end), still over its own place, the gap the rows around it leave, where every drag
starts (it doesn't move: Chromium would reorder as soon as the dragged row's edge passes the next
row's middle, before the drag reaches it; `OwnPlaceHeadsFor` picks the row it heads for), or
elsewhere (Chromium's reorder). Rows are where the
drag's layout puts them (`GetLayoutForDrag`), as Chromium's own reorder takes them; the side the
dragged tab comes from is the half of the row its middle entered through (`EnteredRowFromBelow`), since Chromium lays a
dragged tab's own row out at the top of its list and a drag into a group changes the tab strip's
order first.
`lb::TabDropSplitHold` times the hold over a middle: after `kTabDropSplitHold` that row lights up (a
layer above it, sized to the row), and a drop then calls `TabStripModel::AddToNewSplit`, reversed
when the dragged tab came first (`TabDropSplitNeedsReverse`, since a split orders its tabs as the
tab strip does) so the tab dropped onto is on the left, and shows the dropped tab. The end of a drag,
dropped or cancelled, lets the hold go. New split view is offered only while the
active tab shows a page and isn't split already.

**Pinned tabs as a list.** Upstream draws pinned tabs as outlined icon tiles in a flow layout. With
`patches/lb/pinned-list.patch` an expanded strip draws them as rows, one per line with icon and
title, like the other tabs, and a close button; only the collapsed strip keeps icon tiles. A
pinned split view in the list is drawn as a today one, two tabs a small gap apart, not as Chromium's
one outlined tile holding both, which it stays among the tiles (`lb::SplitTabsAsOneTile`,
`patches/lb/pinned-split-two-tabs-ui.patch`, in `SplitTabView` and `TabView`).

**Pinned groups.** Chromium's tab model can't group pinned tabs (its pinned collection holds only
tabs and split views), so a group among the pinned tabs (ux.md §6.1) is ours, over Chromium's pinned
tabs: to Chromium and extensions they stay pinned tabs in no group, so everything pinned tabs do
(sleeping, restoring, the collapsed strip's icon tiles, tabs on top) keeps working.
`PinnedGroupTracker`, one per window and owned by `SidebarController`, keeps each group's name,
colour and collapsed state and which tabs are in it, also while their space is parked; another
window that takes a parked space takes its tabs' groups too, and a tab that goes to another window
leaves its group. After every tab strip change, and after a pin or unpin that leaves the tab where
it is (`OnTabPinnedStateChanged`), the tracker keeps each group one unbroken run: a tab that moved
or was inserted takes the group of where it landed, judged by neighbours that didn't move with it
(`lb::GroupAfterMove`: between two tabs of a group it joins, next to its own group it stays,
elsewhere it leaves), then `lb::NormalizePinnedGroups` repairs the rest. It moves tabs as units, a
split view whole (`MoveSplitTo`), so no move takes a split apart. In the expanded vertical strip
`patches/lb/pinned-groups.patch` has `PinnedTabContainerView` ask `lb::PinnedGroupLayout` (a
property of the container) for each child's row: a header view above a group's first tab, an indent
for its tabs, hidden tabs in a collapsed group (all but the active one, `lb::PinnedRows`), and a
colour line in the indent, where tab rows, which have their own layers, can't paint over it. The
layout reads a child's tabs from its nodes, never from the tab collection, which Chromium may be
changing as it lays the container out. Header views are added outside layouts, one per group, and
removed when the group goes; each looks like Chromium's vertical group header (a pill in the group's
strip colour, paler in an inactive window, with the name, the count while collapsed and the chevron
in its most readable colour). A header's click collapses and expands, a double click renames inline,
and its menu (`lb::PinnedGroupMenu`) has Rename, Colour, Unpin Group (the tabs become a Chromium
group with the same name, colour and collapsed state, expanded when it holds the shown tab), Ungroup
and Close: `lb::DecidePinnedGroupClose` picks the awake tabs, which `lb::SleepPinnedTabs` puts to
sleep together (a split comes apart as its tab sleeps, and none of the group is shown instead of
another), or Remove once they all sleep. A tab in a collapsed pinned group counts as collapsed for
Chromium too (`TabStripModel::IsTabCollapsed`), so Ctrl+Tab and the choice of the next tab skip
it. The same patch makes the tab menu's Add to New Group and Tab > Group Tab make a pinned group of
pinned tabs where pinned groups show (`lb::AddToNewPinnedGroup`, placed by
`lb::NewPinnedGroupPosition`, its name being edited; `lb::TogglePinnedGroup` also takes tabs out),
and adds Pin Group to a today group's menu. Each member's group is written to Chromium's session as
tab extra data (`lb_pinned_group`, also when Chromium rebuilds the session file and in tab restore's
record of a closed tab or window), and `lb::OnTabRestored`, called from `chrome::AddRestoredTab`,
gives a restored tab its group back; saved space tabs carry it in the same `group` record today
groups use, on pinned tabs. During a drag the pinned container tells `PinnedGroupLayout` where each
dragged row is drawn (a transform moves it, not its bounds) and where its place is, and the row
joins or leaves a group as `lb::DraggedTabInPinnedGroup` decides, with Chromium's thresholds for
today groups and its own place counted in its group, while the drag lasts; tabs that are all of
their group's tabs keep it, as `lb::GroupAfterMove` does when they are dropped. While a drag runs the
tracker remembers each tab's group before its first change, and a cancelled drag (Esc) gives those
back once Chromium has put the tabs back (`lb::OnTabDragEnded`, from
`TabDragController::EndDragImpl`). Dragging a pinned group's header is our own drag. The pinned area
clips what is drawn outside it, so an image of the group, its header and tabs painted as Chromium
paints drag images, follows the pointer in a small window of its own over the browser window while
the group's tabs fold away under the header; a line, in a small window of its own too, shows where
it would land. Every tab counts for that place, one hidden in a collapsed group at its group's
header, so a drop never lands inside a group (`lb::GroupDropIndex`, `lb::GroupDropLineY`). On
release `lb::DecideGroupDrop` says what happens: above the middle of "Tabs" the group moves
among the pinned tabs, below it it becomes a today group among the today tabs. A drag of today
groups dropped above that middle pins them, any other dragged tabs with them
(`lb::OnTabGroupDropped`).

**Sleeping pinned tabs.** Every tab close passes through `lb::SleepInsteadOfClose`
(`lb/browser/ui/tabs/pinned_tab_sleep.*`, hooked into `TabStripModel::CloseTabs` by
`patches/lb/pinned-tab-sleep.patch`). A pinned tab the user closes is kept, and goes to sleep right
after the close returns, together with the pinned tabs closed with it (`lb::SleepQueue`).

A page with a beforeunload handler that the user has typed into (`PageNode::HadUserEdits`, the check
Chromium's memory saver makes before a discard) may hold unsaved input, so it is asked first, as
Chromium asks before it closes a tab (`TabStripModelDelegate::RunUnloadListenerBeforeClosing`);
other pages aren't. The answer comes to `UnloadController::BeforeUnloadFired`, where
`lb::SleepOnceAsked` takes it: the tab may sleep if the page may be left, which includes the many
pages that have a handler and never ask, and stays as it was if the user stays, so its next close
asks again. Unpinned before it sleeps, or closed by something else (sync, an extension), it closes
for good, but not before a page that is being asked is left. Pages are asked one at a time, over all
closes, and none while Chromium asks one of a tab it closes: an open question holds up every page of
its renderer, and Chromium takes a page that hasn't answered within half a second for one that may
be left. That would go for the page of the open question too, so it is asked only once, unless its
tab gets another page or the user closes the tab again. A page paused in the developer tools answers
only when it runs on, and the others wait for it. The tabs of a close sleep once it has no page left
to ask.

As they sleep, another tab is shown if one of them is (the one focused last, preferring tabs outside
collapsed groups and awake tabs and leaving out tabs on their way to sleep, or a new tab;
`lb::ChooseTabToShow`; a collapsed pinned group counts as a collapsed group), a split view one is in
comes apart, and each page is unloaded with Chromium's own discard
(`TabLifecycleUnitExternal::DiscardTab`, the call `chrome.tabs.discard` makes, which has no
eligibility policy), marked `NeedsReload()` so it loads again whenever it is shown. A tab closed
while it showed another page than its link gets `TabCustom::wakes_at_link` (`lb::AfterPinnedSleep`),
kept with its name and link in the session and the space's saved tabs; when its window next shows
it, `SidebarController::OnTabStripModelChanged` posts `lb::OnTabShownForNames` (not inside the
notification: it changes the tab's data and starts a load), which loads the link if the tab is still
shown (`lb::OnTabShown`). Chromium may already have started reloading the old page as the tab was
shown; the link's load replaces it. A restored tab that is already shown no longer wakes at its link
(`lb::RestoredTabCustom`). A tab muted on its own stays muted. The patch also makes a discard clear
the old page's media, capture and device alerts, which Chromium otherwise keeps, since its own
policy never discards such tabs; a tab replaced in a split view closes with `CLOSE_NONE`, so it
doesn't sleep.

What a close does to a tab is lb-core's rule (`decide_pinned_close` in `core/lb-core/src/tabs.rs`),
which `lb::DecidePinnedClose` (`lb/browser/tabs/pinned_close.h`) calls.

Closing a pinned tab that is already asleep removes it, as do closes without a user gesture, closing
the window, and closing a pinned tab in a split view (Chromium takes it out of the split); not while
it is on its way to sleep, nor within a double click's time of it falling asleep. A pinned tab
counts as asleep when it is discarded or not loaded yet (as after a restart or a space switch). A
restored session loads only the shown tab
(`patches/lb/no-restore-background-load.patch`); Chromium would load up to 20 restored tabs in
the background, pinned tabs first, waking every sleeping pinned tab at start. It also adds the
selected tab to a restored window first (`patches/lb/restore-selected-first.patch`,
`lb::TabRestoreOrder`, unit tested): the first tab added to an empty window becomes active for a
moment, and on macOS that shows and loads it, so the top pinned tab would wake although another
tab is selected. `pinned-tab-sleep.patch` draws a sleeping pinned tab faded (`TabIcon` and the
title) with "−" instead of "✕" on its close button; the second click of a double click on "✕",
which lands on that "−", is ignored. Chromium's "press ⌘W again to close a pinned tab" toast is
skipped: `lb::HandleCommand` closes the selected pinned tabs itself.

**Dragging** is Chromium's own, with two changes. `patches/lb/drag-pins.patch` lets a tab cross
between the pinned and the today area the way it crosses into a group. The pointer picks the area
(above the middle of the "Tabs" heading is pinned), and entering the other area pins or unpins the
dragged tabs, split views whole; the drag then places them as within any area. Pinned tabs, a list
here, are dragged up and down only (`pinned-list.patch`). A drag that includes a tab group stays
among the today tabs, since Chromium's model has no pinned groups; dropped above the middle of
"Tabs", the group then becomes a pinned group where it was dropped (`lb::OnTabGroupDropped`,
from `TabDragController::EndDragImpl` in `pinned-groups.patch`). While it is held there, a line
shows that place (`lb::OnTabGroupDragged`, from `TabDragController::ContinueDragging`). Upstream
rebuilds a tab's view when its pin state changes, which would free the views the drag holds, so a
dragged tab keeps its view for as long as the drag holds it (`TabDragHandler::LbHoldsDraggedView`),
also while Esc reverts it to its original pin state. `patches/lb/no-tab-detach.patch`
makes a dragged tab never detach into a new window.

**Toolbar in the sidebar.** In a normal window with vertical tabs, Chromium's whole `ToolbarView`
moves into the strip, at the top of its content area (`lb::PlaceToolbar`,
`lb/browser/ui/views/sidebar/sidebar_toolbar.*`; the rule is `lb::ToolbarPlaceFor` in
`lb/browser/tabs/toolbar_place.h`, unit tested). Moving the view itself keeps every pointer to it
valid: bubbles anchored to its buttons, the app menu, the extensions container, the omnibox. It is
moved when the sidebar is built, whenever the strip's mode changes (tabs on top) and when the
strip's collapse state changes (`lb::UpdateSidebarWindowButtons`), never during a layout; little
windows and tabs on top keep it in the top container, where Chromium lays it out.
`patches/lb/sidebar-toolbar-ui.patch` hooks it in: `ToolbarView` keeps its FlexLayout for the
buttons, takes the location bar out of it (a flexible spacer keeps the trailing buttons at the end)
and lays the location bar out on its own row under them (`lb::LayOutSidebarAddressRow`), with its
background hidden so the sidebar's colour shows. The extensions container moves into the location
bar (and the divider after it hides), which lays it out at its end with its trailing icons
(`lb::AddressExtensionsOf`, `patches/lb/address-extensions-ui.patch`); it goes back to the row when
the toolbar leaves the sidebar. Every extension's icon is pinned: Chromium pins new ones by
default, and the controller pins those installed earlier once per profile
(`lb::ExtensionIconsToPin`, `lb.extension_icons_pinned`). The address shows a web page's domain
only (`patches/lb/address-domain-only.patch`: the location bar model trims after the host, and our
pref defaults turn off "Always show full URLs", which ungoogled-chromium turns on), and has no
Install icon (`patches/lb/no-install-icon.patch`). Its row of buttons is the window's title row, as in
Arc: the strip's own top row lends it the sidebar toggle (first) and Tab Search (after the spacer),
the same views, so the Tab Search bubble still hangs from its button, and the top row lays out
empty until they go back (tabs on top). The buttons start after the window buttons
(`lb::ToolbarLeadingInset`, unit tested; in fullscreen at the row's edge, measured again on
entering and leaving it), the macOS title bar is as high as the row of buttons, not
the whole toolbar, so the window buttons sit centred on it (`BrowserView::GetFrameElementInfo`),
and a press on the row that isn't on a button drags the window (`lb::IsSidebarToolbarCaption`,
asked by the strip's hit test); so does a press in the margin above the page, right across the
window (`lb::IsAboveContentsCard`, asked by `BrowserView::NonClientHitTest`,
`window-drag-above-page-ui.patch`). The sidebar opens at, and narrows to, 312 px
(`sidebar-max-width.patch`), just room for the row. Chromium's profile button is hidden in every
window (`lb::PlaceToolbar`): spaces are in the ⋮ menu's Spaces submenu, profiles in Settings, and Cmd+Shift+M
(`IDC_SHOW_AVATAR_MENU`) opens the ⋮ menu (`lb::HandleCommand`). The tabbed layout leaves the toolbar out of the
page's minimum width, insets the card on top too (`lb::ContentsCardBounds`) and still gives the
strip the window buttons' size. A click on the address (`lb::AddressClick`, a pre-target handler on
the location bar that takes only clicks on the field) opens the command bar in edit-address mode.
The find bar opens at the page's top right, not under the address (`ToolbarView::GetFindBarBoundingBox`
is empty in the sidebar, so `BrowserView::GetFindBarBoundingBox` uses the page's bounds), and stays
off the sidebar unless the page is narrower than the bar, which then keeps its width
(`lb::FindBarBox`). With the
sidebar hidden and not slid in, the window's buttons are hidden
(`lb::UpdateSidebarWindowButtons`, `lb::WindowButtonsShown`; in fullscreen they are macOS's, in
the title bar it reveals at the top of the screen, and always show), and a slid-in sidebar stays out while
a bubble anchored in it or a menu is open (`lb::KeepsSidebarOutForPopup`, rechecked every 250 ms
until it closes).

On Linux the window's buttons are Chromium's own, drawn in its frame (`OpaqueBrowserFrameView`),
at the corners its button layout gives them. Leading ones are in the title row as macOS's are (the
same `lb::ToolbarLeadingInset`). Trailing ones end where the sidebar's toolbar does: the sidebar
sets the row's end on the frame view (`lb::kTitleRowButtonsEndKey`, `lb::TitleRowButtonsEnd`,
from `sidebar_toolbar_linux.cc` after each toolbar layout, cleared when the toolbar leaves the
sidebar), `patches/lb/linux-window-buttons-ui.patch` lays them out there and stops reporting the
window's corner as theirs, and the toolbar's row ends before them (`lb::SidebarToolbarTrailingInset`).
Hiding them is a frame property too (`lb::kWindowButtonsHiddenKey`), which the frame's layout
obeys.

Rebase risk is concentrated in `browser_view_tabbed_layout_impl.cc`, which changes often because
vertical tabs are new upstream. The page-card patch there stays a few lines; all logic is in `lb/`.

## Command bar

Cmd+T, the new-tab buttons and Cmd+L open the command bar. It lists open tabs
across spaces, commands, bookmarks (the best six, from `BookmarkModel`, with their folder; a page
listed as a bookmark isn't listed again from history), archived tabs, history and the address
or search entry;
the ranking boosts per kind are in `command_matching.*`. It has a
rename-space mode. Two hooks in `patches/lb/command-hooks.patch` route into it: the command
controller's entry point (keyboard and menus) and the `kActionNewTab` action in
`browser_actions.cc`, because Chromium runs some commands through its actions framework, which
bypasses `HandleCommandWithDisposition`. Both work with tabs on top too.

Shortcuts: Ctrl+1…9 and Ctrl+Option+←/→ switch spaces
(view accelerators, since plain Ctrl+arrows belong to macOS; on Linux with Shift as well,
`lb::SpaceNumberModifiers`, since Chromium takes Ctrl+1…9 and Alt+1…9 for tabs there and desktops
take Ctrl+Alt+arrows for workspaces). The command bar's shortcut labels are macOS's glyphs there,
and on Linux the window's own accelerator for each command. macOS gives a key only to the window in
front, so each window that takes the keyboard registers the space keys itself
(`lb::RegisterSpaceKeys`, the keys in `space_keys.*`): the sidebar's header, a little window's
controls and a Peek, whose page doesn't get them first, as a tab's doesn't. They work whenever that
window is on screen, also while the header or the controls aren't (tabs on top, fullscreen, a narrow
little window; `lb::CanTakeSpaceKeys`). `lb::HandleSpaceKey` switches the window's space or, from a
little window, what `lb::PlanSpaceKey` says: the space of the window its button names, the profile's
most recent one, which comes back behind the little window if another profile's window took its
place; a space of another profile comes to the front in its own window. The Spaces menu does the same
with a little window in front. A two-finger sideways swipe on the sidebar switches space, once per
gesture and without wrap-around.

## Spaces

- **Model.** Spaces are browser-wide and live in Local State (`lb.spaces`); each names its
  profile. Each profile remembers its last active
  space (`lb.active_space`).
- **Tint.** A space's colour tints each window on its own (`BrowserWidget::SetUserColorOverride`),
  so two windows of one profile can show different spaces.
- **Animation.** The sidebar contents slide and fade on a space switch (180 ms).
- **Hidden sidebar.** Nothing shows; slid in over the page it has its full form.
- **Editing.** Right-click a space → Rename…, Icon, Colour, Delete; the same actions are
  commands. The new-space dialog (`new_space_dialog.*`) asks for name, profile (existing or new),
  colour and icon.
- **Switching inside a profile** detaches the current space's tabs, keeping them alive but frozen
  (`SetPageFrozen`), and inserts the target space's tabs. Groups and split views move whole, via
  `DetachTabsAndCollectionsForInsertion` and re-insertion the way Chromium moves tabs between
  windows, so they keep their identity, title, colour and collapsed state. Chromium code assumes a
  tab always has a window, so detached tabs need guards (`patches/lb/tab-metrics-detached-guard.patch`).
- **Moving a tab to a space.** The tab menu's Move Tab to Space ▸ (`patches/lb/move-to-space.patch`
  over `TabMenuModel`, `lb/browser/ui/tabs/move_to_space_menu.*`, its command ids from 3000, the
  space names without mnemonics) lists `lb::SpacesToMoveTo`, every other space, and calls
  `SidebarController::MoveTabsToSpace`: the tabs leave their split views, tab groups and pinned
  groups, then (`lb::MoveDestinationFor`) move alive into the window showing that space
  (`DetachTabAtForInsertion`, pinned ones after its pinned tabs), else join its parked tabs, frozen:
  in the window that holds them, or in this one, which first parks the space's saved tabs there
  (unloaded), as a switch to it and back would. They are also written into its saved tabs
  (`AddSpaceTabs`, through lb-core's `merge_order`), and the session is rebuilt, so a restart keeps
  them there. Nothing closes, so a page that asks before it is left can't keep a copy behind.
  Then `GoToTab` opens the space on the first tab moved: the window showing it comes up, or this
  window switches to it. Another profile's space can't take a live page
  (`SidebarController::MoveTabsToOtherProfile`): the tabs go from here at once, with no
  leave-page question that could keep a copy here too, and open there from their addresses: in
  the window of that profile that shows or holds the space (switched to it first) and shown
  there, else in its saved tabs as the one it opens on (`lb::MoveIntoSpaceTabs`, the rule
  Android's Move to Space writes with too), and `SwitchTo` brings that profile's window up on it
  or opens one. A window that opens on it with the profile's last session (below) replaces what
  it opened from the saved tabs, so it is given the moved tabs again (`AddTabsMovedIn`).
  Menus name another profile's space with its profile (`lb::SpaceMenuLabel`).
- **Send to device** (ux.md §15). The tab menu's "Send to ‹device›" items (`tab_custom_data.cc`,
  command ids from 950, through the same hooks as Rename Tab…) and the command bar's commands of the
  same name list `lb::SendTargets()` and call `lb::SendTabToDevice`, for a web page. A page another
  device sent comes to `SidebarController::SentTabsHooks` (`sidebar_shared_space.cc`): unless the
  tab with its sync id is here and shows that page already (`SentPageHasItsTab`), it is added asleep
  at the end of its space (`AddImportedTabs`), and the last used window shows the notice with the
  sender's name (`lb::ShowNotice` in `peek.cc`, the "Opened in a new tab" notice with other words),
  whose click brings up the tab it opened in, or the sender's once that tab took it over
  (`SentNoticeTabs`, `ShowTabWithSyncId`).
- **Shared spaces** (ux.md §5). A window opened from another window of its profile opens on that
  window's space (lb-core's `choose_space_for_window` takes the space of the window used last,
  outside session restore), and `SwitchTo` a space another window of the profile shows shares it
  too. Windows that show the same space keep the same tabs (`sidebar_shared_space.cc`, its rules in
  `lb/browser/tabs/tab_mirror.*`): every tab but a new tab that has shown no page yet, pinned and
  today tabs, with their names and links, pinned groups, tab groups and split views. Each window
  has its own Chromium tab for each, and the tabs that stand for one share a mirror id; a window's
  tab groups and split views have Chromium ids of their own, so the windows share a key for each.
  After any change to a window's tab strip, a tab's data, its pinned groups, a group or a split
  view, it compares its tabs with what the windows sharing the space last agreed on (`DiffMirror`)
  and sends what it did: tabs added (after which tab), removed and moved, pinned or unpinned,
  names and links, groups, split views. The other windows make that change to their own tabs
  (`ApplyMirrorChange`), so changes two windows made before either saw the other's both stay (a tab
  drag holds a window's change back until it ends), and a window that is merely behind undoes
  nothing; then they close, add, pin and move tabs (`PlanMirror`), group them (a tab group of their
  own for each key, `AddToNewGroup`, with the same name, colour and collapsed state), split them
  (`RestoreSplit`), and take the names and links (`SetTabCustom`) and pinned groups
  (`PinnedGroupTracker::Mirror`, which then keeps each group unbroken). Split views come apart
  first when tabs move or pin, as a split view's tabs move together. Changes made to apply a change
  send nothing, and a closing window's leaving tabs aren't removals. A tab dragged in from another
  window showing the space gets a mirror id of its own (`NoteMirrorInserted`), so it is a new tab
  there and the window it left gives up the old one. A new tab elsewhere is added as a sleeping
  copy, with the original's history and mute, which doesn't load by itself and is never taken for
  an unused new tab; a copy follows the original's page (a new copy when it goes to another page,
  its title in place when only that changes), so its row shows what it shows. A tab's page is open
  in one window at a time: the controller keeps which tabs hold only a sleeping copy (Chromium
  forgets that a tab slept as soon as it loads it again), and when a window shows one (both of a
  split view's), the page moves over (`TabStripModel::DiscardWebContents` in both windows: the
  window that had it gets a sleeping copy of it, after showing another tab,
  `lb::ShowAnotherTabInstead`), or the copy loads its own page if none is open; a page in use in the
  window in use stays there until the window showing its copy is used (`ShouldPullPage`,
  `RegisterDidBecomeActive`). The tab shown instead is never the split view's other tab, and a
  page whose window still shows it doesn't move. The window receiving a split view's pages shows
  the page that replaces its other half's copy (`patches/lb/split-page-replaced-ui.patch`:
  Chromium's views follow a replaced page only for the active tab). The window a split view's page
  left can still report that page's focus, its tab now in the other window's split view; Chromium
  would make the focused half of a split view the active tab and look that split view up in its
  own tab strip, so such a focus changes nothing (`lb::ActivatesOnSplitFocus`,
  `patches/lb/shared-space-split-focus-ui.patch`). A tab that Chromium put to sleep and that got
  a page this way sleeps again with an unloaded copy of its own (Chromium still counts it as discarded). A window leaving
  the space hands the pages its outgoing tabs have open to another window's copies and closes them
  (the other windows have them all, so nothing is parked); a window closing does the same just
  before it closes its tabs (`patches/lb/shared-space-close.patch`, `lb::OnWindowWillCloseTabs`),
  except when the app quits. A tab moved to another space with Move Tab to Space that holds only a
  copy takes its page along first. A window coming to a shared space takes its own parked tabs, its
  tabs stand for the others' by link (`MatchTabsByLink`, as after a restart, where both come back
  with their own copies), and those that stand for none (a link opened in a new window, Move Tab to
  New Window) join the shared tabs; with one other window, what they agreed on is what that window
  shows. Any window of a shared space saves it whole; a window closing while others share its space
  leaves saving to them, and when all of them close (quitting) the first one saves it. The command
  bar lists a space's tabs once and goes to a tab in the window that has it; deleting a shared space
  moves its windows to the same other space. Each window's copy of a tab group is saved separately
  in Chromium's saved tab groups. Android has one window per profile, so it has no shared spaces.
- **Switching to a space in another profile** opens or reuses that profile's window at the same
  bounds and hides the current one.
- **After every switch** the controller saves the window's space and calls
  `ResetFromCurrentBrowsers()`; without it Chromium's session file keeps listing detached tabs.
- **Private windows** get one unsaved "Private" space, and open the command bar for a new tab the first time they come to the front (`OpensWithNewTabBar`); a new-tab pick on a blank first tab opens in it (`NewTabOpensInShownTab`, in every window).

## Saving and restoring tabs

- Every space's tabs are saved in Local State (`lb.space_tabs`, space id → list), about a second
  after any tab change and once more when a window starts closing (`WillCloseAllTabs` with
  `closing_all()`). Closing every tab of a window instead leaves its space's list empty. The pref is separate from `lb.spaces`,
  which sidebars observe, so saving doesn't redraw every window.
- Saved records keep each tab's active flag, tab group (including its saved-group id) and split
  view. `AddSavedTabs` rebuilds groups first, each under its saved id unless a window has a group
  with it, then splits with `RestoreSplit`, keeping layout and ratio. Session restore gives each
  group it restores a new id (crbug.com/40055647); once Chromium's saved tab groups have connected
  them, each takes back the id of the saved group it replaces (`KeepRestoredGroupIds`, paired by
  `PairRestoredGroups`). Sync and the saved tabs know a group by one key (`group_keys.*`): its id,
  or, where a window's group couldn't take the id back, the id it was saved under.
- **What sync changed while no window had a space** (all windows closed, or before session restore)
  is in its saved tabs, and Local State `lb.synced_unshown` says so, with the tabs sync closed. A
  window that session restore brings back with the older session's tabs takes that before it saves
  or reports its own: it closes those tabs, and adds, moves and pins what sync did
  (`SidebarController::ClosedWhileUnshown`, `ShowSyncedTabs`).
- Saved tabs open lazily, as in session restore: `chrome::AddRestoredTab` with one navigation
  entry per tab. Only the space's active tab loads; the others load when first shown. Inactive
  spaces' tabs come back as fresh pages, without back/forward history.
- A window's space is saved as session window extra data (`lb_space`,
  `patches/lb/session-spaces.patch`), and "continue where you left off" is the default
  (`patches/lb/continue-session-default.patch`).
- Restoring into an open window (the crash bubble's Restore, or a profile's first window on macOS)
  goes through `lb::OnRestoringIntoWindow`, which saves that window's space first. If the restored
  tabs belong to the space the window shows, only the untouched copies it loaded from saved tabs
  close, so nothing the user opened is lost. If they belong to a free space, the window's own
  tabs are parked and the window moves there, unless it was opened for a chosen space, in which
  case the restored tabs are parked. A space parked in another window is never taken twice; one
  another window shows is shared again (below), as after a restart of windows that shared it.
- A window reopened through Chromium's tab restore returns to its space through
  `lb::OnWindowRestored`, called from `BrowserLiveTabContext::Create`. The browser itself offers
  no reopening (see "No reopening" above); an extension can, with `chrome.sessions.restore`.
- **Saved tab groups** (Chromium's `TabGroupSyncService`): a group parked with its space is in no
  tab strip, so it is unsaved while parked and saved again when the space returns: Chromium's
  saved-group code expects a connected group to be in a tab strip. A group rebuilt from saved tabs reconnects to its
  saved entry once the service is ready (`TabGroupSaver`) instead of adding a copy on every
  restart.
- With more than one profile Chromium asks "Who's using Little Browser?" at launch. Spaces span
  profiles, so launches restore the spaces instead (`patches/lb/profile-picker-off-at-startup.patch`);
  the picker's "Show on startup" box turns it back on.

## Search engine choice

`search/search_choice_dialog.*` runs once per profile while ungoogled's "No Search" is the
default, and again from the command bar. It offers Brave Search, DuckDuckGo, Ecosia, Google,
Microsoft Bing, Qwant and Startpage, alphabetically, without suggestions; Google uses our own
definition because ungoogled replaced the built-in one. The list and when to ask are lb-core's
(`search_choice.rs`), so every platform offers the same engines; `search/search_engine_choice.*`
in `//lb:engine`, which Android's screen uses too, maps them to Chromium's built-in definitions
and sets the user's pick. After "Not now", a search from the command
bar brings the choice back and runs once an engine is picked.

## Password manager choice

`password/password_manager_choice_dialog.*` runs once per profile, right after the search engine
choice, unless one of the offered password managers is already installed. The list and that rule
are lb-core's (`password_manager.rs`, with each manager's Android app too), which
`//lb:model`'s `browser/password/password_manager_choice.*` calls. Picking one runs Chromium's
`WebstoreInstallWithPrompt`: it fetches the extension's details from the store, shows the install
prompt and installs from the Chrome Web Store.

Browser-modal dialogs don't own their `DialogDelegate` (only allow-listed classes may ask the
widget to), so ours derive from `BrowserModalDialog` (`browser_modal_dialog.*`), which deletes the
dialog when its widget is destroyed.

The first-run questions (the import offer, the search engine, auto-archive, auto-PiP, the lock, the
password manager) each open when the one before closes, and not while the browser is locked. Closing
the window or quitting closes the open one from inside the window's teardown (`~Browser` has already
reset its window), so each question first asks `CanAskFirstRunQuestionIn` (`browser_modal_dialog.*`,
the rule in `//lb:model`'s `browser/first_run/first_run_questions.*`) and opens nothing over a
closing window or while the app quits.

## Import

Behaviour is in [ux.md](ux.md) §13, and the split between lb-core and the shell in
[design.md](design.md) §7.6. Everything is in `browser/importer/` unless named otherwise.

- **Sources.** `import_sources.*` finds the browsers on the computer, each install once with what
  the dialog's second step lists: each Chrome-family browser with its profiles and Arc with its
  spaces (read through lb-core's `arc_sidebar`, a space outside Arc's default profile labelled with
  that profile's name), from lb-core's table of browsers (`Local State` in each data folder);
  Firefox with its profiles and Safari from Chromium's `ImporterList`. The default browser comes
  first. Where browsers keep their data, which one is the default, and their icons are the
  platform's (`import_sources_platform.h`). macOS (`import_sources_mac.cc`): Application Support,
  Launch Services' handler for https, the app's icon by bundle id. Linux
  (`import_sources_linux.cc`): each install lb-core lists (`linux_sources`: the distribution's
  package under `~/.config`, the Flatpak's under `~/.var/app`, Chromium's Snap under `~/snap`,
  named by package when a browser has more than one), the `.desktop` id `xdg-settings` reports, and
  the PNG its `.desktop` file names in the hicolor icon theme, read with the source (lb-core's
  `linux_apps`; `import_app_icon_linux.cc` sizes it).
- **Reading** a Chrome-family profile: `chromium_profile_reader.*` (in `//lb:model`, unit tested)
  on a `MayBlock` single-threaded runner (Chromium's session backend needs one). It copies the
  profile's SQLite files (with any `-wal` and `-journal` files) and its `Sessions` folder into a
  temporary folder and reads only the copies: `sql::Database`, choosing columns and table names
  by what each file has, so older and newer Chromium versions both read; open tabs through
  `sessions::CommandStorageBackend` and `RestoreSessionFromCommands`; extensions from `Preferences`
  and `Secure Preferences`, with names an extension keeps in its `messages.json`. Addresses: only
  local ones (`addresses.record_type` 0 where the table holds Google-account addresses too). Text
  goes to lb-core as valid UTF-8 (`import_text.*`; a cookie whose name or value isn't text stays
  behind, since it must stay byte for byte). Chromium is moving `Sessions` and `Bookmarks` to
  encrypted copies (`Sessions_Encrypted`, `EncryptedBookmarks2`): a browser first saves both at once,
  then only the encrypted one. The plain file is read unless the encrypted copy is more
  than a minute newer or there is no plain one (`PlainCopyIsStale`); then the item is a problem line
  ("this browser keeps them encrypted"). Cookies only when ticked: the source's "‹browser› Safe
  Storage" password comes from the keychain (`import_keychain.mm`, which only reads, never adds an
  item), and `cookie_decryptor.*` opens each value as Chromium's `os_crypt` does on macOS
  (PBKDF2-SHA1 key through BoringSSL, AES-128-CBC). On Linux the password is the Secret Service
  item `{application: <browser's>, xdg:schema: chrome_libsecret_os_crypt_password_v2}`, or on KDE
  KWallet's entry "‹Name› Safe Storage" in its folder "‹Name› Keys" (`lb_core` `kwallet_folder`,
  `kwallet_entry`), as Chromium's key provider picks by desktop (`import_keyring_linux.*` over
  D-Bus, read-only like the keychain reader, unlocking a locked item through the keyring's own
  prompt and ending the wait when its Completed signal says it was dismissed, on a D-Bus thread of
  its own; `import_keychain_linux.cc`), and the decryptor's Linux scheme
  opens "v11" values with it and "v10" ones with Chromium's fixed key, so a browser run without a
  keyring still brings its cookies. Text and rows go through lb-core's rules
  (`lb::core`, `lb/core_bridge`).
- **Writing**, on the UI thread, by `chromium_import.*`, once each service has loaded. Bookmarks:
  `BookmarkModel` `AddFolder` / `AddURL` from lb-core's merge, under the bookmarks bar, other or
  mobile node. History: `AddHistoryPages`, a history DB task that adds only pages history doesn't
  have or has with an older visit, and counts them. Search shortcuts: Chromium's own
  `ProfileWriter::AddKeywords`, which skips keywords already here. Addresses:
  `AddressDataManager::AddProfile`, after lb-core leaves out those already saved; Chromium drops
  addresses silently while "Save and fill addresses" is off, so the import reports that instead,
  and a web database that never loads is given up on after a while. Open tabs:
  `SidebarController::AddImportedTabs`, as tabs that load when first shown. Cookies: the profile's
  `CookieManager::SetCanonicalCookie`, created now (the store caps a cookie's life at 400 days
  from its creation), a reply that never comes counting as not written. Extensions are only
  listed; the dialog installs them. If the profile goes away first, the import ends with that as
  a problem.
- **A whole browser** (its chosen Chrome-family profiles, or Arc's chosen spaces):
  `browser_import.*` reads the browser's `Local State` for its profiles' names and, for Arc,
  `StorableSidebar.json` through lb-core's `chosen_arc_spaces` (the chosen spaces, Favourites in
  each profile's first chosen one); Arc's source profiles are those of the chosen spaces. It maps
  the source profiles through lb-core's `map_profiles` (making missing ones with
  `ProfileManager::CreateMultiProfileAsync`), places the spaces through lb-core (Arc's spaces, or
  one space per Chrome-family profile, named after it) with `SidebarController::AddImportedSpace`,
  or `AddImportedTabs` for an empty space it fills (a welcome page, first run's or a new space's,
  counts as empty, shown or saved: `IsUntouchedTabUrl`, `AreUntouchedTabs`), and then imports each source profile into its profile as above, one after
  another (two may go into one profile), a Chrome-family profile's open tabs into its space. The
  browser's keychain item is read once for all of them, and with several profiles each problem
  line names the one it came from. Without "Spaces, profiles and tabs" it makes no profile or
  space, brings no tabs and imports everything into the current profile.
- **Chromium's importers** (Firefox, Safari, bookmarks HTML): `other_import.*` runs
  `ExternalProcessImporterHost` with a `ProfileWriter` subclass. Its `AddBookmarks` turns the
  entries' folder paths into lb-core's flat list (`imported_bookmarks.*`, which maps the source's
  root folders, such as the toolbar and Firefox's "unfiled", to our places) and merges them,
  instead of making an "Imported from" folder; its `AddHistoryPage` passes history through
  lb-core's rule (web pages, once each) and `AddHistoryPages`; its `AddKeywords` adds search
  shortcuts only when they are ticked, and counts them. Firefox's chosen profiles are imported
  one after another. An import that never started (Firefox
  left open and its lock prompt dismissed) or didn't finish is named in the summary. Safari's
  export `.zip` is unzipped (`zip::Unzip`, only its `.html` and `History*.json` files; its
  passwords and cards never reach the disk): the bookmarks go to Chromium's bookmarks-file
  importer, every history file through lb-core, and the folder is deleted in the background.
- **The dialog** is `ui/views/importer/import_dialog.*`, a `BrowserModalDialog` that steps from
  the browser (Next) to its profiles or spaces and items (with a Back button as the dialog's
  extra view) to the progress line and the summary (`import_choices.*` in `//lb:model` holds what
  each source offers, when the profiles or spaces are listed, when Import can be pressed, the
  labels and the summary line). The first step lists each browser with its macOS app icon
  (`import_app_icon.mm`, from the browser's bundle id, a globe when it isn't installed; the two
  file choices get a document glyph) and the "what comes along" step gives each item a leading
  icon. Each row is an icon beside a radio or a checkbox; the radios sit in those rows yet stay
  one group through a cascading radio-group view set on the body. While a Chrome-family browser
  or Arc imports, the progress step lists the chosen items, each with a spinner that becomes a
  check as it comes over: the profile writer reports each item once it is written (or has nothing
  to write), through `ChromiumImportRequest::on_item_written`; `ImportBrowser` passes on the
  reports of the last source profile that imports each item, so a check means every profile's
  share is in, and reports spaces, profiles and tabs together once the tabs have joined their
  spaces (an item still unreported when the import ends is reported then). It then
  installs the ticked
  extensions one after another (`importer/extension_install.*`: Chromium's
  `WebstoreInstallWithPrompt` with no prompt, so `WebstoreStandaloneInstaller` goes straight to
  the store download, and no "added" bubble); what follows the dialog (the next first-run
  question) waits for the installs. Files are picked with
  `ui::SelectFileDialog`, attached to the dialog's own window (a second sheet on the browser
  window would wait behind the dialog's).
- **Entry points.** `IDC_IMPORT_SETTINGS` (the app menu's "Import Bookmarks and Settings…") is
  taken in `lb::HandleCommandFirst`, which opens the dialog over a normal window of the original
  profile (a private window's is never used) and does nothing in guest or forced-incognito
  windows; the command bar's "Import from another browser" runs it, and so does Settings'
  importData route, which the row, the app menu with no window open and the address all reach
  (`patches/lb/import-settings-row.patch`), instead of Chromium's WebUI dialog. On first run
  the dialog opens by itself before the other questions (`MaybeShowImportOffer`, Local State
  `lb.import_offered`, on the browser's first run only; `NextImportOfferStep` in
  `import_choices.*`), with the browsers it already found, an introduction on its first step and
  "Not now" for Cancel; other windows' first-run questions wait until the dialog and its installs
  are over. The dialog's body is a `views::ScrollView` clipped to 480 high, so a long step
  scrolls under a fixed title and buttons.
- **Address autofill** is off by default (`browser/prefs/pref_defaults.*`, on every platform), and Chromium drops
  addresses added while it is off, so the choices step greys out Addresses (`lb::CanTickImportItem`,
  with `lb::AddressesOffNote` under it) while the window's profile doesn't save addresses. An
  import into another profile that doesn't save them names it in its problem lines.
- **Check.** The `import-fixture`, `import-arc`, `import-arc-unreadable`, `import-edge`,
  `import-files`, `import-dialog`, `import-choices`, `import-progress`, `import-first-run` and
  `import-first-run-close` demos import the made-up sources in `lb/test/data/import/home`, and
  `import-extensions` installs a store extension as an import does (`lb/README.md`); `import` with
  a real profile folder logs only how many of each item came along.

## Ad blocker

Chromium's **subresource filter** does the blocking: the engine Chrome uses against abusive ads,
which ungoogled-chromium keeps. `chromium/patches/ad-blocking.patch` turns it on for every site (a
preset that outranks Chrome's own, which only act on sites Safe Browsing lists), and stops it from
keeping a per-site record of where it ran and from showing Chrome's "intrusive ads blocked" notice.

`lb/browser/adblock/ad_blocker.*` keeps the rules fresh. It starts with the browser (a line in
`chromium/patches/ad-blocking.patch`, next to Chromium's ruleset service), whatever windows open.
Soon after startup and every six hours it checks when the filter lists were last downloaded (Local
State `lb.filter_lists_updated`); after four days, or if the newest downloaded rules were never
indexed (the browser quit or crashed while Chromium indexed them), it downloads them again, without
cookies, along with the files a list includes (`!#include`, as uBlock filters does for its yearly
lists). `filter_lists.*` (in `//lb:engine`) turns the text into the subresource filter's unindexed
format: it skips uBlock Origin's `!#if` blocks that don't apply to Chromium on the desktop, rewrites
uBlock Origin's option names to the ones Chromium's filter-list parser knows (`xhr`, `frame`, `1p`,
`3p`, `from=`, ...), honours `badfilter`, and keeps URL rules only. The file goes to `Filter
Lists/<version>/` in the user data folder, and Chromium's ruleset service indexes it after startup
and shares it with the page processes. A download that fails or takes more than five minutes keeps
the current rules, and the lists are tried again an hour later; with no rules yet, the lists that
did download are used meanwhile. Until the first download finishes after a new install, nothing is
blocked; the lists and the rules are shared by all profiles.

Ads are allowed per site with Chromium's "ads" content setting, which the subresource filter reads.
The site-info panel's "Cookies and site data" view has an **Ads** switch under the third-party
cookies one, on every web page (`adblock/site_ads_row.*`, placed by
`patches/lb/ad-blocking-page-info-ui.patch` on the accessors of
`chromium/patches/ad-blocking-page-info.patch`); the command bar offers "Allow ads on this site" or
"Block ads on this site" (`adblock/site_ads.*`). Both go through `SetAdsAllowedForTab`, which stores
an exception only where it differs from what applies anyway (the Settings default, a wider site
pattern, or, in a private window, the normal profile), and reload the page; that reload also applies
a change to the cookie switch, so the panel doesn't ask for one. Chrome's third-party cookies "eye"
icon, which repeats the cookie switch on most sites, is hidden
(`patches/lb/no-cookie-controls-icon.patch`), so that panel is the one place for both. Settings →
Privacy and security → Site settings → Additional content settings → **Ads** lists the sites and can
turn the blocker off for all of them; `chromium/patches/ad-blocking-settings.patch` gives that page
our wording instead of Chrome's ("Intrusive ads", blocking only on sites known for misleading ads).

**Element hiding** hides what is left of a blocked ad. Each list update also saves the lists'
hiding rules ("Hiding Rules", next to the ruleset; lines that aren't UTF-8 and exceptions a
`badfilter` cancels are left out), which lb-core indexes in the browser process
(`adblock/element_hiding_host.*`); they are read at startup without waiting for it to finish.
Every frame gets an `ElementHidingAgent` (`lb/renderer/element_hiding_agent.*`, created by
`chromium/patches/element-hiding.patch`), which talks to the browser over
`lb/common/element_hiding.mojom`; prerendered pages may ask too. When an http(s) document starts
it asks for its site's rules plus the generic rules that name no class or id first, and inserts
them as a user stylesheet, whose `display: none !important` wins over the page's styles. A
document that asks before the rules are loaded gets its answer once they are. Where generic rules
apply, it then sends the class and id names the document uses (each once, up to 20,000 names of
up to 256 characters, `lb/common/page_names.*`) at DOMContentLoaded, at load and 1, 3 and 8
seconds later, and inserts the generic rules for those names. A frame is answered by its own
site's rules; the browser also passes the hosts of the pages that embed it, whose exceptions
(`$elemhide`, `$document`, `$generichide`) apply in it too, and each host's public suffix, which
`name.*` rules need. Where the top page allows ads nothing is hidden. A ruleset whose hiding
rules didn't load (missing, or damaged) makes the next check download the lists again, and a
partial download then fills them in.

## Peek and the little window

**Peek** (`lb/browser/ui/views/peek/peek.*`) catches Shift+click in the tabs' web contents
delegate (`patches/lb/peek-hooks.patch`): a link the page opens with `OpenURLFromTab`, and a page
the renderer creates for a `target=_blank` link (`AddNewContents`). The rules are in `//lb:model`
(`lb/browser/peek/peek_rules.*`). `OpensInPeek` takes Shift+click's new-window disposition, started
by the page with a user gesture from a trusted event, in a normal or little window; the link menu's
"Open Link in New Window" is started by the browser, and a script's dispatched Shift+click is
untrusted, so both still open a window.

The Peek's page is its own `WebContents`. Chromium creates most of a tab's helpers (`TabFeatures`)
only when a page joins a tab strip, so `PreviewTab::Adopt` attaches, before its first navigation,
those it needs in the Peek and that must have seen that navigation once it is a tab: page content
settings, the session id, zoom, infobars, the autofill client and then the password manager
(which needs it), the subresource filter (the ad blocker), the favicon driver, page-load metrics,
the extensions' tab helpers, printing, the page's dialogs and find in page, as Chromium's
prerendering does for pages it later turns into tabs. `TabFeatures` reuses them. Chromium's popup
blocker blocks only in tabs, so the Peek has its own (`lb::PeekBlocksPopup`, the same dispositions):
the page's new windows don't load until it has decided (`ShouldResumeRequestsForCreatedWindow`), and
a blocked one is recorded on the page for the popup icon once it is a tab. The Peek is the page's
delegate: dialogs go to the app-modal dialog manager; fullscreen, permission prompts, HTTP sign-in
and external-protocol prompts are refused (they need a tab's dialog managers and a browser to anchor
to); links stay in it, replace it on the user's Shift+click (`ActionForLinkInPeek`), or go to the
window past the Peek's popup blocker, and one that opens a tab in front first turns the Peek's page
into a tab (`PromotesPeekBeforeOpening`), so `window.opener` survives. While a Peek is open,
`lb::HandleCommandFirst` (`patches/lb/command-hooks.patch`, before Chromium's command table) sends
each browser command through `PeekCommandActionFor`: ⌘W closes the Peek (after the page's
beforeunload), Esc its find bar if open and else the Peek (`PeekEscapeActionFor`), reload, back,
zoom, find, Copy URL and print act on the Peek's page, other page commands do nothing, and the
window's commands pass. A reload that would send a form again asks first, in Chromium's dialog
(`ShowRepostFormWarningDialog`). Find and print don't open while a dialog is over the page
(`PeekPageTakesOverlay`). Find is Chromium's own find bar (`FindBarHost`, `FindBarController`) over
the card: the window's serves its tabs and lies under the Peek, so `PeekFind` is a `FindBarOwner`
with a second one, a child of the Peek's widget, made on the first ⌘F and registered in a host of
its own (`patches/lb/peek-find.patch` gives the controller a constructor for that,
`patches/lb/peek-find-ui.patch` lets a page leave it for a tab's, and
`patches/lb/find-bar-position.patch` has it move off a match by where the card is). It follows the
card, hides and comes back with the Peek, keyboard included unless a dialog is over the page
(`PeekFocusWhenShownAgain`), and closes when the page leaves the Peek. It is opened from the page's
view, so Esc in it always gives the page the keyboard, and the next Esc is the Peek's, even while
the bar still slides away. macOS shares one find text between all find bars, so a find bar left open
on the page under the Peek takes the text typed in the Peek's, as between two windows. The Peek
hosts the dialogs over its page (Chromium's `WebContentsModalDialogManager`, whose delegate and host
it is), so print preview opens over the card; they close when the page leaves the Peek, and a tab it
becomes hosts its own. In the Peek's page, Esc closes the find bar or the Peek before the page gets
it (the Peek's `PreHandleKeyboardEvent`, `lb::PeekTakesKeyBeforePage`), so a page that handles Esc
itself can't keep them open, and the keys that switch spaces don't reach the page either; ⌘W and
other keys go to the page first, then to the Peek's accelerators.

It is shown in a child widget over the whole browser window: the dimmed backdrop, the card (from
a margin at the top down to the window's bottom edge, rounded at the top only, and a little
narrower than the page area, `BrowserView::contents_container()`; `PeekCardBounds`), the site label
above it (`PeekLabelBounds`; its text, tooltip and warning from `PeekSiteLabelFor`, which takes the
site from `url_formatter::FormatUrlForDisplayOmitSchemePathAndTrivialSubdomains` and the warning
from the page's security level, with the address bar's icon for that warning only) and the round
buttons beside it (`PeekControlBounds`). The card is laid out once at its size and moves
by its layer's transform, so the page isn't resized while it grows from `PeekStartBounds` or
expands; the page's corners are rounded on the web view's layer, as Chromium rounds its own. "Open
as tab" animates the card to the page area, then adds the same `WebContents` to the tab strip after
the page it came from and records the visit in history (a page isn't recorded while in a Peek);
"Open in split view" animates it to the right half (`PeekSplitBounds`), adds it the same way and
pairs it with that page (`AddToNewSplit`, as Chromium's "Open link in split view" does), when
`CanOpenPeekInSplitView` allows. The Peek keeps the tab it opened over; a `TabStripModelObserver`
hides its widget when the window shows another tab, shows it again over that tab, and closes it
when the tab leaves the window (`PeekTabActionFor`, lb-core's `peek_tab_action`, which Android's
Peek follows too); a hidden Peek takes no commands (`ClosePeek`,
`HandlePeekCommand`), and a Shift+click on another tab replaces it. The window stays the user's: the backdrop (`PeekView`) moves the browser window on a drag,
or resizes it from the edges a drag starts near (`PeekWindowGrabAt`, `PeekDraggedWindowBounds`,
never below the window's minimum size), showing the resize pointers there. A drag starts past the
drag threshold, moving or resizing alike (`PeekBackdropDragStarts`), and follows the pointer's
screen position (the window moves under the event's own); a release that didn't work the window
closes the Peek, near the edges too (`PeekBackdropReleaseCloses`). A hidden sidebar slides in
above the Peek: the Peek's widget takes the pointer's moves, so the strip counts the pointer over
its bounds as hovering (`SlidesSidebarInUnderPeek`, `patches/lb/peek-hidden-sidebar-ui.patch`,
through `lb::IsPeekOpen`), and while the layout has the strip over the page
(`SidebarWidths::over_page`, which changes only with the strip's width) the Peek's widget lies
beside it, on the window's other side (`PeekWidgetBounds`, never empty), following it as it slides;
the window edge the hidden sidebar's band lies along doesn't resize (`PeekSidebarEdge`), and the
backdrop keeps the window's own rounded corners.

The **little window** (`lb/browser/ui/views/little_window/little_window.*`) is Chromium's popup
window, whose toolbar is a single row with the address. On macOS that row is the window's title
bar, as in Arc: `patches/lb/little-window-title-row.patch` gives the popup the frame a window with
tabs has (full-size content, a transparent title bar, no title), lays the toolbar out beside the
window buttons (`BrowserViewPopupLayoutImpl`, with `lb::LittleWindowToolbarBounds`), makes the
title bar as high as the row (`lb::LittleWindowRowHeight`) so the buttons sit centred in it,
colours the row under the buttons as the address (the popup layout's top container background),
sizes a popup as its page plus that row (`BrowserView::GetSavedWindowPlacement`), and lets a press
on the row that isn't on a control drag the window. `patches/lb/little-window-toolbar.patch`
adds Copy URL and "Open in ‹space›" to that row; the button reads the space of the profile's most
recently used window with tabs whenever spaces change and when the little window comes to the
front, and moves the page there as Chromium's own "Show as tab" does (detach the `WebContents`, add
it to the window `chrome::ScopedTabbedBrowserDisplayer` finds or opens). New little windows get
their bounds from `LittleWindowBounds` (`little_window_rules.*`): the window (with its row,
measured from the newest little window) is `kLittleWindowShare` (90%) of the profile's
window with tabs each way, centred on it, or a step down from the last little window while it
fits, always on the screen. ⌥⌘N is `IDC_NEW_LITTLE_WINDOW`,
an id of ours (`lb/browser/ui/lb_command_ids.h`) that Chromium's command table doesn't list, so
`lb::HandleCommandFirst` handles it before that table: it opens the command bar in its
little-window mode, which lists only pages to open (`OffersResult`), in a new little window.
A little window has a command bar of its own (`lb::CommandBar` without a `SidebarController`, owned
by the controls in its toolbar row), so the bar on its address, or ⌥⌘N's, is a child of the little
window and shows over it, whether or not a window with tabs is open.
`patches/lb/little-window-shortcut.patch` maps the key, taking it from "New Split Tab", which has it
in Chromium on macOS. `patches/lb/little-window-menu.patch` adds the File menu's "New little
window" (`little_window_menu.mm`, right after "New Incognito window", with ⌥⌘N) and has every
browser window enable it, since the window's menu check asks Chromium's command table, which
doesn't list our id. On Linux, `patches/lb/little-window-shortcut-linux.patch` maps Ctrl+Alt+N
(free there: New Split Tab is Alt+Shift+N) and `patches/lb/little-window-app-menu-linux.patch`
puts "New little window" in the ⋮ menu after the new windows, enabled the same way
(`little_window_menu_linux.cc` has its demo). `patches/lb/little-window-link-menu.patch` adds "Open Link in Little Window"
to a link's menu; it opens with the page's referrer and initiator, as "Open Link in New Window"
does. Links from other apps open in little windows (`lb::OpensFromOtherAppInLittleWindow`: web
pages and local files, not browser pages or links Chromium marks untrusted):
`patches/lb/little-window-other-apps-mac.patch` hooks macOS's (`AppController`'s `openURLs:`, the
path of mail links and `open <url>`, at `OpenStartupTabsInBrowserWithProfile`) through
`lb::OpenLinksFromOtherAppsInLittleWindows`, and `patches/lb/little-window-other-apps.patch` a
second launch's command line (`StartupBrowserCreator::ProcessCommandLineWithProfile`, with the
profile Chromium's `GetPrivateProfileIfRequested` picks: guest or incognito when asked for or
required by policy) through `lb::OpenCommandLineLinksInLittleWindows`, which takes it only when
every link on it qualifies and a window can open in that profile
(`lb::OpensCommandLineInLittleWindows`).
The first launch's own command line opens its links as tabs, as Chromium does.

## Quit warning

With "Warn Before Quitting" on (the default), every user quit asks — Cmd+Q, the menu, the Dock and
AppleScript — with Quit / Cancel / Quit and Don't Ask Again (`patches/lb/confirm-every-quit.patch`).
Restarts, logout and shutdown never ask. On Linux, where Chromium has no such warning, ours is the
Local State pref `lb.warn_before_quitting` (`lb/browser/lifetime/quit_warning.h`, on by default):
`lb::HandleCommandFirst` takes `IDC_EXIT` (Ctrl+Shift+Q, the ⋮ menu's Exit) and, by
`lb::QuitActionFor`, quits, asks with the same three buttons (`lb/browser/ui/views/lifetime/quit_dialog.*`),
or does nothing while it is already asking. Exits that are already decided (restarts,
chrome://quit, signals, logout) don't run `IDC_EXIT`, so they never ask. Settings › Appearance has
"Show warning before quitting" for it (`patches/lb/quit-warning-linux.patch` lets Settings change
the pref, `patches/lb/quit-warning-linux-ui.patch` shows the toggle). `--lb-sidebar-demo=quit-warning`
checks it.

## Checking UI changes

`--lb-ui-snapshot=<png>` reads the window from Chromium's compositor, so UI can be checked without
screen access. On macOS, pages render in their own compositor, which the tool doesn't capture: the
page area is blank. `--lb-sidebar-demo=<mode>` drives states (new space, collapsed strip, tab
group, restore after a crash, …). Modes and flags are listed in
[chromium/lb/README.md](../chromium/lb/README.md); they send keys to the
page or the window's accelerators themselves, so what macOS does with a key before it reaches the
window isn't covered, nor are right-click menus or animation, which need real input.
