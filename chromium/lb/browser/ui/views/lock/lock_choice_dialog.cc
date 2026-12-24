// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/views/lock/lock_choice_dialog.h"

#include <memory>
#include <optional>
#include <utility>

#include "base/functional/bind.h"
#include "base/memory/raw_ptr.h"
#include "base/memory/weak_ptr.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "lb/browser/ui/views/browser_modal_dialog.h"
#include "lb/browser/unlock/browser_lock.h"
#include "lb/browser/unlock/system_unlock.h"
#include "ui/base/mojom/dialog_button.mojom.h"
#include "ui/base/mojom/ui_base_types.mojom-shared.h"
#include "ui/gfx/geometry/insets.h"
#include "ui/views/controls/button/radio_button.h"
#include "ui/views/controls/label.h"
#include "ui/views/layout/box_layout.h"
#include "ui/views/view_class_properties.h"
#include "ui/views/widget/widget.h"

namespace lb {
namespace {

constexpr char16_t kTitle[] = u"Lock Little Browser when you're away?";
constexpr char16_t kIntro[] =
    u"When it is locked, Little Browser shows nothing until you unlock it with Touch ID or your "
    u"Mac's password. It also locks each time it starts. You can change this in Settings → Privacy "
    u"and security.";
constexpr char16_t kDontLock[] = u"Don't lock";
constexpr char16_t kLock[] = u"Lock after 5 minutes away";
constexpr char16_t kUseThis[] = u"Use this";

bool g_asking = false;

class LockChoiceDialog : public BrowserModalDialog {
 public:
  explicit LockChoiceDialog(base::OnceClosure done) : done_(std::move(done)) {
    g_asking = true;
    SetTitle(kTitle);
    SetModalType(ui::mojom::ModalType::kWindow);
    SetShowCloseButton(false);
    SetButtons(static_cast<int>(ui::mojom::DialogButton::kOk));
    SetButtonLabel(ui::mojom::DialogButton::kOk, kUseThis);
    // Use this and Escape take the choice shown; they close the dialog only once it is settled.
    SetAcceptCallbackWithClose(
        base::BindRepeating(&LockChoiceDialog::Choose, base::Unretained(this)));
    SetCancelCallbackWithClose(
        base::BindRepeating(&LockChoiceDialog::Choose, base::Unretained(this)));
    set_margins(gfx::Insets::TLBR(8, 20, 16, 20));
    set_fixed_width(380);
    auto contents = std::make_unique<views::View>();
    contents->SetLayoutManager(std::make_unique<views::BoxLayout>(
        views::BoxLayout::Orientation::kVertical, gfx::Insets(), 6));
    auto* intro = contents->AddChildView(std::make_unique<views::Label>(kIntro));
    intro->SetMultiLine(true);
    intro->SetHorizontalAlignment(gfx::ALIGN_LEFT);
    intro->SetProperty(views::kMarginsKey, gfx::Insets::TLBR(0, 0, 8, 0));
    contents->AddChildView(std::make_unique<views::RadioButton>(kDontLock, 1))->SetChecked(true);
    lock_ = contents->AddChildView(std::make_unique<views::RadioButton>(kLock, 1));
    SetContentsView(std::move(contents));
  }

  ~LockChoiceDialog() override {
    g_asking = false;
    if (done_) {
      std::move(done_).Run();
    }
  }

 private:
  // Whether the dialog closes now. Only an answer counts as asked: a window that goes first asks
  // again.
  bool Choose() {
    if (!lock_->GetChecked()) {
      GetBrowserLock().MarkAsked();
      return true;
    }
    if (!asking_) {
      asking_ = true;
      AskForUnlock(UnlockReason::kChangeLock,
                   base::BindOnce(&LockChoiceDialog::OnUnlocked, weak_.GetWeakPtr()));
    }
    return false;
  }

  void OnUnlocked(std::optional<UnlockProof> proof) {
    asking_ = false;
    if (!proof || !GetWidget()) {
      return;
    }
    GetBrowserLock().Set(BrowserLock::Offered(), *std::move(proof));
    GetWidget()->CloseWithReason(views::Widget::ClosedReason::kAcceptButtonClicked);
  }

  // BrowserModalDialog: its question goes with it.
  void OnClosed() override {
    weak_.InvalidateWeakPtrs();
    if (std::exchange(asking_, false)) {
      CancelUnlockQuestion();
    }
  }

  base::OnceClosure done_;
  raw_ptr<views::RadioButton> lock_ = nullptr;
  // The system's dialog is up for this one.
  bool asking_ = false;
  base::WeakPtrFactory<LockChoiceDialog> weak_{this};
};

}  // namespace

void MaybeShowLockChoice(BrowserWindowInterface* browser, base::OnceClosure done) {
  if (g_asking || !CanAskFirstRunQuestionIn(browser) ||
      !GetBrowserLock().ShouldAskQuestion(browser->GetProfile()->IsOffTheRecord())) {
    std::move(done).Run();
    return;
  }
  BrowserModalDialog::Show(std::make_unique<LockChoiceDialog>(std::move(done)), browser);
}

}  // namespace lb
