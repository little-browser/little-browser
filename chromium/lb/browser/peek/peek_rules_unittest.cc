// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/peek/peek_rules.h"

#include "chrome/app/chrome_command_ids.h"
#include "lb/browser/ui/lb_command_ids.h"
#include "testing/gtest/include/gtest/gtest.h"
#include "url/gurl.h"

namespace lb {
namespace {

LinkOpen ShiftClick(WindowKind window = WindowKind::kNormal) {
  return {WindowOpenDisposition::kNewWindow, /*renderer_initiated=*/true, /*user_gesture=*/true,
          window};
}

TEST(PeekRulesTest, ShiftClickOpensInPeekInNormalAndLittleWindows) {
  EXPECT_TRUE(OpensInPeek(ShiftClick(WindowKind::kNormal)));
  EXPECT_TRUE(OpensInPeek(ShiftClick(WindowKind::kLittle)));
  EXPECT_FALSE(OpensInPeek(ShiftClick(WindowKind::kOther)));
}

TEST(PeekRulesTest, MenuItemOpenLinkInNewWindowStillOpensAWindow) {
  LinkOpen open = ShiftClick();
  open.renderer_initiated = false;  // the context menu's "Open Link in New Window"
  EXPECT_FALSE(OpensInPeek(open));
}

TEST(PeekRulesTest, ScriptWithoutAClickOpensNoPeek) {
  LinkOpen open = ShiftClick();
  open.user_gesture = false;
  EXPECT_FALSE(OpensInPeek(open));
}

TEST(PeekRulesTest, ScriptDispatchedShiftClickOpensNoPeek) {
  // During the user's click, the page dispatches a Shift+click of its own on a link it chose.
  LinkOpen open = ShiftClick();
  open.untrusted_event = true;
  EXPECT_FALSE(OpensInPeek(open));
}

TEST(PeekRulesTest, OtherDispositionsOpenNoPeek) {
  for (WindowOpenDisposition d :
       {WindowOpenDisposition::kCurrentTab, WindowOpenDisposition::kNewForegroundTab,
        WindowOpenDisposition::kNewBackgroundTab, WindowOpenDisposition::kNewPopup,
        WindowOpenDisposition::kSaveToDisk, WindowOpenDisposition::kOffTheRecord}) {
    LinkOpen open = ShiftClick();
    open.disposition = d;
    EXPECT_FALSE(OpensInPeek(open)) << static_cast<int>(d);
  }
}

TEST(PeekRulesTest, LinksInThePeek) {
  LinkOpen same = ShiftClick();
  same.disposition = WindowOpenDisposition::kCurrentTab;
  EXPECT_EQ(ActionForLinkInPeek(same), PeekLinkAction::kLoadInPeek);
  EXPECT_EQ(ActionForLinkInPeek(ShiftClick()), PeekLinkAction::kReplacePeek);
  for (WindowOpenDisposition d :
       {WindowOpenDisposition::kNewForegroundTab, WindowOpenDisposition::kNewBackgroundTab,
        WindowOpenDisposition::kNewPopup, WindowOpenDisposition::kSaveToDisk,
        WindowOpenDisposition::kOffTheRecord, WindowOpenDisposition::kSingletonTab,
        WindowOpenDisposition::kNewPictureInPicture}) {
    LinkOpen open = ShiftClick();
    open.disposition = d;
    EXPECT_EQ(ActionForLinkInPeek(open), PeekLinkAction::kOpenInWindow) << static_cast<int>(d);
  }
}

TEST(PeekRulesTest, MenuItemOpenLinkInNewWindowInThePeekOpensAWindow) {
  LinkOpen open = ShiftClick();
  open.renderer_initiated = false;
  EXPECT_EQ(ActionForLinkInPeek(open), PeekLinkAction::kOpenInWindow);
}

TEST(PeekRulesTest, NewWindowWithoutTheUsersShiftClickDoesNotReplaceThePeek) {
  LinkOpen no_gesture = ShiftClick();
  no_gesture.user_gesture = false;
  EXPECT_EQ(ActionForLinkInPeek(no_gesture), PeekLinkAction::kOpenInWindow);
  LinkOpen scripted = ShiftClick();
  scripted.untrusted_event = true;
  EXPECT_EQ(ActionForLinkInPeek(scripted), PeekLinkAction::kOpenInWindow);
}

TEST(PeekRulesTest, ATabInFrontFromThePeekKeepsItsPageAsATab) {
  for (WindowOpenDisposition d :
       {WindowOpenDisposition::kNewForegroundTab, WindowOpenDisposition::kSingletonTab,
        WindowOpenDisposition::kSwitchToTab, WindowOpenDisposition::kNewSplitView}) {
    EXPECT_TRUE(PromotesPeekBeforeOpening(d, WindowKind::kNormal)) << static_cast<int>(d);
    // A little window's tabs open in the space's window: the Peek stays.
    EXPECT_FALSE(PromotesPeekBeforeOpening(d, WindowKind::kLittle)) << static_cast<int>(d);
  }
  for (WindowOpenDisposition d :
       {WindowOpenDisposition::kNewBackgroundTab, WindowOpenDisposition::kNewPopup,
        WindowOpenDisposition::kNewWindow, WindowOpenDisposition::kSaveToDisk,
        WindowOpenDisposition::kNewPictureInPicture}) {
    EXPECT_FALSE(PromotesPeekBeforeOpening(d, WindowKind::kNormal)) << static_cast<int>(d);
  }
}

TEST(PeekRulesTest, OpenAsTabGoesToThisWindowOnlyIfItHasTabs) {
  EXPECT_EQ(TargetForOpenAsTab(WindowKind::kNormal), OpenAsTabTarget::kThisWindow);
  EXPECT_EQ(TargetForOpenAsTab(WindowKind::kLittle), OpenAsTabTarget::kSpaceWindow);
}

// The Peek belongs to its tab: another tab hides it, its tab brings it back, and it goes with it.
TEST(PeekRulesTest, ThePeekFollowsItsTab) {
  EXPECT_EQ(PeekTabActionFor(true, false, true), PeekTabAction::kHide);
  EXPECT_EQ(PeekTabActionFor(true, true, false), PeekTabAction::kShow);
  EXPECT_EQ(PeekTabActionFor(true, true, true), PeekTabAction::kNone);
  EXPECT_EQ(PeekTabActionFor(true, false, false), PeekTabAction::kNone);
  // Its tab closed, or moved to another window or space: shown or not, it goes.
  for (bool tab_shown : {false, true}) {
    for (bool peek_shown : {false, true}) {
      EXPECT_EQ(PeekTabActionFor(false, tab_shown, peek_shown), PeekTabAction::kClose);
    }
  }
}

TEST(PeekRulesTest, SplitViewOnlyBesideAPageNotSplitAlready) {
  EXPECT_TRUE(CanOpenPeekInSplitView(WindowKind::kNormal, false));
  EXPECT_FALSE(CanOpenPeekInSplitView(WindowKind::kNormal, true));
  EXPECT_FALSE(CanOpenPeekInSplitView(WindowKind::kLittle, false));
}

TEST(PeekRulesTest, ACmdClickedLinkAnnouncesItsBackgroundTab) {
  const LinkOpen cmd_click = {WindowOpenDisposition::kNewBackgroundTab,
                              /*renderer_initiated=*/true,
                              /*user_gesture=*/true, WindowKind::kNormal};
  EXPECT_TRUE(AnnouncesBackgroundTab(cmd_click));
  LinkOpen little = cmd_click;
  little.window = WindowKind::kLittle;
  EXPECT_TRUE(AnnouncesBackgroundTab(little));
  // A tab in front shows itself; Shift+click is a Peek.
  for (WindowOpenDisposition d :
       {WindowOpenDisposition::kNewForegroundTab, WindowOpenDisposition::kNewWindow,
        WindowOpenDisposition::kCurrentTab}) {
    LinkOpen other = cmd_click;
    other.disposition = d;
    EXPECT_FALSE(AnnouncesBackgroundTab(other)) << static_cast<int>(d);
  }
  // The browser's own (a menu), a script's, or one without the user: no notice.
  LinkOpen browser = cmd_click;
  browser.renderer_initiated = false;
  EXPECT_FALSE(AnnouncesBackgroundTab(browser));
  LinkOpen script = cmd_click;
  script.untrusted_event = true;
  EXPECT_FALSE(AnnouncesBackgroundTab(script));
  LinkOpen no_gesture = cmd_click;
  no_gesture.user_gesture = false;
  EXPECT_FALSE(AnnouncesBackgroundTab(no_gesture));
  LinkOpen app = cmd_click;
  app.window = WindowKind::kOther;
  EXPECT_FALSE(AnnouncesBackgroundTab(app));
}

TEST(PeekRulesTest, CommandsCloseThePeekOrActOnItsPage) {
  EXPECT_EQ(PeekCommandActionFor(IDC_CLOSE_TAB), PeekCommandAction::kClosePeek);
  EXPECT_EQ(PeekCommandActionFor(IDC_CLOSE_FIND_OR_STOP), PeekCommandAction::kEscape);
  for (int id : {IDC_RELOAD, IDC_RELOAD_BYPASSING_CACHE, IDC_RELOAD_CLEARING_CACHE, IDC_STOP,
                 IDC_BACK, IDC_FORWARD, IDC_ZOOM_PLUS, IDC_ZOOM_MINUS, IDC_ZOOM_NORMAL, IDC_FIND,
                 IDC_FIND_NEXT, IDC_FIND_PREVIOUS, IDC_COPY_URL, IDC_PRINT, IDC_BASIC_PRINT}) {
    EXPECT_EQ(PeekCommandActionFor(id), PeekCommandAction::kForPeekPage) << id;
  }
}

TEST(PeekRulesTest, EscClosesTheFindBarBeforeThePeek) {
  EXPECT_EQ(PeekEscapeActionFor(/*find_open=*/true), PeekEscapeAction::kCloseFind);
  EXPECT_EQ(PeekEscapeActionFor(/*find_open=*/false), PeekEscapeAction::kClosePeek);
}

TEST(PeekRulesTest, FindAndPrintOpenOnlyOverAFreePage) {
  EXPECT_TRUE(PeekPageTakesOverlay({.has_page = true}));
  EXPECT_FALSE(PeekPageTakesOverlay({}));
  EXPECT_FALSE(PeekPageTakesOverlay({.leaving = true, .has_page = true}));
  EXPECT_FALSE(PeekPageTakesOverlay({.has_page = true, .crashed = true}));
  EXPECT_FALSE(PeekPageTakesOverlay({.has_page = true, .dialog_over_page = true}));
}

TEST(PeekRulesTest, TheKeyboardComesBackWithThePeek) {
  EXPECT_EQ(PeekFocusWhenShownAgain(false, false, false), PeekFocus::kPage);
  EXPECT_EQ(PeekFocusWhenShownAgain(false, true, false), PeekFocus::kPage);
  EXPECT_EQ(PeekFocusWhenShownAgain(false, true, true), PeekFocus::kFindBar);
  // The find bar has closed since.
  EXPECT_EQ(PeekFocusWhenShownAgain(false, false, true), PeekFocus::kPage);
  EXPECT_EQ(PeekFocusWhenShownAgain(true, false, false), PeekFocus::kDialog);
  EXPECT_EQ(PeekFocusWhenShownAgain(true, true, true), PeekFocus::kDialog);
}

TEST(PeekRulesTest, ReloadTooltipNamesItsShortcut) {
  EXPECT_EQ(PeekReloadTooltip(u"\u2318R"), u"Reload (\u2318R)");
  EXPECT_EQ(PeekReloadTooltip(u"Ctrl+R"), u"Reload (Ctrl+R)");
  EXPECT_EQ(PeekReloadTooltip(u""), u"Reload");
}

TEST(PeekRulesTest, PageCommandsThePeekCantRunDoNothing) {
  // They would otherwise act on the dimmed page under the Peek.
  for (int id : {IDC_SAVE_PAGE, IDC_VIEW_SOURCE, IDC_DEV_TOOLS, IDC_DEV_TOOLS_CONSOLE,
                 IDC_DEV_TOOLS_INSPECT, IDC_DEV_TOOLS_TOGGLE, IDC_FOCUS_LOCATION, IDC_HOME,
                 IDC_BOOKMARK_THIS_TAB, IDC_DUPLICATE_TAB}) {
    EXPECT_EQ(PeekCommandActionFor(id), PeekCommandAction::kIgnore) << id;
  }
}

TEST(PeekRulesTest, WindowCommandsPassThrough) {
  for (int id : {IDC_NEW_TAB, IDC_NEW_WINDOW, IDC_NEW_INCOGNITO_WINDOW, IDC_SELECT_NEXT_TAB,
                 IDC_CLOSE_WINDOW, IDC_EXIT, IDC_OPTIONS, IDC_SHOW_HISTORY, IDC_FULLSCREEN,
                 IDC_NEW_LITTLE_WINDOW}) {
    EXPECT_EQ(PeekCommandActionFor(id), PeekCommandAction::kPass) << id;
  }
}

// A window with the sidebar on the left and the toolbar on top of the page.
const gfx::Rect kWindow(0, 0, 1100, 900);
const gfx::Rect kPage(100, 50, 1000, 800);

TEST(PeekRulesTest, ThePeekTakesEscBeforeThePageSeesIt) {
  EXPECT_TRUE(PeekTakesKeyBeforePage({.escape = true, .key_down = true}));
}

TEST(PeekRulesTest, EscComingUpOrWithModifiersLeavesThePeek) {
  EXPECT_FALSE(PeekTakesKeyBeforePage({.escape = true}));
  EXPECT_FALSE(PeekTakesKeyBeforePage({.escape = true, .modified = true, .key_down = true}));
}

TEST(PeekRulesTest, ThePeekTakesTheKeysThatSwitchSpaces) {
  EXPECT_TRUE(PeekTakesKeyBeforePage({.space_key = true, .modified = true, .key_down = true}));
  EXPECT_FALSE(PeekTakesKeyBeforePage({.space_key = true, .modified = true}));  // coming up
}

TEST(PeekRulesTest, OtherKeysGoToThePage) {
  EXPECT_FALSE(PeekTakesKeyBeforePage({.key_down = true}));
  EXPECT_FALSE(PeekTakesKeyBeforePage({.modified = true, .key_down = true}));
}

TEST(PeekRulesTest, CardIsAsTallAsTheWindowAndALittleNarrowerThanThePage) {
  const gfx::Rect card = PeekCardBounds(kPage, kWindow);
  // 8.5% of the page's width on each side; the window's height less the label's row above (32),
  // down to the window's bottom edge.
  EXPECT_EQ(card, gfx::Rect(185, 32, 830, 868));
  EXPECT_EQ(card.bottom(), kWindow.bottom());
  EXPECT_EQ(card.CenterPoint().x(), kPage.CenterPoint().x());
}

TEST(PeekRulesTest, SiteLabelIsAboveTheCard) {
  const gfx::Rect card = PeekCardBounds(kPage, kWindow);
  const gfx::Rect label = PeekLabelBounds(card);
  EXPECT_EQ(label, gfx::Rect(185, 6, 830, kPeekLabelHeight));
  EXPECT_LT(label.bottom(), card.y());
  EXPECT_GE(label.y(), kWindow.y());
}

TEST(PeekRulesTest, NarrowPageKeepsRoomForTheButtons) {
  // 8.5% of 400 is 34: less than a button and its margins, so 56 on each side.
  const gfx::Rect window(0, 0, 400, 300);
  EXPECT_EQ(PeekCardBounds(window, window), gfx::Rect(56, 32, 288, 268));
  EXPECT_EQ(PeekCardBounds(gfx::Rect(0, 0, 100, 300), window).width(), 0);
  EXPECT_TRUE(PeekCardBounds(gfx::Rect(), gfx::Rect()).IsEmpty());
}

TEST(PeekRulesTest, ButtonsInAColumnRightOfTheCard) {
  const gfx::Rect page = kPage;
  const gfx::Rect card = PeekCardBounds(page, kWindow);
  const gfx::Rect first = PeekControlBounds(page, card, 0);
  const gfx::Rect second = PeekControlBounds(page, card, 1);
  EXPECT_EQ(first, gfx::Rect(1015 + (85 - 32) / 2, 44, 32, 32));
  EXPECT_EQ(second, first + gfx::Vector2d(0, 40));
  EXPECT_GT(first.x(), card.right());
  EXPECT_LE(first.right(), page.right());
}

TEST(PeekRulesTest, SplitViewIsTheRightHalf) {
  EXPECT_EQ(PeekSplitBounds(gfx::Rect(100, 50, 1001, 800)), gfx::Rect(600, 50, 501, 800));
}

TEST(PeekRulesTest, TheNewTabNoticeIsAtThePagesTopRight) {
  EXPECT_EQ(BackgroundTabNoticeBounds(gfx::Rect(100, 50, 1000, 800), gfx::Size(180, 34)),
            gfx::Rect(904, 66, 180, 34));
  // A page narrower than the notice keeps its start on the page.
  EXPECT_EQ(BackgroundTabNoticeBounds(gfx::Rect(100, 50, 150, 800), gfx::Size(180, 34)),
            gfx::Rect(100, 66, 180, 34));
}

TEST(PeekRulesTest, TheNewTabNoticeMovesLeftOfAnOpenPeeksButtons) {
  const gfx::Rect page(100, 50, 1000, 800);
  const gfx::Rect card = PeekCardBounds(page, page);
  // The Peek's buttons, from Close down.
  gfx::Rect buttons = PeekControlBounds(page, card, 0);
  buttons.Union(PeekControlBounds(page, card, 3));
  const gfx::Rect notice = BackgroundTabNoticeBounds(page, gfx::Size(180, 34), buttons);
  EXPECT_FALSE(notice.Intersects(buttons));
  EXPECT_EQ(notice.right(), buttons.x() - 16);
  EXPECT_EQ(notice.y(), 66);
  // Clear of them already: it stays at the top right.
  EXPECT_EQ(BackgroundTabNoticeBounds(page, gfx::Size(180, 34), gfx::Rect(100, 700, 40, 40)),
            gfx::Rect(904, 66, 180, 34));
}

TEST(PeekRulesTest, GrowsFromThePointer) {
  const gfx::Rect page(0, 0, 1000, 800);
  const gfx::Rect card = PeekCardBounds(page, page);
  const gfx::Rect start = PeekStartBounds(page, card, gfx::Point(300, 200));
  EXPECT_EQ(start.CenterPoint(), gfx::Point(300, 200));
  EXPECT_EQ(start.size(), gfx::Size(124, 115));  // 15% of 830 x 768
}

TEST(PeekRulesTest, StartStaysInsideThePage) {
  const gfx::Rect page(0, 0, 1000, 800);
  const gfx::Rect card = PeekCardBounds(page, page);
  const gfx::Rect corner = PeekStartBounds(page, card, gfx::Point(2, 798));
  EXPECT_TRUE(page.Contains(corner));
  EXPECT_EQ(corner.x(), 0);
  EXPECT_EQ(corner.bottom(), 800);
}

TEST(PeekRulesTest, PointerOffThePageGrowsFromTheCentre) {
  // E.g. Shift+Enter on a link with the pointer over the sidebar.
  const gfx::Rect page(100, 100, 1000, 800);
  const gfx::Rect card = PeekCardBounds(page, page);
  EXPECT_EQ(PeekStartBounds(page, card, gfx::Point(5, 5)).CenterPoint(), page.CenterPoint());
}

TEST(PeekRulesTest, StartIsNeverEmpty) {
  const gfx::Rect page(0, 0, 4, 4);
  EXPECT_FALSE(PeekStartBounds(page, PeekCardBounds(page, page), gfx::Point(1, 1)).IsEmpty());
}

TEST(PeekRulesTest, SecureSiteIsItsDomainAlone) {
  const PeekSiteLabel label = PeekSiteLabelFor(
      GURL("https://www.kp.ru/daily/277833.5/5328415/?from=promo"), security_state::SECURE);
  EXPECT_EQ(label.text, u"kp.ru");
  EXPECT_EQ(label.warning, PeekSiteWarning::kNone);
  EXPECT_EQ(label.tooltip, u"https://www.kp.ru/daily/277833.5/5328415/?from=promo");
}

TEST(PeekRulesTest, PathCannotPassForAnotherSite) {
  const PeekSiteLabel label = PeekSiteLabelFor(
      GURL("https://evil.example/https://yourbank.example/login"), security_state::SECURE);
  EXPECT_EQ(label.text, u"evil.example");
}

TEST(PeekRulesTest, NotSecureAndDangerousSaySo) {
  const GURL url("http://example.com/page");
  const PeekSiteLabel http = PeekSiteLabelFor(url, security_state::WARNING);
  EXPECT_EQ(http.text, u"Not secure · example.com");
  EXPECT_EQ(http.warning, PeekSiteWarning::kNotSecure);
  const PeekSiteLabel bad = PeekSiteLabelFor(url, security_state::DANGEROUS);
  EXPECT_EQ(bad.text, u"Dangerous · example.com");
  EXPECT_EQ(bad.warning, PeekSiteWarning::kDangerous);
}

TEST(PeekRulesTest, NeutralPageHasNoWarning) {
  const PeekSiteLabel label = PeekSiteLabelFor(GURL("http://example.com/"), security_state::NONE);
  EXPECT_EQ(label.text, u"example.com");
  EXPECT_EQ(label.warning, PeekSiteWarning::kNone);
}

TEST(PeekRulesTest, SiteKeepsItsPortAndDropsCredentials) {
  const PeekSiteLabel label =
      PeekSiteLabelFor(GURL("https://user:pw@example.com:8443/x"), security_state::SECURE);
  EXPECT_EQ(label.text, u"example.com:8443");
  EXPECT_EQ(label.tooltip, u"https://example.com:8443/x");
}

TEST(PeekRulesTest, SafeInternationalNameIsShownAsWritten) {
  EXPECT_EQ(
      PeekSiteLabelFor(GURL("https://www.xn--frgbolaget-q5a.se/"), security_state::SECURE).text,
      u"färgbolaget.se");
}

TEST(PeekRulesTest, LocalFileShowsItsPath) {
  const PeekSiteLabel label =
      PeekSiteLabelFor(GURL("file:///tmp/peek/b.html"), security_state::NONE);
  EXPECT_EQ(label.text, u"file:///tmp/peek/b.html");
  EXPECT_EQ(label.warning, PeekSiteWarning::kNone);
}

constexpr gfx::Size kGrabWindow(1000, 700);

TEST(PeekRulesTest, BackdropAwayFromTheEdgesMovesTheWindow) {
  const PeekWindowGrab grab = PeekWindowGrabAt({500, 30}, kGrabWindow, /*fullscreen=*/false);
  EXPECT_TRUE(grab.move);
  EXPECT_FALSE(grab.resizes());
  // Just inside the edge band is still a move.
  EXPECT_TRUE(PeekWindowGrabAt({kPeekResizeEdge, 300}, kGrabWindow, false).move);
  EXPECT_TRUE(PeekWindowGrabAt({1000 - kPeekResizeEdge - 1, 300}, kGrabWindow, false).move);
}

TEST(PeekRulesTest, BackdropAtEachEdgeResizesFromIt) {
  EXPECT_EQ(PeekWindowGrabAt({0, 300}, kGrabWindow, false), (PeekWindowGrab{.left = true}));
  EXPECT_EQ(PeekWindowGrabAt({kPeekResizeEdge - 1, 300}, kGrabWindow, false),
            (PeekWindowGrab{.left = true}));
  EXPECT_EQ(PeekWindowGrabAt({999, 300}, kGrabWindow, false), (PeekWindowGrab{.right = true}));
  EXPECT_EQ(PeekWindowGrabAt({500, 0}, kGrabWindow, false), (PeekWindowGrab{.top = true}));
  EXPECT_EQ(PeekWindowGrabAt({500, 699}, kGrabWindow, false), (PeekWindowGrab{.bottom = true}));
}

TEST(PeekRulesTest, BackdropNearACornerResizesFromBothEdges) {
  // In the corner itself.
  EXPECT_EQ(PeekWindowGrabAt({0, 0}, kGrabWindow, false),
            (PeekWindowGrab{.left = true, .top = true}));
  EXPECT_EQ(PeekWindowGrabAt({999, 699}, kGrabWindow, false),
            (PeekWindowGrab{.right = true, .bottom = true}));
  // Along the left edge, near the bottom corner.
  EXPECT_EQ(PeekWindowGrabAt({2, 700 - kPeekResizeCorner}, kGrabWindow, false),
            (PeekWindowGrab{.left = true, .bottom = true}));
  // Along the top edge, near the right corner.
  EXPECT_EQ(PeekWindowGrabAt({1000 - kPeekResizeCorner, 1}, kGrabWindow, false),
            (PeekWindowGrab{.top = true, .right = true}));
  // Along the top edge, past the corner's reach: the top alone.
  EXPECT_EQ(PeekWindowGrabAt({kPeekResizeCorner, 1}, kGrabWindow, false),
            (PeekWindowGrab{.top = true}));
  // Near a corner but on no edge: a move.
  EXPECT_TRUE(
      PeekWindowGrabAt({kPeekResizeEdge + 2, kPeekResizeEdge + 2}, kGrabWindow, false).move);
}

TEST(PeekRulesTest, TinyWindowGrabsOneEdgePerAxis) {
  const PeekWindowGrab grab = PeekWindowGrabAt({1, 1}, gfx::Size(4, 4), false);
  EXPECT_TRUE(grab.left && grab.top);
  EXPECT_FALSE(grab.right || grab.bottom || grab.move);
}

TEST(PeekRulesTest, FullscreenWindowIsNeitherMovedNorResized) {
  EXPECT_EQ(PeekWindowGrabAt({500, 30}, kGrabWindow, /*fullscreen=*/true), PeekWindowGrab());
  EXPECT_EQ(PeekWindowGrabAt({0, 0}, kGrabWindow, /*fullscreen=*/true), PeekWindowGrab());
}

TEST(PeekRulesTest, MoveDragKeepsTheWindowsSize) {
  EXPECT_EQ(PeekDraggedWindowBounds({100, 50, 1000, 700}, {.move = true}, {-30, 45}, {400, 300}),
            gfx::Rect(70, 95, 1000, 700));
}

TEST(PeekRulesTest, ResizeDragMovesOnlyTheGrabbedEdges) {
  const gfx::Rect start(100, 50, 1000, 700);
  const gfx::Size minimum(400, 300);
  EXPECT_EQ(PeekDraggedWindowBounds(start, {.right = true}, {60, 99}, minimum),
            gfx::Rect(100, 50, 1060, 700));
  EXPECT_EQ(PeekDraggedWindowBounds(start, {.left = true}, {-40, 7}, minimum),
            gfx::Rect(60, 50, 1040, 700));
  EXPECT_EQ(PeekDraggedWindowBounds(start, {.bottom = true}, {5, -100}, minimum),
            gfx::Rect(100, 50, 1000, 600));
  EXPECT_EQ(PeekDraggedWindowBounds(start, {.left = true, .top = true}, {20, 30}, minimum),
            gfx::Rect(120, 80, 980, 670));
}

TEST(PeekRulesTest, ResizeDragStopsAtTheMinimumSize) {
  const gfx::Rect start(100, 50, 1000, 700);
  const gfx::Size minimum(400, 300);
  // The right edge can't pass left of the minimum; the left edge stays.
  EXPECT_EQ(PeekDraggedWindowBounds(start, {.right = true}, {-900, 0}, minimum),
            gfx::Rect(100, 50, 400, 700));
  // The left edge stops short of the right edge by the minimum; the right edge stays.
  EXPECT_EQ(PeekDraggedWindowBounds(start, {.left = true}, {900, 0}, minimum),
            gfx::Rect(700, 50, 400, 700));
  EXPECT_EQ(PeekDraggedWindowBounds(start, {.top = true}, {0, 650}, minimum),
            gfx::Rect(100, 450, 1000, 300));
  EXPECT_EQ(PeekDraggedWindowBounds(start, {.bottom = true}, {0, -650}, minimum),
            gfx::Rect(100, 50, 1000, 300));
}

TEST(PeekRulesTest, PointerOverTheStripUnderAPeekSlidesTheSidebarIn) {
  const gfx::Rect band(100, 50, 8, 700);  // a hidden sidebar's edge band, in screen coordinates
  EXPECT_TRUE(SlidesSidebarInUnderPeek({103, 400}, band, /*peek_open=*/true));
  EXPECT_FALSE(SlidesSidebarInUnderPeek({108, 400}, band, true));  // just right of it
  EXPECT_FALSE(SlidesSidebarInUnderPeek({300, 400}, band, true));
  // Without a Peek the strip's own hover decides.
  EXPECT_FALSE(SlidesSidebarInUnderPeek({103, 400}, band, /*peek_open=*/false));
  // Slid in, the strip is wider: the pointer on it keeps it in.
  EXPECT_TRUE(SlidesSidebarInUnderPeek({300, 400}, gfx::Rect(100, 50, 260, 700), true));
}

TEST(PeekRulesTest, PeekCoversTheWholeWindowWithoutASlidInSidebar) {
  const gfx::Rect window(100, 50, 1000, 700);
  EXPECT_EQ(PeekWidgetBounds(window, gfx::Rect()), window);
}

TEST(PeekRulesTest, PeekLeavesASlidInSidebarAboveIt) {
  const gfx::Rect window(100, 50, 1000, 700);
  EXPECT_EQ(PeekWidgetBounds(window, gfx::Rect(100, 50, 260, 700)), gfx::Rect(360, 50, 740, 700));
  // Halfway in, as it slides.
  EXPECT_EQ(PeekWidgetBounds(window, gfx::Rect(100, 50, 130, 700)), gfx::Rect(230, 50, 870, 700));
  // Never past the window's edges.
  EXPECT_EQ(PeekWidgetBounds(window, gfx::Rect(0, 50, 50, 700)), window);
  // A sidebar as wide as the window leaves the Peek all of it, never an empty window.
  EXPECT_EQ(PeekWidgetBounds(window, gfx::Rect(100, 50, 1000, 700)), window);
  EXPECT_EQ(PeekWidgetBounds(window, gfx::Rect(100, 50, 1200, 700)), window);
}

// In a right-to-left UI the sidebar is on the window's right: the Peek gives way on that side.
TEST(PeekRulesTest, PeekLeavesASlidInSidebarOnTheRightAboveIt) {
  const gfx::Rect window(100, 50, 1000, 700);
  EXPECT_EQ(PeekWidgetBounds(window, gfx::Rect(840, 50, 260, 700)), gfx::Rect(100, 50, 740, 700));
  // Halfway in, as it slides.
  EXPECT_EQ(PeekWidgetBounds(window, gfx::Rect(970, 50, 130, 700)), gfx::Rect(100, 50, 870, 700));
}

TEST(PeekRulesTest, HiddenSidebarsEdgeDoesntResize) {
  // The left edge is the hidden sidebar's band: a press there neither resizes nor reaches its
  // corners, so it moves the window (and the pointer there slides the sidebar in).
  EXPECT_TRUE(PeekWindowGrabAt({2, 300}, kGrabWindow, false, PeekSidebarEdge::kLeft).move);
  EXPECT_EQ(PeekWindowGrabAt({2, 2}, kGrabWindow, false, PeekSidebarEdge::kLeft),
            (PeekWindowGrab{.top = true}));
  EXPECT_EQ(PeekWindowGrabAt({2, 699}, kGrabWindow, false, PeekSidebarEdge::kLeft),
            (PeekWindowGrab{.bottom = true}));
  // The other edges still resize.
  EXPECT_EQ(PeekWindowGrabAt({999, 300}, kGrabWindow, false, PeekSidebarEdge::kLeft),
            (PeekWindowGrab{.right = true}));
  // In a right-to-left UI it is the right edge.
  EXPECT_TRUE(PeekWindowGrabAt({998, 300}, kGrabWindow, false, PeekSidebarEdge::kRight).move);
  EXPECT_EQ(PeekWindowGrabAt({0, 300}, kGrabWindow, false, PeekSidebarEdge::kRight),
            (PeekWindowGrab{.left = true}));
}

TEST(PeekRulesTest, BackdropDragStartsPastTheThreshold) {
  EXPECT_FALSE(PeekBackdropDragStarts({.move = true}, /*exceeded_drag_threshold=*/false));
  EXPECT_TRUE(PeekBackdropDragStarts({.move = true}, true));
  // Resizing waits for the threshold too, so a click in the edge band stays a click.
  EXPECT_FALSE(PeekBackdropDragStarts({.right = true}, false));
  EXPECT_TRUE(PeekBackdropDragStarts({.right = true}, true));
  // Nothing to work (fullscreen).
  EXPECT_FALSE(PeekBackdropDragStarts(PeekWindowGrab(), true));
}

TEST(PeekRulesTest, ClickOnTheBackdropClosesThePeek) {
  EXPECT_TRUE(PeekBackdropReleaseCloses({.left_button = true}));
  // A click in the edge band (which a drag would resize from) closes it too.
  EXPECT_TRUE(PeekBackdropReleaseCloses({.left_button = true, .worked_window = false}));
  // Not a drag that moved or resized the window, nor one past the threshold, nor on the card,
  // nor with another button.
  EXPECT_FALSE(PeekBackdropReleaseCloses({.left_button = true, .worked_window = true}));
  EXPECT_FALSE(PeekBackdropReleaseCloses({.left_button = true, .exceeded_drag_threshold = true}));
  EXPECT_FALSE(PeekBackdropReleaseCloses({.left_button = true, .on_card = true}));
  EXPECT_FALSE(PeekBackdropReleaseCloses({.left_button = false}));
}

TEST(PeekRulesTest, APopupWithoutAClickIsBlocked) {
  // Every disposition Chromium's popup blocker considers (ConsiderForPopupBlocking).
  for (WindowOpenDisposition d :
       {WindowOpenDisposition::kNewForegroundTab, WindowOpenDisposition::kNewBackgroundTab,
        WindowOpenDisposition::kNewPopup, WindowOpenDisposition::kNewWindow,
        WindowOpenDisposition::kNewPictureInPicture, WindowOpenDisposition::kNewSplitView}) {
    const LinkOpen script = {d, /*renderer_initiated=*/true, /*user_gesture=*/false};
    EXPECT_TRUE(PeekBlocksPopup(script, /*site_allows_popups=*/false));
    // A site the user allows popups.
    EXPECT_FALSE(PeekBlocksPopup(script, /*site_allows_popups=*/true));
    // A click on the page.
    const LinkOpen click = {d, /*renderer_initiated=*/true, /*user_gesture=*/true};
    EXPECT_FALSE(PeekBlocksPopup(click, false));
    // The browser's own (a menu item), not the page's.
    const LinkOpen browser = {d, /*renderer_initiated=*/false, /*user_gesture=*/false};
    EXPECT_FALSE(PeekBlocksPopup(browser, false));
  }
}

TEST(PeekRulesTest, NavigatingThePageItselfIsNoPopup) {
  // The dispositions Chromium's popup blocker doesn't consider.
  for (WindowOpenDisposition d :
       {WindowOpenDisposition::kUnknown, WindowOpenDisposition::kCurrentTab,
        WindowOpenDisposition::kSingletonTab, WindowOpenDisposition::kOffTheRecord,
        WindowOpenDisposition::kSaveToDisk, WindowOpenDisposition::kIgnoreAction,
        WindowOpenDisposition::kSwitchToTab}) {
    EXPECT_FALSE(PeekBlocksPopup({d, /*renderer_initiated=*/true, /*user_gesture=*/false}, false));
  }
}

TEST(PeekRulesTest, OnlyAHiddenSidebarHasAnEdge) {
  EXPECT_EQ(PeekSidebarEdgeFor(/*vertical_tabs=*/true, /*hidden=*/true, 4, 600),
            PeekSidebarEdge::kLeft);
  // A right-to-left UI has it on the right.
  EXPECT_EQ(PeekSidebarEdgeFor(true, true, 1196, 600), PeekSidebarEdge::kRight);
  // Shown, it isn't a band the pointer slides in.
  EXPECT_EQ(PeekSidebarEdgeFor(true, false, 4, 600), PeekSidebarEdge::kNone);
  // Tabs on top: no sidebar, even if the strip was left collapsed.
  EXPECT_EQ(PeekSidebarEdgeFor(false, true, 4, 600), PeekSidebarEdge::kNone);
}

// A hidden Peek's page only navigates itself: it opens nothing and doesn't show itself.
TEST(PeekRulesTest, AHiddenPeeksPageOnlyNavigatesItself) {
  EXPECT_TRUE(HiddenPeekAllows(PeekLinkAction::kLoadInPeek));
  EXPECT_FALSE(HiddenPeekAllows(PeekLinkAction::kReplacePeek));
  EXPECT_FALSE(HiddenPeekAllows(PeekLinkAction::kOpenInWindow));
}

}  // namespace
}  // namespace lb
