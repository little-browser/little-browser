// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/views/sync/sync_notice_dialog.h"

#include <memory>
#include <string>
#include <utility>

#include "base/command_line.h"
#include "base/functional/bind.h"
#include "base/functional/callback_helpers.h"
#include "base/logging.h"
#include "base/memory/raw_ptr.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/strings/utf_string_conversions.h"
#include "base/task/sequenced_task_runner.h"
#include "base/time/time.h"
#include "base/timer/timer.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface_iterator.h"
#include "lb/browser/demo/demo_report.h"
#include "lb/browser/sync/sync_news.h"
#include "lb/browser/sync/sync_service.h"
#include "lb/browser/ui/views/browser_modal_dialog.h"
#include "lb/browser/ui/views/lock/lock_screen.h"
#include "lb/browser/ui/views/sync/sync_dialog.h"
#include "ui/base/mojom/dialog_button.mojom.h"
#include "ui/base/mojom/ui_base_types.mojom-shared.h"
#include "ui/gfx/geometry/insets.h"
#include "ui/views/controls/label.h"
#include "ui/views/layout/box_layout.h"
#include "ui/views/style/typography.h"
#include "ui/views/widget/widget.h"

namespace lb {
namespace {

constexpr char16_t kMine[] = u"It was me";
constexpr char16_t kRemovePhrase[] = u"Remove the phrase";
constexpr char16_t kRemoveDevice[] = u"Remove…";
constexpr char16_t kSeeDevices[] = u"See devices";
constexpr char16_t kRemove[] = u"Remove";
constexpr char16_t kCancel[] = u"Cancel";

class SyncNoticeDialog;
SyncNoticeDialog* g_open_notice = nullptr;

void LookForNoticesSoon();

class SyncNoticeDialog : public BrowserModalDialog {
 public:
  SyncNoticeDialog(BrowserWindowInterface* browser, SyncNotice notice)
      : browser_(browser->GetWeakPtr()), notice_(std::move(notice)) {
    g_open_notice = this;
    SetModalType(ui::mojom::ModalType::kWindow);
    set_margins(gfx::Insets::TLBR(8, 20, 16, 20));
    set_fixed_width(400);
    SetButtons(static_cast<int>(ui::mojom::DialogButton::kOk) |
               static_cast<int>(ui::mojom::DialogButton::kCancel));
    // Neither is the default: this asks what happened, and a stray Return mustn't say it.
    SetDefaultButton(static_cast<int>(ui::mojom::DialogButton::kNone));
    SetAcceptCallbackWithClose(
        base::BindRepeating(&SyncNoticeDialog::OnAccept, base::Unretained(this)));
    SetCancelCallbackWithClose(
        base::BindRepeating(&SyncNoticeDialog::OnRemove, base::Unretained(this)));
    // Escape and the window going are no answer: the destructor puts it off.
    SetCloseCallback(base::DoNothing());
    auto body = std::make_unique<views::View>();
    body->SetLayoutManager(std::make_unique<views::BoxLayout>(
        views::BoxLayout::Orientation::kVertical, gfx::Insets(), 8));
    body_ = SetContentsView(std::move(body));
    Draw();
  }

  ~SyncNoticeDialog() override {
    if (!answered_ && !outdated_) {
      SyncService::Get().NoticePutOff(notice_);
    }
    if (g_open_notice == this) {
      g_open_notice = nullptr;
    }
    LookForNoticesSoon();  // another may have waited for this one
  }

  const SyncNotice& notice() const { return notice_; }

  // What it is about is no more (the phrase was replaced, the device left): it closes, which is no
  // answer and puts nothing off, since some of what it was about may still be due.
  void Outdated() {
    outdated_ = true;
    if (views::Widget* widget = GetWidget()) {
      widget->CloseWithReason(views::Widget::ClosedReason::kUnspecified);
    }
  }

 private:
  void AddText(const std::u16string& text, int style = views::style::STYLE_PRIMARY) {
    auto* label = body_->AddChildView(
        std::make_unique<views::Label>(text, views::style::CONTEXT_LABEL, style));
    label->SetMultiLine(true);
    label->SetHorizontalAlignment(gfx::ALIGN_LEFT);
  }

  // The notice, or, after Remove…, the question Settings → Sync asks before removing a device.
  void Draw() {
    body_->RemoveAllChildViews();
    if (asking_) {
      SetTitle(std::u16string(kRemove));
      AddText(RemoveDeviceQuestion(notice_.name));
      SetButtonLabel(ui::mojom::DialogButton::kOk, kCancel);
      SetButtonLabel(ui::mojom::DialogButton::kCancel, kRemove);
    } else {
      SetTitle(notice_.title);
      AddText(notice_.text);
      for (const auto& [name, added] : notice_.rows) {
        AddText(name, views::style::STYLE_BODY_3_MEDIUM);
        if (!added.empty()) {
          AddText(added, views::style::STYLE_SECONDARY);
        }
      }
      SetButtonLabel(ui::mojom::DialogButton::kOk, kMine);
      SetButtonLabel(ui::mojom::DialogButton::kCancel,
                     notice_.kind == SyncNotice::Kind::kPhrase   ? kRemovePhrase
                     : notice_.kind == SyncNotice::Kind::kDevice ? kRemoveDevice
                                                                 : kSeeDevices);
    }
    DialogModelChanged();
    if (views::Widget* widget = GetWidget()) {
      widget->UpdateWindowTitle();
      widget->SetSize(widget->non_client_view()->GetPreferredSize());
    }
  }

  // The first button: It was me, or Cancel under the question, which goes back to the notice.
  // Answers whether the dialog closes.
  bool OnAccept() {
    if (asking_) {
      asking_ = false;
      Draw();
      return false;
    }
    answered_ = true;
    SyncService::Get().NoticeAnswered(notice_);
    return true;
  }

  // The second button.
  bool OnRemove() {
    switch (notice_.kind) {
      case SyncNotice::Kind::kNone:
        return true;
      case SyncNotice::Kind::kPhrase:
        // Settings says what was removed once it was: the phrase may have ended meanwhile.
        answered_ = true;
        SyncService::Get().NoticePutOff(notice_);
        SyncService::Get().RemoveRecoveryPhrase(
            notice_.phrase, base::BindOnce(&SyncNoticeDialog::OpenDevices, browser_,
                                           notice_.removed));
        return true;
      case SyncNotice::Kind::kDevice:
        if (!asking_) {
          asking_ = true;
          Draw();
          return false;
        }
        answered_ = true;
        SyncService::Get().NoticePutOff(notice_);
        SyncService::Get().RemoveToldDevice(notice_.devices.front());
        break;
      case SyncNotice::Kind::kDevices:
        break;  // looking at them is no answer
    }
    // After this dialog has gone: two window-modal dialogs don't share a window.
    base::SequencedTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE, base::BindOnce(&SyncNoticeDialog::OpenDevices, browser_, notice_.removed, true));
    return true;
  }

  // Settings → Sync's Devices, saying `removed` if something was; not over a browser that locked
  // meanwhile, once it is unlocked.
  static void OpenDevices(base::WeakPtr<BrowserWindowInterface> browser,
                          std::u16string removed,
                          bool was_removed) {
    RunWhenUnlocked(base::BindOnce(
        [](base::WeakPtr<BrowserWindowInterface> browser, std::u16string note) {
          if (browser && browser->GetWindow()) {
            ShowSyncDevices(browser.get(), note);
          }
        },
        browser, was_removed ? removed : std::u16string()));
  }

  base::WeakPtr<BrowserWindowInterface> browser_;
  const SyncNotice notice_;
  raw_ptr<views::View> body_ = nullptr;
  bool asking_ = false;
  bool answered_ = false;
  bool outdated_ = false;
};

// Asks after each check whether a notice is due, and shows it.
class SyncNoticesShown : public SyncObserver {
 public:
  static SyncNoticesShown& Get() {
    static base::NoDestructor<SyncNoticesShown> shown;
    return *shown;
  }

  void Start() {
    if (!started_) {
      started_ = true;
      SyncService::Get().AddObserver(this);
    }
    Look();
  }

  void Look() {
    if (!started_) {
      return;
    }
    if (g_open_notice) {
      SyncService::Get().IsNoticeDue(
          g_open_notice->notice(),
          base::BindOnce(
              [](SyncNotice notice, bool due) {
                if (!due && g_open_notice && g_open_notice->notice().phrase == notice.phrase &&
                    g_open_notice->notice().devices == notice.devices) {
                  g_open_notice->Outdated();
                }
              },
              g_open_notice->notice()));
      return;
    }
    if (looking_ || IsSyncDialogOpen()) {
      return;  // in Settings → Sync the user sees both already; it comes once that closes
    }
    if (IsBrowserLocked()) {
      WaitForUnlock();
      return;
    }
    looking_ = true;
    SyncService::Get().NextNotice(base::BindOnce([](SyncNotice notice) {
      Get().looking_ = false;
      Get().Show(std::move(notice));
    }));
  }

 private:
  void WaitForUnlock() {
    if (!waiting_) {
      waiting_ = true;
      RunWhenUnlocked(base::BindOnce([] {
        Get().waiting_ = false;
        Get().Look();
      }));
    }
  }

  // SyncObserver:
  void OnSyncStateChanged() override { Look(); }

  void Show(SyncNotice notice) {
    if (notice.kind == SyncNotice::Kind::kNone || g_open_notice || IsSyncDialogOpen()) {
      return;
    }
    if (IsBrowserLocked()) {  // it locked meanwhile
      WaitForUnlock();
      return;
    }
    // The window in use, if it is a regular one, or the last that was.
    BrowserWindowInterface* window = nullptr;
    ForEachCurrentBrowserWindowInterfaceOrderedByActivation([&](BrowserWindowInterface* browser) {
      if (browser->GetType() == BrowserWindowInterface::Type::TYPE_NORMAL &&
          !browser->GetProfile()->IsOffTheRecord() && CanAskFirstRunQuestionIn(browser) &&
          !HasModalDialog(browser)) {
        window = browser;
        return false;
      }
      return true;
    });
    if (window) {
      BrowserModalDialog::Show(std::make_unique<SyncNoticeDialog>(window, std::move(notice)),
                               window);
    }
  }

  bool started_ = false;
  bool looking_ = false;
  bool waiting_ = false;
};

void LookForNoticesSoon() {
  base::SequencedTaskRunner::GetCurrentDefault()->PostTask(
      FROM_HERE, base::BindOnce([] { SyncNoticesShown::Get().Look(); }));
}

// The sync-notice demo.
class NoticeDemo {
 public:
  explicit NoticeDemo(std::string answer) : answer_(std::move(answer)) {
    timer_.Start(FROM_HERE, base::Seconds(1),
                 base::BindRepeating(&NoticeDemo::Wait, base::Unretained(this)));
  }

 private:
  void Wait() {
    if (!g_open_notice) {
      if (base::Time::Now() > until_) {
        End("no notice came", false);
      } else if (++waited_ % 10 == 0) {
        SyncService::Get().CheckNow();
      }
      return;
    }
    const SyncNotice notice = g_open_notice->notice();
    LOG(WARNING) << "lb demo sync-notice: " << base::UTF16ToUTF8(notice.title) << " | "
                 << base::UTF16ToUTF8(notice.text);
    timer_.Stop();
    if (answer_ == "remove") {
      if (notice.kind == SyncNotice::Kind::kDevice) {
        g_open_notice->CancelDialog();  // Remove…, which asks first
      }
      g_open_notice->CancelDialog();
    } else {
      g_open_notice->AcceptDialog();
    }
    timer_.Start(FROM_HERE, base::Seconds(3),
                 base::BindRepeating(&NoticeDemo::Check, base::Unretained(this)));
  }

  void Check() {
    timer_.Stop();
    const bool closed = !g_open_notice;
    const bool devices = IsSyncDialogOpen() == (answer_ == "remove");
    End(std::string("closed=") + (closed ? "1" : "0") + " devices_shown_if_removed=" +
            (devices ? "1" : "0"),
        closed && devices);
  }

  void End(const std::string& detail, bool ok) {
    ReportDemo("sync-notice", ok, " " + detail);
    delete this;
  }

  const std::string answer_;
  const base::Time until_ = base::Time::Now() + base::Minutes(4);
  int waited_ = 0;
  base::RepeatingTimer timer_;
};

}  // namespace

void StartSyncNotices(BrowserWindowInterface* browser) {
  SyncNoticesShown::Get().Start();
}

void SyncDialogClosed() {
  LookForNoticesSoon();
}

void RunSyncNoticeDemo(BrowserWindowInterface* browser) {
  SyncService::Get().CheckNow();
  new NoticeDemo(
      base::CommandLine::ForCurrentProcess()->GetSwitchValueASCII(kSyncDemoAnswerSwitch));
}

}  // namespace lb
