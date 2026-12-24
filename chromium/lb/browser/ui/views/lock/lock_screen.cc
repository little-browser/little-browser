// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/views/lock/lock_screen.h"

#include <algorithm>
#include <memory>
#include <optional>
#include <string>
#include <utility>
#include <vector>

#include "base/callback_list.h"
#include "base/command_line.h"
#include "base/functional/bind.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/power_monitor/power_monitor.h"
#include "base/power_monitor/power_observer.h"
#include "base/scoped_observation.h"
#include "base/logging.h"
#include "base/strings/string_number_conversions.h"
#include "base/strings/string_util.h"
#include "base/task/sequenced_task_runner.h"
#include "base/time/time.h"
#include "base/timer/timer.h"
#include "base/values.h"
#include "chrome/app/chrome_command_ids.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/lifetime/browser_shutdown.h"
#include "chrome/browser/notifications/notification_common.h"
#include "chrome/browser/notifications/notification_display_service_impl.h"
#include "chrome/browser/notifications/notification_handler.h"
#include "chrome/browser/picture_in_picture/picture_in_picture_window_manager.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/ui/browser_window/public/browser_collection_observer.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/browser_window/public/global_browser_collection.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "chrome/browser/ui/views/frame/browser_view.h"
#include "chrome/grit/chrome_unscaled_resources.h"
#include "content/public/browser/media_session.h"
#include "content/public/browser/navigation_controller.h"
#include "content/public/browser/render_frame_host.h"
#include "content/public/browser/web_contents.h"
#include "content/public/common/isolated_world_ids.h"
#include "content/public/common/referrer.h"
#include "lb/browser/demo/demo_log.h"
#include "lb/browser/demo/demo_report.h"
#include "lb/browser/demo/demo_unlock.h"
#include "lb/browser/ui/views/browser_modal_dialog.h"
#include "lb/browser/ui/views/lock/lock_windows.h"
#include "lb/browser/unlock/away_time.h"
#include "lb/browser/unlock/boot_clock.h"
#include "lb/browser/unlock/browser_lock.h"
#include "lb/browser/unlock/lock_looks.h"
#include "lb/browser/unlock/locked_commands.h"
#include "lb/browser/unlock/system_unlock.h"
#include "ui/base/base_window.h"
#include "ui/base/idle/idle.h"
#include "ui/base/page_transition_types.h"
#include "ui/base/metadata/metadata_header_macros.h"
#include "ui/base/metadata/metadata_impl_macros.h"
#include "ui/base/models/image_model.h"
#include "ui/base/mojom/ui_base_types.mojom-shared.h"
#include "ui/base/resource/resource_bundle.h"
#include "ui/color/color_id.h"
#include "ui/views/accessibility/view_accessibility.h"
#include "ui/views/background.h"
#include "ui/views/controls/button/md_text_button.h"
#include "ui/views/controls/image_view.h"
#include "ui/views/controls/label.h"
#include "ui/views/controls/textfield/textfield.h"
#include "ui/views/focus/focus_manager.h"
#include "ui/views/layout/box_layout.h"
#include "ui/views/style/typography.h"
#include "ui/views/view.h"
#include "ui/views/view_tracker.h"
#include "ui/views/widget/widget.h"
#include "ui/views/window/non_client_view.h"
#include "url/gurl.h"

namespace lb {
namespace {

constexpr char16_t kLockedTitle[] = u"Little Browser";
constexpr char16_t kLocked[] = u"Little Browser is locked";
constexpr char16_t kUnlock[] = u"Unlock";

// The cover: the logo, what it is, and Unlock.
class LockScreenView : public views::View {
  METADATA_HEADER(LockScreenView, views::View)

 public:
  explicit LockScreenView(base::RepeatingClosure unlock) {
    SetBackground(views::CreateSolidBackground(ui::kColorDialogBackground));
    // Its own layer, over everything the window draws.
    SetPaintToLayer();
    auto* layout = SetLayoutManager(std::make_unique<views::BoxLayout>(
        views::BoxLayout::Orientation::kVertical, gfx::Insets(), 16));
    layout->set_main_axis_alignment(views::BoxLayout::MainAxisAlignment::kCenter);
    layout->set_cross_axis_alignment(views::BoxLayout::CrossAxisAlignment::kCenter);
    auto* logo = AddChildView(std::make_unique<views::ImageView>());
    logo->SetImage(ui::ImageModel::FromImageSkia(
        *ui::ResourceBundle::GetSharedInstance().GetImageSkiaNamed(IDR_PRODUCT_LOGO_128)));
    AddChildView(std::make_unique<views::Label>(kLocked, views::style::CONTEXT_DIALOG_TITLE));
    button_ = AddChildView(std::make_unique<views::MdTextButton>(std::move(unlock), kUnlock));
    button_->SetStyle(ui::ButtonStyle::kProminent);
    // Return presses it at once: on a Mac a button takes no keyboard otherwise.
    button_->SetFocusBehavior(views::View::FocusBehavior::ALWAYS);
  }

  views::MdTextButton* button() { return button_; }

 private:
  raw_ptr<views::MdTextButton> button_ = nullptr;
};

BEGIN_METADATA(LockScreenView)
END_METADATA

class LockScreen : public BrowserLock::Observer,
                   public BrowserCollectionObserver,
                   public base::PowerSuspendObserver {
 public:
  static LockScreen& Get() {
    static base::NoDestructor<LockScreen> screen;
    return *screen;
  }

  LockScreen() : lock_(GetBrowserLock()) {
    if (base::CommandLine::ForCurrentProcess()->GetSwitchValueASCII(kDemoSwitch) ==
        "lock-start") {
      // Before the system's dialog opens by itself, over the first window.
      DemoUnlock::SetAnswer(false);
      SetUnlockSystemForDemo(std::make_unique<DemoUnlock>());
    }
    WatchOpenMenus();
    lock_->AddObserver(this);
    browsers_.Observe(GlobalBrowserCollection::GetInstance());
    base::PowerMonitor::GetInstance()->AddPowerSuspendObserver(this);
    WatchAppFront(base::BindRepeating(&LockScreen::OnFront, base::Unretained(this)),
                  base::BindRepeating(&LockScreen::OnBack, base::Unretained(this)));
    if (lock_->locked()) {
      asks_.OnLocked();
      Hide();
    }
    LookLater();
  }

  BrowserLock& lock() { return *lock_; }

  void Cover(BrowserWindowInterface* browser) {
    BrowserView* view = BrowserView::GetBrowserViewForBrowser(browser);
    views::Widget* widget = view ? view->GetWidget() : nullptr;
    if (!widget || !widget->non_client_view() || IsCovered(browser)) {
      return;
    }
    LockScreenView* cover = CoverWidget(widget);
    covered_.back().browser = browser->GetWeakPtr();
    // Under the cover nothing is drawn, clicked or read out, and its pages count as hidden, as
    // those of a covered window do.
    view->SetVisible(false);
    if (IsInAnotherProcess(widget)) {
      HideOver(widget);
    }
    FocusIn(widget, cover->button());
    widget->UpdateWindowTitle();
  }

  void RunWhenUnlocked(base::OnceClosure task) {
    if (lock_->locked()) {
      waiting_.push_back(std::move(task));
    } else {
      std::move(task).Run();
    }
  }

  void RunOnChange(base::RepeatingClosure changed) {
    on_change_.AddUnsafe(std::move(changed));
  }

  // Asks for the unlock, once at a time.
  void Ask() {
    if (!lock_->locked() || AskingForUnlock()) {
      return;
    }
    asks_.OnAsked();
    // The proof opens the browser (AskForUnlock); without one it stays locked.
    AskForUnlock(UnlockReason::kOpenBrowser,
                 base::BindOnce([](std::optional<UnlockProof> proof) {
                   Get().asks_.OnEnded(SinceBoot());
                 }));
  }

  // Looks at how long the user has been away.
  void Look(bool sleeping = false) {
    if (lock_->locked()) {
      // Someone is back at a browser that locked in front: asked once, as when it comes there.
      if (asks_.would_ask() && InFront() && Idle() < base::Seconds(2) && !Paused(sleeping)) {
        AskByItself();
      }
      lock_->Update();
    } else if (lock_->setting() != BrowserLock::kNever) {
      lock_->AwaySince(away_.Since({.now = SinceBoot(),
                                    .idle = Idle(),
                                    .paused = Paused(sleeping),
                                    .display_kept_on = DisplayKeptOn()}));
    }
    LookLater();
  }

  // The demo: the user went away for `away`.
  void AwayForDemo(base::TimeDelta away) {
    PassTimeForDemo(away);
    lock_->AwaySince(SinceBoot() - away);
  }
  views::View* ButtonForDemo(BrowserWindowInterface* browser) const {
    for (const Covered& covered : covered_) {
      if (covered.browser.get() == browser && covered.cover->view()) {
        return static_cast<LockScreenView*>(covered.cover->view())->button();
      }
    }
    return nullptr;
  }
  bool IsCovered(BrowserWindowInterface* browser) const {
    return std::ranges::any_of(covered_, [&](const Covered& covered) {
      return covered.browser.get() == browser && covered.cover->view();
    });
  }

 private:
  struct Covered {
    // Null for a dialog over a window of another process.
    base::WeakPtr<BrowserWindowInterface> browser;
    std::unique_ptr<views::ViewTracker> cover;
    // What had the keyboard.
    std::unique_ptr<views::ViewTracker> focused;
  };

  static base::TimeDelta Idle() { return base::Seconds(ui::CalculateIdleTime()); }
  static bool Paused(bool sleeping) { return sleeping || ui::CheckIdleStateIsLocked(); }

  void LookLater() {
    const std::optional<base::TimeDelta> in =
        NextLookIn({.never = lock_->setting() == BrowserLock::kNever,
                    .only_start = lock_->setting() == BrowserLock::kOnlyStart,
                    .locked = lock_->locked(),
                    .unlocked = lock_->unlocked(),
                    .due_in = lock_->DueIn(),
                    .in_front = InFront(),
                    .would_ask = asks_.would_ask()});
    if (in) {
      timer_.Start(FROM_HERE, *in, base::BindOnce(&LockScreen::Look, base::Unretained(this), false));
    } else {
      timer_.Stop();
    }
  }

  // An installed site's window can be in front in an app of its own.
  static bool InFront() {
    bool in_front = AppIsInFront();
    GlobalBrowserCollection::GetInstance()->ForEach([&](BrowserWindowInterface* browser) {
      in_front = in_front || (browser->GetWindow() && browser->GetWindow()->IsActive());
      return !in_front;
    });
    return in_front;
  }

  void AskByItself() {
    if (!browser_shutdown::IsTryingToQuit()) {
      Ask();
    }
  }

  void OnFront() {
    if (lock_->locked() && asks_.OnFront(SinceBoot())) {
      AskByItself();
    }
    LookLater();
  }

  void OnBack() {
    if (!InFront()) {
      asks_.OnLeftFront();
    }
    LookLater();
  }

  void Hide() {
    HideAppWindowsBut(
        base::BindRepeating(&LockScreen::CoveredWindows, base::Unretained(this)),
        base::BindRepeating(&LockScreen::Ask, base::Unretained(this)));
    SetPageMenusHidden(true);
  }

  std::vector<gfx::NativeWindow> CoveredWindows() {
    std::vector<gfx::NativeWindow> windows;
    for (const Covered& covered : covered_) {
      if (covered.cover->view() && covered.cover->view()->GetWidget()) {
        windows.push_back(covered.cover->view()->GetWidget()->GetNativeWindow());
      }
    }
    return windows;
  }

  // Puts the lock screen over all of `widget`, and it last in covered_.
  LockScreenView* CoverWidget(views::Widget* widget) {
    views::FocusManager* focus = widget->GetFocusManager();
    views::View* focused =
        focus->GetFocusedView() ? focus->GetFocusedView() : focus->GetStoredFocusView();
    Covered covered;
    covered.focused = std::make_unique<views::ViewTracker>(focused);
    auto* cover = widget->non_client_view()->SetOverlayView(std::make_unique<LockScreenView>(
        base::BindRepeating(&LockScreen::Ask, base::Unretained(this))));
    // Adding a view marks its parent only, and nothing else has the window lay it out: it would
    // stay empty until the window's size changes.
    cover->InvalidateLayout();
    covered.cover = std::make_unique<views::ViewTracker>(cover);
    covered_.push_back(std::move(covered));
    return cover;
  }

  // The keyboard goes to `view`: now, or once `widget` is in front, which this doesn't bring there.
  static void FocusIn(views::Widget* widget, views::View* view) {
    if (widget->IsActive()) {
      view->RequestFocus();
    } else {
      widget->GetFocusManager()->SetStoredFocusView(view);
    }
  }

  // The windows over `widget`, all in another process, where HideAppWindowsBut doesn't reach: a
  // dialog that the window waits for shows the lock screen too, as only it takes clicks then; the
  // rest go out of sight.
  void HideOver(views::Widget* widget) {
    for (views::Widget* over : views::Widget::GetAllOwnedWidgets(widget->GetNativeView())) {
      if (over == widget) {
        continue;
      }
      if (over->IsModal() && over->non_client_view()) {
        LockScreenView* cover = CoverWidget(over);
        over->GetContentsView()->SetVisible(false);
        FocusIn(over, cover->button());
        continue;
      }
      over->SetOpacity(0);
      faded_.push_back(over->GetWeakPtr());
    }
  }

  void Uncover(Covered& covered) {
    views::View* cover = covered.cover->view();
    views::Widget* widget = cover ? cover->GetWidget() : nullptr;
    if (!widget) {
      return;
    }
    if (BrowserWindowInterface* browser = covered.browser.get()) {
      BrowserView::GetBrowserViewForBrowser(browser)->SetVisible(true);
    } else if (views::View* contents = widget->GetContentsView()) {
      contents->SetVisible(true);
    }
    widget->non_client_view()->SetOverlayView(std::unique_ptr<views::View>());
    // The window's size may have changed while its contents were hidden.
    widget->non_client_view()->InvalidateLayout();
    if (views::View* focused = covered.focused->view()) {
      FocusIn(widget, focused);
    }
    widget->UpdateWindowTitle();
  }

  // BrowserLock::Observer:
  void OnBrowserLockChanged() override {
    // The system's media controls name the page that plays, but not of a locked browser.
    GlobalBrowserCollection::GetInstance()->ForEach([](BrowserWindowInterface* browser) {
      TabStripModel* tabs = browser->GetTabStripModel();
      for (int i = 0; i < tabs->count(); ++i) {
        if (auto* media = content::MediaSession::GetIfExists(tabs->GetWebContentsAt(i))) {
          media->HideMetadataMayHaveChanged();
        }
      }
      return true;
    });
    on_change_.Notify();
    if (lock_->locked()) {
      asks_.OnLocked();
      GlobalBrowserCollection::GetInstance()->ForEach([this](BrowserWindowInterface* browser) {
        Cover(browser);
        return true;
      });
      Hide();
      LookLater();
      return;
    }
    std::vector<Covered> covered = std::exchange(covered_, {});
    for (Covered& window : covered) {
      Uncover(window);
    }
    for (base::WeakPtr<views::Widget>& over : std::exchange(faded_, {})) {
      if (over) {
        over->SetOpacity(1);
      }
    }
    ShowAppWindows();
    SetPageMenusHidden(false);
    LookLater();
    for (base::OnceClosure& task : std::exchange(waiting_, {})) {
      std::move(task).Run();
    }
  }
  void OnBrowserLockSettingChanged() override { LookLater(); }

  // BrowserCollectionObserver:
  void OnBrowserClosed(BrowserWindowInterface* browser) override {
    std::erase_if(covered_, [&](const Covered& covered) {
      return !covered.cover->view() || covered.browser.get() == browser;
    });
  }
  // Settled first: one window hands over to another.
  void OnBrowserActivated(BrowserWindowInterface* browser) override { SettleFront(); }
  void OnBrowserDeactivated(BrowserWindowInterface* browser) override { SettleFront(); }

  void SettleFront() {
    if (lock_->locked()) {
      base::SequencedTaskRunner::GetCurrentDefault()->PostTask(
          FROM_HERE, base::BindOnce([] { InFront() ? Get().OnFront() : Get().OnBack(); }));
    }
  }

  // base::PowerSuspendObserver:
  void OnSuspend() override { Look(/*sleeping=*/true); }
  void OnResume() override { Look(); }

  const raw_ref<BrowserLock> lock_;
  base::ScopedObservation<BrowserCollection, BrowserCollectionObserver> browsers_{this};
  AwayTime away_;
  std::vector<Covered> covered_;
  std::vector<base::OnceClosure> waiting_;
  base::RepeatingClosureList on_change_;
  // Windows of another process put out of sight.
  std::vector<base::WeakPtr<views::Widget>> faded_;
  UnlockAsks asks_;
  base::OneShotTimer timer_;
};

// In Settings' page: the lock's row, wherever it is under the shadow roots.
constexpr char16_t kFindLockRow[] =
    u"const find = root => {"
    u"  for (const n of root.querySelectorAll('*')) {"
    u"    if (n.localName === 'settings-lb-lock-row') { return n.shadowRoot; }"
    u"    if (n.shadowRoot) { const f = find(n.shadowRoot); if (f) { return f; } }"
    u"  }"
    u"  return null;"
    u"};"
    u"const row = find(document);"
    u"const menu = row && row.querySelector('select');";

// A dialog over the window with the keyboard in it, as one the user left open.
class DemoDialog : public BrowserModalDialog {
 public:
  DemoDialog() {
    SetTitle(u"A page's name");
    SetModalType(ui::mojom::ModalType::kWindow);
    auto field = std::make_unique<views::Textfield>();
    field->GetViewAccessibility().SetName(u"A page's name");
    field->SetText(u"Typed by the user");
    field->SelectAll(false);
    SetInitiallyFocusedView(field.get());
    SetContentsView(std::move(field));
  }
};

// The lock demos, one step after the other, each a moment after the last: =lock turns the lock on
// and lets its time pass; =lock-start, in a profile that has it on, finds the browser locked.
// Both then unlock it, and change it in Settings.
class LockDemo {
 public:
  explicit LockDemo(BrowserWindowInterface* browser) : browser_(browser->GetWeakPtr()) {}

  void Start() {
    SetUnlockSystemForDemo(std::make_unique<DemoUnlock>());
    DemoUnlock::SetAnswer(false);
    AskForUnlock(UnlockReason::kChangeLock, base::BindOnce([](std::optional<UnlockProof> proof) {
                   Run().checks_.Check(!proof, "refused_gives_no_proof");
                   DemoUnlock::SetAnswer(true);
                   AskForUnlock(UnlockReason::kChangeLock,
                                base::BindOnce([](std::optional<UnlockProof> proof) {
                                  Run().TurnOn(std::move(proof));
                                }));
                 }));
  }

  // The browser started locked (LockScreen's constructor put the stand-in in place).
  void StartLocked() {
    at_start_ = true;
    checks_.Check(IsBrowserLocked(), "locked_at_start");
    Next(&LockDemo::CheckLocked, base::Seconds(3));
  }

  static LockDemo& Run(BrowserWindowInterface* browser = nullptr) {
    static base::NoDestructor<LockDemo> demo(browser);
    return *demo;
  }

 private:
  void Next(void (LockDemo::*step)(), base::TimeDelta in = base::Seconds(1)) {
    timer_.Start(FROM_HERE, in, base::BindOnce(step, base::Unretained(this)));
  }

  content::WebContents* Page() {
    return browser_ ? browser_->GetTabStripModel()->GetActiveWebContents() : nullptr;
  }
  std::u16string Title() {
    BrowserView* view = browser_ ? BrowserView::GetBrowserViewForBrowser(browser_.get()) : nullptr;
    return view ? view->GetWindowTitle() : std::u16string();
  }

  void TurnOn(std::optional<UnlockProof> proof) {
    checks_.Check(proof.has_value(), "unlocked");
    if (!proof || !Page()) {
      return End();
    }
    title_ = Title();
    // Behind another app's window a page counts as covered with or without the lock: the checks of
    // what the lock does to it need the window in sight.
    checks_.Check(Page()->GetVisibility() == content::Visibility::VISIBLE, "page_in_sight_first");
    // On a web page, File › Share works until the browser locks.
    checks_.Check((!Page()->GetLastCommittedURL().SchemeIsHTTPOrHTTPS() &&
                          !Page()->GetLastCommittedURL().SchemeIsFile()) ||
                      std::ranges::contains(WorkingItems(), kShare),
                  "shares_first");
    GetBrowserLock().Set(BrowserLock::Offered(), *std::move(proof));
    checks_.Check(!IsBrowserLocked(), "turning_it_on_doesnt_lock");
    dialog_ = BrowserModalDialog::Show(std::make_unique<DemoDialog>(), browser_.get())->GetWeakPtr();
    Next(&LockDemo::GoAway);
  }

  void GoAway() {
    playing_ = NowPlayingForDemo();
    LOG(WARNING) << "lb demo: playing: " << playing_;
    // Refused from here on: the dialog that opens by itself must not open the browser.
    DemoUnlock::SetAnswer(false);
    LockScreen::Get().AwayForDemo(base::Minutes(4));
    checks_.Check(!IsBrowserLocked(), "open_before_its_time");
    checks_.Check(dialog_ && HasKeyboardForDemo(dialog_->GetNativeWindow()), "typing_in_a_dialog");
    checks_.Check(std::ranges::contains(WorkingItems(), kCopy), "copies_first");
    checks_.Check(LockClosesMenuForDemo(base::BindOnce(
                      [] { LockScreen::Get().AwayForDemo(base::Minutes(5)); })),
                  "closes_an_open_menu");
    checks_.Check(IsBrowserLocked(), "locks_at_its_time");
    Next(&LockDemo::CheckLocked);
  }

  void CheckLocked() {
    if (!browser_ || !Page()) {
      return End();
    }
    checks_.Check(LockScreen::Get().IsCovered(browser_.get()), "covered");
    views::View* unlock = LockScreen::Get().ButtonForDemo(browser_.get());
    checks_.Check(unlock && unlock->parent()->size() == unlock->GetWidget()->GetSize() &&
                      !unlock->size().IsEmpty() &&
                      unlock->parent()->GetLocalBounds().Contains(unlock->bounds()),
                  "unlock_in_sight");
    // Its contents fit it once it is open.
    if (views::Widget* window = Browser()->GetWidget()) {
      gfx::Rect bounds = window->GetWindowBoundsInScreen();
      bounds.set_width(bounds.width() - 40);
      window->SetBounds(bounds);
    }
    checks_.Check(!BrowserView::GetBrowserViewForBrowser(browser_.get())->GetVisible(),
                  "nothing_under_it_in_reach");
    checks_.Check(Page()->GetVisibility() != content::Visibility::VISIBLE, "page_hidden");
    checks_.Check(Title() == kLockedTitle, "title_names_no_page");
    checks_.Check(PageMenusHiddenForDemo(), "no_page_menus");
    size_t browsers = 0;
    GlobalBrowserCollection::GetInstance()->ForEach([&](BrowserWindowInterface*) {
      ++browsers;
      return true;
    });
    checks_.Check(AppWindowsInSightForDemo().size() <= browsers, "no_other_window_in_sight");
    checks_.Check(HiddenWindowsOutOfReachForDemo(), "hidden_ones_out_of_reach");
    checks_.Check(!PictureInPictureWindowManager::GetInstance()->GetWebContents(),
                  "no_video_pops_out");
    checks_.Check(!CommandWorksNow(IDC_NEW_TAB) && !CommandWorksNow(IDC_SHOW_HISTORY) &&
                      CommandWorksNow(IDC_CLOSE_WINDOW) && CommandWorksNow(IDC_EXIT),
                  "commands");
    RunWhenUnlocked(base::BindOnce([] { Run().link_opened_ = true; }));
    checks_.Check(!link_opened_, "links_wait");
    NotificationDisplayServiceImpl::GetForProfile(browser_->GetProfile())
        ->ProcessNotificationOperation(
            NotificationOperation::kClick, NotificationHandler::Type::TRANSIENT, GURL(), "lb-demo",
            std::nullopt, std::nullopt, std::nullopt, std::nullopt,
            base::BindOnce([] { Run().notification_clicked_ = true; }));
    checks_.Check(!notification_clicked_, "notification_clicks_wait");
    const std::vector<std::u16string> working = WorkingItems();
    LOG(WARNING) << "lb demo: menu items that work locked: " << base::JoinString(working, u", ");
    checks_.Check(!std::ranges::contains(working, kShare) &&
                      !std::ranges::contains(working, u"new tab") &&
                      !std::ranges::contains(working, u"new little window"),
                  "no_menu_shares_a_page");
    checks_.Check(!std::ranges::contains(working, kCopy) &&
                      !std::ranges::contains(working, u"select all") &&
                      !std::ranges::contains(working, u"paste"),
                  "no_menu_reaches_a_hidden_field");
    LOG(WARNING) << "lb demo: playing, locked: " << NowPlayingForDemo();
    checks_.Check(playing_.empty() || NowPlayingForDemo() != playing_, "media_controls_name_none");
    if (!dialog_) {
      Next(&LockDemo::CheckRefused);  // the click on the notification asked
      return;
    }
    // One that opens meanwhile, as a page's alert does.
    views::Widget::InitParams params(views::Widget::InitParams::CLIENT_OWNS_WIDGET,
                                     views::Widget::InitParams::TYPE_WINDOW_FRAMELESS);
    params.bounds = gfx::Rect(200, 200, 200, 100);
    opened_ = std::make_unique<views::Widget>(std::move(params));
    opened_->ShowInactive();
    Next(&LockDemo::Click);
  }

  // The click on the notification was refused by now.
  void Click() {
    if (!browser_) {
      return End();
    }
    asked_ = DemoUnlock::asked();
    // Beside the dialog: anywhere on the lock screen does.
    ClickForDemo(Window(), BrowserView::GetBrowserViewForBrowser(browser_.get())
                               ->GetWidget()
                               ->GetWindowBoundsInScreen()
                               .CenterPoint());
    Next(&LockDemo::CheckClicked);
  }

  void CheckClicked() {
    if (!browser_ || !dialog_) {
      return End();
    }
    checks_.Check(DemoUnlock::asked() == asked_ + 1, "click_beside_a_dialog_asks");
    checks_.Check(HiddenWindowsOutOfReachForDemo() &&
                      !std::ranges::contains(AppWindowsInSightForDemo(),
                                             opened_->GetNativeWindow()),
                  "opened_meanwhile_out_of_sight");
    asked_ = DemoUnlock::asked();
    PressReturnForDemo(dialog_->GetNativeWindow());
    Next(&LockDemo::CheckPressed);
  }

  void CheckPressed() {
    checks_.Check(DemoUnlock::asked() == asked_ + 1, "return_in_a_dialog_asks");
    checks_.Check(!!dialog_, "return_left_the_dialog");
    CheckRefused();
  }

  // In lower case: Chromium's names vary in that.
  static std::vector<std::u16string> WorkingItems() {
    std::vector<std::u16string> items = WorkingMenuItemsForDemo();
    std::ranges::transform(items, items.begin(),
                           [](const std::u16string& item) { return base::ToLowerASCII(item); });
    return items;
  }

  gfx::NativeWindow Window() {
    return BrowserView::GetBrowserViewForBrowser(browser_.get())->GetWidget()->GetNativeWindow();
  }

  void CheckRefused() {
    checks_.Check(IsBrowserLocked(), "refused_stays_locked");
    DemoUnlock::SetAnswer(true);
    LockScreen::Get().Ask();
    // Chromium takes a second to say that the page of a window behind another is back.
    Next(&LockDemo::CheckUnlocked, base::Seconds(2));
  }

  void CheckUnlocked() {
    if (!browser_ || !Page()) {
      return End();
    }
    checks_.Check(!IsBrowserLocked(), "opens");
    checks_.Check(BrowserView::GetBrowserViewForBrowser(browser_.get())->GetVisible(),
                  "window_back");
    checks_.Check(Page()->GetVisibility() == content::Visibility::VISIBLE, "page_back");
    checks_.Check(Browser()->width() == Browser()->GetWidget()->GetSize().width(), "contents_fit");
    checks_.Check(title_.empty() ? Title() != kLockedTitle : Title() == title_, "title_back");
    checks_.Check(!PageMenusHiddenForDemo(), "menus_back");
    checks_.Check(CommandWorksNow(IDC_NEW_TAB), "commands_back");
    checks_.Check(link_opened_, "links_open_then");
    checks_.Check(notification_clicked_, "notification_clicks_act_then");
    checks_.Check(NowPlayingForDemo() == playing_, "media_controls_back");
    if (opened_) {
      const std::vector<gfx::NativeWindow> in_sight = AppWindowsInSightForDemo();
      checks_.Check(dialog_ && std::ranges::contains(in_sight, dialog_->GetNativeWindow()),
                    "dialog_back");
      checks_.Check(dialog_ && HasKeyboardForDemo(dialog_->GetNativeWindow()), "typing_goes_on");
      checks_.Check(std::ranges::contains(in_sight, opened_->GetNativeWindow()),
                    "opened_meanwhile_in_sight");
      opened_.reset();
      if (dialog_) {
        dialog_->Close();
      }
      // Whoever unlocked it was here, however long ago they last typed.
      LockScreen::Get().Look();
      checks_.Check(!IsBrowserLocked(), "stays_open");
    }
    setting_ = GetBrowserLock().setting();
    Page()->GetController().LoadURL(GURL("chrome://settings/privacy"), content::Referrer(),
                                    ui::PAGE_TRANSITION_TYPED, std::string());
    Next(&LockDemo::PickInSettings, base::Seconds(5));
  }

  // Settings' row says what is set; a pick without the unlock changes nothing, and shows so.
  void PickInSettings() {
    if (!browser_ || !Page()) {
      return End();
    }
    checks_.Check(setting_ != kPicked && setting_ != BrowserLock::kNever, "setting_kept");
    const std::vector<std::u16string> working = WorkingItems();
    LOG(WARNING) << "lb demo: menu items that work again: " << base::JoinString(working, u", ");
    checks_.Check(std::ranges::contains(working, u"new tab"), "menu_items_back");
    DemoUnlock::SetAnswer(false);
    InSettings(u"const was = menu ? menu.value : 'none';"
               u"if (menu) { menu.value = '" +
                   base::NumberToString16(kPicked) +
                   u"'; menu.dispatchEvent(new Event('change')); }"
                   u"return was;",
               base::BindOnce([](base::Value was) {
                 Run().checks_.Check(was.is_string() && was.GetString() ==
                                                            base::NumberToString(Run().setting_),
                                     "settings_row_says_it");
                 Run().Next(&LockDemo::CheckRefusedPick);
               }));
  }

  void CheckRefusedPick() {
    if (!browser_ || !Page()) {
      return End();
    }
    checks_.Check(GetBrowserLock().setting() == setting_, "refused_pick_changes_nothing");
    DemoUnlock::SetAnswer(true);
    InSettings(u"const shown = menu ? menu.value : 'none';"
               u"if (menu) { menu.value = '" +
                   base::NumberToString16(kPicked) +
                   u"'; menu.dispatchEvent(new Event('change')); }"
                   u"return shown;",
               base::BindOnce([](base::Value shown) {
                 Run().checks_.Check(shown.is_string() && shown.GetString() ==
                                                              base::NumberToString(Run().setting_),
                                     "settings_row_goes_back");
                 Run().Next(&LockDemo::CheckPicked);
               }));
  }

  void CheckPicked() {
    checks_.Check(GetBrowserLock().setting() == kPicked, "unlocked_pick_changes_it");
    if (at_start_ || !browser_) {
      return End();
    }
    // A window over the browser's that is no dialog, as a Peek, with the keyboard in it.
    views::Widget::InitParams params(views::Widget::InitParams::CLIENT_OWNS_WIDGET,
                                     views::Widget::InitParams::TYPE_WINDOW_FRAMELESS);
    params.bounds = gfx::Rect(200, 200, 200, 100);
    params.parent = BrowserView::GetBrowserViewForBrowser(browser_.get())->GetWidget()->GetNativeView();
    params.activatable = views::Widget::InitParams::Activatable::kYes;
    opened_ = std::make_unique<views::Widget>(std::move(params));
    auto* field = opened_->SetContentsView(std::make_unique<views::Textfield>());
    field->GetViewAccessibility().SetName(u"A page's name");
    opened_->Show();
    field->RequestFocus();
    Next(&LockDemo::LockUnderPeek);
  }

  void LockUnderPeek() {
    checks_.Check(HasKeyboardForDemo(opened_->GetNativeWindow()), "typing_in_a_peek");
    DemoUnlock::SetAnswer(false);
    LockScreen::Get().AwayForDemo(base::Hours(1));
    Next(&LockDemo::CheckPeekLocked);
  }

  void CheckPeekLocked() {
    checks_.Check(IsBrowserLocked() && HiddenWindowsOutOfReachForDemo() &&
                      !HasKeyboardForDemo(opened_->GetNativeWindow()),
                  "peek_out_of_reach");
    DemoUnlock::SetAnswer(true);
    LockScreen::Get().Ask();
    Next(&LockDemo::CheckPeekBack);
  }

  void CheckPeekBack() {
    checks_.Check(!IsBrowserLocked() && HasKeyboardForDemo(opened_->GetNativeWindow()),
                  "typing_goes_on_in_a_peek");
    opened_.reset();
    DemoUnlock::SetAnswer(false);
    checks_.Check(LockEndsQuestionForDemo(base::BindOnce(
                      [] { LockScreen::Get().AwayForDemo(base::Hours(1)); })),
                  "ends_a_question");
    checks_.Check(IsBrowserLocked(), "locks_under_a_question");
    Next(&LockDemo::ClickAfterQuestion);
  }

  // The question ended as the browser locked, and a click on Unlock does what it says.
  void ClickAfterQuestion() {
    asked_ = DemoUnlock::asked();
    DemoUnlock::SetAnswer(true);
    views::View* button = LockScreen::Get().ButtonForDemo(browser_.get());
    if (browser_ && button) {
      ClickForDemo(Window(), button->GetBoundsInScreen().CenterPoint());
    }
    Next(&LockDemo::CheckAfterQuestion);
  }

  void CheckAfterQuestion() {
    checks_.Check(DemoUnlock::asked() == asked_ + 1 && !IsBrowserLocked(),
                  "unlock_clicked_asks");
    End();
  }

  BrowserView* Browser() { return BrowserView::GetBrowserViewForBrowser(browser_.get()); }

  void InSettings(const std::u16string& script, base::OnceCallback<void(base::Value)> done) {
    Page()->GetPrimaryMainFrame()->ExecuteJavaScriptForTests(
        u"(() => {" + std::u16string(kFindLockRow) + script + u"})()",
        std::move(done), content::ISOLATED_WORLD_ID_GLOBAL);
  }

  void End() { ReportDemo(at_start_ ? "lock-start" : "lock", checks_.ok, checks_.detail); }

  // After 1 hour away: neither what the demo sets nor what the first-run question offers.
  static constexpr int kPicked = 5;
  // In File › Share.
  static constexpr char16_t kShare[] = u"email link";
  static constexpr char16_t kCopy[] = u"copy";

  base::WeakPtr<BrowserWindowInterface> browser_;
  DemoChecks checks_;
  std::u16string title_;
  // What the media controls name, when a page plays: started with one, the demo checks that too.
  std::u16string playing_;
  bool link_opened_ = false;
  bool notification_clicked_ = false;
  int setting_ = BrowserLock::kNever;
  bool at_start_ = false;
  // Open as the browser locks, and opened while it is.
  base::WeakPtr<views::Widget> dialog_;
  std::unique_ptr<views::Widget> opened_;
  int asked_ = 0;
  base::OneShotTimer timer_;
};

}  // namespace

bool IsBrowserLocked() {
  return g_browser_process && g_browser_process->local_state() && GetBrowserLock().locked();
}

bool CommandWorksNow(int command_id) {
  return !IsBrowserLocked() || CommandWorksWhileLocked(command_id);
}

std::u16string LockedWindowTitle() {
  return kLockedTitle;
}

void StartBrowserLock() {
  LockScreen::Get();
}

void CoverWindowIfLocked(BrowserWindowInterface* browser) {
  if (LockScreen::Get().lock().locked()) {
    LockScreen::Get().Cover(browser);
  }
}

void RunWhenUnlocked(base::OnceClosure task) {
  if (!IsBrowserLocked()) {
    std::move(task).Run();
    return;
  }
  LockScreen::Get().RunWhenUnlocked(std::move(task));
}

void AskToUnlockFor(base::OnceClosure task) {
  RunWhenUnlocked(std::move(task));
  if (IsBrowserLocked()) {
    LockScreen::Get().Ask();
  }
}

bool LockIfDue() {
  LockScreen::Get().Look();
  return IsBrowserLocked();
}

void RunOnLockChange(base::RepeatingClosure changed) {
  LockScreen::Get().RunOnChange(std::move(changed));
}

void RunLockDemo(BrowserWindowInterface* browser, bool locked_at_start) {
  if (locked_at_start) {
    LockDemo::Run(browser).StartLocked();
  } else {
    LockDemo::Run(browser).Start();
  }
}

}  // namespace lb
