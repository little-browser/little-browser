// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/views/media/auto_pip_choice_dialog.h"

#include <memory>
#include <set>
#include <utility>

#include "base/functional/bind.h"
#include "base/functional/callback_helpers.h"
#include "base/logging.h"
#include "base/memory/raw_ptr.h"
#include "base/no_destructor.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/content_settings/host_content_settings_map_factory.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "components/content_settings/core/browser/host_content_settings_map.h"
#include "lb/browser/demo/demo_report.h"
#include "lb/browser/media/auto_pip.h"
#include "lb/browser/ui/views/browser_modal_dialog.h"
#include "ui/base/mojom/dialog_button.mojom.h"
#include "ui/base/mojom/ui_base_types.mojom-shared.h"
#include "ui/gfx/geometry/insets.h"
#include "ui/views/controls/button/radio_button.h"
#include "ui/views/controls/label.h"
#include "ui/views/layout/box_layout.h"
#include "ui/views/view_class_properties.h"

namespace lb {
namespace {

// The question's words, in one place.
constexpr char16_t kTitle[] = u"Pop out playing videos when you switch away?";
constexpr char16_t kIntro[] =
    u"When you switch to another tab or space while a video plays with sound, it can keep playing "
    u"in a small window above your other windows, and go back when you return. You can turn it "
    u"off for a site from the site's info, or for every site in Settings.";
constexpr char16_t kOn[] = u"Pop out playing videos";
constexpr char16_t kOff[] = u"Don't pop them out";
constexpr char16_t kUseThis[] = u"Use this";

// The profiles whose question is open in some window: another window of the profile goes on
// without it, and asks it next time if this one is never answered.
std::set<const Profile*>& Asking() {
  static base::NoDestructor<std::set<const Profile*>> asking;
  return *asking;
}

class AutoPipChoiceDialog : public BrowserModalDialog {
 public:
  AutoPipChoiceDialog(Profile* profile, base::OnceClosure done)
      : profile_(profile),
        map_(HostContentSettingsMapFactory::GetForProfile(profile)),
        done_(std::move(done)) {
    Asking().insert(profile_);
    SetTitle(kTitle);
    SetModalType(ui::mojom::ModalType::kWindow);
    SetShowCloseButton(false);
    SetButtons(static_cast<int>(ui::mojom::DialogButton::kOk));
    SetButtonLabel(ui::mojom::DialogButton::kOk, kUseThis);
    // Use this, Escape and closing all take the choice shown.
    SetAcceptCallback(base::BindOnce(&AutoPipChoiceDialog::Choose, base::Unretained(this)));
    SetCancelCallback(base::BindOnce(&AutoPipChoiceDialog::Choose, base::Unretained(this)));
    SetCloseCallback(base::BindOnce(&AutoPipChoiceDialog::Choose, base::Unretained(this)));
    set_margins(gfx::Insets::TLBR(8, 20, 16, 20));
    set_fixed_width(380);
    auto contents = std::make_unique<views::View>();
    contents->SetLayoutManager(std::make_unique<views::BoxLayout>(
        views::BoxLayout::Orientation::kVertical, gfx::Insets(), 6));
    auto* intro = contents->AddChildView(std::make_unique<views::Label>(kIntro));
    intro->SetMultiLine(true);
    intro->SetHorizontalAlignment(gfx::ALIGN_LEFT);
    intro->SetProperty(views::kMarginsKey, gfx::Insets::TLBR(0, 0, 8, 0));
    const bool on = AutoPipOn(*map_);
    on_ = contents->AddChildView(std::make_unique<views::RadioButton>(kOn, 1));
    on_->SetChecked(on);
    off_ = contents->AddChildView(std::make_unique<views::RadioButton>(kOff, 1));
    off_->SetChecked(!on);
    SetContentsView(std::move(contents));
  }

  ~AutoPipChoiceDialog() override {
    Asking().erase(profile_);
    if (done_) {
      std::move(done_).Run();
    }
  }

  // The demo: picks On or Off, as a click does, and reads which one shows.
  void PickForDemo(bool on) { (on ? on_ : off_)->SetChecked(true); }
  bool OnShownForDemo() const { return on_->GetChecked(); }

 private:
  // Answered: only now does the question count as asked (docs/ux.md §12), so a window that goes
  // first, or a browser that ends, with it open asks it again.
  void Choose() {
    SetAutoPipOn(*map_, on_->GetChecked());
    MarkAutoPipAsked(*profile_->GetPrefs());
  }

  raw_ptr<Profile> profile_;
  raw_ptr<HostContentSettingsMap> map_;
  base::OnceClosure done_;
  raw_ptr<views::RadioButton> on_ = nullptr;
  raw_ptr<views::RadioButton> off_ = nullptr;
};

}  // namespace

void MaybeShowAutoPipChoice(BrowserWindowInterface* browser, base::OnceClosure done) {
  Profile* profile = browser->GetProfile();
  if (!ShouldAskAutoPip(*profile->GetPrefs(), *g_browser_process->local_state(),
                        profile->GetBaseName().AsUTF8Unsafe(), profile->IsOffTheRecord()) ||
      !CanAskFirstRunQuestionIn(browser) || Asking().contains(profile)) {
    std::move(done).Run();
    return;
  }
  VLOG(1) << "lb: auto-pip choice shown";
  BrowserModalDialog::Show(std::make_unique<AutoPipChoiceDialog>(profile, std::move(done)),
                           browser);
}

void CheckAutoPipChoiceForDemo(Profile* profile, DemoChecks& checks) {
  HostContentSettingsMap* map = HostContentSettingsMapFactory::GetForProfile(profile);
  const bool before = AutoPipOn(*map);
  checks.Check(before, "default_on");
  checks.Expect(before, "auto-PiP is on by default");
  auto question = std::make_unique<AutoPipChoiceDialog>(profile, base::DoNothing());
  const bool only_use_this = question->buttons() == static_cast<int>(ui::mojom::DialogButton::kOk);
  checks.Check(only_use_this, "question_only_use_this");
  checks.Expect(only_use_this, "the question has only Use this");
  checks.Expect(question->OnShownForDemo() == before, "the question opens on the setting");
  question->PickForDemo(/*on=*/false);
  question->Cancel();
  const bool escape_uses = !AutoPipOn(*map);
  checks.Check(escape_uses, "question_escape_uses_choice");
  checks.Expect(escape_uses, "Escape uses the choice shown");
  SetAutoPipOn(*map, before);
}

}  // namespace lb
