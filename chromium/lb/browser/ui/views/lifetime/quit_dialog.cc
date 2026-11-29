// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/views/lifetime/quit_dialog.h"

#include <memory>
#include <string>
#include <utility>

#include "base/functional/bind.h"
#include "base/location.h"
#include "base/task/single_thread_task_runner.h"
#include "base/time/time.h"
#include "chrome/app/chrome_command_ids.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/lifetime/application_lifetime.h"
#include "chrome/browser/lifetime/browser_shutdown.h"
#include "chrome/browser/ui/browser_commands.h"
#include "chrome/grit/branded_strings.h"
#include "components/prefs/pref_service.h"
#include "lb/browser/demo/demo_log.h"
#include "lb/browser/lifetime/quit_warning.h"
#include "lb/browser/ui/views/browser_modal_dialog.h"
#include "ui/base/l10n/l10n_util.h"
#include "ui/base/mojom/dialog_button.mojom.h"
#include "ui/base/mojom/ui_base_types.mojom-shared.h"
#include "ui/views/controls/button/md_text_button.h"
#include "ui/views/controls/label.h"
#include "ui/views/layout/fill_layout.h"

namespace lb {

namespace {

class QuitDialog;
QuitDialog* g_open = nullptr;

PrefService* LocalState() {
  return g_browser_process ? g_browser_process->local_state() : nullptr;
}

class QuitDialog : public BrowserModalDialog {
 public:
  QuitDialog() {
    const std::u16string product = l10n_util::GetStringUTF16(IDS_PRODUCT_NAME);
    SetTitle(u"Quit " + product + u"?");
    SetModalType(ui::mojom::ModalType::kWindow);
    SetShowCloseButton(false);
    SetButtonLabel(ui::mojom::DialogButton::kOk, u"Quit");
    SetButtonLabel(ui::mojom::DialogButton::kCancel, u"Cancel");
    SetAcceptCallback(base::BindOnce(&QuitDialog::Quit, base::Unretained(this),
                                     /*dont_ask_again=*/false));
    auto dont_ask = std::make_unique<views::MdTextButton>(
        base::BindRepeating(&QuitDialog::QuitAndDontAskAgain, base::Unretained(this)),
        u"Quit and Don't Ask Again");
    SetExtraView(std::move(dont_ask));
    auto body = std::make_unique<views::View>();
    body->SetLayoutManager(std::make_unique<views::FillLayout>());
    auto* text = body->AddChildView(std::make_unique<views::Label>(
        u"You can turn this off in Settings › Appearance › Show warning before quitting."));
    text->SetMultiLine(true);
    text->SetHorizontalAlignment(gfx::ALIGN_LEFT);
    SetContentsView(std::move(body));
    g_open = this;
  }

  ~QuitDialog() override {
    if (g_open == this) {
      g_open = nullptr;
    }
  }

  void Answer(QuitAnswer answer) {
    switch (answer) {
      case QuitAnswer::kQuit:
        AcceptDialog();
        break;
      case QuitAnswer::kCancel:
        CancelDialog();
        break;
      case QuitAnswer::kQuitAndDontAskAgain:
        QuitAndDontAskAgain();
        break;
    }
  }

 private:
  void QuitAndDontAskAgain() {
    Quit(/*dont_ask_again=*/true);
    if (GetWidget()) {
      GetWidget()->Close();
    }
  }

  void Quit(bool dont_ask_again) {
    if (dont_ask_again) {
      if (PrefService* local_state = LocalState()) {
        local_state->SetBoolean(kWarnBeforeQuittingPref, false);
      }
    }
    // Once this task is over: the dialog closes first.
    g_open = nullptr;
    base::SingleThreadTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE, base::BindOnce(&chrome::AttemptUserExit));
  }
};

}  // namespace

void QuitAskingFirst(BrowserWindowInterface* browser) {
  PrefService* local_state = LocalState();
  const bool warn = local_state && local_state->GetBoolean(kWarnBeforeQuittingPref);
  switch (QuitActionFor(warn, g_open != nullptr)) {
    case QuitAction::kQuit:
      chrome::AttemptUserExit();
      return;
    case QuitAction::kAsk:
      if (!browser) {
        chrome::AttemptUserExit();
        return;
      }
      BrowserModalDialog::Show(std::make_unique<QuitDialog>(), browser);
      return;
    case QuitAction::kNothing:
      return;
  }
}

bool IsQuitQuestionOpenForTesting() {
  return g_open != nullptr;
}

bool AnswerQuitQuestionForTesting(QuitAnswer answer) {
  if (!g_open) {
    return false;
  }
  g_open->Answer(answer);
  return true;
}

namespace {

constexpr char kQuitDemo[] = "quit-warning";

void CheckCancelled(std::string detail) {
  const bool closed = !IsQuitQuestionOpenForTesting();
  const bool running = !browser_shutdown::IsTryingToQuit();
  detail += std::string(" cancel_closes=") + (closed ? "1" : "0") +
            " still_running=" + (running ? "1" : "0");
  ReportDemo(kQuitDemo, closed && running, detail);
}

}  // namespace

void RunQuitWarningDemo(BrowserWindowInterface* browser) {
  PrefService* local_state = LocalState();
  if (!local_state) {
    ReportDemo(kQuitDemo, false, "no Local State");
    return;
  }
  const bool on_by_default = local_state->GetBoolean(kWarnBeforeQuittingPref);
  local_state->SetBoolean(kWarnBeforeQuittingPref, true);
  chrome::ExecuteCommand(browser, IDC_EXIT);
  const bool asks = IsQuitQuestionOpenForTesting();
  // The key again while it asks: still the one question, and no quit.
  chrome::ExecuteCommand(browser, IDC_EXIT);
  const bool one = IsQuitQuestionOpenForTesting() && !browser_shutdown::IsTryingToQuit();
  const bool cancelled = AnswerQuitQuestionForTesting(QuitAnswer::kCancel);
  std::string detail = std::string("on_by_default=") + (on_by_default ? "1" : "0") +
                       " asks=" + (asks ? "1" : "0") + " again_one=" + (one ? "1" : "0");
  if (!on_by_default || !asks || !one || !cancelled) {
    ReportDemo(kQuitDemo, false, detail);
    return;
  }
  PostDemoTask(base::BindOnce(&CheckCancelled, detail), base::Milliseconds(300));
}

}  // namespace lb
