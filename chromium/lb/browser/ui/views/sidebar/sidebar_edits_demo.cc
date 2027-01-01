// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/views/sidebar/sidebar_edits_demo.h"

#include <algorithm>
#include <cmath>
#include <cstdlib>
#include <memory>
#include <string>
#include <utility>

#include "base/command_line.h"
#include "base/files/file_path.h"
#include "base/functional/bind.h"
#include "base/memory/raw_ptr.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/numerics/safe_conversions.h"
#include "base/strings/string_number_conversions.h"
#include "base/strings/utf_string_conversions.h"
#include "base/time/time.h"
#include "base/values.h"
#include "chrome/app/chrome_command_ids.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/lifetime/application_lifetime.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/resource_coordinator/lifecycle_unit_state.mojom.h"
#include "chrome/browser/resource_coordinator/tab_lifecycle_unit_external.h"
#include "chrome/browser/ui/browser_commands.h"
#include "chrome/browser/ui/browser_tabstrip.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface_iterator.h"
#include "chrome/browser/ui/find_bar/find_bar.h"
#include "chrome/browser/ui/find_bar/find_bar_controller.h"
#include "chrome/browser/ui/layout_constants.h"
#include "chrome/browser/ui/startup/startup_tab.h"
#include "chrome/browser/ui/tabs/split_tab_metrics.h"
#include "chrome/browser/ui/tabs/tab_enums.h"
#include "chrome/browser/ui/tabs/tab_group_model.h"
#include "chrome/browser/ui/tabs/tab_menu_model.h"
#include "chrome/browser/ui/tabs/tab_menu_model_delegate.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "chrome/browser/ui/tabs/vertical_tab_strip_state.h"
#include "chrome/browser/ui/tabs/vertical_tab_strip_state_controller.h"
#include "chrome/browser/ui/views/extensions/extensions_toolbar_desktop.h"
#include "chrome/browser/ui/views/frame/browser_frame_view.h"
#include "chrome/browser/ui/views/frame/browser_view.h"
#include "chrome/browser/ui/views/frame/browser_widget.h"
#include "chrome/browser/ui/views/frame/contents_web_view.h"
#include "chrome/browser/ui/views/frame/multi_contents_view.h"
#include "chrome/browser/ui/views/frame/multi_contents_view_delegate.h"
#include "chrome/browser/ui/views/frame/tab_strip_region_view.h"
#include "chrome/browser/ui/views/frame/top_container_view.h"
#include "chrome/browser/ui/views/frame/vertical_tab_strip_region_view.h"
#include "chrome/browser/ui/views/infobars/infobar_container_view.h"
#include "chrome/browser/ui/views/location_bar/location_bar_view.h"
#include "chrome/browser/ui/views/omnibox/omnibox_view_views.h"
#include "chrome/browser/ui/views/profiles/avatar_toolbar_button.h"
#include "chrome/browser/ui/views/tabs/common/split_tab_view.h"
#include "chrome/browser/ui/views/tabs/common/tab_strip_view.h"
#include "chrome/browser/ui/views/tabs/common/tab_view.h"
#include "chrome/browser/ui/views/tabs/hovercard/tab_hover_card_bubble_view.h"
#include "chrome/browser/ui/views/tabs/shared/tab_strip_combo_button.h"
#include "chrome/browser/ui/views/tabs/tab/tab_accessibility.h"
#include "chrome/browser/ui/views/tabs/tab/tab_title.h"
#include "chrome/browser/ui/views/tabs/vertical/vertical_tab_strip_top_container.h"
#include "chrome/browser/ui/views/toolbar/reload_button.h"
#include "chrome/browser/ui/views/toolbar/toolbar_view.h"
#include "chrome/common/pref_names.h"
#include "components/find_in_page/find_types.h"
#include "components/omnibox/browser/location_bar_model.h"
#include "components/prefs/pref_service.h"
#include "components/split_tabs/split_tab_id.h"
#include "components/split_tabs/split_tab_visual_data.h"
#include "components/tab_groups/tab_group_color.h"
#include "components/tab_groups/tab_group_visual_data.h"
#include "components/tabs/public/tab_group.h"
#include "components/tabs/public/tab_interface.h"
#include "content/public/browser/navigation_controller.h"
#include "content/public/browser/render_frame_host.h"
#include "content/public/browser/web_contents.h"
#include "content/public/common/isolated_world_ids.h"
#include "lb/browser/demo/demo_mouse.h"
#include "lb/browser/demo/demo_report.h"
#include "lb/browser/spaces/space_store.h"
#include "lb/browser/spaces/spaces_menu.h"
#include "lb/browser/sync/pinned_sync.h"
#include "lb/browser/tabs/page_input.h"
#include "lb/browser/tabs/sidebar_width.h"
#include "lb/browser/tabs/tab_drop_split.h"
#include "lb/browser/tabs/tab_names.h"
#include "lb/browser/ui/lb_ui_snapshot.h"
#include "lb/browser/ui/tabs/move_to_space_menu.h"
#include "lb/browser/ui/tabs/pinned_tab_sleep.h"
#include "lb/browser/ui/tabs/tab_custom_data.h"
#include "lb/browser/ui/views/command_bar/command_bar.h"
#include "lb/browser/ui/views/frame/contents_card.h"
#include "lb/browser/ui/views/frame/load_progress_line.h"
#include "lb/browser/ui/views/little_window/little_window.h"
#include "lb/browser/ui/views/sidebar/section_heading_view.h"
#include "lb/browser/ui/views/sidebar/sidebar_controller.h"
#include "lb/browser/ui/views/sidebar/sidebar_toolbar.h"
#include "ui/base/base_window.h"
#include "ui/base/hit_test.h"
#include "ui/base/mojom/dialog_button.mojom.h"
#include "ui/compositor/layer.h"
#include "ui/events/base_event_utils.h"
#include "ui/events/event.h"
#include "ui/events/event_constants.h"
#include "ui/gfx/geometry/point_f.h"
#include "ui/gfx/geometry/transform.h"
#include "ui/menus/simple_menu_model.h"
#include "ui/views/bubble/bubble_dialog_delegate_view.h"
#include "ui/views/controls/resize_area.h"
#include "ui/views/controls/scroll_view.h"
#include "ui/views/view_tracker.h"
#include "ui/views/widget/widget.h"
#include "ui/views/window/non_client_view.h"

namespace lb {

namespace {

constexpr char kHiddenMode[] = "hidden-sidebar";
constexpr char kNamesMode[] = "tab-names";
constexpr char kProgressMode[] = "load-progress";
constexpr char kOtherAppsMode[] = "other-apps";
// --lb-sidebar-demo=pinned-fresh --lb-demo-url=<url>: <url> is an HTTP page the cache may keep
// for long (Cache-Control: max-age) whose title changes with each response.
constexpr char kFreshMode[] = "pinned-fresh";
constexpr char kAsksMode[] = "pinned-asks";
constexpr char kToolbarMode[] = "sidebar-toolbar";
constexpr char kDropSplitMode[] = "tab-drop-split";
constexpr char kDropSplitMouseMode[] = "tab-drop-split-mouse";
constexpr char kPinnedSplitSnapshotSwitch[] = "lb-ui-snapshot-pinned-split";
constexpr char kScrollMode[] = "sidebar-scroll";
constexpr char kSectionsMode[] = "sidebar-sections";
constexpr char kIncognitoMode[] = "incognito-window";
constexpr char kMoveToSpaceMode[] = "move-to-space";
constexpr char kSharedSpaceMode[] = "shared-space";
constexpr char kSharedQuitMode[] = "shared-space-quit";
constexpr char kSharedRestartMode[] = "shared-space-restart";
constexpr char kSnapshotSwitch[] = "lb-ui-snapshot-sidebar";
constexpr char kProgressSnapshotSwitch[] = "lb-ui-snapshot-load-progress";

// --------------------------------------------------------------- hidden-sidebar

VerticalTabStripRegionView* Region(BrowserWindowInterface* browser) {
  BrowserView* view = BrowserView::GetBrowserViewForBrowser(browser);
  return view ? view->vertical_tab_strip_region_view_for_testing() : nullptr;
}

// How the split view of `start` and `end` is drawn: "tabs" when its tabs are drawn each on its
// own, a split view's gap apart in one row, with no outline on it or them and each clipped to its
// own shape (as in the sidebar's list); "tile" when it is one outlined tile holding both, two
// pinned tiles tall (among pinned tiles); else what it is.
std::string SplitLook(BrowserWindowInterface* browser,
                      const tabs::TabInterface* start,
                      const tabs::TabInterface* end) {
  TabView* a = browser && start ? FindTabViewForDemo(browser, start) : nullptr;
  TabView* b = browser && end ? FindTabViewForDemo(browser, end) : nullptr;
  auto* split = a ? views::AsViewClass<SplitTabView>(a->parent()) : nullptr;
  if (!a || !b || !split || b->parent() != split) {
    return "no split view";
  }
  const gfx::Rect ra = a->GetBoundsInScreen();
  const gfx::Rect rb = b->GetBoundsInScreen();
  const bool outlined = split->GetBorder() != nullptr;
  // Its height: two tiles less the outline they share, and the gap between them.
  const int tile_height = 2 * GetLayoutConstant(LayoutConstant::kVerticalTabPinnedHeight);
  if (outlined && split->IsOneTile() && split->height() == tile_height) {
    return "tile";
  }
  // A tab's corners are clipped as its shape is drawn (the clip follows its border).
  const bool clipped = a->clip_path() == a->GetPath() && b->clip_path() == b->GetPath();
  if (!outlined && !split->IsOneTile() && !a->GetBorder() && !b->GetBorder() && clipped &&
      ra.y() == rb.y() && rb.x() - ra.right() == SplitTabView::kSplitViewGap) {
    return "tabs";
  }
  return std::string(outlined ? "outlined " : "") + (clipped ? "" : "stale clip ") + ra.ToString() +
         "," + rb.ToString() + " h=" + base::NumberToString(split->height());
}

// The page's left edge in the window.
int PageLeft(BrowserWindowInterface* browser) {
  BrowserView* view = BrowserView::GetBrowserViewForBrowser(browser);
  return view && view->multi_contents_view() ? view->multi_contents_view()->bounds().x() : -1;
}

struct HiddenRun : DemoChecks {
  base::WeakPtr<BrowserWindowInterface> browser;
  int width = 0;  // the sidebar's width before the drag
  std::unique_ptr<ExpandOnHoverLock> slide_in;
  tabs::TabHandle split_start, split_end;    // a split view's two tabs
  tabs::TabHandle pinned_start, pinned_end;  // a pinned split view's two tabs

  enum class SplitRows { kSideBySide, kStacked, kOverlapping };

  // How the split view's two tabs are drawn: side by side in one row, one above the other, or
  // neither; nullopt while either isn't drawn with a size.
  std::optional<SplitRows> SplitArrangement() {
    TabView* start = browser && split_start.Get()
                         ? FindTabViewForDemo(browser.get(), split_start.Get())
                         : nullptr;
    TabView* end =
        browser && split_end.Get() ? FindTabViewForDemo(browser.get(), split_end.Get()) : nullptr;
    if (!start || !end || !start->IsDrawn() || !end->IsDrawn()) {
      return std::nullopt;
    }
    const gfx::Rect a = start->GetBoundsInScreen();
    const gfx::Rect b = end->GetBoundsInScreen();
    detail += " split=" + a.ToString() + "," + b.ToString();
    if (a.IsEmpty() || b.IsEmpty()) {
      return std::nullopt;
    }
    if (a.y() == b.y() && a.right() <= b.x()) {
      return SplitRows::kSideBySide;
    }
    return a.bottom() <= b.y() ? SplitRows::kStacked : SplitRows::kOverlapping;
  }

  // How the pinned split view is drawn (SplitLook).
  std::string PinnedSplitLook() {
    return SplitLook(browser.get(), pinned_start.Get(), pinned_end.Get());
  }

  // Makes a split view of `start` and `end`, `start` on the left; whether it did.
  bool Split(tabs::TabHandle start, tabs::TabHandle end) {
    tabs::TabInterface* a = start.Get();
    tabs::TabInterface* b = end.Get();
    if (!browser || !a || !b) {
      return false;
    }
    // A split view pairs the shown tab with the others given.
    TabStripModel* model = browser->GetTabStripModel();
    model->ActivateTab(a);
    model->AddToNewSplit({model->GetIndexOfTab(b)}, split_tabs::SplitTabVisualData(),
                         split_tabs::SplitTabCreatedSource::kDragAndDropTab);
    return a->IsSplit() && a->GetSplit() == b->GetSplit();
  }

  // Closes the split views' tabs, which the demo added.
  void CloseSplit() {
    for (const tabs::TabHandle handle : {split_start, split_end, pinned_start, pinned_end}) {
      tabs::TabInterface* tab = handle.Get();
      if (!tab || !browser) {
        continue;
      }
      TabStripModel* model = browser->GetTabStripModel();
      if (const int index = model->GetIndexOfTab(tab); index != TabStripModel::kNoTab) {
        model->CloseWebContentsAt(index, TabCloseTypes::CLOSE_NONE);
      }
    }
  }

  std::string State(VerticalTabStripRegionView* region) {
    return "strip=" + base::NumberToString(region->width()) +
           " opacity=" + base::NumberToString(region->layer()->opacity()) +
           " page_x=" + base::NumberToString(PageLeft(browser.get()));
  }
};

HiddenRun& TheHiddenRun() {
  static base::NoDestructor<HiddenRun> run;
  return *run;
}

void HiddenCantStayAColumn();
void HiddenSplitSlidIn();
void HiddenFromOutside();
void HiddenLeftOutside();

void HiddenSlidOut() {
  HiddenRun& run = TheHiddenRun();
  VerticalTabStripRegionView* region = run.browser ? Region(run.browser.get()) : nullptr;
  if (!region) {
    ReportDemo(kHiddenMode, false, "the window went away");
    return;
  }
  run.detail += " | let go: " + run.State(region);
  run.Expect(region->width() == kHiddenSidebarEdgeWidth, "slides out to the edge band");
  run.Expect(region->layer()->opacity() == 0.0f, "not drawn once slid out");
  // The pointer resting just left of the window (lb::InSidebarOutsideZone) slides it in too, in
  // the active window.
  run.browser->GetWindow()->Activate();
  region->LbSetPointerNearEdgeForTesting(true);
  PostDemoTask(base::BindOnce(&HiddenFromOutside), base::Milliseconds(1500));
}

void HiddenFromOutside() {
  HiddenRun& run = TheHiddenRun();
  VerticalTabStripRegionView* region = run.browser ? Region(run.browser.get()) : nullptr;
  if (!region) {
    ReportDemo(kHiddenMode, false, "the window went away");
    return;
  }
  // Chromium slides it in only while the window is active. If macOS kept another app in front
  // (someone is using the Mac), the check can't run: say so rather than fail.
  run.detail += " | from outside: " + run.State(region);
  if (region->GetWidget()->ShouldPaintAsActive()) {
    run.Expect(region->is_expanded_on_hover(), "slides in from left of the window");
  } else {
    run.detail += " (not checked: the window isn't active)";
  }
  // The pointer leaves that zone (and isn't over the sidebar): it slides out.
  region->LbSetPointerNearEdgeForTesting(false);
  PostDemoTask(base::BindOnce(&HiddenLeftOutside), base::Milliseconds(1500));
}

void HiddenLeftOutside() {
  HiddenRun& run = TheHiddenRun();
  VerticalTabStripRegionView* region = run.browser ? Region(run.browser.get()) : nullptr;
  if (!region) {
    ReportDemo(kHiddenMode, false, "the window went away");
    return;
  }
  run.detail += " | left outside: " + run.State(region);
  run.Expect(!region->is_expanded_on_hover() && region->width() == kHiddenSidebarEdgeWidth,
             "slides out once the pointer leaves the zone");
  // The stand-in pointer stays away from the edge until the next step is done, so the real one
  // can't slide the sidebar in meanwhile.
  // Turning expand on hover off would leave it Chromium's column of icons: nothing can, and a
  // profile an earlier build saved it off in opens its windows with it on.
  if (auto* state = tabs::VerticalTabStripStateController::From(run.browser.get())) {
    state->SetExpandOnHoverEnabled(false);
  }
  chrome::ExecuteCommand(run.browser.get(), IDC_TOGGLE_VERTICAL_TABS_EXPAND_ON_HOVER);
  Profile* profile = run.browser->GetProfile();
  profile->GetPrefs()->SetBoolean(prefs::kVerticalTabsExpandOnHoverEnabled, false);
  chrome::NewEmptyWindow(profile);
  PostDemoTask(base::BindOnce(&HiddenCantStayAColumn), base::Seconds(2));
}

void HiddenShownAgain() {
  HiddenRun& run = TheHiddenRun();
  BrowserView* view =
      run.browser ? BrowserView::GetBrowserViewForBrowser(run.browser.get()) : nullptr;
  if (!view) {
    ReportDemo(kHiddenMode, false, "the window went away");
    return;
  }
  run.Expect(IsToolbarInSidebar(view->toolbar()), "toolbar back in the shown sidebar");
  run.Expect(run.SplitArrangement() == HiddenRun::SplitRows::kSideBySide,
             "a split view side by side, shown");
  const std::string pinned = run.PinnedSplitLook();
  run.Expect(pinned == "tabs", "a pinned split view drawn as a today one, shown: " + pinned);
  // Leave the window's tabs as they were.
  run.CloseSplit();
  ReportDemo(kHiddenMode, run.ok, run.detail);
}

void HiddenCantStayAColumn() {
  HiddenRun& run = TheHiddenRun();
  VerticalTabStripRegionView* region = run.browser ? Region(run.browser.get()) : nullptr;
  auto* state =
      run.browser ? tabs::VerticalTabStripStateController::From(run.browser.get()) : nullptr;
  if (!region || !state) {
    ReportDemo(kHiddenMode, false, "the window went away");
    return;
  }
  run.detail += " | turned off: " + run.State(region);
  run.Expect(state->IsExpandOnHoverEnabled(), "expand on hover stays on");
  run.Expect(!chrome::IsCommandEnabled(run.browser.get(), IDC_TOGGLE_VERTICAL_TABS_EXPAND_ON_HOVER),
             "no command turns it off");
  run.Expect(!region->GetTopContainer()->GetCollapseButton()->context_menu_controller(),
             "the toggle has no menu");
  run.Expect(region->width() == kHiddenSidebarEdgeWidth && !region->is_expanded_on_hover(),
             "still hidden");
  run.Expect(!WindowMenuHasForDemo(run.browser.get(), IDC_TOGGLE_VERTICAL_TABS_EXPAND_ON_HOVER),
             "the window menu has no Expand on Hover");
  // The window opened with the pref saved off.
  BrowserWindowInterface* second = nullptr;
  ForEachCurrentBrowserWindowInterfaceOrderedByActivation([&](BrowserWindowInterface* window) {
    if (window != run.browser.get() && window->GetProfile() == run.browser->GetProfile()) {
      second = window;
      return false;
    }
    return true;
  });
  auto* second_state = second ? tabs::VerticalTabStripStateController::From(second) : nullptr;
  run.Expect(second_state && second_state->IsExpandOnHoverEnabled(),
             "on in a window opened with it saved off");
  run.Expect(second && !WindowMenuHasForDemo(second, IDC_TOGGLE_VERTICAL_TABS_EXPAND_ON_HOVER),
             "no Expand on Hover in that window's menu");
  if (second) {
    second->GetWindow()->Close();
  }
  run.browser->GetProfile()->GetPrefs()->ClearPref(prefs::kVerticalTabsExpandOnHoverEnabled);
  region->LbSetPointerNearEdgeForTesting(std::nullopt);
  // Leave the sidebar as it was.
  state->SetUncollapsedWidth(run.width);
  state->RequestCollapse(false);
  PostDemoTask(base::BindOnce(&HiddenShownAgain), base::Seconds(1));
}

void HiddenResized() {
  HiddenRun& run = TheHiddenRun();
  VerticalTabStripRegionView* region = run.browser ? Region(run.browser.get()) : nullptr;
  auto* state =
      run.browser ? tabs::VerticalTabStripStateController::From(run.browser.get()) : nullptr;
  if (!region || !state) {
    ReportDemo(kHiddenMode, false, "the window went away");
    return;
  }
  const int wider = SlidInSidebarWidth(run.width + 300, tabs::kVerticalTabStripUncollapsedMinWidth,
                                       tabs::kVerticalTabStripUncollapsedMaxWidth);
  // Wider than Chromium's 400 px (patches/lb/sidebar-max-width.patch).
  run.Expect(wider > 400, "wider than 400");
  run.detail += " | dragged: " + run.State(region) +
                " saved_width=" + base::NumberToString(state->GetUncollapsedWidth());
  run.Expect(region->width() == wider, "widened in place");
  run.Expect(state->GetUncollapsedWidth() == wider, "the new width is the sidebar's");
  run.Expect(state->IsCollapsed(), "still hidden");
  run.Expect(PageLeft(run.browser.get()) == kHiddenSidebarEdgeWidth, "the page stays put under it");
  // Its edge can be dragged again: the resize area stays while it is slid in.
  run.Expect(region->resize_area_for_testing()->GetVisible(), "resize area kept after a drag");
  if (base::CommandLine::ForCurrentProcess()->HasSwitch(kSnapshotSwitch)) {
    // Keep it slid in for the capture, which quits the app.
    ReportDemo(kHiddenMode, run.ok, run.detail + " (captured slid in)");
    MaybeScheduleUiSnapshot(region->GetWidget(), kSnapshotSwitch);
    return;
  }
  // Let go, and the pointer leaves it (the real pointer may rest over it, which keeps it out).
  run.slide_in.reset();
  region->OnMouseExited(ui::MouseEvent(ui::EventType::kMouseExited, gfx::PointF(), gfx::PointF(),
                                       base::TimeTicks::Now(), ui::EF_NONE, ui::EF_NONE));
  PostDemoTask(base::BindOnce(&HiddenSlidOut), base::Milliseconds(1500));
}

void HiddenSlidIn() {
  HiddenRun& run = TheHiddenRun();
  VerticalTabStripRegionView* region = run.browser ? Region(run.browser.get()) : nullptr;
  if (!region) {
    ReportDemo(kHiddenMode, false, "the window went away");
    return;
  }
  run.detail += " | slid in: " + run.State(region);
  run.Expect(region->is_expanded_on_hover(), "slid in");
  // Slid in, a split view is one row, its tabs side by side, as on the shown sidebar (Chromium
  // still calls the strip collapsed: lb::SplitTabsSideBySide).
  run.Expect(run.SplitArrangement() == HiddenRun::SplitRows::kSideBySide,
             "a split view side by side, slid in");
  run.Expect(region->width() == run.width, "slides in to the sidebar's width");
  run.Expect(region->layer()->opacity() == 1.0f, "drawn while slid in");
  run.Expect(PageLeft(run.browser.get()) == kHiddenSidebarEdgeWidth,
             "over the page, which doesn't move");
  // Its top row is the shown sidebar's: one row, the toolbar's (the toggle, back, forward, reload
  // and Tab Search) beside the window controls, not Chromium's column for a collapsed strip.
  VerticalTabStripTopContainer* top = region->GetTopContainer();
  views::View* toggle = top ? top->GetCollapseButton() : nullptr;
  BrowserView* view = BrowserView::GetBrowserViewForBrowser(run.browser.get());
  ToolbarView* toolbar = view ? view->toolbar() : nullptr;
  const gfx::Rect close = CloseButtonBoundsForTesting(region->GetWidget());
  const gfx::Rect toggle_bounds =
      toggle ? toggle->ConvertRectToWidget(toggle->GetLocalBounds()) : gfx::Rect();
  const gfx::Rect reload = toolbar ? toolbar->reload_button()->ConvertRectToWidget(
                                         toolbar->reload_button()->GetLocalBounds())
                                   : gfx::Rect();
  run.detail += " close=" + close.ToString() + " toggle=" + toggle_bounds.ToString() +
                " reload=" + reload.ToString();
  run.Expect(toggle && toggle->GetVisible() && toggle->parent() == toolbar &&
                 std::abs(toggle_bounds.CenterPoint().y() - reload.CenterPoint().y()) <= 1 &&
                 std::abs(close.CenterPoint().y() - reload.CenterPoint().y()) <= 3,
             "top row is one row");
  run.Expect(toggle && toggle_bounds.x() >= close.right(), "toggle right of the window controls");
  // Two pinned tabs made a split view here, as a drop on the slid-in sidebar makes one: its view
  // is new, laid out once at its row's width.
  run.Expect(run.Split(run.pinned_start, run.pinned_end), "a pinned split view made slid in");
  PostDemoTask(base::BindOnce(&HiddenSplitSlidIn), base::Milliseconds(500));
}

void HiddenSplitSlidIn() {
  HiddenRun& run = TheHiddenRun();
  VerticalTabStripRegionView* region = run.browser ? Region(run.browser.get()) : nullptr;
  if (!region) {
    ReportDemo(kHiddenMode, false, "the window went away");
    return;
  }
  const std::string pinned = run.PinnedSplitLook();
  run.Expect(pinned == "tabs", "a pinned split view drawn as a today one, slid in: " + pinned);
  // Drag its edge 300 px to the right, as the resize area does.
  region->OnResize(150, /*done_resizing=*/false);
  region->OnResize(300, /*done_resizing=*/true);
  PostDemoTask(base::BindOnce(&HiddenResized), base::Seconds(1));
}

void HiddenCollapsed() {
  HiddenRun& run = TheHiddenRun();
  VerticalTabStripRegionView* region = run.browser ? Region(run.browser.get()) : nullptr;
  auto* state =
      run.browser ? tabs::VerticalTabStripStateController::From(run.browser.get()) : nullptr;
  if (!region || !state) {
    ReportDemo(kHiddenMode, false, "the window went away");
    return;
  }
  run.width = state->GetUncollapsedWidth();
  run.detail = "hidden: " + run.State(region);
  // A width saved before the sidebar's limits changed (Chromium's 240) comes back within them,
  // so it slides in at a width its row fits in.
  state->SetUncollapsedWidth(240);
  run.Expect(state->GetUncollapsedWidth() == tabs::kVerticalTabStripUncollapsedMinWidth,
             "an old narrow width comes back at the minimum");
  state->SetUncollapsedWidth(run.width);
  run.Expect(state->IsCollapsed(), "hidden");
  run.Expect(region->width() == kHiddenSidebarEdgeWidth, "only the edge band");
  run.Expect(region->layer()->opacity() == 0.0f, "not drawn");
  run.Expect(PageLeft(run.browser.get()) == kHiddenSidebarEdgeWidth,
             "the page leaves only the edge band");
  // What the pointer at the window's edge does.
  run.slide_in = region->GetExpandOnHoverLock(ExpandOnHoverLockType::kKeepExpanded);
  PostDemoTask(base::BindOnce(&HiddenSlidIn), base::Milliseconds(1500));
}

void RunHiddenSidebarDemo(BrowserWindowInterface* browser) {
  FailDemoAfter(kHiddenMode, base::Seconds(30));
  auto* state = tabs::VerticalTabStripStateController::From(browser);
  if (!state || !Region(browser)) {
    ReportDemo(kHiddenMode, false, "no vertical tab strip");
    return;
  }
  HiddenRun& run = TheHiddenRun();
  run.browser = browser->GetWeakPtr();
  // A today split view of two new pages, to see its row in each state, and two new pinned pages,
  // which become a split view once the sidebar is slid in (HiddenSlidIn).
  TabStripModel* model = browser->GetTabStripModel();
  const auto add_tab = [&](const char* title, bool pinned, tabs::TabHandle& handle) {
    content::WebContents* contents = chrome::AddAndReturnTabAt(
        browser, GURL(std::string("data:text/html,<title>") + title + "</title>"), -1,
        /*foreground=*/false);
    tabs::TabInterface* tab = contents ? tabs::TabInterface::GetFromContents(contents) : nullptr;
    if (!tab) {
      return false;
    }
    handle = tab->GetHandle();
    if (pinned) {
      model->SetTabPinned(model->GetIndexOfTab(tab), true);
    }
    return true;
  };
  const bool added = add_tab("Up", /*pinned=*/true, run.pinned_start) &&
                     add_tab("Down", /*pinned=*/true, run.pinned_end) &&
                     add_tab("Left", /*pinned=*/false, run.split_start) &&
                     add_tab("Right", /*pinned=*/false, run.split_end);
  if (!added || !run.Split(run.split_start, run.split_end)) {
    ReportDemo(kHiddenMode, false, "no split views");
    run.CloseSplit();
    return;
  }
  state->RequestCollapse(true);
  PostDemoTask(base::BindOnce(&HiddenCollapsed), base::Seconds(2));
}

// --------------------------------------------------------------- tab-names

const GURL& PageA() {
  static const base::NoDestructor<GURL> url("data:text/html,<title>Alpha page</title>A");
  return *url;
}
const GURL& PageB() {
  static const base::NoDestructor<GURL> url("data:text/html,<title>Beta page</title>B");
  return *url;
}

// A menu delegate that runs nothing: the demo only reads the menu's items.
class NoMenuDelegate : public ui::SimpleMenuModel::Delegate {
 public:
  void ExecuteCommand(int command_id, int event_flags) override {}
};

struct NamesRun : DemoChecks {
  base::WeakPtr<BrowserWindowInterface> browser;
  tabs::TabHandle tab;
  raw_ptr<const content::WebContents> contents_before_sleep = nullptr;
  bool only_tab = false;  // the window's only tab, so its drag must not move the window
  gfx::Rect window_before_drag;

  void Expect(bool condition, const std::string& what) { Check(condition, what); }
  TabStripModel* Model() { return browser ? browser->GetTabStripModel() : nullptr; }
  int Index() {
    TabStripModel* model = Model();
    return model && tab.Get() ? model->GetIndexOfTab(tab.Get()) : -1;
  }
  // The tab menu's items for names and links, as "ids:enabled", e.g. "900:1 901:1 902:0".
  std::string MenuItems() {
    TabStripModel* model = Model();
    if (!model || Index() < 0) {
      return "none";
    }
    NoMenuDelegate delegate;
    TabMenuModel menu(&delegate, TabMenuModelDelegate::From(browser.get()), model, Index());
    std::string items;
    for (size_t i = 0; i < menu.GetItemCount(); ++i) {
      const int id = menu.GetCommandIdAt(i);
      if (TabNameCommandFromId(id)) {
        items += (items.empty() ? "" : " ") + base::NumberToString(id) + ":" +
                 (model->IsContextMenuCommandEnabled(
                      Index(), static_cast<TabStripModel::ContextMenuCommand>(id))
                      ? "1"
                      : "0");
      }
    }
    return items;
  }
  void Run(TabNameCommand command) {
    if (TabStripModel* model = Model(); model && Index() >= 0) {
      model->ExecuteContextMenuCommand(
          Index(), static_cast<TabStripModel::ContextMenuCommand>(TabNameCommandId(command)));
    }
  }
  std::u16string RowTitle() {
    TabView* row = browser && tab.Get() ? FindTabViewForDemo(browser.get(), tab.Get()) : nullptr;
    return row && row->title_for_testing() ? std::u16string(row->title_for_testing()->GetText())
                                           : u"(no row)";
  }
};

NamesRun& TheNamesRun() {
  static base::NoDestructor<NamesRun> run;
  return *run;
}

void Load(tabs::TabInterface* tab, const GURL& url) {
  tab->GetContents()->GetController().LoadURL(url, content::Referrer(), ui::PAGE_TRANSITION_TYPED,
                                              std::string());
}

void NamesDragAcross();
void NamesDragged();
void NamesSlept();

void NamesFinish() {
  NamesRun& run = TheNamesRun();
  if (!run.browser || !run.tab.Get()) {
    ReportDemo(kNamesMode, false, "the tab went away");
    return;
  }
  // Shown again, the tab closed away from its link loads its link, not the page it was on.
  run.Expect(CurrentUrlOf(run.tab.Get()) == PageB(), "woke_at_link");
  run.Expect(!IsAsleep(*run.tab.Get()), "awake");
  run.Expect(!GetTabCustom(run.tab.Get()).wakes_at_link, "wakes_at_link_cleared");
  if (base::CommandLine::ForCurrentProcess()->HasSwitch(kSnapshotSwitch)) {
    ReportDemo(kNamesMode, run.ok, run.detail + " (captured)");
    MaybeScheduleUiSnapshot(
        views::Widget::GetWidgetForNativeWindow(run.browser->GetWindow()->GetNativeWindow()),
        kSnapshotSwitch);
    return;
  }
  ReportDemo(kNamesMode, run.ok, run.detail);
}

void NamesSaved() {
  NamesRun& run = TheNamesRun();
  if (!run.browser || !run.tab.Get()) {
    ReportDemo(kNamesMode, false, "the tab went away");
    return;
  }
  // The space's saved tabs carry the name, the link and that it wakes at its link.
  SidebarController* controller = SidebarController::FromBrowser(run.browser.get());
  const base::DictValue& all = g_browser_process->local_state()->GetDict("lb.space_tabs");
  const base::ListValue* saved =
      controller ? all.FindList(controller->GetActiveSpaceId()) : nullptr;
  bool saved_ok = false;
  const base::ListValue empty;
  for (const base::Value& record : saved ? *saved : empty) {
    const base::DictValue* dict = record.GetIfDict();
    const std::string* name = dict ? dict->FindString("name") : nullptr;
    const std::string* link = dict ? dict->FindString("pinned_url") : nullptr;
    saved_ok = saved_ok || (name && *name == "Docs" && link && GURL(*link) == PageB() &&
                            dict->FindBool("wakes_at_link").value_or(false));
  }
  run.Expect(saved_ok, "saved_with_space");
  // Show it again, as a click on its row does.
  run.Model()->ActivateTabAt(
      run.Index(), TabStripUserGestureDetails(TabStripUserGestureDetails::GestureType::kOther));
  PostDemoTask(base::BindOnce(&NamesFinish), base::Seconds(2));
}

void NamesUsedPage() {
  NamesRun& run = TheNamesRun();
  if (!run.tab.Get()) {
    ReportDemo(kNamesMode, false, "the tab went away");
    return;
  }
  run.Expect(GetTabCustom(run.tab.Get()).pinned_url == PageB(), "page_became_link");
  run.Expect(!HasLeftPinnedUrl(run.tab.Get()), "on_link_again");
  run.detail += " menu_on_link=[" + run.MenuItems() + "]";
  // Leave the link, then drag the tab below "Tabs" and back up: the drag unpins and pins it
  // again on the way, which must not touch its link.
  Load(run.tab.Get(), PageA());
  PostDemoTask(base::BindOnce(&NamesDragAcross), base::Seconds(2));
}

void NamesDragAcross() {
  NamesRun& run = TheNamesRun();
  TabView* row =
      run.browser && run.tab.Get() ? FindTabViewForDemo(run.browser.get(), run.tab.Get()) : nullptr;
  SectionHeadingView* tabs =
      run.browser ? FindTabsHeading(WindowViewForDemo(run.browser.get())) : nullptr;
  if (!row || !tabs) {
    ReportDemo(kNamesMode, false, run.detail + " no row to drag, or no Tabs heading");
    return;
  }
  const int from = row->GetBoundsInScreen().CenterPoint().y();
  const int below = tabs->GetBoundsInScreen().bottom() + 30;
  run.window_before_drag = run.browser->GetWindow()->GetBounds();
  // Below "Tabs" the tab is unpinned; back up, pinned again. The tab moves, not the window
  // (dragging a window's only tab moved the window in Chromium: patches/lb/no-tab-detach.patch).
  views::ViewTracker tracker(row);
  const bool down = StartViewDragForDemo(row, DragPathForDemo(from, below));
  run.Expect(down && run.tab.Get() && !run.tab.Get()->IsPinned(), "unpinned_below_tabs");
  const bool up = down && tracker.view() &&
                  ContinueViewDragForDemo(tracker.view(), DragPathForDemo(below, from));
  run.Expect(up, "dragged_back_up");
  EndTabDragForDemo(run.browser.get(), /*drop=*/true);
  PostDemoTask(base::BindOnce(&NamesDragged), base::Seconds(1));
}

void NamesDragged() {
  NamesRun& run = TheNamesRun();
  if (!run.tab.Get()) {
    ReportDemo(kNamesMode, false, "the tab went away");
    return;
  }
  run.Expect(run.only_tab, "only_tab");
  run.Expect(run.browser && run.browser->GetWindow()->GetBounds() == run.window_before_drag,
             "window_stays_put");
  run.Expect(run.tab.Get()->IsPinned(), "pinned_after_drag");
  run.Expect(GetTabCustom(run.tab.Get()).pinned_url == PageB(), "link_kept_through_drag");
  // Put it to sleep, as closing it does: it gets a new page, and keeps its name and link.
  run.contents_before_sleep = run.tab.Get()->GetContents();
  SleepPinnedTabs(*run.Model(), {run.tab.Get()});
  PostDemoTask(base::BindOnce(&NamesSlept), base::Seconds(2));
}

void NamesSlept() {
  NamesRun& run = TheNamesRun();
  if (!run.tab.Get()) {
    ReportDemo(kNamesMode, false, "the tab went away");
    return;
  }
  run.Expect(IsAsleep(*run.tab.Get()), "asleep");
  run.detail += std::string(" new_page_when_asleep=") +
                (run.tab.Get()->GetContents() != run.contents_before_sleep ? "1" : "0");
  run.Expect(run.RowTitle() == u"Docs", "name_kept_asleep");
  // Unnamed, asleep away from its link (page B), it would show its link's title again.
  run.Expect(TabTitleWithoutName(run.tab.Get(), u"Alpha page") == u"Beta page",
             "unnamed_asleep_shows_link_title");
  run.Expect(GetTabCustom(run.tab.Get()).pinned_url == PageB(), "link_kept_asleep");
  run.Expect(
      GetTabCustomSessionData(run.tab.Get()->GetContents()).find("Docs") != std::string::npos,
      "session_data_for_new_page");
  // Closed on page A, away from its link (page B): it wakes at its link.
  run.Expect(GetTabCustom(run.tab.Get()).wakes_at_link, "wakes_at_link");
  run.Expect(GetTabCustomSessionData(run.tab.Get()->GetContents()).find("wakes_at_link") !=
                 std::string::npos,
             "wakes_at_link_in_session");
  PostDemoTask(base::BindOnce(&NamesSaved), base::Seconds(3));  // the space saves its tabs
}

void NamesLeftAgain() {
  NamesRun& run = TheNamesRun();
  if (!run.tab.Get()) {
    ReportDemo(kNamesMode, false, "the tab went away");
    return;
  }
  run.Run(TabNameCommand::kUsePageAsPinnedUrl);
  PostDemoTask(base::BindOnce(&NamesUsedPage), base::Seconds(1));
}

void NamesWentBack() {
  NamesRun& run = TheNamesRun();
  if (!run.tab.Get()) {
    ReportDemo(kNamesMode, false, "the tab went away");
    return;
  }
  run.Expect(CurrentUrlOf(run.tab.Get()) == PageA(), "back_to_link");
  run.Expect(!HasLeftPinnedUrl(run.tab.Get()), "on_link");
  Load(run.tab.Get(), PageB());
  PostDemoTask(base::BindOnce(&NamesLeftAgain), base::Seconds(2));
}

void NamesLeftLink() {
  NamesRun& run = TheNamesRun();
  if (!run.tab.Get()) {
    ReportDemo(kNamesMode, false, "the tab went away");
    return;
  }
  run.Expect(HasLeftPinnedUrl(run.tab.Get()), "left_link");
  const std::string menu = run.MenuItems();
  run.detail += " menu_left=[" + menu + "]";
  run.Expect(menu == "900:1 901:1 902:1", "menu_left_ok");
  run.Expect(run.RowTitle() == u"Docs", "name_kept_on_other_page");
  // Its link keeps its title; unnamed and open, the row would follow the page it shows
  // (docs/ux.md §6).
  run.Expect(GetTabCustom(run.tab.Get()).pinned_title == u"Alpha page", "link_title_kept");
  run.Expect(TabTitleWithoutName(run.tab.Get(), u"Beta page") == u"Beta page",
             "unnamed_follows_page");
  Load(run.tab.Get(), PageA());
  PostDemoTask(base::BindOnce(&NamesWentBack), base::Seconds(2));
}

void NamesPinned() {
  NamesRun& run = TheNamesRun();
  if (!run.tab.Get()) {
    ReportDemo(kNamesMode, false, "the tab went away");
    return;
  }
  run.Expect(run.tab.Get()->IsPinned(), "pinned");
  run.Expect(GetTabCustom(run.tab.Get()).pinned_url == PageA(), "link_is_page_when_pinned");
  const std::string menu = run.MenuItems();
  run.detail += " menu_pinned=[" + menu + "]";
  run.Expect(menu == "900:1 901:1 902:0", "menu_pinned_ok");
  Load(run.tab.Get(), PageB());
  PostDemoTask(base::BindOnce(&NamesLeftLink), base::Seconds(2));
}

void NamesRenamedInBar() {
  NamesRun& run = TheNamesRun();
  if (!run.tab.Get()) {
    ReportDemo(kNamesMode, false, "the tab went away");
    return;
  }
  run.Expect(run.RowTitle() == u"Docs", "renamed_in_bar");
  // VoiceOver reads it by its name too.
  run.Expect(tabs::GetAccessibleTabLabel(run.tab.Get(), /*is_for_tab=*/true).find(u"Docs") !=
                 std::u16string::npos,
             "accessible_name");
  run.Expect(
      GetTabCustomSessionData(run.tab.Get()->GetContents()).find("Docs") != std::string::npos,
      "session_data");
  run.Model()->SetTabPinned(run.Index(), true);
  PostDemoTask(base::BindOnce(&NamesPinned), base::Seconds(1));
}

void NamesBarOpen() {
  NamesRun& run = TheNamesRun();
  const std::optional<std::u16string> text = CommandBarTextForTesting();
  run.detail += " bar_text=" + (text ? base::UTF16ToUTF8(*text) : std::string("(no bar)"));
  run.Expect(text == u"My Notes", "bar_starts_with_name");
  run.Expect(RunFirstCommandBarResultForTesting(u"  Docs "), "bar_ran");
  PostDemoTask(base::BindOnce(&NamesRenamedInBar), base::Seconds(1));
}

void NamesRenamed() {
  NamesRun& run = TheNamesRun();
  if (!run.tab.Get()) {
    ReportDemo(kNamesMode, false, "the tab went away");
    return;
  }
  run.Expect(run.RowTitle() == u"My Notes", "row_shows_name");
  const std::string menu = run.MenuItems();
  run.detail += " menu_today=[" + menu + "]";
  run.Expect(menu == "900:1", "menu_today_ok");
  run.Run(TabNameCommand::kRename);  // opens the command bar on the tab's name
  PostDemoTask(base::BindOnce(&NamesBarOpen), base::Seconds(1));
}

void NamesLoaded() {
  NamesRun& run = TheNamesRun();
  if (!run.tab.Get()) {
    ReportDemo(kNamesMode, false, "the tab went away");
    return;
  }
  run.Expect(run.RowTitle() == u"Alpha page", "row_shows_page_title");
  RenameTab(run.tab.Get(), u"  My \n Notes ");
  PostDemoTask(base::BindOnce(&NamesRenamed), base::Milliseconds(500));
}

void RunTabNamesDemo(BrowserWindowInterface* browser) {
  FailDemoAfter(kNamesMode, base::Seconds(40));
  tabs::TabInterface* tab = browser->GetTabStripModel()->GetActiveTab();
  if (!tab) {
    ReportDemo(kNamesMode, false, "no tab");
    return;
  }
  if (tab->IsPinned()) {
    browser->GetTabStripModel()->SetTabPinned(browser->GetTabStripModel()->GetIndexOfTab(tab),
                                              false);
  }
  SetTabCustom(tab, TabCustom());  // a name left by an earlier run
  NamesRun& run = TheNamesRun();
  // The window's only tab: its drag across "Tabs" below moves the tab, not the window
  // (patches/lb/no-tab-detach.patch). Tabs left by an earlier run go.
  TabStripModel* model = browser->GetTabStripModel();
  for (int tries = model->count(); tries > 0 && model->count() > 1; --tries) {
    tabs::TabInterface* other = model->GetTabAtIndex(model->GetTabAtIndex(0) == tab ? 1 : 0);
    if (other->IsPinned()) {
      model->SetTabPinned(model->GetIndexOfTab(other), false);  // closed for good, not asleep
    }
    model->CloseWebContentsAt(model->GetIndexOfTab(other), TabCloseTypes::CLOSE_NONE);
  }
  run.only_tab = model->count() == 1;
  run.browser = browser->GetWeakPtr();
  run.tab = tab->GetHandle();
  Load(tab, PageA());
  PostDemoTask(base::BindOnce(&NamesLoaded), base::Seconds(2));
}

// --------------------------------------------------------------- load-progress

struct ProgressRun : DemoChecks {
  base::WeakPtr<BrowserWindowInterface> browser;

  void Expect(bool condition, const std::string& what) { Check(condition, what); }
};

ProgressRun& TheProgressRun() {
  static base::NoDestructor<ProgressRun> run;
  return *run;
}

// The line runs along the toolbar's bottom edge, as wide as the page card under it.
void ExpectLineOnThePage(ProgressRun& run, const std::string& when) {
  BrowserView* view = BrowserView::GetBrowserViewForBrowser(run.browser.get());
  const std::optional<LoadProgressLineShown> shown =
      GetLoadProgressLineForTesting(run.browser.get());
  if (!view || !shown) {
    run.Expect(false, "line_" + when);
    return;
  }
  const gfx::Rect card = view->multi_contents_view()->GetBoundsInScreen();
  const gfx::Rect toolbar = view->toolbar()->GetBoundsInScreen();
  run.detail += " " + when + "=[" + shown->bounds.ToString() + " card " + card.ToString() + "]";
  // Along the toolbar row's bottom, or, with the toolbar in the sidebar, just above the card, or
  // along its top where it has no margin above it (fullscreen); in the window either way.
  const bool in_sidebar = IsToolbarInSidebar(view->toolbar());
  const gfx::Rect window = view->GetBoundsInScreen();
  const bool above_card =
      shown->bounds.bottom() < card.y() && shown->bounds.bottom() >= card.y() - kContentsCardInset;
  const bool card_top = card.y() - window.y() < LoadProgressHeight() + kContentsCardInset / 2 &&
                        shown->bounds.y() == card.y();
  run.Expect(
      shown->bounds.height() == LoadProgressHeight() && window.Contains(shown->bounds) &&
          (in_sidebar ? above_card || card_top : shown->bounds.bottom() == toolbar.bottom()) &&
          shown->bounds.x() == card.x() && shown->bounds.width() == card.width(),
      "line_on_page_" + when + (in_sidebar ? "_sidebar_toolbar" : ""));
}

// The sidebar's toggle in the window, and the window's close button (empty without one).
std::pair<gfx::Rect, gfx::Rect> ToggleAndCloseButton(BrowserWindowInterface* browser) {
  VerticalTabStripRegionView* region = Region(browser);
  views::View* toggle = region ? region->GetTopContainer()->GetCollapseButton() : nullptr;
  if (!toggle) {
    return {};
  }
  return {toggle->ConvertRectToWidget(toggle->GetLocalBounds()),
          CloseButtonBoundsForTesting(region->GetWidget())};
}

void ProgressLeftFullscreen() {
  ProgressRun& run = TheProgressRun();
  if (!run.browser) {
    return;
  }
  ExpectLineOnThePage(run, "after_fullscreen");
  // Out of fullscreen the row's buttons start after the window buttons again.
  const auto [toggle, close] = ToggleAndCloseButton(run.browser.get());
  run.detail += " toggle_after_fullscreen=" + toggle.ToString() + " close=" + close.ToString();
  run.Expect(!close.IsEmpty() && toggle.x() >= close.right(), "row_inset_back_after_fullscreen");
  ReportDemo(kProgressMode, run.ok, run.detail);
}

void ProgressFullscreenHidden() {
  ProgressRun& run = TheProgressRun();
  VerticalTabStripRegionView* region = run.browser ? Region(run.browser.get()) : nullptr;
  if (!region) {
    return;
  }
  // Hidden in fullscreen: the window buttons are macOS's, in the title bar it reveals.
  run.Expect(WindowButtonsShownForTesting(region->GetWidget()), "buttons_in_fullscreen_hidden");
  tabs::VerticalTabStripStateController::From(run.browser.get())->RequestCollapse(false);
  chrome::ExecuteCommand(run.browser.get(), IDC_FULLSCREEN);
  PostDemoTask(base::BindOnce(&ProgressLeftFullscreen), base::Seconds(3));
}

void ProgressFullscreen() {
  ProgressRun& run = TheProgressRun();
  if (!run.browser) {
    return;
  }
  // macOS fullscreen moves the toolbar's parent into a widget of its own: the line must follow the
  // page there (it used to convert between the two widgets' views, a CHECK failure).
  run.Expect(run.browser->GetWindow()->IsFullscreen(), "fullscreen");
  ExpectLineOnThePage(run, "fullscreen");
  // No window buttons in the row in fullscreen: its buttons start at its edge.
  const auto [toggle, close] = ToggleAndCloseButton(run.browser.get());
  BrowserView* view = BrowserView::GetBrowserViewForBrowser(run.browser.get());
  const int toolbar_x =
      view ? view->toolbar()->ConvertRectToWidget(view->toolbar()->GetLocalBounds()).x() : 0;
  run.detail += " toggle_in_fullscreen=" + toggle.ToString() +
                " toolbar_x=" + base::NumberToString(toolbar_x);
  run.Expect(!toggle.IsEmpty() && toggle.x() - toolbar_x < 40, "row_inset_follows_fullscreen");
  tabs::VerticalTabStripStateController::From(run.browser.get())->RequestCollapse(true);
  PostDemoTask(base::BindOnce(&ProgressFullscreenHidden), base::Seconds(2));
}

void ProgressHidden() {
  ProgressRun& run = TheProgressRun();
  if (!run.browser) {
    return;
  }
  ExpectLineOnThePage(run, "hidden_sidebar");
  tabs::VerticalTabStripStateController::From(run.browser.get())->RequestCollapse(false);
  chrome::ExecuteCommand(run.browser.get(), IDC_FULLSCREEN);
  PostDemoTask(base::BindOnce(&ProgressFullscreen), base::Seconds(3));
}

void ProgressForced() {
  ProgressRun& run = TheProgressRun();
  if (!run.browser) {
    return;
  }
  // Halfway-ish through a load: the drawn part is that much of the line.
  SetLoadProgressForTesting(run.browser.get(), {.loading = true, .progress = 0.6});
  const std::optional<LoadProgressLineShown> shown =
      GetLoadProgressLineForTesting(run.browser.get());
  run.Expect(shown && shown->opacity == 1.0f &&
                 std::abs(shown->filled.width() - 0.6 * shown->bounds.width()) <= 1 &&
                 shown->filled.x() == shown->bounds.x(),
             "fills_its_progress");
  if (base::CommandLine::ForCurrentProcess()->HasSwitch(kProgressSnapshotSwitch)) {
    ReportDemo(kProgressMode, run.ok, run.detail + " (captured at 60%)");
    MaybeScheduleUiSnapshot(
        views::Widget::GetWidgetForNativeWindow(run.browser->GetWindow()->GetNativeWindow()),
        kProgressSnapshotSwitch);
    return;
  }
  SetLoadProgressForTesting(run.browser.get(), PageLoad());
  // Hidden sidebar: the line still runs along the page card, which now starts at the edge band.
  tabs::VerticalTabStripStateController::From(run.browser.get())->RequestCollapse(true);
  PostDemoTask(base::BindOnce(&ProgressHidden), base::Seconds(2));
}

void ProgressLoaded() {
  ProgressRun& run = TheProgressRun();
  if (!run.browser) {
    return;
  }
  const std::optional<LoadProgressLineShown> shown =
      GetLoadProgressLineForTesting(run.browser.get());
  run.Expect(shown && !shown->line.visible && shown->filled.IsEmpty(), "gone_after_load");
  ProgressForced();
}

void RunLoadProgressDemo(BrowserWindowInterface* browser) {
  FailDemoAfter(kProgressMode, base::Seconds(30));
  ProgressRun& run = TheProgressRun();
  run.browser = browser->GetWeakPtr();
  tabs::TabInterface* tab = browser->GetTabStripModel()->GetActiveTab();
  if (!tab || !GetLoadProgressLineForTesting(browser)) {
    ReportDemo(kProgressMode, false, "no tab, or no load progress line");
    return;
  }
  ExpectLineOnThePage(run, "shown_sidebar");
  // A page starting to load shows the line at once.
  Load(tab, PageA());
  const std::optional<LoadProgressLineShown> shown = GetLoadProgressLineForTesting(browser);
  run.Expect(shown && shown->line.visible && shown->line.fraction > 0 && !shown->line.finishing,
             "shows_while_loading");
  PostDemoTask(base::BindOnce(&ProgressLoaded), base::Seconds(2));
}

// --------------------------------------------------------------- other-apps

// Pages that never load (nothing listens on port 9): a little window shows its address anyway.
GURL OtherAppPage(const char* path) {
  return GURL(std::string("http://127.0.0.1:9/") + path);
}

struct OtherAppsRun : DemoChecks {
  base::WeakPtr<BrowserWindowInterface> browser;

  void Expect(bool condition, const std::string& what) { Check(condition, what); }
};

OtherAppsRun& TheOtherAppsRun() {
  static base::NoDestructor<OtherAppsRun> run;
  return *run;
}

// The profile's little window showing `url`, if one does.
BrowserWindowInterface* LittleWindowShowing(Profile* profile, const GURL& url) {
  BrowserWindowInterface* found = nullptr;
  ForEachCurrentBrowserWindowInterfaceOrderedByActivation([&](BrowserWindowInterface* window) {
    content::WebContents* shown = window->GetTabStripModel()->GetActiveWebContents();
    if (window->GetProfile() == profile && WindowKindOf(window) == WindowKind::kLittle && shown &&
        shown->GetVisibleURL() == url) {
      found = window;
      return false;
    }
    return true;
  });
  return found;
}

void OtherAppsCheck() {
  OtherAppsRun& run = TheOtherAppsRun();
  if (!run.browser) {
    return;
  }
  Profile* profile = run.browser->GetProfile();
  run.Expect(LittleWindowShowing(profile, OtherAppPage("mail")) != nullptr,
             "mail_link_in_little_window");
  run.Expect(LittleWindowShowing(profile, OtherAppPage("script")) != nullptr,
             "command_line_link_in_little_window");
  run.Expect(LittleWindowShowing(profile, OtherAppPage("mixed")) == nullptr,
             "mixed_command_line_left_to_chromium");
  // Close the little windows it opened.
  for (const char* path : {"mail", "script"}) {
    if (BrowserWindowInterface* little = LittleWindowShowing(profile, OtherAppPage(path))) {
      little->GetWindow()->Close();
    }
  }
  ReportDemo(kOtherAppsMode, run.ok, run.detail);
}

void RunOtherAppsDemo(BrowserWindowInterface* browser) {
  FailDemoAfter(kOtherAppsMode, base::Seconds(20));
  OtherAppsRun& run = TheOtherAppsRun();
  run.browser = browser->GetWeakPtr();
  Profile* profile = browser->GetProfile();
  // Links handed over by macOS (a mail link): the web page opens in a little window, a browser page
  // is left to open as a tab.
  StartupTabs links;
  links.emplace_back(OtherAppPage("mail"));
  links.emplace_back(GURL("chrome://version/"));
  const StartupTabs rest = OpenLinksFromOtherAppsInLittleWindows(profile, links);
  run.Expect(rest.size() == 1 && rest[0].url == GURL("chrome://version/"),
             "browser_page_left_as_tab");
  // A second launch's command line with a link: a little window, nothing left to Chromium.
  base::CommandLine script(base::CommandLine::NO_PROGRAM);
  script.AppendArg(OtherAppPage("script").spec());
  run.Expect(OpenCommandLineLinksInLittleWindows(profile, script, base::FilePath()),
             "command_line_taken");
  // One with a page that opens as a tab too (about:blank; Chromium drops chrome:// pages from a
  // command line): all of it goes to Chromium (here: not opened at all).
  base::CommandLine mixed(base::CommandLine::NO_PROGRAM);
  mixed.AppendArg(OtherAppPage("mixed").spec());
  mixed.AppendArg("about:blank");
  run.Expect(!OpenCommandLineLinksInLittleWindows(profile, mixed, base::FilePath()),
             "mixed_command_line_not_taken");
  PostDemoTask(base::BindOnce(&OtherAppsCheck), base::Seconds(2));
}

// --------------------------------------------------------------- sidebar-toolbar

struct ToolbarRun : DemoChecks {
  base::WeakPtr<BrowserWindowInterface> browser;
  GURL page;
  std::unique_ptr<ExpandOnHoverLock> slide_in;
  // A popup left open from the slid-in sidebar's toolbar.
  std::unique_ptr<views::BubbleDialogDelegate> bubble;
  std::unique_ptr<views::Widget> bubble_widget;
  // The toggle's lowest opacity while the sidebar hides.
  float toggle_opacity = 1.0f;

  void Expect(bool condition, const std::string& what) { Check(condition, what); }
};

ToolbarRun& TheToolbarRun() {
  static base::NoDestructor<ToolbarRun> run;
  return *run;
}

void ToolbarWebAddress() {
  ToolbarRun& run = TheToolbarRun();
  BrowserView* view =
      run.browser ? BrowserView::GetBrowserViewForBrowser(run.browser.get()) : nullptr;
  if (!view) {
    ReportDemo(kToolbarMode, false, "the window went away");
    return;
  }
  const std::u16string shown =
      view->toolbar()->location_bar_view()->GetLocationBarModel()->GetURLForDisplay();
  run.detail += " web_address=" + base::UTF16ToUTF8(shown);
  run.Expect(shown == u"lb-demo.invalid", "web_page_shows_domain_only");
  ReportDemo(kToolbarMode, run.ok, run.detail);
}

void ToolbarBackInSidebar() {
  ToolbarRun& run = TheToolbarRun();
  BrowserView* view =
      run.browser ? BrowserView::GetBrowserViewForBrowser(run.browser.get()) : nullptr;
  if (!view) {
    ReportDemo(kToolbarMode, false, "the window went away");
    return;
  }
  run.Expect(IsToolbarInSidebar(view->toolbar()), "back_in_sidebar_with_sidebar");
  // Moved back in, the window buttons sit on its row again: the title bar is measured anew.
  {
    ToolbarView* toolbar = view->toolbar();
    const gfx::Rect close = CloseButtonBoundsForTesting(view->GetWidget());
    const gfx::Rect reload =
        toolbar->reload_button()->ConvertRectToWidget(toolbar->reload_button()->GetLocalBounds());
    run.detail += " back: close=" + close.ToString() + " reload=" + reload.ToString();
    run.Expect(!close.IsEmpty() &&
                   std::abs(close.CenterPoint().y() - reload.CenterPoint().y()) <= 3 &&
                   toolbar->height() == toolbar->GetPreferredSize().height(),
               "buttons_on_row_after_moving_back");
  }
  if (VerticalTabStripRegionView* region = Region(run.browser.get())) {
    run.Expect(region->GetTopContainer()->GetCollapseButton()->parent() == view->toolbar(),
               "toggle_back_in_toolbar_row");
  }
  // Last, a web page: its address shows the domain only.
  chrome::AddAndReturnTabAt(run.browser.get(), GURL("http://lb-demo.invalid/a/b?c=1"), -1,
                            /*foreground=*/true);
  PostDemoTask(base::BindOnce(&ToolbarWebAddress), base::Seconds(1));
}

void ToolbarOnTop() {
  ToolbarRun& run = TheToolbarRun();
  BrowserView* view =
      run.browser ? BrowserView::GetBrowserViewForBrowser(run.browser.get()) : nullptr;
  if (!view) {
    ReportDemo(kToolbarMode, false, "the window went away");
    return;
  }
  run.Expect(!IsToolbarInSidebar(view->toolbar()) &&
                 view->toolbar()->parent() == view->top_container() &&
                 view->top_container()->height() > 0,
             "tabs_on_top_toolbar_row");
  run.Expect(!view->toolbar()->avatar_toolbar_button() ||
                 !view->toolbar()->avatar_toolbar_button()->GetVisible(),
             "no_profile_button_on_top");
  // The strip's top row has its toggle and Tab Search back.
  if (VerticalTabStripRegionView* region = Region(run.browser.get())) {
    run.Expect(
        region->GetTopContainer()->GetCollapseButton()->parent() == region->GetTopContainer() &&
            region->GetTopContainer()->GetComboButton()->parent() == region->GetTopContainer(),
        "top_row_buttons_back");
  }
  tabs::VerticalTabStripStateController::From(run.browser.get())->SetVerticalTabsEnabled(true);
  PostDemoTask(base::BindOnce(&ToolbarBackInSidebar), base::Seconds(2));
}

void ToolbarSlidOut() {
  ToolbarRun& run = TheToolbarRun();
  VerticalTabStripRegionView* region = run.browser ? Region(run.browser.get()) : nullptr;
  if (!region) {
    ReportDemo(kToolbarMode, false, "the window went away");
    return;
  }
  run.Expect(!WindowButtonsShownForTesting(region->GetWidget()), "buttons_hide_again");
  auto* state = tabs::VerticalTabStripStateController::From(run.browser.get());
  state->RequestCollapse(false);
  // Tabs on top: Chromium's toolbar row above the page again.
  state->SetVerticalTabsEnabled(false);
  PostDemoTask(base::BindOnce(&ToolbarOnTop), base::Seconds(2));
}

void CloseHeldPopup(ToolbarRun& run) {
  if (run.bubble_widget) {
    run.bubble_widget->CloseNow();
    run.bubble_widget.reset();
  }
  run.bubble.reset();
}

void ToolbarShownWithPopup() {
  ToolbarRun& run = TheToolbarRun();
  VerticalTabStripRegionView* region = run.browser ? Region(run.browser.get()) : nullptr;
  if (!region) {
    ReportDemo(kToolbarMode, false, "the window went away");
    return;
  }
  // Shown, with the popup still open: nothing is left to watch.
  run.Expect(!region->lb_popup_timer_running_for_testing(), "popup_timer_stops_when_shown");
  CloseHeldPopup(run);
  tabs::VerticalTabStripStateController::From(run.browser.get())->RequestCollapse(true);
  PostDemoTask(base::BindOnce(&ToolbarSlidOut), base::Seconds(2));
}

void ToolbarHeldByPopup() {
  ToolbarRun& run = TheToolbarRun();
  VerticalTabStripRegionView* region = run.browser ? Region(run.browser.get()) : nullptr;
  if (!region) {
    ReportDemo(kToolbarMode, false, "the window went away");
    return;
  }
  // Chromium slides it in and out only while the window is active.
  if (region->GetWidget()->ShouldPaintAsActive()) {
    run.Expect(region->is_expanded_on_hover() && region->lb_popup_timer_running_for_testing(),
               "popup_holds_it_out");
  } else {
    run.detail += " popup_holds_it_out=(not checked: the window isn't active)";
  }
  // Shown while the popup is open.
  tabs::VerticalTabStripStateController::From(run.browser.get())->RequestCollapse(false);
  PostDemoTask(base::BindOnce(&ToolbarShownWithPopup), base::Seconds(1));
}

void ToolbarSlidIn() {
  ToolbarRun& run = TheToolbarRun();
  VerticalTabStripRegionView* region = run.browser ? Region(run.browser.get()) : nullptr;
  BrowserView* view =
      run.browser ? BrowserView::GetBrowserViewForBrowser(run.browser.get()) : nullptr;
  if (!region || !view) {
    ReportDemo(kToolbarMode, false, "the window went away");
    return;
  }
  run.Expect(region->is_expanded_on_hover(), "slid_in");
  run.Expect(WindowButtonsShownForTesting(region->GetWidget()), "buttons_show_slid_in");
  // A popup hanging from the toolbar in the slid-in sidebar keeps it out; closed, it doesn't.
  views::BubbleDialogDelegate bubble(view->toolbar()->reload_button(),
                                     views::BubbleBorder::TOP_LEFT);
  bubble.SetButtons(static_cast<int>(ui::mojom::DialogButton::kNone));
  bubble.SetContentsView(std::make_unique<views::View>());
  std::unique_ptr<views::Widget> widget = views::BubbleDialogDelegate::CreateBubble(&bubble);
  widget->ShowInactive();
  run.Expect(KeepsSidebarOutForPopup(region, /*sidebar_hidden=*/true), "popup_keeps_it_out");
  widget->CloseNow();
  widget.reset();
  run.Expect(!KeepsSidebarOutForPopup(region, true), "closed_popup_doesnt");
  // A tab's hover card isn't a popup: it goes as the pointer leaves the tab.
  if (TabView* row =
          FindTabViewForDemo(run.browser.get(), run.browser->GetTabStripModel()->GetActiveTab())) {
    TabHoverCardBubbleView::InitParams params;
    params.use_animation = false;
    params.show_image_preview = false;
    auto* card = new TabHoverCardBubbleView(row, params);  // owned by its widget
    card->GetWidget()->ShowInactive();
    run.Expect(!KeepsSidebarOutForPopup(region, true), "hover_card_doesnt_keep_it_out");
    card->GetWidget()->CloseNow();
  } else {
    run.Expect(false, "hover_card_doesnt_keep_it_out");
  }
  // One left open: the pointer leaves, and it keeps the sidebar out.
  run.bubble = std::make_unique<views::BubbleDialogDelegate>(view->toolbar()->reload_button(),
                                                             views::BubbleBorder::TOP_LEFT);
  run.bubble->SetButtons(static_cast<int>(ui::mojom::DialogButton::kNone));
  run.bubble->SetContentsView(std::make_unique<views::View>());
  run.bubble_widget = views::BubbleDialogDelegate::CreateBubble(run.bubble.get());
  run.bubble_widget->ShowInactive();
  run.slide_in.reset();
  region->OnMouseExited(ui::MouseEvent(ui::EventType::kMouseExited, gfx::PointF(), gfx::PointF(),
                                       base::TimeTicks::Now(), ui::EF_NONE, ui::EF_NONE));
  PostDemoTask(base::BindOnce(&ToolbarHeldByPopup), base::Seconds(1));
}

void ToolbarHidden() {
  ToolbarRun& run = TheToolbarRun();
  VerticalTabStripRegionView* region = run.browser ? Region(run.browser.get()) : nullptr;
  if (!region) {
    ReportDemo(kToolbarMode, false, "the window went away");
    return;
  }
  run.Expect(!WindowButtonsShownForTesting(region->GetWidget()), "buttons_hide_with_sidebar");
  // The toggle in the toolbar's row doesn't fade while the sidebar hides, as the strip's own
  // top row does.
  run.detail += " toggle_opacity_min=" + base::NumberToString(run.toggle_opacity);
  run.Expect(run.toggle_opacity == 1.0f, "toggle_stays_while_hiding");
  // Slid in, as the pointer at the edge does.
  run.slide_in = region->GetExpandOnHoverLock(ExpandOnHoverLockType::kKeepExpanded);
  PostDemoTask(base::BindOnce(&ToolbarSlidIn), base::Seconds(2));
}

// Notes the toggle's lowest opacity, every frame for `ticks` frames.
void WatchToggleOpacity(int ticks) {
  ToolbarRun& run = TheToolbarRun();
  VerticalTabStripRegionView* region = run.browser ? Region(run.browser.get()) : nullptr;
  views::View* toggle = region ? region->GetTopContainer()->GetCollapseButton() : nullptr;
  if (!toggle || ticks == 0) {
    return;
  }
  if (toggle->layer()) {
    run.toggle_opacity = std::min(run.toggle_opacity, toggle->layer()->opacity());
  }
  PostDemoTask(base::BindOnce(&WatchToggleOpacity, ticks - 1), base::Milliseconds(16));
}

void ToolbarPlaced() {
  ToolbarRun& run = TheToolbarRun();
  BrowserView* view =
      run.browser ? BrowserView::GetBrowserViewForBrowser(run.browser.get()) : nullptr;
  VerticalTabStripRegionView* region = run.browser ? Region(run.browser.get()) : nullptr;
  if (!view || !region) {
    ReportDemo(kToolbarMode, false, "no window or sidebar");
    return;
  }
  ToolbarView* toolbar = view->toolbar();
  run.Expect(IsToolbarInSidebar(toolbar) && region->Contains(toolbar), "toolbar_in_sidebar");
  run.Expect(view->top_container()->height() == 0, "nothing_above_page");
  const gfx::Rect card = view->multi_contents_view()->bounds();
  run.detail += " card=" + card.ToString();
  run.Expect(card.y() == kContentsCardInset, "card_inset_at_top");
  LocationBarView* bar = toolbar->location_bar_view();
  run.Expect(
      bar && bar->GetVisible() &&
          bar->GetBoundsInScreen().y() > toolbar->reload_button()->GetBoundsInScreen().bottom(),
      "address_under_buttons");
  // The extensions' icons sit at the address's end (address-extensions-ui.patch), and a page that
  // isn't on the web shows its whole address (lb::AddressShowsDomainOnly).
  views::View* extensions = toolbar->extensions_container_for_testing();
  run.Expect(extensions && bar && bar->Contains(extensions), "extensions_in_address");
  run.Expect(bar && bar->GetLocationBarModel()->GetURLForDisplay().find(u"Toolbar") !=
                        std::u16string::npos,
             "data_page_shows_whole_address");
  run.Expect(WindowButtonsShownForTesting(region->GetWidget()), "buttons_shown");
  // One row with the window buttons, as in Arc: they sit centred on the toolbar's buttons, which
  // start after them with the strip's toggle, and Tab Search is at the row's end; the strip's own
  // top row is empty. The gap between them drags the window; a button doesn't.
  {
    VerticalTabStripTopContainer* top = region->GetTopContainer();
    const gfx::Rect close = CloseButtonBoundsForTesting(region->GetWidget());
    const gfx::Rect reload =
        toolbar->reload_button()->ConvertRectToWidget(toolbar->reload_button()->GetLocalBounds());
    views::View* toggle = top->GetCollapseButton();
    const gfx::Rect toggle_bounds = toggle->ConvertRectToWidget(toggle->GetLocalBounds());
    run.detail += " close=" + close.ToString() + " reload=" + reload.ToString() +
                  " toggle=" + toggle_bounds.ToString();
    run.Expect(toggle->parent() == toolbar && top->GetComboButton()->parent() == toolbar &&
                   top->height() == 0,
               "toggle_and_tab_search_in_toolbar_row");
    run.Expect(!close.IsEmpty() &&
                   std::abs(close.CenterPoint().y() - reload.CenterPoint().y()) <= 3 &&
                   toggle_bounds.x() >= close.right() && reload.x() > toggle_bounds.x(),
               "one_row_with_window_buttons");
    // The row's inset for the window buttons is the laid-out one: a space switch's slide (a layer
    // transform on the sidebar's content) doesn't change it.
    {
      views::View* sliding = toolbar->parent();
      const bool had_layer = sliding->layer() != nullptr;
      if (!had_layer) {
        sliding->SetPaintToLayer();
      }
      const int inset = SidebarToolbarLeadingInset(toolbar);
      gfx::Transform slide;
      slide.Translate(24, 0);
      sliding->layer()->SetTransform(slide);
      const int inset_sliding = SidebarToolbarLeadingInset(toolbar);
      sliding->layer()->SetTransform(gfx::Transform());
      if (!had_layer) {
        sliding->DestroyLayer();
      }
      run.detail += " inset=" + base::NumberToString(inset) +
                    " inset_sliding=" + base::NumberToString(inset_sliding);
      run.Expect(inset > 0 && inset_sliding == inset, "inset_ignores_slide");
    }
    // The row drags the window where it has no button: beside the window buttons, and in the gap
    // between the leading and trailing buttons when the sidebar is wide enough to have one.
    const gfx::Rect gap = SidebarToolbarGapForTesting(toolbar);
    run.detail += " gap=" + gap.ToString();
    views::NonClientView* frame = region->GetWidget()->non_client_view();
    const gfx::Point beside_buttons(toggle_bounds.x() - 4, toggle_bounds.CenterPoint().y());
    run.Expect(frame->NonClientHitTest(beside_buttons) == HTCAPTION &&
                   (gap.IsEmpty() || frame->NonClientHitTest(gap.CenterPoint()) == HTCAPTION) &&
                   frame->NonClientHitTest(reload.CenterPoint()) == HTCLIENT,
               "row_drags_window");
    // So does the margin above the page, right across the window; the page is the page's.
    const gfx::Rect card = view->multi_contents_view()->ConvertRectToWidget(
        view->multi_contents_view()->GetLocalBounds());
    run.detail += " card=" + card.ToString();
    run.Expect(card.y() > 0 &&
                   frame->NonClientHitTest(gfx::Point(card.CenterPoint().x(), card.y() - 2)) ==
                       HTCAPTION &&
                   frame->NonClientHitTest(gfx::Point(card.right() + 2, card.y() / 2)) ==
                       HTCAPTION &&
                   frame->NonClientHitTest(card.CenterPoint()) == HTCLIENT,
               "margin_above_page_drags_window");
    // An infobar laid out in that margin takes its own presses (its buttons, its ✕); the margin
    // beside it still drags. The container is placed there by hand: a real infobar needs
    // Chromium's allowlist.
    if (views::View* infobars = view->infobar_container(); infobars && card.y() > 4) {
      const bool was_visible = infobars->GetVisible();
      const gfx::Rect was_bounds = infobars->bounds();
      const gfx::Rect in_margin(card.x(), 0, card.width() / 2, card.y());
      infobars->SetVisible(true);
      infobars->SetBoundsRect(views::View::ConvertRectToTarget(
          view->GetWidget()->GetRootView(), infobars->parent(), in_margin));
      run.Expect(frame->NonClientHitTest(in_margin.CenterPoint()) == HTCLIENT &&
                     frame->NonClientHitTest(gfx::Point(in_margin.right() + 8, card.y() - 2)) ==
                         HTCAPTION,
                 "infobar_above_page_takes_its_presses");
      infobars->SetBoundsRect(was_bounds);
      infobars->SetVisible(was_visible);
    }
    // The toolbar is as tall as it asks to be, its address row in it: laid out with its margins
    // when it moved in, not left at its height from before.
    LocationBarView* address = toolbar->location_bar_view();
    run.Expect(toolbar->height() == toolbar->GetPreferredSize().height() && address &&
                   address->bounds().bottom() <= toolbar->height(),
               "toolbar_full_height");
    // No profile button: the space's icon is in the footer and beside its name already. The
    // sidebar opens, and can be narrowed, only to a width that fits the whole row.
    run.Expect(!toolbar->avatar_toolbar_button() || !toolbar->avatar_toolbar_button()->GetVisible(),
               "no_profile_button_in_row");
    const int inset =
        views::View::ConvertRectToTarget(toolbar, region, toolbar->GetLocalBounds()).x();
    const int row_needs = toolbar->GetPreferredSize().width() + 2 * inset;
    // Also with macOS 13-15's window buttons, which take 94 px with their margins (86 on 26).
    constexpr int kWidestWindowButtons = 94;
    const int window_buttons = base::ClampCeil(view->browser_widget()
                                                   ->GetFrameView()
                                                   ->GetBrowserLayoutParams()
                                                   .leading_exclusion.ContentWithPadding()
                                                   .width());
    const int widest_row_needs = row_needs + std::max(0, kWidestWindowButtons - window_buttons);
    run.detail += " row_needs=" + base::NumberToString(row_needs) +
                  " widest_row_needs=" + base::NumberToString(widest_row_needs);
    run.Expect(widest_row_needs <= tabs::kVerticalTabStripUncollapsedMinWidth &&
                   tabs::kVerticalTabStripDefaultUncollapsedWidth ==
                       tabs::kVerticalTabStripUncollapsedMinWidth,
               "opens_at_the_rows_width");
  }
  // Cmd+F's find bar opens at the page's top right, not at the address in the sidebar.
  chrome::ExecuteCommand(run.browser.get(), IDC_FIND);
  {
    FindBarController* find = FindBarController::From(run.browser.get());
    FindBar* find_bar = find ? find->find_bar() : nullptr;
    gfx::Point position;
    bool fully_visible = false;
    const bool shown =
        find_bar && find_bar->GetFindBarTesting() &&
        find_bar->GetFindBarTesting()->GetFindBarWindowInfo(&position, &fully_visible);
    const gfx::Rect page = view->multi_contents_view()->GetBoundsInScreen();
    run.detail += " find_bar_at=" + position.ToString() + " page=" + page.ToString();
    // Its window starts a little above the page, for its shadow.
    run.Expect(shown && position.x() > page.CenterPoint().x() && position.x() < page.right() &&
                   std::abs(position.y() - page.y()) <= 16,
               "find_bar_on_page");
    if (find) {
      find->EndFindSession(find_in_page::SelectionAction::kKeep, find_in_page::ResultAction::kKeep);
    }
  }
  // A click on the address opens the command bar on the page's address.
  if (bar && bar->omnibox_view()) {
    gfx::Point point = bar->omnibox_view()->GetLocalBounds().CenterPoint();
    views::View::ConvertPointToWidget(bar->omnibox_view(), &point);
    for (ui::EventType type : {ui::EventType::kMousePressed, ui::EventType::kMouseReleased}) {
      ui::MouseEvent event(type, point, point, base::TimeTicks::Now(), ui::EF_LEFT_MOUSE_BUTTON,
                           ui::EF_LEFT_MOUSE_BUTTON);
      bar->GetWidget()->OnMouseEvent(&event);
    }
  }
  const std::optional<std::u16string> text = CommandBarTextForTesting();
  run.Expect(text == base::UTF8ToUTF16(run.page.spec()), "address_click_edits");
  RunFirstCommandBarResultForTesting(base::UTF8ToUTF16(run.page.spec()));  // closes the bar
  // Hidden: the window's buttons go with the sidebar.
  auto* state = tabs::VerticalTabStripStateController::From(run.browser.get());
  state->RequestCollapse(true);
  run.toggle_opacity = 1.0f;
  WatchToggleOpacity(60);  // about a second, the animation's length and more
  PostDemoTask(base::BindOnce(&ToolbarHidden), base::Seconds(2));
}

void RunSidebarToolbarDemo(BrowserWindowInterface* browser) {
  FailDemoAfter(kToolbarMode, base::Seconds(30));
  ToolbarRun& run = TheToolbarRun();
  run.browser = browser->GetWeakPtr();
  run.page = GURL("data:text/html,<title>Toolbar</title>T");
  chrome::AddAndReturnTabAt(browser, run.page, -1, /*foreground=*/true);
  PostDemoTask(base::BindOnce(&ToolbarPlaced), base::Seconds(2));
}

// --------------------------------------------------------------- pinned-fresh

struct FreshRun {
  base::WeakPtr<BrowserWindowInterface> browser;
  tabs::TabHandle tab;
  std::u16string title_before;
  // What the page's script set (window.lbScript, "-" for none): a script the server sends with
  // a new value each time and `Cache-Control: no-cache`, so a copy must be checked first.
  std::string script_before;
  std::string slept;  // the tab's state asleep, for the log
};

// Reads the page's window.lbScript into `done` ("-" if the page has none).
void ReadFreshScript(content::WebContents* contents, base::OnceCallback<void(std::string)> done) {
  contents->GetPrimaryMainFrame()->ExecuteJavaScriptForTests(
      u"String(window.lbScript || '-')",
      base::BindOnce(
          [](base::OnceCallback<void(std::string)> done, base::Value value) {
            std::move(done).Run(value.is_string() ? value.GetString() : "-");
          },
          std::move(done)),
      content::ISOLATED_WORLD_ID_GLOBAL);
}

FreshRun& TheFreshRun() {
  static base::NoDestructor<FreshRun> run;
  return *run;
}

void FreshReport(std::string script_after);
void FreshSleep(std::string script_before);

void FreshWoke() {
  FreshRun& run = TheFreshRun();
  tabs::TabInterface* tab = run.tab.Get();
  if (!run.browser || !tab) {
    ReportDemo(kFreshMode, false, "the tab went away");
    return;
  }
  ReadFreshScript(tab->GetContents(), base::BindOnce(&FreshReport));
}

void FreshReport(std::string script_after) {
  FreshRun& run = TheFreshRun();
  tabs::TabInterface* tab = run.tab.Get();
  if (!run.browser || !tab) {
    ReportDemo(kFreshMode, false, "the tab went away");
    return;
  }
  const std::u16string after = tab->GetContents()->GetTitle();
  // Shown again, the page asks the server, which answers with a new title: not the cached copy.
  // Its script too (when the page has one): not the copy from before.
  const bool script_fresh = run.script_before == "-" || script_after != run.script_before;
  ReportDemo(
      kFreshMode, !after.empty() && after != run.title_before && !IsAsleep(*tab) && script_fresh,
      "before=" + base::UTF16ToUTF8(run.title_before) + " after=" + base::UTF16ToUTF8(after) +
          " script_before=" + run.script_before + " script_after=" + script_after +
          (run.script_before == "-" ? " (the page has no script: not checked)" : "") + " asleep: " +
          run.slept + " awake: discarded=" + (tab->GetContents()->WasDiscarded() ? "1" : "0") +
          " live=" + (tab->GetContents()->GetPrimaryMainFrame()->IsRenderFrameLive() ? "1" : "0") +
          " needs_reload=" + (tab->GetContents()->GetController().NeedsReload() ? "1" : "0"));
}

void FreshSlept() {
  FreshRun& run = TheFreshRun();
  tabs::TabInterface* tab = run.tab.Get();
  if (!run.browser || !tab || !IsAsleep(*tab)) {
    ReportDemo(kFreshMode, false, "the pinned tab didn't sleep");
    return;
  }
  run.slept = "discarded=" + std::string(tab->GetContents()->WasDiscarded() ? "1" : "0") +
              " needs_reload=" + (tab->GetContents()->GetController().NeedsReload() ? "1" : "0");
  run.browser->GetTabStripModel()->ActivateTab(tab);
  // Showing it loads it once its window is visible; the demo's window may be behind others, so
  // load it as showing does.
  tab->GetContents()->GetController().LoadIfNecessary();
  PostDemoTask(base::BindOnce(&FreshWoke), base::Seconds(4));
}

void FreshLoaded() {
  FreshRun& run = TheFreshRun();
  tabs::TabInterface* tab = run.tab.Get();
  if (!run.browser || !tab) {
    ReportDemo(kFreshMode, false, "the tab went away");
    return;
  }
  run.title_before = tab->GetContents()->GetTitle();
  ReadFreshScript(tab->GetContents(), base::BindOnce(&FreshSleep));
}

void FreshSleep(std::string script_before) {
  FreshRun& run = TheFreshRun();
  tabs::TabInterface* tab = run.tab.Get();
  if (!run.browser || !tab) {
    ReportDemo(kFreshMode, false, "the tab went away");
    return;
  }
  run.script_before = std::move(script_before);
  TabStripModel* model = run.browser->GetTabStripModel();
  model->SetTabPinned(model->GetIndexOfTab(tab), true);
  model->ActivateTabAt(model->count() - 1);  // another tab, so this one can sleep
  SleepPinnedTabs(*model, {tab});
  PostDemoTask(base::BindOnce(&FreshSlept), base::Seconds(4));
}

void RunPinnedFreshDemo(BrowserWindowInterface* browser) {
  FailDemoAfter(kFreshMode, base::Seconds(30));
  const std::string url =
      base::CommandLine::ForCurrentProcess()->GetSwitchValueASCII("lb-demo-url");
  if (url.empty()) {
    ReportDemo(kFreshMode, false, "needs --lb-demo-url");
    return;
  }
  content::WebContents* contents =
      chrome::AddAndReturnTabAt(browser, GURL(url), 0, /*foreground=*/true);
  FreshRun& run = TheFreshRun();
  run.browser = browser->GetWeakPtr();
  run.tab = tabs::TabInterface::GetFromContents(contents)->GetHandle();
  PostDemoTask(base::BindOnce(&FreshLoaded), base::Seconds(3));
}

// ---------------------------------------------------------------- pinned-asks

// A page that listens for being left, as many do, with a field to type into: with `asks` it asks
// first ("Leave site?"); without, it never does.
GURL PageThatListens(bool asks) {
  return GURL(
      std::string("data:text/html,<title>") + (asks ? "Asks" : "Quiet") +
      "</title><textarea id=t></textarea><script>addEventListener('beforeunload',(e)=>{if(" +
      (asks ? "true" : "false") + "){e.preventDefault();e.returnValue='';}});</script>");
}

class PinnedAsksDemo {
 public:
  // The object is never deleted (the demo runs once per launch), so base::Unretained is safe.
  void Start(BrowserWindowInterface* browser) {
    FailDemoAfter(kAsksMode, base::Minutes(2));
    browser_ = browser->GetWeakPtr();
    other_ = Add(GURL("data:text/html,<title>Other</title>Other"));
    untouched_ = Add(PageThatListens(/*asks=*/true));
    quiet_ = AddPinned(/*asks=*/false);
    asks_ = AddPinned(/*asks=*/true);
    // A page that never asks sleeps at once, whatever was typed into it.
    TypeInto({quiet_}, &PinnedAsksDemo::CloseQuiet);
  }

 private:
  using Step = void (PinnedAsksDemo::*)();

  TabStripModel* model() { return browser_->GetTabStripModel(); }
  int IndexOf(tabs::TabHandle tab) { return model()->GetIndexOfTab(tab.Get()); }
  tabs::TabHandle Add(const GURL& url) {
    return tabs::TabInterface::GetFromContents(
               chrome::AddAndReturnTabAt(browser_.get(), url, -1, /*foreground=*/true))
        ->GetHandle();
  }
  tabs::TabHandle AddPinned(bool asks) {
    const tabs::TabHandle tab = Add(PageThatListens(asks));
    model()->SetTabPinned(IndexOf(tab), true);
    return tab;
  }
  bool Shown(tabs::TabHandle tab) { return model()->GetActiveTab() == tab.Get(); }
  // In its place among the pinned tabs, asleep, with another tab shown.
  bool Sleeps(tabs::TabHandle tab) {
    return tab.Get() && tab.Get()->IsPinned() && IsAsleep(*tab.Get()) && !Shown(tab);
  }
  // As it was: pinned, and its page loaded, with what was typed into it.
  bool Stays(tabs::TabHandle tab) {
    return tab.Get() && tab.Get()->IsPinned() && !IsAsleep(*tab.Get()) &&
           ReadPageInput(*tab.Get()->GetContents()).had_user_edits;
  }
  bool ShownAndStays(tabs::TabHandle tab) { return Shown(tab) && Stays(tab); }
  bool IsGone(tabs::TabHandle tab) { return !tab.Get(); }
  // Its ✕; or a close that isn't the user's (an extension's, sync's).
  void CloseRow(tabs::TabHandle tab, uint32_t close_types = TabCloseTypes::CLOSE_USER_GESTURE) {
    model()->CloseWebContentsAt(IndexOf(tab), close_types);
  }
  void CommandW() { chrome::ExecuteCommand(browser_.get(), IDC_CLOSE_TAB); }
  // Unloads every other tab, so that those are the last to show instead of a tab that sleeps.
  void UnloadAllBut(const std::vector<tabs::TabHandle>& tabs) {
    for (tabs::TabInterface* tab : *model()) {
      if (!std::ranges::contains(tabs, tab->GetHandle()) && !IsAsleep(*tab)) {
        resource_coordinator::TabLifecycleUnitExternal::FromWebContents(tab->GetContents())
            ->DiscardTab(::mojom::LifecycleUnitDiscardReason::EXTERNAL);
      }
    }
    tabs_ = model()->count();
  }

  // Runs `next` once `done` holds for `tab`; the demo fails if it doesn't in time.
  void WaitFor(const std::string& what,
               bool (PinnedAsksDemo::*done)(tabs::TabHandle),
               tabs::TabHandle tab,
               Step next) {
    WaitForDemo(base::BindRepeating(&PinnedAsksDemo::GoneOr, base::Unretained(this),
                                    base::BindRepeating(done, base::Unretained(this), tab)),
                base::BindOnce(&PinnedAsksDemo::Go, base::Unretained(this), next),
                base::BindOnce(&PinnedAsksDemo::TimedOut, base::Unretained(this), what),
                base::Seconds(8));
  }
  bool GoneOr(base::RepeatingCallback<bool()> done) { return !browser_ || done.Run(); }
  void Go(Step next) {
    if (!browser_) {
      ReportDemo(kAsksMode, false, "the window closed");
      return;
    }
    (this->*next)();
  }
  void TimedOut(const std::string& what) {
    checks_.Expect(false, "waiting for " + what);
    Finish();
  }
  // Runs `next` in a while, for what must not happen: a page's half a second to answer is over.
  void After(Step next, base::TimeDelta delay = base::Milliseconds(700)) {
    PostDemoTask(base::BindOnce(&PinnedAsksDemo::Go, base::Unretained(this), next), delay);
  }

  // Shows each of `tabs` (waking it), types into its page, and runs `next` once Chromium knows.
  void TypeInto(std::vector<tabs::TabHandle> tabs, Step next) {
    to_type_ = std::move(tabs);
    after_typing_ = next;
    TypeIntoNext();
  }
  void TypeIntoNext() {
    if (to_type_.empty()) {
      return Go(after_typing_);
    }
    const tabs::TabHandle tab = to_type_.front();
    to_type_.erase(to_type_.begin());
    if (!tab.Get()) {
      return TimedOut("a tab that went away");
    }
    model()->ActivateTab(tab.Get());
    tab.Get()->GetContents()->GetController().LoadIfNecessary();
    typed_ = false;
    WaitFor("typing", &PinnedAsksDemo::Typed, tab, &PinnedAsksDemo::TypeIntoNext);
  }
  bool Typed(tabs::TabHandle tab) {
    content::WebContents* contents = tab.Get() ? tab.Get()->GetContents() : nullptr;
    if (!contents || IsAsleep(*tab.Get()) || contents->IsLoading()) {
      return false;
    }
    if (!typed_) {
      typed_ = true;
      contents->GetPrimaryMainFrame()->ExecuteJavaScriptForTests(
          u"t.focus(); true",
          base::BindOnce(
              [](base::WeakPtr<content::WebContents> page, base::Value) {
                if (page) {
                  TypeForDemo(page.get());
                }
              },
              contents->GetWeakPtr()),
          content::ISOLATED_WORLD_ID_GLOBAL);
      return false;
    }
    return ReadPageInput(*contents).had_user_edits;
  }

  // Waits for the question of `tab`'s page.
  void AwaitQuestion(tabs::TabHandle tab, Step next) {
    WaitFor("the question", &PinnedAsksDemo::Asks, tab, next);
  }
  bool Asks(tabs::TabHandle tab) {
    return tab.Get() && PageWithDialogForDemo() == tab.Get()->GetContents();
  }
  void Leave() { AnswerPageDialogForDemo(/*accept=*/true); }
  void Stay() { AnswerPageDialogForDemo(/*accept=*/false); }

  void CloseQuiet() {
    CommandW();
    WaitFor("the page that never asks to sleep", &PinnedAsksDemo::Sleeps, quiet_,
            &PinnedAsksDemo::TypeAsks);
  }

  // One that asks, does; Cancel leaves the tab as it was, and its next close asks again.
  void TypeAsks() {
    checks_.Check(!PageWithDialogForDemo(), "sleeps_without_a_question");
    TypeInto({asks_}, &PinnedAsksDemo::CloseAsks);
  }
  void CloseAsks() {
    CommandW();
    AwaitQuestion(asks_, &PinnedAsksDemo::StayOnce);
  }
  void StayOnce() {
    checks_.Check(ShownAndStays(asks_), "shown_while_asked");
    Stay();
    After(&PinnedAsksDemo::CloseAfterStay);
  }
  void CloseAfterStay() {
    checks_.Check(ShownAndStays(asks_) && !PageWithDialogForDemo(), "cancel_keeps_it");
    CloseRow(asks_);
    AwaitQuestion(asks_, &PinnedAsksDemo::LeaveOnce);
  }
  void LeaveOnce() {
    Leave();
    WaitFor("the page left to sleep", &PinnedAsksDemo::Sleeps, asks_, &PinnedAsksDemo::ClickTwice);
  }

  // The second click of a double click on its "✕" comes once the tab sleeps and its button is
  // "−": it doesn't remove the tab.
  void ClickTwice() {
    CloseRow(asks_);
    After(&PinnedAsksDemo::TypeForBehind);
  }

  // Closed while another tab is shown, it asks and sleeps too.
  void TypeForBehind() {
    checks_.Check(Sleeps(asks_) && !PageWithDialogForDemo(), "double_click_keeps_it");
    TypeInto({asks_}, &PinnedAsksDemo::CloseBehind);
  }
  void CloseBehind() {
    model()->ActivateTab(other_.Get());
    CloseRow(asks_);
    AwaitQuestion(asks_, &PinnedAsksDemo::KeepQuestion);
  }
  // Its question stays open until it is answered, though another page that Chromium asks as its tab
  // closes, with nothing to say, answers meanwhile.
  void KeepQuestion() { After(&PinnedAsksDemo::CloseUntouched); }
  void CloseUntouched() {
    CloseRow(untouched_, TabCloseTypes::CLOSE_NONE);
    WaitFor("a page with nothing to say to close", &PinnedAsksDemo::IsGone, untouched_,
            &PinnedAsksDemo::KeepQuestionOn);
  }
  void KeepQuestionOn() { After(&PinnedAsksDemo::LeaveBehind); }
  void LeaveBehind() {
    checks_.Check(Stays(asks_) && Asks(asks_), "asks_until_answered");
    Leave();
    WaitFor("the page left behind to sleep", &PinnedAsksDemo::Sleeps, asks_,
            &PinnedAsksDemo::Duplicate);
  }

  // Three closed together (a pinned group's Close), two of them pages of one renderer, whose first
  // question blocks the other: it is asked once the first has answered. Only the page that may be
  // left sleeps, with the quiet one, and none of the three is woken to be shown.
  void Duplicate() {
    AddTwin();
    TypeInto({asks_, twin_, quiet_}, &PinnedAsksDemo::CloseTogether);
  }
  void AddTwin() {
    model()->ActivateTab(asks_.Get());
    twin_ =
        tabs::TabInterface::GetFromContents(chrome::DuplicateTabAt(browser_.get(), IndexOf(asks_)))
            ->GetHandle();
  }
  void ExpectOneRenderer() {
    checks_.Expect(asks_.Get()->GetContents()->GetPrimaryMainFrame()->GetProcess() ==
                       twin_.Get()->GetContents()->GetPrimaryMainFrame()->GetProcess(),
                   "the duplicate shares its page's renderer");
  }
  void CloseTogether() {
    ExpectOneRenderer();
    UnloadAllBut({asks_, twin_, quiet_});
    SleepPinnedTabs(*model(), {quiet_.Get(), asks_.Get(), twin_.Get()});
    AwaitQuestion(asks_, &PinnedAsksDemo::StayFirst);
  }
  void StayFirst() {
    // The other page's half a second to answer passes while this question is open.
    After(&PinnedAsksDemo::StayFirstLater);
  }
  void StayFirstLater() {
    checks_.Check(Stays(asks_) && Stays(twin_) && !IsAsleep(*quiet_.Get()), "asked_in_turn");
    Stay();
    AwaitQuestion(twin_, &PinnedAsksDemo::LeaveSecond);
  }
  void LeaveSecond() {
    Leave();
    WaitFor("those that may be left to sleep", &PinnedAsksDemo::Sleeps, twin_,
            &PinnedAsksDemo::CloseWithQuiet);
  }
  void CloseWithQuiet() {
    checks_.Check(Stays(asks_) && Sleeps(quiet_) && OthersSleep(), "each_as_answered");
    // The shown page asks; the quiet one, awake, is the tab used last, but it sleeps too.
    TypeInto({quiet_, asks_}, &PinnedAsksDemo::CloseBoth);
  }
  void CloseBoth() {
    UnloadAllBut({asks_, quiet_});
    SleepPinnedTabs(*model(), {quiet_.Get(), asks_.Get()});
    AwaitQuestion(asks_, &PinnedAsksDemo::LeaveBoth);
  }
  void LeaveBoth() {
    Leave();
    WaitFor("both to sleep", &PinnedAsksDemo::Sleeps, asks_, &PinnedAsksDemo::TypeQuietShown);
  }
  // The quiet one is shown, and the other cancels: it is shown, and no other tab is.
  void TypeQuietShown() {
    checks_.Check(Sleeps(quiet_) && model()->count() == tabs_, "sleeping_together_none_wakes");
    TypeInto({asks_, quiet_}, &PinnedAsksDemo::CloseBothQuietShown);
  }
  void CloseBothQuietShown() {
    UnloadAllBut({asks_, quiet_});
    SleepPinnedTabs(*model(), {quiet_.Get(), asks_.Get()});
    AwaitQuestion(asks_, &PinnedAsksDemo::StayBehindQuiet);
  }
  void StayBehindQuiet() {
    Stay();
    WaitFor("the quiet page to sleep", &PinnedAsksDemo::Sleeps, quiet_,
            &PinnedAsksDemo::TypeForMixed);
  }
  // Closed together with a today tab of its renderer, whose page Chromium asks: the pinned one is
  // asked once that has answered.
  void TypeForMixed() {
    checks_.Check(Stays(asks_) && OthersSleep(), "cancel_opens_no_other");
    TypeInto({twin_, asks_}, &PinnedAsksDemo::CloseMixed);
  }
  void CloseMixed() {
    model()->SetTabPinned(IndexOf(twin_), false);
    model()->SelectTabAt(IndexOf(twin_));
    CommandW();
    AwaitQuestion(twin_, &PinnedAsksDemo::StayToday);
  }
  void StayToday() { After(&PinnedAsksDemo::StayTodayLater); }
  void StayTodayLater() {
    checks_.Check(Stays(asks_), "asked_after_a_today_tab");
    Stay();
    AwaitQuestion(asks_, &PinnedAsksDemo::LeaveMixed);
  }
  void LeaveMixed() {
    Leave();
    WaitFor("the one closed with a today tab to sleep", &PinnedAsksDemo::Sleeps, asks_,
            &PinnedAsksDemo::SplitView);
  }

  // Whether every tab but those closed together is still asleep, and none was added.
  bool OthersSleep() {
    int awake = 0;
    for (const tabs::TabInterface* tab : *model()) {
      awake += IsAsleep(*tab) ? 0 : 1;
    }
    return awake == 1 && model()->count() == tabs_;
  }

  // A split view of two that ask stays while neither may be left, and comes apart as one sleeps.
  void SplitView() {
    checks_.Check(twin_.Get() && !twin_.Get()->IsPinned(), "cancel_keeps_the_today_tab");
    model()->SetTabPinned(IndexOf(twin_), true);
    TypeInto({twin_, asks_}, &PinnedAsksDemo::CloseSplit);
  }
  void CloseSplit() {
    model()->AddToNewSplit({IndexOf(twin_)}, split_tabs::SplitTabVisualData(),
                           split_tabs::SplitTabCreatedSource::kDragAndDropTab);
    checks_.Expect(InSplit(), "the split view");
    SleepPinnedTabs(*model(), {asks_.Get(), twin_.Get()});
    AwaitQuestion(asks_, &PinnedAsksDemo::StaySplitFirst);
  }
  bool InSplit() {
    return asks_.Get()->IsSplit() && asks_.Get()->GetSplit() == twin_.Get()->GetSplit();
  }
  void StaySplitFirst() {
    Stay();
    AwaitQuestion(twin_, &PinnedAsksDemo::StaySplitSecond);
  }
  void StaySplitSecond() {
    Stay();
    After(&PinnedAsksDemo::LeaveSplit);
  }
  void LeaveSplit() {
    checks_.Check(InSplit() && Stays(asks_) && Stays(twin_), "cancel_keeps_the_split_view");
    SleepPinnedTabs(*model(), {twin_.Get()});
    AwaitQuestion(twin_, &PinnedAsksDemo::LeaveSplitHalf);
  }
  void LeaveSplitHalf() {
    Leave();
    WaitFor("half a split view to sleep", &PinnedAsksDemo::Sleeps, twin_,
            &PinnedAsksDemo::TypeForTurns);
  }

  // Two pages of one renderer, in closes of their own, wait for another's answer. One is unpinned
  // meanwhile: Chromium asks it as its tab closes for good, and the other is asked after that.
  void TypeForTurns() {
    checks_.Check(!asks_.Get()->IsSplit() && Stays(asks_), "split_view_comes_apart");
    first_ = AddPinned(/*asks=*/true);
    TypeInto({twin_, asks_, first_}, &PinnedAsksDemo::CloseFirst);
  }
  void CloseFirst() {
    ExpectOneRenderer();
    CloseRow(first_);
    AwaitQuestion(first_, &PinnedAsksDemo::CloseNext);
  }
  void CloseNext() {
    CloseRow(twin_);
    After(&PinnedAsksDemo::CloseLast);
  }
  void CloseLast() {
    CloseRow(asks_);
    After(&PinnedAsksDemo::LeaveFirst);
  }
  void LeaveFirst() {
    checks_.Check(Stays(twin_) && Stays(asks_) && Asks(first_), "closes_wait_their_turn");
    model()->SetTabPinned(IndexOf(twin_), false);
    Leave();
    AwaitQuestion(twin_, &PinnedAsksDemo::KeepNext);
  }
  void KeepNext() { After(&PinnedAsksDemo::LeaveNext); }
  void LeaveNext() {
    checks_.Check(Sleeps(first_) && Stays(asks_) && Asks(twin_), "unpinned_it_has_its_turn");
    Leave();
    AwaitQuestion(asks_, &PinnedAsksDemo::KeepLast);
  }
  void KeepLast() { After(&PinnedAsksDemo::LeaveLast); }
  void LeaveLast() {
    checks_.Check(IsGone(twin_) && Stays(asks_) && Asks(asks_), "asked_after_one_that_closed");
    Leave();
    WaitFor("the last one closed to sleep", &PinnedAsksDemo::Sleeps, asks_,
            &PinnedAsksDemo::DuplicateAgain);
  }

  // Closed together with the one asked first, both are unpinned meanwhile: they have their turns
  // all the same.
  void DuplicateAgain() {
    AddTwin();
    TypeInto({first_, asks_, twin_}, &PinnedAsksDemo::CloseThree);
  }
  void CloseThree() {
    ExpectOneRenderer();
    SleepPinnedTabs(*model(), {first_.Get(), asks_.Get(), twin_.Get()});
    AwaitQuestion(first_, &PinnedAsksDemo::UnpinTwo);
  }
  void UnpinTwo() {
    model()->SetTabPinned(IndexOf(asks_), false);
    model()->SetTabPinned(IndexOf(twin_), false);
    Leave();
    AwaitQuestion(asks_, &PinnedAsksDemo::KeepUnpinned);
  }
  // Chromium gives a page it closes as long again to unload.
  void KeepUnpinned() { After(&PinnedAsksDemo::StayUnpinned, base::Milliseconds(1500)); }
  void StayUnpinned() {
    checks_.Check(Asks(asks_) && twin_.Get(), "both_unpinned_asked_in_turn");
    Stay();
    AwaitQuestion(twin_, &PinnedAsksDemo::LeaveUnpinned);
  }
  void LeaveUnpinned() {
    Leave();
    WaitFor("the unpinned one that is left to close", &PinnedAsksDemo::IsGone, twin_,
            &PinnedAsksDemo::TypeForUnpin);
  }

  // Unpinned while it is asked, or while the page of one closed with it is, a tab closes for good,
  // as any today tab.
  void TypeForUnpin() {
    model()->SetTabPinned(IndexOf(asks_), true);
    TypeInto({quiet_, asks_}, &PinnedAsksDemo::CloseForUnpin);
  }
  void CloseForUnpin() {
    SleepPinnedTabs(*model(), {quiet_.Get(), asks_.Get()});
    AwaitQuestion(asks_, &PinnedAsksDemo::UnpinAndLeave);
  }
  void UnpinAndLeave() {
    model()->SetTabPinned(IndexOf(asks_), false);
    model()->SetTabPinned(IndexOf(quiet_), false);
    Leave();
    WaitFor("the unpinned tab to close", &PinnedAsksDemo::IsGone, asks_,
            &PinnedAsksDemo::AwaitQuietGone);
  }
  void AwaitQuietGone() {
    WaitFor("the one unpinned as it waited to close", &PinnedAsksDemo::IsGone, quiet_,
            &PinnedAsksDemo::TypeForExtension);
  }

  // So does one that something else closes while it is asked, once its page is left: not at once,
  // though Chromium would ask it nothing more by then.
  void TypeForExtension() { TypeInto({first_}, &PinnedAsksDemo::CloseForExtension); }
  void CloseForExtension() {
    CloseRow(first_);
    AwaitQuestion(first_, &PinnedAsksDemo::KeepForExtension);
  }
  void KeepForExtension() { After(&PinnedAsksDemo::ExtensionCloses); }
  void ExtensionCloses() {
    CloseRow(first_, TabCloseTypes::CLOSE_NONE);
    checks_.Check(Asks(first_) && Stays(first_), "another_close_waits_for_the_answer");
    Leave();
    WaitFor("the tab something else closed to go", &PinnedAsksDemo::IsGone, first_,
            &PinnedAsksDemo::TypeForCancelled);
  }

  // The user's cancelled close of a today tab doesn't count for a later one that isn't theirs.
  void TypeForCancelled() {
    asks_ = Add(PageThatListens(/*asks=*/true));
    TypeInto({asks_}, &PinnedAsksDemo::CloseToCancel);
  }
  void CloseToCancel() {
    CommandW();
    AwaitQuestion(asks_, &PinnedAsksDemo::CancelClose);
  }
  void CancelClose() {
    Stay();
    After(&PinnedAsksDemo::PinAndClose);
  }
  void PinAndClose() {
    model()->SetTabPinned(IndexOf(asks_), true);
    CloseRow(asks_, TabCloseTypes::CLOSE_NONE);
    AwaitQuestion(asks_, &PinnedAsksDemo::LeaveForGood);
  }
  void LeaveForGood() {
    Leave();
    WaitFor("a close that isn't the user's to close for good", &PinnedAsksDemo::IsGone, asks_,
            &PinnedAsksDemo::TypeForNoAnswer);
  }

  // Something else closes a tab whose page is being asked, then the user does, and Chromium waits
  // no longer for the page's answer (one paused in the developer tools, say): the tab goes.
  void TypeForNoAnswer() {
    asks_ = AddPinned(/*asks=*/true);
    TypeInto({asks_}, &PinnedAsksDemo::CloseForNoAnswer);
  }
  void CloseForNoAnswer() {
    CommandW();
    AwaitQuestion(asks_, &PinnedAsksDemo::WaitForNoAnswer);
  }
  void WaitForNoAnswer() { After(&PinnedAsksDemo::CloseUnanswered); }
  void CloseUnanswered() {
    CloseRow(asks_, TabCloseTypes::CLOSE_NONE);
    checks_.Expect(Stays(asks_), "a tab being asked went before its page was left");
    CloseRow(asks_);
    WaitFor("a tab closed for good to go unanswered", &PinnedAsksDemo::IsGone, asks_,
            &PinnedAsksDemo::UnansweredIsGone);
  }
  void UnansweredIsGone() {
    checks_.Check(!PageWithDialogForDemo(), "goes_without_an_answer");
    TypeForRemove();
  }

  void TypeForRemove() {
    quiet_ = AddPinned(/*asks=*/false);
    TypeInto({quiet_}, &PinnedAsksDemo::SleepForRemove);
  }
  void SleepForRemove() {
    CloseRow(quiet_);
    // Later than the second click of a double click would come.
    WaitFor("the last one to sleep", &PinnedAsksDemo::Sleeps, quiet_,
            &PinnedAsksDemo::WaitForRemove);
  }
  void WaitForRemove() { After(&PinnedAsksDemo::RemoveSleeping); }
  void RemoveSleeping() {
    CloseRow(quiet_);
    checks_.Check(IsGone(quiet_) && !PageWithDialogForDemo(), "asleep_it_is_removed");
    TypeForSync();
  }

  // Another device closes the window's other tab while a pinned one asks before it sleeps: that one
  // stays either way, so no new tab opens over it.
  void TypeForSync() {
    asks_ = AddPinned(/*asks=*/true);
    other_ = Add(GURL("data:text/html,<title>Other</title>Other"));
    TypeInto({asks_}, &PinnedAsksDemo::AskForSync);
  }
  void AskForSync() {
    for (tabs::TabInterface* tab :
         std::vector<tabs::TabInterface*>(model()->begin(), model()->end())) {
      if (tab != asks_.Get() && tab != other_.Get()) {
        CloseRow(tab->GetHandle(), TabCloseTypes::CLOSE_NONE);
      }
    }
    CommandW();
    AwaitQuestion(asks_, &PinnedAsksDemo::CloseOtherBySync);
  }
  void CloseOtherBySync() {
    SyncTabs({asks_, other_}, /*pinned_stays=*/true);
    checks_.Expect(IsGone(other_), "a tab closed elsewhere stayed");
    Stay();
    After(&PinnedAsksDemo::KeptAlone);
  }
  void KeptAlone() {
    checks_.Check(ShownAndStays(asks_) && model()->count() == 1, "closed_elsewhere_no_tab_opens");
    // Unpinned as it is asked, it goes: then one does.
    other_ = Add(GURL("data:text/html,<title>Other</title>Other"));
    TypeInto({asks_}, &PinnedAsksDemo::AskToUnpin);
  }
  void AskToUnpin() {
    CommandW();
    AwaitQuestion(asks_, &PinnedAsksDemo::UnpinAndCloseOther);
  }
  void UnpinAndCloseOther() {
    model()->SetTabPinned(IndexOf(asks_), false);
    ForgetSyncId(asks_.Get());  // else that closes it too
    SyncTabs({other_}, /*pinned_stays=*/false);
    Leave();
    WaitFor("the unpinned tab to go", &PinnedAsksDemo::IsGone, asks_,
            &PinnedAsksDemo::WaitForUnpinned);
  }
  void WaitForUnpinned() { After(&PinnedAsksDemo::UnpinnedIsGone); }
  void UnpinnedIsGone() {
    checks_.Check(IsGone(other_) && model()->count() == 1, "unpinned_the_window_stays");
    TypeForAll();
  }

  // Then all the window has, one tab with a page that is being asked already and one that has
  // something to do as it goes: once they are left, the window stays, with a new tab.
  void TypeForAll() {
    for (tabs::TabInterface* tab :
         std::vector<tabs::TabInterface*>(model()->begin(), model()->end())) {
      untouched_ = tab->GetHandle();
    }
    asks_ = AddPinned(/*asks=*/true);
    first_ =
        Add(GURL("data:text/html,<title>Hides</title><textarea id=t></textarea>"
                 "<script>addEventListener('pagehide',()=>{});</script>"));
    other_ = Add(GURL("data:text/html,<title>Other</title>Other"));
    TypeInto({first_, asks_}, &PinnedAsksDemo::AskForAll);
  }
  void AskForAll() {
    CloseRow(untouched_, TabCloseTypes::CLOSE_NONE);
    CommandW();
    AwaitQuestion(asks_, &PinnedAsksDemo::CloseAllBySync);
  }
  void CloseAllBySync() {
    SyncTabs({asks_, first_, other_}, /*pinned_stays=*/false);
    After(&PinnedAsksDemo::LeaveSynced);
  }
  void LeaveSynced() {
    checks_.Expect(IsGone(other_) && Stays(asks_), "the wrong tab went before the page was left");
    Leave();
    WaitFor("the tab closed elsewhere to go", &PinnedAsksDemo::IsGone, asks_,
            &PinnedAsksDemo::WaitForWindow);
  }
  void WaitForWindow() { After(&PinnedAsksDemo::WindowStays); }
  void WindowStays() {
    checks_.Check(IsGone(first_) && model()->count() == 1, "closed_elsewhere_the_window_stays");
    Finish();
  }
  // Another device closes `known`, the tabs of the window that sync knows; pinned asks_ stays, if
  // `pinned_stays`.
  void SyncTabs(const std::vector<tabs::TabHandle>& known, bool pinned_stays) {
    for (const tabs::TabHandle& tab : known) {
      TabCustom custom = GetTabCustom(tab.Get());
      custom.sync_id = base::NumberToString(tab.raw_value());
      SetTabCustom(tab.Get(), std::move(custom));
    }
    std::vector<SavedTab> saved;
    if (pinned_stays) {
      saved.push_back({.url = PageThatListens(/*asks=*/true),
                       .pinned = true,
                       .custom = GetTabCustom(asks_.Get())});
    }
    const std::string space = SidebarController::FromBrowser(browser_.get())->GetActiveSpaceId();
    WriteSpaceTabs(*g_browser_process->local_state(), space, saved);
    checks_.Expect(ShowSyncedTabsForDemo(space), "the window doesn't show its space");
  }

  // Reports, and closes what the demo opened: a page that then asks is left.
  void Finish() {
    ReportDemo(kAsksMode, checks_.ok, checks_.detail);
    Stay();
    for (const tabs::TabHandle& tab : {quiet_, asks_, twin_, first_, untouched_, other_}) {
      if (browser_ && tab.Get()) {
        CloseRow(tab, TabCloseTypes::CLOSE_NONE);
      }
    }
    LeaveAll(/*tries=*/20);
  }
  void LeaveAll(int tries) {
    Leave();
    if (tries > 0) {
      PostDemoTask(base::BindOnce(&PinnedAsksDemo::LeaveAll, base::Unretained(this), tries - 1),
                   base::Milliseconds(100));
    }
  }

  base::WeakPtr<BrowserWindowInterface> browser_;
  tabs::TabHandle quiet_, asks_, twin_, first_, untouched_, other_;
  std::vector<tabs::TabHandle> to_type_;
  Step after_typing_ = nullptr;
  bool typed_ = false;
  int tabs_ = 0;
  DemoChecks checks_;
};

// --------------------------------------------------------------- tab-drop-split

struct DropSplitRun : DemoChecks {
  base::WeakPtr<BrowserWindowInterface> browser;
  tabs::TabHandle a, b, c, d, e, f, g, h, i, j, k;
  TabStripModel* model() { return browser->GetTabStripModel(); }
  int IndexOf(tabs::TabHandle tab) { return tab.Get() ? model()->GetIndexOfTab(tab.Get()) : -1; }
};

DropSplitRun& TheDropSplitRun() {
  static base::NoDestructor<DropSplitRun> run;
  return *run;
}

tabs::TabHandle AddDemoTab(BrowserWindowInterface* browser, const char* page) {
  content::WebContents* contents = chrome::AddAndReturnTabAt(
      browser, GURL(std::string("data:text/html,") + page), -1, /*foreground=*/false);
  return tabs::TabInterface::GetFromContents(contents)->GetHandle();
}

// Whether `tab`'s row is lit as a split target: the light the drag puts over it, as big as the row.
bool LitForSplit(BrowserWindowInterface* browser, tabs::TabHandle tab) {
  TabView* view = FindTabViewForDemo(browser, tab.Get());
  if (!view || !view->layer() || !view->layer()->parent()) {
    return false;
  }
  for (const ui::Layer* layer : view->layer()->parent()->children()) {
    if (layer->name() == "LittleBrowserTabDropSplit") {
      return !layer->bounds().IsEmpty() && layer->bounds().size() == view->size();
    }
  }
  return false;
}

int RowMiddle(BrowserWindowInterface* browser, tabs::TabHandle tab) {
  TabView* view = FindTabViewForDemo(browser, tab.Get());
  return view ? view->GetBoundsInScreen().CenterPoint().y() : -1;
}

// Drags on the row of `tab`, whose drag StartViewDragForDemo began, through `ys` one step per
// task, 40 ms apart, as the mouse does: the sidebar lays out between steps. Then runs `next`.
void DragOnInSteps(tabs::TabHandle tab, std::vector<int> ys, base::OnceClosure next) {
  DropSplitRun& run = TheDropSplitRun();
  if (!run.browser) {
    ReportDemo(kDropSplitMode, false, "the window went away");
    return;
  }
  if (ys.empty()) {
    std::move(next).Run();
    return;
  }
  TabView* view = FindTabViewForDemo(run.browser.get(), tab.Get());
  run.Expect(view && ContinueViewDragForDemo(view, {ys.front()}), "the drag goes on");
  ys.erase(ys.begin());
  PostDemoTask(base::BindOnce(&DragOnInSteps, tab, std::move(ys), std::move(next)),
               base::Milliseconds(40));
}

// Drags `tab` from its row's middle to `to`, in steps across tasks, then runs `next`.
void DragInSteps(tabs::TabHandle tab, int to, base::OnceClosure next) {
  DropSplitRun& run = TheDropSplitRun();
  TabView* view = FindTabViewForDemo(run.browser.get(), tab.Get());
  const int from = RowMiddle(run.browser.get(), tab);
  if (!view || from < 0 || to < 0) {
    run.Expect(false, "a row to drag");
    std::move(next).Run();
    return;
  }
  std::vector<int> ys = DragPathForDemo(from, to);
  run.Expect(StartViewDragForDemo(view, {ys.front()}), "the drag starts");
  ys.erase(ys.begin());
  DragOnInSteps(tab, std::move(ys), std::move(next));
}

// Closes the demo's tabs and reports, on success and failure alike.
void DropSplitFinish(const std::string& failure = std::string()) {
  DropSplitRun& run = TheDropSplitRun();
  if (!failure.empty()) {
    run.Expect(false, failure);
  }
  if (run.browser) {
    for (tabs::TabHandle tab :
         {run.a, run.b, run.c, run.d, run.e, run.f, run.g, run.h, run.i, run.j, run.k}) {
      if (tab.Get()) {
        if (tab.Get()->IsPinned()) {
          run.model()->SetTabPinned(run.IndexOf(tab), false);
        }
        run.model()->CloseWebContentsAt(run.IndexOf(tab), TabCloseTypes::CLOSE_NONE);
      }
    }
  }
  ReportDemo(kDropSplitMode, run.ok, run.detail);
}

void DropSplitQuickPassChecked();
void DropSplitLastTabChecked();
void DropSplitIntoGroup();
void DropSplitIntoGroupChecked();
void DropSplitDownward();
void DropSplitDownwardHeld();
void DropSplitDownwardChecked();
void DropSplitQuickDrop();
void DropSplitQuickDropChecked();
void DropSplitPinned();
void DropSplitPinnedChecked();

void DropSplitDone() {
  DropSplitRun& run = TheDropSplitRun();
  if (!run.browser) {
    ReportDemo(kDropSplitMode, false, "the window went away");
    return;
  }
  // Dropped on the lit B: B on the left, A on the right, A shown.
  tabs::TabInterface* a = run.a.Get();
  tabs::TabInterface* b = run.b.Get();
  run.Expect(a && b && a->IsSplit() && b->IsSplit() && a->GetSplit() == b->GetSplit(),
             "A and B in one split view");
  run.Expect(run.IndexOf(run.b) + 1 == run.IndexOf(run.a), "B on the left, A on the right");
  run.Expect(run.model()->GetActiveTab() == a, "A shown");
  run.Expect(!LitForSplit(run.browser.get(), run.b), "the light goes with the drop");
  const std::string look = SplitLook(run.browser.get(), b, a);
  run.Expect(look == "tabs", "drawn as two tabs a small gap apart: " + look);
  // A quick pass over C's middle reorders it and splits nothing.
  const int from = RowMiddle(run.browser.get(), run.d);
  const int to = RowMiddle(run.browser.get(), run.c);
  run.Expect(from > 0 && to > 0, "C's and D's rows");
  const int c_before = run.IndexOf(run.c);
  SimulateTabDragForDemo(run.browser.get(), run.d.Get(), DragPathForDemo(from, to - 30),
                         /*drop=*/true);
  run.detail += " c_before=" + base::NumberToString(c_before);
  PostDemoTask(base::BindOnce(&DropSplitQuickPassChecked), base::Milliseconds(800));
}

void DropSplitQuickPassChecked() {
  DropSplitRun& run = TheDropSplitRun();
  if (!run.browser) {
    ReportDemo(kDropSplitMode, false, "the window went away");
    return;
  }
  run.Expect(run.c.Get() && run.d.Get() && !run.c.Get()->IsSplit() && !run.d.Get()->IsSplit(),
             "a quick pass splits nothing");
  run.Expect(run.IndexOf(run.d) < run.IndexOf(run.c), "a quick pass reorders");
  // The last tab, C, dragged up into the top of D's row (past its middle) goes above D.
  TabView* c_view = FindTabViewForDemo(run.browser.get(), run.c.Get());
  TabView* d_view = FindTabViewForDemo(run.browser.get(), run.d.Get());
  run.Expect(run.IndexOf(run.c) == run.model()->count() - 1, "C is the last tab");
  if (c_view) {
    // A press on the last tab's row reaches that row, not a view over it.
    views::View* root = c_view->GetWidget()->GetRootView();
    gfx::Point at = c_view->GetBoundsInScreen().CenterPoint();
    views::View::ConvertPointFromScreen(root, &at);
    views::View* hit = root->GetEventHandlerForPoint(at);
    const bool on_row = hit && (hit == c_view || c_view->Contains(hit));
    run.Expect(on_row, std::string("a press on the last tab reaches it, not ") +
                           std::string(hit ? hit->GetClassName() : "nothing"));
  }
  if (c_view && d_view) {
    const gfx::Rect d_row = d_view->GetBoundsInScreen();
    DragInSteps(run.c, d_row.y() + d_row.height() / 16, base::BindOnce([] {
                  DropSplitRun& run = TheDropSplitRun();
                  if (run.browser) {
                    EndTabDragForDemo(run.browser.get(), /*drop=*/true);
                  }
                  PostDemoTask(base::BindOnce(&DropSplitLastTabChecked), base::Milliseconds(800));
                }));
    return;
  }
  PostDemoTask(base::BindOnce(&DropSplitLastTabChecked), base::Milliseconds(800));
}

void DropSplitLastTabChecked() {
  DropSplitRun& run = TheDropSplitRun();
  if (!run.browser) {
    ReportDemo(kDropSplitMode, false, "the window went away");
    return;
  }
  run.Expect(run.IndexOf(run.c) + 1 == run.IndexOf(run.d), "the last tab dragged up moves up");
  run.detail += " c=" + base::NumberToString(run.IndexOf(run.c)) +
                " d=" + base::NumberToString(run.IndexOf(run.d));
  // C and D in a tab group, E after it, the last tab: E dragged up into the bottom of D's row,
  // the group's last, joins the group after D.
  // In the strip's order, as Chromium asks, also when the drag above failed.
  const int c = run.IndexOf(run.c);
  const int d = run.IndexOf(run.d);
  run.model()->AddToNewGroup({std::min(c, d), std::max(c, d)});
  run.e = AddDemoTab(run.browser.get(), "<title>E</title>E");
  PostDemoTask(base::BindOnce(&DropSplitIntoGroup), base::Seconds(1));
}

void DropSplitIntoGroup() {
  DropSplitRun& run = TheDropSplitRun();
  if (!run.browser) {
    ReportDemo(kDropSplitMode, false, "the window went away");
    return;
  }
  TabView* d_view = FindTabViewForDemo(run.browser.get(), run.d.Get());
  if (!d_view) {
    run.Expect(false, "a row for D");
    DropSplitIntoGroupChecked();
    return;
  }
  const gfx::Rect d_row = d_view->GetBoundsInScreen();
  // Into D's bottom edge, the near one coming from below.
  DragInSteps(run.e, d_row.y() + d_row.height() * 85 / 100, base::BindOnce([] {
                DropSplitRun& run = TheDropSplitRun();
                if (run.browser) {
                  EndTabDragForDemo(run.browser.get(), /*drop=*/true);
                }
                PostDemoTask(base::BindOnce(&DropSplitIntoGroupChecked), base::Milliseconds(800));
              }));
}

void DropSplitIntoGroupChecked() {
  DropSplitRun& run = TheDropSplitRun();
  if (!run.browser) {
    ReportDemo(kDropSplitMode, false, "the window went away");
    return;
  }
  tabs::TabInterface* d = run.d.Get();
  tabs::TabInterface* e = run.e.Get();
  run.Expect(d && e && d->GetGroup() && e->GetGroup() == d->GetGroup(),
             "E dropped at the group's end joins it");
  run.Expect(run.IndexOf(run.d) + 1 == run.IndexOf(run.e), "E after D, the group's last");
  // F above G, both at the end: F dragged down onto G's middle and held there.
  run.f = AddDemoTab(run.browser.get(), "<title>F</title>F");
  run.g = AddDemoTab(run.browser.get(), "<title>G</title>G");
  PostDemoTask(base::BindOnce(&DropSplitDownward), base::Seconds(1));
}

void DropSplitDownward() {
  DropSplitRun& run = TheDropSplitRun();
  if (!run.browser) {
    ReportDemo(kDropSplitMode, false, "the window went away");
    return;
  }
  DragInSteps(run.f, RowMiddle(run.browser.get(), run.g), base::BindOnce([] {
                // The pointer rests: only the hold's timer can light G.
                PostDemoTask(base::BindOnce(&DropSplitDownwardHeld), lb::kTabDropSplitHold * 2);
              }));
}

void DropSplitDownwardHeld() {
  DropSplitRun& run = TheDropSplitRun();
  if (!run.browser) {
    ReportDemo(kDropSplitMode, false, "the window went away");
    return;
  }
  run.Expect(LitForSplit(run.browser.get(), run.g), "G lit after a hold from above");
  EndTabDragForDemo(run.browser.get(), /*drop=*/true);
  PostDemoTask(base::BindOnce(&DropSplitDownwardChecked), base::Milliseconds(800));
}

void DropSplitDownwardChecked() {
  DropSplitRun& run = TheDropSplitRun();
  if (!run.browser) {
    ReportDemo(kDropSplitMode, false, "the window went away");
    return;
  }
  // Dropped from above: still G, the tab dropped onto, on the left, and F on the right, shown.
  tabs::TabInterface* f = run.f.Get();
  tabs::TabInterface* g = run.g.Get();
  run.Expect(f && g && f->IsSplit() && f->GetSplit() == g->GetSplit(), "F and G in one split");
  run.Expect(run.IndexOf(run.g) + 1 == run.IndexOf(run.f), "G on the left, F on the right");
  run.Expect(run.model()->GetActiveTab() == f, "F shown");
  // H above I: H dropped on I's middle at once, before the hold lasts.
  run.h = AddDemoTab(run.browser.get(), "<title>H</title>H");
  run.i = AddDemoTab(run.browser.get(), "<title>I</title>I");
  PostDemoTask(base::BindOnce(&DropSplitQuickDrop), base::Seconds(1));
}

void DropSplitQuickDrop() {
  DropSplitRun& run = TheDropSplitRun();
  if (!run.browser) {
    ReportDemo(kDropSplitMode, false, "the window went away");
    return;
  }
  DragInSteps(run.h, RowMiddle(run.browser.get(), run.i), base::BindOnce([] {
                DropSplitRun& run = TheDropSplitRun();
                if (run.browser) {
                  EndTabDragForDemo(run.browser.get(), /*drop=*/true);
                }
                // Past the hold's time: the drop let it go, so nothing lights up later.
                PostDemoTask(base::BindOnce(&DropSplitQuickDropChecked), lb::kTabDropSplitHold * 3);
              }));
}

void DropSplitQuickDropChecked() {
  DropSplitRun& run = TheDropSplitRun();
  if (!run.browser) {
    ReportDemo(kDropSplitMode, false, "the window went away");
    return;
  }
  run.Expect(!LitForSplit(run.browser.get(), run.i), "no light after a quick drop");
  run.Expect(run.h.Get() && run.i.Get() && !run.h.Get()->IsSplit() && !run.i.Get()->IsSplit(),
             "a quick drop splits nothing");
  // Two pinned tabs, J above K: K dragged up onto J's middle, held and dropped.
  run.j = AddDemoTab(run.browser.get(), "<title>J</title>J");
  run.k = AddDemoTab(run.browser.get(), "<title>K</title>K");
  run.model()->SetTabPinned(run.IndexOf(run.j), true);
  run.model()->SetTabPinned(run.IndexOf(run.k), true);
  PostDemoTask(base::BindOnce(&DropSplitPinned), base::Seconds(1));
}

void DropSplitPinned() {
  DropSplitRun& run = TheDropSplitRun();
  if (!run.browser) {
    ReportDemo(kDropSplitMode, false, "the window went away");
    return;
  }
  DragInSteps(run.k, RowMiddle(run.browser.get(), run.j), base::BindOnce([] {
                PostDemoTask(base::BindOnce([] {
                               DropSplitRun& run = TheDropSplitRun();
                               if (!run.browser) {
                                 ReportDemo(kDropSplitMode, false, "the window went away");
                                 return;
                               }
                               run.Expect(LitForSplit(run.browser.get(), run.j),
                                          "pinned J lit after the hold");
                               EndTabDragForDemo(run.browser.get(), /*drop=*/true);
                               PostDemoTask(base::BindOnce(&DropSplitPinnedChecked),
                                            base::Milliseconds(800));
                             }),
                             lb::kTabDropSplitHold * 2);
              }));
}

void DropSplitPinnedChecked() {
  DropSplitRun& run = TheDropSplitRun();
  if (!run.browser) {
    ReportDemo(kDropSplitMode, false, "the window went away");
    return;
  }
  tabs::TabInterface* j = run.j.Get();
  tabs::TabInterface* k = run.k.Get();
  run.Expect(j && k && j->IsSplit() && j->GetSplit() == k->GetSplit(), "J and K in one split");
  run.Expect(j && k && j->IsPinned() && k->IsPinned(), "a pinned split view");
  run.Expect(run.IndexOf(run.j) + 1 == run.IndexOf(run.k), "J on the left, K on the right");
  run.Expect(run.model()->GetActiveTab() == k, "K shown");
  // In the list it is drawn as a today split view is, not as one outlined tile.
  const std::string look = SplitLook(run.browser.get(), j, k);
  run.Expect(look == "tabs", "the pinned split view drawn as a today one: " + look);
  // --lb-ui-snapshot-pinned-split=<png> captures the pinned split view's row (and quits), so its
  // tabs stay.
  if (base::CommandLine::ForCurrentProcess()->HasSwitch(kPinnedSplitSnapshotSwitch)) {
    ReportDemo(kDropSplitMode, run.ok, run.detail);
    views::View* window = WindowViewForDemo(run.browser.get());
    MaybeScheduleUiSnapshot(window ? window->GetWidget() : nullptr, kPinnedSplitSnapshotSwitch);
    return;
  }
  DropSplitFinish();
}

void DropSplitHeld() {
  DropSplitRun& run = TheDropSplitRun();
  if (!run.browser) {
    ReportDemo(kDropSplitMode, false, "the window went away");
    return;
  }
  // Held over B's middle: B lit, nothing reordered or split yet.
  run.Expect(LitForSplit(run.browser.get(), run.b), "B lit after the hold");
  run.Expect(run.a.Get() && !run.a.Get()->IsSplit(), "no split before the drop");
  EndTabDragForDemo(run.browser.get(), /*drop=*/true);
  PostDemoTask(base::BindOnce(&DropSplitDone), base::Milliseconds(800));
}

void DropSplitStart() {
  DropSplitRun& run = TheDropSplitRun();
  if (!run.browser) {
    ReportDemo(kDropSplitMode, false, "the window went away");
    return;
  }
  // Drag A (below B) up, a step at a time as the mouse does, until its middle rests on B's
  // middle, and hold it there.
  DragInSteps(run.a, RowMiddle(run.browser.get(), run.b), base::BindOnce([] {
                // The pointer rests: only the hold's timer can light B.
                PostDemoTask(base::BindOnce(&DropSplitHeld), lb::kTabDropSplitHold * 2);
              }));
}

void RunTabDropSplitDemo(BrowserWindowInterface* browser) {
  FailDemoAfter(kDropSplitMode, base::Seconds(45));
  DropSplitRun& run = TheDropSplitRun();
  run.browser = browser->GetWeakPtr();
  // Four today tabs at the end, in this order: B, A, C, D.
  run.b = AddDemoTab(browser, "<title>B</title>B");
  run.a = AddDemoTab(browser, "<title>A</title>A");
  run.c = AddDemoTab(browser, "<title>C</title>C");
  run.d = AddDemoTab(browser, "<title>D</title>D");
  PostDemoTask(base::BindOnce(&DropSplitStart), base::Seconds(2));
}

// --------------------------------------------------------------- tab-drop-split-mouse

// The same gesture as tab-drop-split, with mouse events the app's event queue delivers, as a real
// mouse does: pressed on a tab's row away from its middle, moved up a few points at a time onto
// the middle of the tab above it, held there without moving, released.
struct DropSplitMouseRun : DemoChecks {
  base::WeakPtr<BrowserWindowInterface> browser;
  tabs::TabHandle a, b;
  gfx::Point pointer;
};

DropSplitMouseRun& TheDropSplitMouseRun() {
  static base::NoDestructor<DropSplitMouseRun> run;
  return *run;
}

views::Widget* DemoWidget(BrowserWindowInterface* browser) {
  views::View* window = WindowViewForDemo(browser);
  return window ? window->GetWidget() : nullptr;
}

void DropSplitMouseChecked() {
  DropSplitMouseRun& run = TheDropSplitMouseRun();
  if (!run.browser) {
    ReportDemo(kDropSplitMouseMode, false, "the window went away");
    return;
  }
  tabs::TabInterface* a = run.a.Get();
  tabs::TabInterface* b = run.b.Get();
  run.Expect(a && b && a->IsSplit() && a->GetSplit() == b->GetSplit(), "A and B in one split");
  run.Expect(a && b &&
                 run.browser->GetTabStripModel()->GetIndexOfTab(b) + 1 ==
                     run.browser->GetTabStripModel()->GetIndexOfTab(a),
             "B on the left, A on the right");
  run.Expect(run.browser->GetTabStripModel()->GetActiveTab() == a, "A shown");
  for (tabs::TabHandle tab : {run.a, run.b}) {
    if (tab.Get()) {
      run.browser->GetTabStripModel()->CloseWebContentsAt(
          run.browser->GetTabStripModel()->GetIndexOfTab(tab.Get()), TabCloseTypes::CLOSE_NONE);
    }
  }
  ReportDemo(kDropSplitMouseMode, run.ok, run.detail);
}

void DropSplitMouseHeld() {
  DropSplitMouseRun& run = TheDropSplitMouseRun();
  if (!run.browser) {
    ReportDemo(kDropSplitMouseMode, false, "the window went away");
    return;
  }
  run.Expect(LitForSplit(run.browser.get(), run.b), "B lit after the hold");
  SendMouseForDemo(DemoWidget(run.browser.get()), DemoMouse::kUp, run.pointer);
  PostDemoTask(base::BindOnce(&DropSplitMouseChecked), base::Milliseconds(800));
}

// Moves the pointer towards `to_y` by `step` points per event, 16 ms apart, then holds.
void DropSplitMouseMove(int to_y, int step) {
  DropSplitMouseRun& run = TheDropSplitMouseRun();
  if (!run.browser) {
    ReportDemo(kDropSplitMouseMode, false, "the window went away");
    return;
  }
  if (run.pointer.y() == to_y) {
    // The pointer rests: only the hold's timer can light B.
    PostDemoTask(base::BindOnce(&DropSplitMouseHeld), lb::kTabDropSplitHold * 2);
    return;
  }
  const int delta = to_y - run.pointer.y();
  run.pointer.Offset(0, std::clamp(delta, -step, step));
  SendMouseForDemo(DemoWidget(run.browser.get()), DemoMouse::kDragged, run.pointer);
  PostDemoTask(base::BindOnce(&DropSplitMouseMove, to_y, step), base::Milliseconds(16));
}

void DropSplitMouseStart() {
  DropSplitMouseRun& run = TheDropSplitMouseRun();
  if (!run.browser) {
    ReportDemo(kDropSplitMouseMode, false, "the window went away");
    return;
  }
  TabView* a = FindTabViewForDemo(run.browser.get(), run.a.Get());
  TabView* b = FindTabViewForDemo(run.browser.get(), run.b.Get());
  if (!a || !b) {
    ReportDemo(kDropSplitMouseMode, false, "no rows for the tabs");
    return;
  }
  const gfx::Rect a_row = a->GetBoundsInScreen();
  const gfx::Rect b_row = b->GetBoundsInScreen();
  // Pressed left of the row's middle and below it, as a hand would.
  run.pointer = gfx::Point(a_row.x() + a_row.width() / 3, a_row.CenterPoint().y() + 4);
  SendMouseForDemo(DemoWidget(run.browser.get()), DemoMouse::kDown, run.pointer);
  // The pointer ends where the dragged row's middle is on B's middle.
  const int to_y = b_row.CenterPoint().y() + 4;
  PostDemoTask(base::BindOnce(&DropSplitMouseMove, to_y, 2), base::Milliseconds(100));
}

void RunTabDropSplitMouseDemo(BrowserWindowInterface* browser) {
  FailDemoAfter(kDropSplitMouseMode, base::Seconds(30));
  DropSplitMouseRun& run = TheDropSplitMouseRun();
  run.browser = browser->GetWeakPtr();
  // Two today tabs at the end: B, then A.
  run.b = AddDemoTab(browser, "<title>B</title>B");
  run.a = AddDemoTab(browser, "<title>A</title>A");
  PostDemoTask(base::BindOnce(&DropSplitMouseStart), base::Seconds(2));
}

// --------------------------------------------------------------- move-to-space

// The tab menu's Move Tab to Space: tabs go to a space only saved, then to one parked in the
// window, and the window switches to show them; into a space another window shows, that window
// shows them. Into another profile's space, a tab opens there from its address: in the window
// that shows the space, then, with none, in one opened on it.
struct MoveRun : DemoChecks {
  base::WeakPtr<BrowserWindowInterface> browser;
  base::WeakPtr<BrowserWindowInterface> other;  // a second window, on the second space
  tabs::TabHandle today, pinned, back;
  std::string home, work;  // the space the window opened on, and the demo's second space
  std::string elsewhere;   // a space in another profile
  tabs::TabHandle across, again;  // tabs moved to it
  int waits = 0;
  std::vector<base::OnceClosure> steps;

  TabStripModel* model() { return browser->GetTabStripModel(); }
  SidebarController* controller() { return SidebarController::FromBrowser(browser.get()); }
  size_t IndexOf(const std::string& id) {
    const std::vector<Space> spaces = controller()->GetSpaces();
    for (size_t i = 0; i < spaces.size(); ++i) {
      if (spaces[i].id == id) {
        return i;
      }
    }
    return 0;
  }
  // The titles of `id`'s saved tabs, pinned ones marked "*".
  std::string Saved(const std::string& id) {
    std::string titles;
    for (const SavedTab& tab : ReadSpaceTabs(*g_browser_process->local_state(), id)) {
      titles += (titles.empty() ? "" : " ") + std::string(tab.pinned ? "*" : "") +
                base::UTF16ToUTF8(tab.title);
    }
    return titles;
  }
  // Runs the tab menu's Move Tab to Space ▸ `space` for `tab`, as choosing it does.
  void Move(tabs::TabHandle tab, const std::string& space) {
    const int index = tab.Get() ? model()->GetIndexOfTab(tab.Get()) : -1;
    std::unique_ptr<ui::SimpleMenuModel> menu =
        index >= 0 ? CreateMoveToSpaceMenu(model(), index) : nullptr;
    const std::vector<Space> spaces = controller()->GetSpaces();
    const std::string label = base::UTF16ToUTF8(SpaceMenuLabel(spaces[IndexOf(space)]));
    for (size_t i = 0; menu && i < menu->GetItemCount(); ++i) {
      if (base::UTF16ToUTF8(menu->GetLabelAt(i)) == label) {
        menu->ActivatedAt(i);
        return;
      }
    }
    Expect(false, "the submenu offers " + label);
  }
};

MoveRun& TheMoveRun() {
  static base::NoDestructor<MoveRun> run;
  return *run;
}

constexpr char kElsewhereName[] = "Elsewhere";
constexpr char kAcrossPage[] = "<title>Across</title>A";
constexpr char kAgainPage[] = "<title>Again</title>G";

// The window of another profile that shows the space named Elsewhere, if one does.
SidebarController* ElsewhereWindow() {
  MoveRun& run = TheMoveRun();
  for (SidebarController* controller : SidebarController::All()) {
    if (controller->IsPrivate() ||
        controller->GetProfileBaseName() == run.controller()->GetProfileBaseName()) {
      continue;
    }
    for (const Space& space : controller->GetSpaces()) {
      if (space.name == kElsewhereName && space.id == controller->GetActiveSpaceId()) {
        return controller;
      }
    }
  }
  return nullptr;
}

// The addresses of a window's tabs.
std::vector<GURL> TabUrls(SidebarController* controller) {
  std::vector<GURL> urls;
  for (tabs::TabInterface* tab : *controller->browser()->GetTabStripModel()) {
    urls.push_back(tab->GetContents()->GetVisibleURL());
  }
  return urls;
}

GURL DemoPageUrl(const char* page) {
  return GURL(std::string("data:text/html,") + page);
}

// Until the new profile's window is up on its space Elsewhere; then back to the first window.
void WaitForElsewhere() {
  MoveRun& run = TheMoveRun();
  SidebarController* there = ElsewhereWindow();
  if (!there) {
    if (++run.waits < 20) {
      run.steps.insert(run.steps.begin(), base::BindOnce(&WaitForElsewhere));
    } else {
      run.Expect(false, "a window of the new profile on its space");
      run.steps.clear();
    }
    return;
  }
  run.elsewhere = there->GetActiveSpaceId();
  there->SwitchTo(run.IndexOf(run.home));
}

void MoveNextStep() {
  MoveRun& run = TheMoveRun();
  if (!run.browser) {
    ReportDemo(kMoveToSpaceMode, false, "the window went away");
    return;
  }
  if (run.steps.empty()) {
    ReportDemo(kMoveToSpaceMode, run.ok, run.detail);
    return;
  }
  base::OnceClosure step = std::move(run.steps.front());
  run.steps.erase(run.steps.begin());
  std::move(step).Run();
  // A second between steps: saving comes a second after a change.
  PostDemoTask(base::BindOnce(&MoveNextStep), base::Milliseconds(1500));
}

void RunMoveToSpaceDemo(BrowserWindowInterface* browser) {
  FailDemoAfter(kMoveToSpaceMode, base::Seconds(80));
  MoveRun& run = TheMoveRun();
  run.browser = browser->GetWeakPtr();
  run.home = run.controller()->GetActiveSpaceId();
  for (const Space& space : run.controller()->GetSpaces()) {
    if (space.id != run.home) {
      run.work = space.id;
      break;
    }
  }
  if (run.work.empty()) {
    ReportDemo(kMoveToSpaceMode, false, "no second space");
    return;
  }
  run.today = AddDemoTab(browser, "<title>Moved</title>M");
  run.pinned = AddDemoTab(browser, "<title>Pin</title>P");
  run.back = AddDemoTab(browser, "<title>Back</title>K");
  run.model()->SetTabPinned(run.model()->GetIndexOfTab(run.pinned.Get()), true);
  // The menu: Move Tab to Space ▸ with the other space, and nothing moving tabs to a window.
  run.steps.push_back(base::BindOnce([] {
    MoveRun& run = TheMoveRun();
    NoMenuDelegate delegate;
    const int index = run.model()->GetIndexOfTab(run.today.Get());
    TabMenuModel menu(&delegate, TabMenuModelDelegate::From(run.browser.get()), run.model(), index);
    std::string move_label;
    bool new_window = false;
    for (size_t i = 0; i < menu.GetItemCount(); ++i) {
      if (menu.GetCommandIdAt(i) == TabStripModel::CommandMoveToExistingWindow) {
        move_label = base::UTF16ToUTF8(menu.GetLabelAt(i));
      }
      new_window |= menu.GetCommandIdAt(i) == TabStripModel::CommandMoveTabsToNewWindow;
    }
    run.Expect(move_label == "Move Tab to Space", "menu item: " + move_label);
    run.Expect(!new_window, "no Move Tab to New Window");
    std::unique_ptr<ui::SimpleMenuModel> submenu = CreateMoveToSpaceMenu(run.model(), index);
    run.Expect(submenu && submenu->GetItemCount() == run.controller()->GetSpaces().size() - 1,
               "the submenu lists the other spaces");
  }));
  // To a space that is only saved: the window switches to it, showing the tab, alive, after the
  // space's today tabs; its saved tabs come with it.
  run.steps.push_back(base::BindOnce([] {
    MoveRun& run = TheMoveRun();
    run.detail += " work_before=[" + run.Saved(run.work) + "]";
    run.Move(run.today, run.work);
  }));
  run.steps.push_back(base::BindOnce([] {
    MoveRun& run = TheMoveRun();
    run.Expect(run.controller()->GetActiveSpaceId() == run.work, "on the space moved to");
    tabs::TabInterface* today = run.today.Get();
    run.Expect(today && run.model()->GetActiveTab() == today, "showing the same tab, alive");
    run.Expect(today && run.model()->GetIndexOfTab(today) == run.model()->count() - 1,
               "after the space's today tabs");
    bool hacker_news = false;
    for (tabs::TabInterface* tab : *run.model()) {
      hacker_news |= tab->IsPinned() && tab->GetContents()->GetTitle() == u"Hacker News";
    }
    run.Expect(hacker_news, "the space's saved tabs are there too");
    // Back to the space it came from, parked in the window.
    run.Move(run.today, run.home);
  }));
  run.steps.push_back(base::BindOnce([] {
    MoveRun& run = TheMoveRun();
    run.Expect(run.controller()->GetActiveSpaceId() == run.home, "back on the first space");
    const int moved = run.today.Get() ? run.model()->GetIndexOfTab(run.today.Get()) : -1;
    const int back = run.back.Get() ? run.model()->GetIndexOfTab(run.back.Get()) : -1;
    run.Expect(moved >= 0 && back >= 0 && moved > back, "after the space's today tabs");
    run.Expect(run.model()->GetActiveTab() == run.today.Get(), "shown");
    // A pinned tab goes after the pinned tabs of the space moved to.
    run.Move(run.pinned, run.work);
  }));
  run.steps.push_back(base::BindOnce([] {
    MoveRun& run = TheMoveRun();
    run.Expect(run.controller()->GetActiveSpaceId() == run.work, "on the space again");
    tabs::TabInterface* pinned = run.pinned.Get();
    const int at = pinned ? run.model()->GetIndexOfTab(pinned) : -1;
    run.Expect(pinned && pinned->IsPinned() && run.model()->GetActiveTab() == pinned,
               "showing the pinned tab, still pinned");
    run.Expect(at == run.model()->IndexOfFirstNonPinnedTab() - 1, "after the space's pinned tabs");
    run.detail += " work_after=[" + run.Saved(run.work) + "]";
    run.controller()->SwitchTo(run.IndexOf(run.home));
  }));
  run.steps.push_back(base::BindOnce([] {
    MoveRun& run = TheMoveRun();
    run.Expect(run.controller()->GetActiveSpaceId() == run.home, "home for the second window");
    // A second window, on the second space (New Window shares this one's; it switches).
    chrome::ExecuteCommand(run.browser.get(), IDC_NEW_WINDOW);
  }));
  run.steps.push_back(base::BindOnce([] {
    MoveRun& run = TheMoveRun();
    for (SidebarController* controller : SidebarController::All()) {
      if (controller->browser() != run.browser.get() && !controller->IsPrivate()) {
        run.other = controller->browser()->GetWeakPtr();
      }
    }
    if (!run.other) {
      run.Expect(false, "a second window");
      run.steps.clear();
      return;
    }
    SidebarController::FromBrowser(run.other.get())->SwitchTo(run.IndexOf(run.work));
  }));
  // Two tabs selected: Move Tabs to Space, into the window that shows the space, alive.
  run.steps.push_back(base::BindOnce([] {
    MoveRun& run = TheMoveRun();
    TabStripModel* model = run.model();
    const int today = model->GetIndexOfTab(run.today.Get());
    const int back = model->GetIndexOfTab(run.back.Get());
    model->ActivateTabAt(today);
    model->SelectTabAt(back);
    NoMenuDelegate delegate;
    TabMenuModel menu(&delegate, TabMenuModelDelegate::From(run.browser.get()), model, back);
    std::string move_label;
    for (size_t i = 0; i < menu.GetItemCount(); ++i) {
      if (menu.GetCommandIdAt(i) == TabStripModel::CommandMoveToExistingWindow) {
        move_label = base::UTF16ToUTF8(menu.GetLabelAt(i));
      }
    }
    run.Expect(move_label == "Move Tabs to Space", "menu item for two tabs: " + move_label);
    run.Move(run.back, run.work);
  }));
  run.steps.push_back(base::BindOnce([] {
    MoveRun& run = TheMoveRun();
    TabStripModel* other = run.other ? run.other->GetTabStripModel() : nullptr;
    run.Expect(other && run.today.Get() && run.back.Get() &&
                   other->GetIndexOfTab(run.today.Get()) >= 0 &&
                   other->GetIndexOfTab(run.back.Get()) >= 0,
               "both in the window showing the space, the same tabs");
    run.Expect(run.model()->GetIndexOfTab(run.today.Get()) < 0, "and out of this one");
    // That window shows the first of them; this one stays on its space.
    run.Expect(other && other->GetActiveTab() == run.back.Get(), "that window shows it");
    run.Expect(run.controller()->GetActiveSpaceId() == run.home, "this window stays put");
    if (run.other) {
      run.other->GetWindow()->Close();
    }
    // A space in a new profile, which opens in a window of its own.
    run.controller()->CreateSpace(kElsewhereName, "🌵", 120, /*profile=*/"",
                                  base::UTF8ToUTF16(std::string(kElsewhereName)));
  }));
  run.steps.push_back(base::BindOnce(&WaitForElsewhere));
  // Into another profile's space that a window shows: the tab closes here and opens there.
  run.steps.push_back(base::BindOnce([] {
    MoveRun& run = TheMoveRun();
    run.Expect(run.controller()->GetActiveSpaceId() == run.home, "back from the new profile");
    std::unique_ptr<ui::SimpleMenuModel> submenu =
        CreateMoveToSpaceMenu(run.model(), run.model()->active_index());
    run.Expect(submenu && submenu->GetItemCount() == run.controller()->GetSpaces().size() - 1,
               "the submenu lists every other space, the other profile's too");
    run.across = AddDemoTab(run.browser.get(), kAcrossPage);
    run.Move(run.across, run.elsewhere);
  }));
  run.steps.push_back(base::BindOnce([] {
    MoveRun& run = TheMoveRun();
    run.Expect(!run.across.Get(), "the moved tab left this profile's window");
    SidebarController* there = ElsewhereWindow();
    tabs::TabInterface* shown =
        there ? there->browser()->GetTabStripModel()->GetActiveTab() : nullptr;
    run.Expect(shown && shown->GetContents()->GetVisibleURL() == DemoPageUrl(kAcrossPage),
               "the window showing the other profile's space shows it, from its address");
    run.Expect(there && there->browser()->GetWindow()->IsVisible(), "and that window is up");
    if (there) {
      there->browser()->GetWindow()->Close();
    }
  }));
  // Into another profile's space no window shows: a window opens on it, showing the tab.
  run.steps.push_back(base::BindOnce([] {
    MoveRun& run = TheMoveRun();
    run.Expect(!ElsewhereWindow(), "no window shows the other profile's space");
    run.again = AddDemoTab(run.browser.get(), kAgainPage);
    run.Move(run.again, run.elsewhere);
  }));
  run.steps.push_back(base::BindOnce([] {
    MoveRun& run = TheMoveRun();
    run.Expect(!run.again.Get(), "the second tab left this profile's window");
    SidebarController* there = ElsewhereWindow();
    tabs::TabInterface* shown =
        there ? there->browser()->GetTabStripModel()->GetActiveTab() : nullptr;
    std::string seen = there ? "" : "none";
    for (const GURL& url : there ? TabUrls(there) : std::vector<GURL>()) {
      seen += (seen.empty() ? "" : " ") + url.possibly_invalid_spec().substr(0, 40);
    }
    run.detail += " elsewhere=[" + seen + "] shown=" +
                  (shown ? shown->GetContents()->GetVisibleURL().possibly_invalid_spec() : "-");
    run.Expect(shown && shown->GetContents()->GetVisibleURL() == DemoPageUrl(kAgainPage),
               "a window opened on the space shows it");
    run.Expect(there && std::ranges::contains(TabUrls(there), DemoPageUrl(kAcrossPage)),
               "with the tab moved there before");
    run.Expect(there && TabUrls(there).back() == DemoPageUrl(kAgainPage),
               "after the space's today tabs");
    if (there) {
      there->browser()->GetWindow()->Close();
    }
  }));
  PostDemoTask(base::BindOnce(&MoveNextStep), base::Seconds(2));
}

// --------------------------------------------------------------- shared-space

// File > New Window opens on the window's space, the two windows share its pinned tabs, and a
// pinned tab's page goes to the window that shows it.
struct SharedRun : DemoChecks {
  base::WeakPtr<BrowserWindowInterface> first;
  base::WeakPtr<BrowserWindowInterface> second;
  std::string space;
  tabs::TabHandle one, two;                                // pinned tabs of the first window
  raw_ptr<const content::WebContents> page_one = nullptr;  // the page of `one`
  raw_ptr<const content::WebContents> page_two = nullptr;  // the page of `two`
  std::vector<base::OnceClosure> steps;

  SidebarController* Of(base::WeakPtr<BrowserWindowInterface>& window) {
    return window ? SidebarController::FromBrowser(window.get()) : nullptr;
  }
  // A window's pinned tabs as "title(name)" with "~" for a sleeping one and "[group]" for one in a
  // pinned group.
  std::string Pinned(base::WeakPtr<BrowserWindowInterface>& window) {
    if (!window) {
      return "gone";
    }
    TabStripModel* model = window->GetTabStripModel();
    SidebarController* controller = Of(window);
    std::string text;
    for (int i = 0; i < model->IndexOfFirstNonPinnedTab(); ++i) {
      tabs::TabInterface* tab = model->GetTabAtIndex(i);
      std::string title = base::UTF16ToUTF8(TabRowTitle(tab, tab->GetContents()->GetTitle()));
      if (const PinnedGroup* group = controller->pinned_groups().GroupOf(tab)) {
        title += "[" + base::UTF16ToUTF8(group->title) + "]";
      }
      text += (text.empty() ? "" : " ") + std::string(IsAsleep(*tab) ? "~" : "") + title;
    }
    return text;
  }
  // What the space's saved tabs are: how many pinned, whether the today tab "Own" is among them,
  // and the titles their rows show ("^" for a pinned one).
  struct Saved {
    int pinned = 0;
    bool own = false;
    std::string text;

    // Saved as the demo's edits leave it: three pinned tabs and the second window's today tab.
    bool Complete() const { return pinned == 3 && own; }
  };
  Saved SavedSpace() const {
    Saved saved;
    const std::vector<SavedTab> tabs = ReadSpaceTabs(*g_browser_process->local_state(), space);
    if (tabs.empty()) {
      saved.text = " none";
    }
    for (const SavedTab& tab : tabs) {
      saved.pinned += tab.pinned;
      saved.own |= !tab.pinned && tab.title == u"Own";
      saved.text += " " + std::string(tab.pinned ? "^" : "") +
                    base::UTF16ToUTF8(TabTitleToShow(tab.custom, tab.title, /*asleep=*/false));
    }
    return saved;
  }
  // `window`'s page views, or null.
  static MultiContentsView* PageViews(base::WeakPtr<BrowserWindowInterface>& window) {
    BrowserView* view = window ? BrowserView::GetBrowserViewForBrowser(window.get()) : nullptr;
    return view ? view->multi_contents_view() : nullptr;
  }
  // The pages `window`'s views hold: the shown one, then the split view's other half.
  std::string Hosted(base::WeakPtr<BrowserWindowInterface>& window) {
    MultiContentsView* views = PageViews(window);
    if (!views) {
      return "gone";
    }
    const auto title = [](ContentsWebView* view) {
      return view && view->web_contents() ? base::UTF16ToUTF8(view->web_contents()->GetTitle())
                                          : std::string("-");
    };
    return title(views->GetActiveContentsView()) +
           (views->IsInSplitView() ? "|" + title(views->GetInactiveContentsView()) : "");
  }
  // Whether one of `window`'s views holds `page`.
  bool Hosts(base::WeakPtr<BrowserWindowInterface>& window, const content::WebContents* page) {
    MultiContentsView* views = PageViews(window);
    return views && (views->GetActiveContentsView()->web_contents() == page ||
                     views->GetInactiveContentsView()->web_contents() == page);
  }
  // Whether `window` shows the split view of `shown` and `other`, each in its own half.
  bool ShowsSplit(base::WeakPtr<BrowserWindowInterface>& window,
                  tabs::TabInterface* shown,
                  tabs::TabInterface* other) {
    MultiContentsView* views = PageViews(window);
    return views && views->IsInSplitView() &&
           views->GetActiveContentsView()->web_contents() == shown->GetContents() &&
           views->GetInactiveContentsView()->web_contents() == other->GetContents();
  }
  // `window`'s today tab titled `title`, or null.
  tabs::TabInterface* TodayTab(base::WeakPtr<BrowserWindowInterface>& window,
                               const std::u16string& title) {
    if (!window) {
      return nullptr;
    }
    for (tabs::TabInterface* tab : *window->GetTabStripModel()) {
      if (!tab->IsPinned() && TabRowTitle(tab, tab->GetContents()->GetTitle()) == title) {
        return tab;
      }
    }
    return nullptr;
  }
  tabs::TabInterface* PinnedAt(base::WeakPtr<BrowserWindowInterface>& window, int index) {
    TabStripModel* model = window ? window->GetTabStripModel() : nullptr;
    return model && index < model->IndexOfFirstNonPinnedTab() ? model->GetTabAtIndex(index)
                                                              : nullptr;
  }
};

SharedRun& TheSharedRun() {
  static base::NoDestructor<SharedRun> run;
  return *run;
}

// Waits, a step at a time and for at most five steps, until the second window shows the first
// window's edits and the space is saved with them (SharedRun::Saved::Complete); the next step
// checks both. The steps it waited are logged, so a save that comes later than it should shows.
void SharedWaitForSave(int tries) {
  SharedRun& run = TheSharedRun();
  const bool level = run.Pinned(run.second) == "~Mail ~Two ~Three";
  if ((!level || !run.SavedSpace().Complete()) && tries < 4) {
    run.steps.insert(run.steps.begin(), base::BindOnce(&SharedWaitForSave, tries + 1));
    return;
  }
  if (tries > 0) {
    run.detail += " save_waits=" + base::NumberToString(tries);
  }
}

void SharedNextStep() {
  SharedRun& run = TheSharedRun();
  if (!run.first) {
    ReportDemo(kSharedSpaceMode, false, "the first window went away");
    return;
  }
  if (run.steps.empty()) {
    ReportDemo(kSharedSpaceMode, run.ok, run.detail);
    return;
  }
  base::OnceClosure step = std::move(run.steps.front());
  run.steps.erase(run.steps.begin());
  std::move(step).Run();
  PostDemoTask(base::BindOnce(&SharedNextStep), base::Milliseconds(1500));
}

void RunSharedSpaceDemo(BrowserWindowInterface* browser) {
  FailDemoAfter(kSharedSpaceMode, base::Seconds(60));
  SharedRun& run = TheSharedRun();
  run.first = browser->GetWeakPtr();
  run.space = run.Of(run.first)->GetActiveSpaceId();
  TabStripModel* model = browser->GetTabStripModel();
  // Two pinned tabs, the first one's page open.
  run.one = AddDemoTab(browser, "<title>One</title>1");
  run.two = AddDemoTab(browser, "<title>Two</title>2");
  model->SetTabPinned(model->GetIndexOfTab(run.one.Get()), true);
  model->SetTabPinned(model->GetIndexOfTab(run.two.Get()), true);
  run.steps.push_back(base::BindOnce([] {
    SharedRun& run = TheSharedRun();
    run.page_one = run.one.Get()->GetContents();
    run.page_two = run.two.Get()->GetContents();
    run.detail += " first=[" + run.Pinned(run.first) + "]";
    chrome::ExecuteCommand(run.first.get(), IDC_NEW_WINDOW);
  }));
  // The new window shows the same space, with sleeping copies of its pinned tabs and a tab of its
  // own.
  run.steps.push_back(base::BindOnce([] {
    SharedRun& run = TheSharedRun();
    for (SidebarController* controller : SidebarController::All()) {
      if (controller->browser() != run.first.get() && !controller->IsPrivate()) {
        run.second = controller->browser()->GetWeakPtr();
      }
    }
    if (!run.second) {
      run.Expect(false, "a new window");
      run.steps.clear();
      return;
    }
    const std::string pinned = run.Pinned(run.second);
    run.detail += " second=[" + pinned + "]";
    run.Expect(run.Of(run.second)->GetActiveSpaceId() == run.space, "the new window's space");
    run.Expect(pinned == "~One ~Two", "the new window's pinned tabs: " + pinned);
    TabStripModel* second = run.second->GetTabStripModel();
    run.Expect(second->count() == second->IndexOfFirstNonPinnedTab() + 1 &&
                   !second->GetActiveTab()->IsPinned(),
               "the new window shows a tab of its own");
    // A today tab of the second window's own.
    chrome::AddAndReturnTabAt(run.second.get(), GURL("data:text/html,<title>Own</title>O"), -1,
                              /*foreground=*/false);
    // A rename and a new pinned tab in the first window reach the second.
    RenameTab(run.one.Get(), u"Mail");
    content::WebContents* three = chrome::AddAndReturnTabAt(
        run.first.get(), GURL("data:text/html,<title>Three</title>3"), -1, /*foreground=*/false);
    run.first->GetTabStripModel()->SetTabPinned(
        run.first->GetTabStripModel()->GetIndexOfWebContents(three), true);
  }));
  // The space is saved a second after its tabs last change, and bringing the other window's tabs
  // level changes them again: the check waits for the save.
  run.steps.push_back(base::BindOnce(&SharedWaitForSave, 0));
  run.steps.push_back(base::BindOnce([] {
    SharedRun& run = TheSharedRun();
    const std::string pinned = run.Pinned(run.second);
    run.Expect(pinned == "~Mail ~Two ~Three", "renamed and added there: " + pinned);
    // The space is saved with its pinned tabs once and both windows' today tabs.
    const SharedRun::Saved saved = run.SavedSpace();
    run.Expect(saved.pinned == 3, "saved with its pinned tabs once, saved:" + saved.text);
    run.Expect(saved.own, "saved with the other window's today tab, saved:" + saved.text);
    // Today tabs are shared too: the first window has the second's, asleep.
    tabs::TabInterface* own = run.TodayTab(run.first, u"Own");
    std::string today;
    for (tabs::TabInterface* tab : *run.first->GetTabStripModel()) {
      if (!tab->IsPinned()) {
        today += " [" + base::UTF16ToUTF8(TabRowTitle(tab, tab->GetContents()->GetTitle())) +
                 (IsAsleep(*tab) ? "~" : "") + "]";
      }
    }
    run.Expect(own && IsAsleep(*own),
               "the first window has the second's today tab, asleep:" + today);
    // A move and a pinned group in the second window reach the first.
    TabStripModel* second = run.second->GetTabStripModel();
    second->MoveWebContentsAt(2, 0, /*select_after_move=*/false);
    run.Of(run.second)
        ->pinned_groups()
        .Create({run.PinnedAt(run.second, 2)}, PinnedGroup{.title = u"G"});
  }));
  run.steps.push_back(base::BindOnce([] {
    SharedRun& run = TheSharedRun();
    const std::string first = run.Pinned(run.first);
    run.Expect(first == "Three Mail Two[G]", "moved and grouped there: " + first);
    // Showing a pinned tab in the second window brings its page over.
    tabs::TabInterface* mail = run.PinnedAt(run.second, 1);
    run.second->GetTabStripModel()->ActivateTab(mail);
  }));
  run.steps.push_back(base::BindOnce([] {
    SharedRun& run = TheSharedRun();
    tabs::TabInterface* mail = run.PinnedAt(run.second, 1);
    run.Expect(mail && mail->GetContents() == run.page_one, "the page came over");
    run.Expect(
        run.one.Get() && run.one.Get()->GetContents() != run.page_one && IsAsleep(*run.one.Get()),
        "the first window's copy sleeps");
    run.detail += " after_show: first=[" + run.Pinned(run.first) + "] second=[" +
                  run.Pinned(run.second) + "]";
    // Removing a pinned tab in one window removes it in the other: Three, asleep, closed.
    tabs::TabInterface* three = run.PinnedAt(run.second, 0);
    run.second->GetTabStripModel()->CloseWebContentsAt(
        run.second->GetTabStripModel()->GetIndexOfTab(three), TabCloseTypes::CLOSE_USER_GESTURE);
  }));
  run.steps.push_back(base::BindOnce([] {
    SharedRun& run = TheSharedRun();
    const std::string first = run.Pinned(run.first);
    run.Expect(first == "~Mail Two[G]", "removed there: " + first);
    // The second window goes to another space: the page goes back to the first window.
    SidebarController* second = run.Of(run.second);
    const std::vector<Space> spaces = second->GetSpaces();
    for (size_t i = 0; i < spaces.size(); ++i) {
      if (spaces[i].id != run.space && spaces[i].profile == second->GetProfileBaseName()) {
        second->SwitchTo(i);
        break;
      }
    }
  }));
  run.steps.push_back(base::BindOnce([] {
    SharedRun& run = TheSharedRun();
    run.Expect(run.Of(run.second)->GetActiveSpaceId() != run.space, "the second window left");
    run.Expect(run.one.Get() && run.one.Get()->GetContents() == run.page_one,
               "the page went back to the first window");
    const std::string first = run.Pinned(run.first);
    run.Expect(first == "Mail Two[G]", "the first window keeps them: " + first);
    tabs::TabInterface* own = run.TodayTab(run.first, u"Own");
    run.Expect(own && !IsAsleep(*own), "and the today tab, with its page");
    const std::string second = run.Pinned(run.second);
    run.Expect(second.find("Mail") == std::string::npos, "none of them in the other space");
    run.Expect(!run.TodayTab(run.second, u"Own"), "nor its today tabs");
    // The space it went to keeps its own pinned tab.
    run.Expect(second.find("Hacker News") != std::string::npos,
               "the other space's pinned tabs: " + second);
    // The first window's command bar lists that tab, and going to it brings the second window up
    // on it without moving the first.
    SidebarController* controller = run.Of(run.first);
    std::optional<TabEntry> entry;
    for (const TabEntry& tab : controller->GetAllTabs()) {
      if (tab.page_title == u"Hacker News" && tab.tab.Get()) {
        entry = tab;
      }
    }
    run.Expect(entry.has_value(), "the command bar lists the other window's tab");
    if (entry) {
      controller->GoToTab(*entry);
      run.Expect(run.second->GetTabStripModel()->GetActiveTab() == entry->tab.Get() &&
                     controller->GetActiveSpaceId() == run.space,
                 "going to it shows it in its window");
    }
    // Back to the shared space: its tabs come from the first window.
    SidebarController* second_controller = run.Of(run.second);
    const std::vector<Space> spaces = second_controller->GetSpaces();
    for (size_t i = 0; i < spaces.size(); ++i) {
      if (spaces[i].id == run.space) {
        second_controller->SwitchTo(i);
      }
    }
  }));
  run.steps.push_back(base::BindOnce([] {
    SharedRun& run = TheSharedRun();
    const std::string second = run.Pinned(run.second);
    run.Expect(run.Of(run.second)->GetActiveSpaceId() == run.space, "back on the shared space");
    run.Expect(second == "~Mail ~Two[G]", "its pinned tabs again: " + second);
    tabs::TabInterface* own = run.TodayTab(run.second, u"Own");
    run.Expect(own && IsAsleep(*own), "and the today tab, asleep");
    // Two windows share it and one other space has none: it can still be deleted (both would go
    // there).
    SidebarController* first = run.Of(run.first);
    const std::vector<Space> spaces = first->GetSpaces();
    for (size_t i = 0; i < spaces.size(); ++i) {
      if (spaces[i].id == run.space) {
        run.Expect(first->CanDeleteSpace(i), "a shared space can be deleted");
      }
    }
    // Mail's page to the second window again.
    run.second->GetTabStripModel()->ActivateTab(run.PinnedAt(run.second, 0));
  }));
  // Today tabs' groups and split views are shared too: a group made in the first window, a split
  // view made of its tabs in the second.
  run.steps.push_back(base::BindOnce([] {
    SharedRun& run = TheSharedRun();
    chrome::AddAndReturnTabAt(run.first.get(), GURL("data:text/html,<title>Notes</title>N"), -1,
                              /*foreground=*/false);
  }));
  run.steps.push_back(base::BindOnce([] {
    SharedRun& run = TheSharedRun();
    TabStripModel* first = run.first->GetTabStripModel();
    tabs::TabInterface* own = run.TodayTab(run.first, u"Own");
    tabs::TabInterface* notes = run.TodayTab(run.first, u"Notes");
    if (!own || !notes) {
      run.Expect(false, "the first window's today tabs");
      return;
    }
    std::vector<int> indices = {first->GetIndexOfTab(own), first->GetIndexOfTab(notes)};
    std::ranges::sort(indices);
    const tab_groups::TabGroupId group = first->AddToNewGroup(indices);
    first->ChangeTabGroupVisuals(
        group, tab_groups::TabGroupVisualData(u"Docs", tab_groups::TabGroupColorId::kGreen));
  }));
  run.steps.push_back(base::BindOnce([] {
    SharedRun& run = TheSharedRun();
    TabStripModel* second = run.second->GetTabStripModel();
    tabs::TabInterface* own = run.TodayTab(run.second, u"Own");
    tabs::TabInterface* notes = run.TodayTab(run.second, u"Notes");
    const std::optional<tab_groups::TabGroupId> group = own ? own->GetGroup() : std::nullopt;
    run.Expect(group && notes && notes->GetGroup() == group &&
                   second->group_model()->GetTabGroup(*group)->visual_data()->title() == u"Docs",
               "the group is in the second window too");
    if (!own || !notes) {
      return;
    }
    second->AddToNewSplit({second->GetIndexOfTab(own), second->GetIndexOfTab(notes)},
                          split_tabs::SplitTabVisualData(),
                          split_tabs::SplitTabCreatedSource::kDragAndDropTab);
  }));
  run.steps.push_back(base::BindOnce([] {
    SharedRun& run = TheSharedRun();
    tabs::TabInterface* own = run.TodayTab(run.first, u"Own");
    tabs::TabInterface* notes = run.TodayTab(run.first, u"Notes");
    run.Expect(own && notes && own->IsSplit() && own->GetSplit() == notes->GetSplit(),
               "the split view is in the first window too");
    run.Expect(own && notes && own->GetGroup() && own->GetGroup() == notes->GetGroup(),
               "still in their group");
  }));
  // A split view's pages move between the windows as one: the window they leave shows another tab
  // first, and the one they come to shows both. A focus the window they left still reports for
  // one of them changes nothing there (lb::ActivatesOnSplitFocus); in the window that has them,
  // focusing the other half makes it the active tab, as in Chromium.
  run.steps.push_back(base::BindOnce([] {
    SharedRun& run = TheSharedRun();
    // The first window shows the split view first, so its views hold both pages.
    if (tabs::TabInterface* own = run.TodayTab(run.first, u"Own")) {
      run.first->GetTabStripModel()->ActivateTab(own);
    }
  }));
  run.steps.push_back(base::BindOnce([] {
    SharedRun& run = TheSharedRun();
    tabs::TabInterface* own = run.TodayTab(run.first, u"Own");
    tabs::TabInterface* notes = run.TodayTab(run.first, u"Notes");
    run.Expect(own && notes && run.first->GetTabStripModel()->GetActiveTab() == own &&
                   !IsAsleep(*own) && !IsAsleep(*notes),
               "the first window shows the split view, both pages open there");
    run.Expect(own && notes && run.ShowsSplit(run.first, own, notes),
               "its views show both pages: " + run.Hosted(run.first));
    // Then the second window shows it: both pages come over.
    if (tabs::TabInterface* second_own = run.TodayTab(run.second, u"Own")) {
      run.second->GetTabStripModel()->ActivateTab(second_own);
    }
  }));
  run.steps.push_back(base::BindOnce([] {
    SharedRun& run = TheSharedRun();
    tabs::TabInterface* own = run.TodayTab(run.second, u"Own");
    tabs::TabInterface* notes = run.TodayTab(run.second, u"Notes");
    tabs::TabInterface* first_own = run.TodayTab(run.first, u"Own");
    tabs::TabInterface* first_notes = run.TodayTab(run.first, u"Notes");
    tabs::TabInterface* first_active = run.first->GetTabStripModel()->GetActiveTab();
    run.Expect(own && notes && run.second->GetTabStripModel()->GetActiveTab() == own &&
                   own->GetSplit() == notes->GetSplit() && first_own && first_notes &&
                   IsAsleep(*first_own) && IsAsleep(*first_notes),
               "the split view's pages are in the second window, the first's copies asleep");
    run.Expect(first_active && first_active != first_own && first_active != first_notes,
               "the first window shows another tab");
    BrowserView* first_view = BrowserView::GetBrowserViewForBrowser(run.first.get());
    MultiContentsView* first_contents = first_view ? first_view->multi_contents_view() : nullptr;
    if (!own || !notes || !first_contents) {
      run.Expect(false, "the second window's split view and the first window's page view");
      return;
    }
    run.Expect(run.ShowsSplit(run.second, own, notes),
               "the second window's views show both pages: " + run.Hosted(run.second));
    run.Expect(
        !run.Hosts(run.first, own->GetContents()) && !run.Hosts(run.first, notes->GetContents()),
        "the first window's views hold neither page: " + run.Hosted(run.first));
    content::WebContents* page = own->GetContents();
    // The late focus: the first window reports its old page's focus, now the second's.
    first_contents->delegate_for_testing()->WebContentsFocused(page);
    run.Expect(
        run.first->GetTabStripModel()->GetActiveTab() == first_active && own->GetContents() == page,
        "a moved page's focus changes nothing in the window it left");
    // Notes, the split view's other half in the second window, gets focus there: it is shown.
    MultiContentsView* second_contents =
        BrowserView::GetBrowserViewForBrowser(run.second.get())->multi_contents_view();
    second_contents->delegate_for_testing()->WebContentsFocused(notes->GetContents());
    run.Expect(run.second->GetTabStripModel()->GetActiveTab() == notes,
               "focusing the other half of the shown split view shows it");
  }));
  run.steps.push_back(base::BindOnce([] {
    SharedRun& run = TheSharedRun();
    run.Expect(
        run.PinnedAt(run.second, 0) && run.PinnedAt(run.second, 0)->GetContents() == run.page_one,
        "the page came over again");
    // The first window unpins Mail: it is a today tab in both windows, its page where it was.
    TabStripModel* first = run.first->GetTabStripModel();
    first->SetTabPinned(first->GetIndexOfTab(run.one.Get()), false);
  }));
  run.steps.push_back(base::BindOnce([] {
    SharedRun& run = TheSharedRun();
    run.Expect(run.one.Get() && !run.one.Get()->IsPinned(), "unpinned in the first window");
    const std::string second = run.Pinned(run.second);
    run.Expect(second == "~Two[G]", "unpinned in the second window too: " + second);
    tabs::TabInterface* mail = run.TodayTab(run.second, u"Mail");
    run.Expect(mail && mail->GetContents() == run.page_one, "a today tab there, with its page");
    // Two's page to the second window, then the second window closes: the pages come back.
    run.second->GetTabStripModel()->ActivateTab(run.PinnedAt(run.second, 0));
  }));
  run.steps.push_back(base::BindOnce([] {
    SharedRun& run = TheSharedRun();
    run.Expect(
        run.PinnedAt(run.second, 0) && run.PinnedAt(run.second, 0)->GetContents() == run.page_two,
        "Two's page came over");
    run.second->GetWindow()->Close();
  }));
  run.steps.push_back(base::BindOnce([] {
    SharedRun& run = TheSharedRun();
    run.Expect(!run.second, "the second window closed");
    run.Expect(run.two.Get() && run.two.Get()->GetContents() == run.page_two && run.one.Get() &&
                   run.one.Get()->GetContents() == run.page_one,
               "its open pages came back to the first window");
    // Move Tab to New Window on a pinned tab: the new window shows the space with that tab and its
    // page, and the first window keeps a copy.
    run.first->GetTabStripModel()->ActivateTab(run.two.Get());
    chrome::ExecuteCommand(run.first.get(), IDC_MOVE_TAB_TO_NEW_WINDOW);
  }));
  run.steps.push_back(base::BindOnce([] {
    SharedRun& run = TheSharedRun();
    tabs::TabInterface* two = run.two.Get();
    BrowserWindowInterface* window = two ? two->GetBrowserWindowInterface() : nullptr;
    run.Expect(window && window != run.first.get() && two->IsPinned() &&
                   two->GetContents() == run.page_two,
               "the moved pinned tab is in the new window, with its page");
    SidebarController* controller = window ? SidebarController::FromBrowser(window) : nullptr;
    run.Expect(controller && controller->GetActiveSpaceId() == run.space, "on the same space");
    const std::string first = run.Pinned(run.first);
    // (It left its pinned group as it went to another window, as any tab does.)
    run.Expect(first == "~Two", "the first window keeps it, asleep: " + first);
    if (window && window != run.first.get()) {
      window->GetWindow()->Close();
    }
  }));
  run.steps.push_back(base::BindOnce([] {
    SharedRun& run = TheSharedRun();
    TabStripModel* model = run.first->GetTabStripModel();
    while (model->IndexOfFirstNonPinnedTab() > 0) {
      model->SetTabPinned(0, false);
    }
    for (const std::u16string& title : {u"Mail", u"Two", u"Own", u"Notes"}) {
      if (tabs::TabInterface* tab = run.TodayTab(run.first, title)) {
        model->CloseWebContentsAt(model->GetIndexOfTab(tab), TabCloseTypes::CLOSE_NONE);
      }
    }
  }));
  PostDemoTask(base::BindOnce(&SharedNextStep), base::Seconds(2));
}

// shared-space-quit: two pinned tabs and a today tab, a second window from New Window, a clean
// quit. shared-space-restart, run next on the same profile: both windows come back on the one space
// with the same tabs and share it again (a rename in one reaches the other).
void RunSharedQuitDemo(BrowserWindowInterface* browser) {
  FailDemoAfter(kSharedQuitMode, base::Seconds(30));
  TabStripModel* model = browser->GetTabStripModel();
  for (const char* page : {"<title>Mail</title>M", "<title>Docs</title>D"}) {
    const tabs::TabHandle tab = AddDemoTab(browser, page);
    model->SetTabPinned(model->GetIndexOfTab(tab.Get()), true);
  }
  AddDemoTab(browser, "<title>Today</title>T");  // and a today tab
  PostDemoTask(base::BindOnce(
                   [](base::WeakPtr<BrowserWindowInterface> browser) {
                     if (browser) {
                       chrome::ExecuteCommand(browser.get(), IDC_NEW_WINDOW);
                     }
                   },
                   browser->GetWeakPtr()),
               base::Seconds(2));
  PostDemoTask(base::BindOnce([] {
                 std::vector<std::string> spaces;
                 for (SidebarController* controller : SidebarController::All()) {
                   spaces.push_back(controller->GetActiveSpaceId());
                 }
                 const bool shared = spaces.size() == 2 && spaces[0] == spaces[1];
                 ReportDemo(kSharedQuitMode, shared, shared ? "two windows on one space" : "");
                 // A clean quit, so the next launch restores this session.
                 PostDemoTask(base::BindOnce(&chrome::AttemptExit), base::Seconds(1));
               }),
               base::Seconds(5));
}

void RunSharedRestartDemo(BrowserWindowInterface* browser) {
  FailDemoAfter(kSharedRestartMode, base::Seconds(30));
  PostDemoTask(
      base::BindOnce([] {
        SharedRun& run = TheSharedRun();
        std::vector<SidebarController*> windows = SidebarController::All();
        if (windows.size() != 2) {
          ReportDemo(kSharedRestartMode, false, "windows: " + base::NumberToString(windows.size()));
          return;
        }
        run.first = windows[0]->browser()->GetWeakPtr();
        run.second = windows[1]->browser()->GetWeakPtr();
        run.Expect(windows[0]->GetActiveSpaceId() == windows[1]->GetActiveSpaceId(),
                   "both windows on one space");
        const std::string first = run.Pinned(run.first);
        const std::string second = run.Pinned(run.second);
        run.detail += " first=[" + first + "] second=[" + second + "]";
        // The restored tabs haven't loaded: titles are the saved ones, and no copy over.
        run.Expect(
            first.find("Mail") != std::string::npos && second.find("Mail") != std::string::npos,
            "both have the pinned tabs");
        RenameTab(run.PinnedAt(run.first, 0), u"Renamed");
      }),
      base::Seconds(4));
  PostDemoTask(
      base::BindOnce([] {
        SharedRun& run = TheSharedRun();
        const std::string second = run.Pinned(run.second);
        run.Expect(second.find("Renamed") != std::string::npos,
                   "the rename reached the other window: " + second);
        // The same pinned tabs, in the same order: their links (a restored tab that hasn't
        // loaded may show its address for a title).
        const auto links = [](base::WeakPtr<BrowserWindowInterface>& window) {
          std::string text;
          for (tabs::TabInterface* tab : *window->GetTabStripModel()) {
            const GURL link = tab->IsPinned() ? PinnedUrlOf(tab) : CurrentUrlOf(tab);
            if (tab->IsPinned() || !IsBlankTabUrl(link)) {
              text += link.spec() + " ";
            }
          }
          return text;
        };
        run.Expect(links(run.first) == links(run.second),
                   "the same pinned tabs: [" + links(run.first) + "] [" + links(run.second) + "]");
        ReportDemo(kSharedRestartMode, run.ok, run.detail);
      }),
      base::Seconds(6));
}

// --------------------------------------------------------------- sidebar-scroll

struct ScrollRun : DemoChecks {
  base::WeakPtr<BrowserWindowInterface> browser;
  std::vector<tabs::TabHandle> added;

  TabStripModel* model() { return browser->GetTabStripModel(); }
  views::ScrollView* Scroll() {
    VerticalTabStripRegionView* region = Region(browser.get());
    return region ? region->lb_tabs_scroll() : nullptr;
  }
  // Whether `tab`'s row is wholly inside the scroll view's visible part.
  bool RowInSight(tabs::TabInterface* tab) {
    views::ScrollView* scroll = Scroll();
    TabView* view = FindTabViewForDemo(browser.get(), tab);
    if (!scroll || !view || !scroll->contents()) {
      return false;
    }
    const gfx::Rect row =
        views::View::ConvertRectToTarget(view, scroll->contents(), view->GetLocalBounds());
    return scroll->GetVisibleRect().Contains(row);
  }
};

ScrollRun& TheScrollRun() {
  static base::NoDestructor<ScrollRun> run;
  return *run;
}

// Closes the demo's tabs (unpinned first) and reports, on success and failure alike.
void ScrollFinish(const std::string& failure = std::string()) {
  ScrollRun& run = TheScrollRun();
  if (!failure.empty()) {
    run.Expect(false, failure);
  }
  if (run.browser) {
    for (tabs::TabHandle tab : run.added) {
      if (tab.Get() && tab.Get()->IsPinned()) {
        run.model()->SetTabPinned(run.model()->GetIndexOfTab(tab.Get()), false);
      }
    }
    for (tabs::TabHandle tab : run.added) {
      if (tab.Get()) {
        run.model()->CloseWebContentsAt(run.model()->GetIndexOfTab(tab.Get()),
                                        TabCloseTypes::CLOSE_NONE);
      }
    }
  }
  ReportDemo(kScrollMode, run.ok, run.detail);
}

void ScrollFirstPinnedShown();

void ScrollLastShown() {
  ScrollRun& run = TheScrollRun();
  if (!run.browser) {
    ReportDemo(kScrollMode, false, "the window went away");
    return;
  }
  // Showing the last tab brings its row into sight.
  run.Expect(run.RowInSight(run.model()->GetActiveTab()), "the last tab, shown, in sight");
  run.model()->ActivateTabAt(0);
  PostDemoTask(base::BindOnce(&ScrollFirstPinnedShown), base::Seconds(1));
}

void ScrollFirstPinnedShown() {
  ScrollRun& run = TheScrollRun();
  if (!run.browser) {
    ReportDemo(kScrollMode, false, "the window went away");
    return;
  }
  // And showing the first pinned tab brings the top back.
  run.Expect(run.model()->GetActiveTab()->IsPinned(), "the first tab is pinned");
  run.Expect(run.RowInSight(run.model()->GetActiveTab()), "the first pinned tab, shown, in sight");
  ScrollFinish();
}

void ScrollWheeled() {
  ScrollRun& run = TheScrollRun();
  views::ScrollView* scroll = run.browser ? run.Scroll() : nullptr;
  if (!scroll) {
    ScrollFinish("no scroll view");
    return;
  }
  run.detail += " after_wheel=" + base::NumberToString(scroll->GetVisibleRect().y());
  run.Expect(scroll->GetVisibleRect().y() > 0, "the wheel over a tab scrolls the whole sidebar");
  run.model()->ActivateTabAt(run.model()->count() - 1);
  PostDemoTask(base::BindOnce(&ScrollLastShown), base::Seconds(1));
}

void ScrollFilled() {
  ScrollRun& run = TheScrollRun();
  VerticalTabStripRegionView* region = run.browser ? Region(run.browser.get()) : nullptr;
  views::ScrollView* scroll = run.browser ? run.Scroll() : nullptr;
  if (!region || !scroll) {
    ScrollFinish("no scroll view around the tab strip");
    return;
  }
  // One scroll view: around the whole strip, overflowing; the strip's own lists never do.
  auto* strip = views::AsViewClass<TabStripView>(scroll->contents());
  run.Expect(strip != nullptr, "the strip in the scroll view");
  run.Expect(scroll->IsVerticalContentOverflowing(), "the sidebar overflows");
  run.Expect(strip && !strip->pinned_tabs_scroll_view()->IsVerticalContentOverflowing() &&
                 !strip->unpinned_tabs_scroll_view()->IsVerticalContentOverflowing(),
             "the lists don't scroll on their own");
  run.detail += " visible=" + scroll->GetVisibleRect().ToString() +
                " contents=" + scroll->contents()->bounds().ToString();
  // The wheel over the first unpinned tab, scrolling down, as the mouse does.
  run.model()->ActivateTabAt(0);
  TabView* row = FindTabViewForDemo(run.browser.get(), run.added[2].Get());
  if (!row) {
    ScrollFinish("no row to scroll over");
    return;
  }
  views::Widget* widget = row->GetWidget();
  gfx::Point at = row->GetBoundsInScreen().CenterPoint();
  views::View::ConvertPointFromScreen(widget->GetRootView(), &at);
  ui::MouseWheelEvent wheel(gfx::Vector2d(0, -360), gfx::PointF(at), gfx::PointF(at),
                            ui::EventTimeForNow(), ui::EF_NONE, ui::EF_NONE);
  widget->OnMouseEvent(&wheel);
  PostDemoTask(base::BindOnce(&ScrollWheeled), base::Milliseconds(500));
}

void RunSidebarScrollDemo(BrowserWindowInterface* browser) {
  FailDemoAfter(kScrollMode, base::Seconds(30));
  ScrollRun& run = TheScrollRun();
  run.browser = browser->GetWeakPtr();
  // Two pinned tabs and forty more: far more than the sidebar holds.
  for (int i = 0; i < 42; ++i) {
    run.added.push_back(
        AddDemoTab(browser, ("<title>Tab " + base::NumberToString(i) + "</title>").c_str()));
  }
  // The first two become the pinned tabs, at the top; the third is then the first unpinned one
  // of those added.
  for (int i = 0; i < 2; ++i) {
    run.model()->SetTabPinned(run.model()->GetIndexOfTab(run.added[i].Get()), true);
  }
  PostDemoTask(base::BindOnce(&ScrollFilled), base::Seconds(2));
}

// ---------------------------------------------------------------- sidebar-sections

struct SectionsRun : DemoChecks {
  base::WeakPtr<BrowserWindowInterface> browser;
  tabs::TabHandle added;

  TabStripModel* model() { return browser->GetTabStripModel(); }
  TabStripView* Strip() {
    VerticalTabStripRegionView* region = Region(browser.get());
    views::ScrollView* scroll = region ? region->lb_tabs_scroll() : nullptr;
    return scroll ? views::AsViewClass<TabStripView>(scroll->contents()) : nullptr;
  }

  // "Pinned" above the pinned tabs, then the divider, then "Tabs" above today's tabs: each drawn,
  // with its words, however many pinned tabs there are (`when` says which check this is).
  void CheckSections(const std::string& when) {
    TabStripView* strip = Strip();
    auto* pinned =
        strip ? views::AsViewClass<SectionHeadingView>(strip->lb_pinned_heading()) : nullptr;
    auto* tabs = strip ? views::AsViewClass<SectionHeadingView>(strip->lb_tabs_heading()) : nullptr;
    views::View* divider = strip ? strip->GetTabsSeparator() : nullptr;
    Expect(pinned && pinned->IsDrawn() && pinned->GetTextForTesting() == u"Pinned",
           when + ": Pinned heading shown");
    Expect(tabs && tabs->IsDrawn() && tabs->GetTextForTesting() == u"Tabs",
           when + ": Tabs heading shown");
    Expect(divider && divider->IsDrawn(), when + ": divider shown");
    if (pinned && tabs && divider) {
      const gfx::Rect pinned_area = strip->pinned_tabs_scroll_view()->bounds();
      Expect(pinned->bounds().bottom() <= pinned_area.y() &&
                 pinned_area.bottom() <= divider->bounds().y() &&
                 divider->bounds().bottom() <= tabs->bounds().y() &&
                 tabs->bounds().bottom() <= strip->unpinned_tabs_scroll_view()->bounds().y(),
             when + ": Pinned, pinned tabs, divider, Tabs, today's tabs, in that order");
    }
    detail += " " + when + "_pinned=" + base::NumberToString(model()->IndexOfFirstNonPinnedTab());
  }
};

SectionsRun& TheSectionsRun() {
  static base::NoDestructor<SectionsRun> run;
  return *run;
}

void SectionsFinish() {
  SectionsRun& run = TheSectionsRun();
  if (run.browser && run.added.Get()) {
    tabs::TabInterface* tab = run.added.Get();
    if (tab->IsPinned()) {
      run.model()->SetTabPinned(run.model()->GetIndexOfTab(tab), false);
    }
    run.model()->CloseWebContentsAt(run.model()->GetIndexOfTab(run.added.Get()),
                                    TabCloseTypes::CLOSE_NONE);
  }
  ReportDemo(kSectionsMode, run.ok, run.detail);
}

void SectionsPinned() {
  SectionsRun& run = TheSectionsRun();
  if (!run.browser) {
    ReportDemo(kSectionsMode, false, "the window went away");
    return;
  }
  run.CheckSections("with_pinned");
  SectionsFinish();
}

void SectionsWithNoPinnedTabs() {
  SectionsRun& run = TheSectionsRun();
  if (!run.browser || !run.added.Get()) {
    ReportDemo(kSectionsMode, false, "the window or its tab went away");
    return;
  }
  // With no pinned tabs, both headings and the divider show all the same.
  if (run.model()->IndexOfFirstNonPinnedTab() == 0) {
    run.CheckSections("no_pinned");
  } else {
    run.detail += " (the profile has pinned tabs: the empty Pinned section wasn't checked)";
  }
  run.model()->SetTabPinned(run.model()->GetIndexOfTab(run.added.Get()), true);
  PostDemoTask(base::BindOnce(&SectionsPinned), base::Seconds(1));
}

void RunSidebarSectionsDemo(BrowserWindowInterface* browser) {
  FailDemoAfter(kSectionsMode, base::Seconds(20));
  SectionsRun& run = TheSectionsRun();
  run.browser = browser->GetWeakPtr();
  run.added = AddDemoTab(browser, "<title>Sections</title>");
  PostDemoTask(base::BindOnce(&SectionsWithNoPinnedTabs), base::Seconds(1));
}

// --lb-sidebar-demo=incognito-window: ⌘⇧N opens a private window with the command bar up for a
// new tab, and the page picked opens in its first tab, so no blank "New Tab" stays beside it.
SidebarController* PrivateWindow() {
  for (SidebarController* controller : SidebarController::All()) {
    if (controller->IsPrivate()) {
      return controller;
    }
  }
  return nullptr;
}

void IncognitoPicked() {
  SidebarController* window = PrivateWindow();
  TabStripModel* model = window ? window->browser()->GetTabStripModel() : nullptr;
  content::WebContents* page =
      model && model->count() == 1 ? model->GetWebContentsAt(0) : nullptr;
  const bool one_tab = page && page->GetVisibleURL().host() == "example.com";
  ReportDemo(kIncognitoMode, one_tab,
             std::string("pick_opens_in_first_tab=") + (one_tab ? "1" : "0") +
                 " tabs=" + base::NumberToString(model ? model->count() : -1));
}

void IncognitoOpened() {
  SidebarController* window = PrivateWindow();
  const bool bar_up = window && CommandBarTextForTesting().has_value();
  if (!bar_up) {
    ReportDemo(kIncognitoMode, false,
               window ? "bar_opens=0" : "no private window opened");
    return;
  }
  if (!RunFirstCommandBarResultForTesting(u"example.com")) {
    ReportDemo(kIncognitoMode, false, "bar_opens=1 no result for example.com");
    return;
  }
  PostDemoTask(base::BindOnce(&IncognitoPicked), base::Seconds(2));
}

void RunIncognitoWindowDemo(BrowserWindowInterface* browser) {
  FailDemoAfter(kIncognitoMode, base::Seconds(30));
  chrome::ExecuteCommand(browser, IDC_NEW_INCOGNITO_WINDOW);
  PostDemoTask(base::BindOnce(&IncognitoOpened), base::Seconds(3));
}

}  // namespace

bool MaybeRunSidebarEditsDemo(BrowserWindowInterface* browser, const std::string& mode) {
  if (mode == kHiddenMode) {
    RunHiddenSidebarDemo(browser);
    return true;
  }
  if (mode == kNamesMode) {
    RunTabNamesDemo(browser);
    return true;
  }
  if (mode == kProgressMode) {
    RunLoadProgressDemo(browser);
    return true;
  }
  if (mode == kOtherAppsMode) {
    RunOtherAppsDemo(browser);
    return true;
  }
  if (mode == kToolbarMode) {
    RunSidebarToolbarDemo(browser);
    return true;
  }
  if (mode == kFreshMode) {
    RunPinnedFreshDemo(browser);
    return true;
  }
  if (mode == kAsksMode) {
    static base::NoDestructor<PinnedAsksDemo> demo;
    demo->Start(browser);
    return true;
  }
  if (mode == kDropSplitMode) {
    RunTabDropSplitDemo(browser);
    return true;
  }
  if (mode == kDropSplitMouseMode) {
    RunTabDropSplitMouseDemo(browser);
    return true;
  }
  if (mode == kMoveToSpaceMode) {
    RunMoveToSpaceDemo(browser);
    return true;
  }
  if (mode == kSharedQuitMode) {
    RunSharedQuitDemo(browser);
    return true;
  }
  if (mode == kSharedRestartMode) {
    RunSharedRestartDemo(browser);
    return true;
  }
  if (mode == kSharedSpaceMode) {
    RunSharedSpaceDemo(browser);
    return true;
  }
  if (mode == kScrollMode) {
    RunSidebarScrollDemo(browser);
    return true;
  }
  if (mode == kSectionsMode) {
    RunSidebarSectionsDemo(browser);
    return true;
  }
  if (mode == kIncognitoMode) {
    RunIncognitoWindowDemo(browser);
    return true;
  }
  return false;
}

}  // namespace lb
