// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/views/sync/sync_dialog.h"

#include <algorithm>
#include <array>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include "base/containers/flat_set.h"
#include "base/functional/bind.h"
#include "base/functional/callback_helpers.h"
#include "base/i18n/time_formatting.h"
#include "base/location.h"
#include "base/logging.h"
#include "base/memory/raw_ptr.h"
#include "base/memory/weak_ptr.h"
#include "base/strings/strcat.h"
#include "base/strings/string_util.h"
#include "base/strings/string_number_conversions.h"
#include "base/strings/utf_string_conversions.h"
#include "base/command_line.h"
#include "base/task/sequenced_task_runner.h"
#include "base/time/time.h"
#include "base/timer/timer.h"
#include "chrome/browser/bookmarks/bookmark_model_factory.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "components/bookmarks/browser/bookmark_model.h"
#include "components/vector_icons/vector_icons.h"
#include "lb/browser/demo/demo_report.h"
#include "lb/browser/demo/demo_unlock.h"
#include "lb/browser/sync/device_name.h"
#include "lb/browser/sync/device_platform.h"
#include "lb/browser/sync/sync_demo.h"
#include "lb/browser/sync/sync_dialog_rules.h"
#include "lb/browser/sync/sync_news.h"
#include "lb/browser/sync/sync_service.h"
#include "lb/browser/ui/views/browser_modal_dialog.h"
#include "lb/browser/ui/views/copy_icon.h"
#include "lb/browser/ui/views/sync/sync_notice_dialog.h"
#include "lb/browser/unlock/device_unlock.h"
#include "lb/browser/unlock/system_unlock.h"
#include "ui/base/clipboard/clipboard.h"
#include "ui/base/clipboard/scoped_clipboard_writer.h"
#include "ui/base/mojom/dialog_button.mojom.h"
#include "ui/base/l10n/time_format.h"
#include "ui/base/models/image_model.h"
#include "ui/color/color_id.h"
#include "ui/base/ui_base_types.h"
#include "ui/base/mojom/ui_base_types.mojom-shared.h"
#include "ui/gfx/geometry/insets.h"
#include "ui/views/controls/button/checkbox.h"
#include "ui/views/controls/button/image_button.h"
#include "ui/views/controls/button/image_button_factory.h"
#include "ui/views/controls/button/md_text_button.h"
#include "ui/views/controls/button/radio_button.h"
#include "ui/views/controls/tabbed_pane/tabbed_pane.h"
#include "ui/views/controls/tabbed_pane/tabbed_pane_listener.h"
#include "ui/views/background.h"
#include "ui/views/border.h"
#include "ui/views/controls/image_view.h"
#include "ui/views/controls/label.h"
#include "ui/views/controls/link.h"
#include "ui/views/controls/progress_bar.h"
#include "ui/views/controls/separator.h"
#include "ui/views/controls/throbber.h"
#include "ui/views/controls/textarea/textarea.h"
#include "ui/views/controls/textfield/textfield.h"
#include "ui/views/layout/box_layout.h"
#include "ui/views/accessibility/view_accessibility.h"
#include "ui/views/style/typography.h"
#include "ui/views/view_class_properties.h"
#include "ui/views/view_utils.h"
#include "ui/views/widget/widget.h"

namespace lb {
namespace {

// UI strings (docs/ux.md section 15).
constexpr char16_t kTitle[] = u"Sync";
constexpr char16_t kOffIntro[] =
    u"Sync keeps your bookmarks, spaces and settings the same on all your devices. Where should "
    u"your devices meet?";
constexpr char16_t kServers[] = u"Little Browser's servers";
constexpr char16_t kServersDetail[] = u"End-to-end encrypted: we can't read it. Nothing to set up.";
constexpr char16_t kTurnOn[] = u"Turn on sync";
constexpr char16_t kLoading[] = u"Loading…";
constexpr char16_t kRoute[] = u"End-to-end encrypted, through Little Browser's servers";
// The status card (lb-core's sync::status).
constexpr char16_t kUpToDate[] = u"Up to date";
constexpr char16_t kSyncing[] = u"Syncing…";
constexpr char16_t kUnreachableHeadline[] = u"Can't reach Little Browser's servers";
constexpr char16_t kFullHeadline[] = u"Out of room on Little Browser's servers";
constexpr char16_t kConnecting[] = u"Checking for changes";
constexpr char16_t kReceiving[] = u"Getting changes from your other devices";
constexpr char16_t kSending[] = u"Sending this device's changes";
constexpr char16_t kFinishing[] = u"Finishing";
constexpr char16_t kOf[] = u" of ";
constexpr char16_t kFirstSync[] = u"You can keep browsing; it carries on in the background.";
constexpr char16_t kUnreachable[] =
    u"Little Browser's servers can't be reached right now. Your data stays on this device and "
    u"syncs once they can be reached again.";
constexpr char16_t kFull[] =
    u"Your synced data has run out of room on Little Browser's servers. Changes made here stay on "
    u"this device and sync once there's room again.";
constexpr char16_t kDevices[] = u"Devices";
constexpr char16_t kThisDevice[] = u" (this device)";
constexpr char16_t kNeverSynced[] = u"Not synced yet";
constexpr char16_t kLastSynced[] = u"Last synced ";
constexpr char16_t kInactive[] = u"Hasn't synced for 90 days; it catches up when it's back.";
constexpr char16_t kWrongClock[] = u"Its clock is wrong.";
constexpr char16_t kSyncedJustNow[] = u"Last synced just now";
constexpr char16_t kWhatSyncs[] = u"What syncs";
constexpr char16_t kWhatSyncsNote[] =
    u"Profiles always sync. What you turn off stays as it is, here and on your other devices.";
constexpr char16_t kRemove[] = u"Remove";
constexpr char16_t kAddDevice[] = u"Add a device";
constexpr char16_t kRename[] = u"Rename";
constexpr char16_t kRenameAsk[] =
    u"Name this device, such as \"My work laptop\". Every device in the group shows the name.";
constexpr char16_t kDeviceName[] = u"Device name";
constexpr char16_t kSave[] = u"Save";
constexpr char16_t kTurnOff[] = u"Turn off sync on this device";
constexpr char16_t kCancel[] = u"Cancel";
constexpr char16_t kAddType[] =
    u"On the device to add, open Settings → Sync, choose Join with another device and type this "
    u"code:";
constexpr char16_t kAddOnce[] = u"The code works once, for 10 minutes.";
constexpr char16_t kMakingCode[] = u"Making a code to type…";
constexpr char16_t kCopyCode[] = u"Copy code";
constexpr char16_t kCopied[] = u"Copied";
constexpr char16_t kAddAskPrefix[] = u"Add ";
constexpr char16_t kAddAskSuffix[] = u" to sync?";
constexpr char16_t kAdd[] = u"Add";
constexpr char16_t kAdding[] = u"Adding…";
constexpr char16_t kJoinAsk[] = u"Already syncing on another device?";
constexpr char16_t kJoin[] = u"Join with another device";
constexpr char16_t kJoinExpired[] =
    u"The code stopped working before this device was added: it ran out, or the other device "
    u"said no. Try again with a new code.";
constexpr char16_t kJoinUnreachable[] =
    u"Little Browser's servers can't be reached right now. Try again in a moment.";
constexpr char16_t kJoinRefused[] = u"Joining didn't work. Show a new code to try again.";
constexpr char16_t kShowNewCode[] = u"Show a new code";
constexpr char16_t kAddWrongCode[] =
    u"The code was typed wrong on the other device, so it stopped working. Show a new one to try "
    u"again.";
constexpr char16_t kAddExpired[] =
    u"The code stopped working before a device used it. Show a new one to try again.";
constexpr char16_t kAddOutdated[] =
    u"The other device has an older Little Browser, which can't sync with your devices. Update it "
    u"there, then show a new code to try again.";
constexpr char16_t kAddFailed[] = u"Adding didn't work. Show a new code to try again.";
constexpr char16_t kJoinType[] =
    u"On the device that syncs, open Settings → Sync and choose Add a device. Type the code it "
    u"shows:";
constexpr char16_t kCodeName[] = u"Code";
constexpr char16_t kCodePlaceholder[] = u"1234 5678";
constexpr char16_t kJoinButton[] = u"Join";
constexpr char16_t kOwnCopyAsk[] = u"What happens to what's on this device?";
constexpr char16_t kKeepOwn[] = u"Keep it and add it to the group";
constexpr char16_t kKeepOwnDetail[] =
    u"Spaces and profiles with the same name become one; bookmarks and tabs are added.";
constexpr char16_t kReplaceOwn[] = u"Replace it with the group's";
constexpr char16_t kReplaceOwnDetail[] =
    u"This device ends up with what the group has. A profile the group doesn't have stays, with "
    u"everything in it.";
constexpr char16_t kReplaceSure[] =
    u"Delete this device's bookmarks, spaces and tabs that the group doesn't have? This can't "
    u"be undone.";
constexpr char16_t kReplace[] = u"Replace";
constexpr char16_t kBack[] = u"Back";
constexpr char16_t kJoinOther[] = u"Join another group";
constexpr char16_t kJoinOtherAsk[] =
    u"Leave the devices this one syncs with and join another group? Everything stays on this "
    u"device. If it is the group's last device, the group's files are deleted from our servers.";
constexpr char16_t kLeaveAndJoin[] = u"Leave and join";
constexpr char16_t kLeaving[] = u"Leaving…";
constexpr char16_t kJoining[] = u"Joining… On your other device, choose Add to let this one in.";
constexpr char16_t kJoinWrongCode[] =
    u"That code didn't work. Check it on the other device, or show a new one there, and try "
    u"again.";
constexpr char16_t kRemoved[] =
    u"This device was removed from sync. It keeps what it synced and gets nothing new.";
constexpr char16_t kGroupGone[] =
    u"This device hadn't synced for over a year, and its sync group is gone. It keeps what it "
    u"synced. Turn sync on to start again, then add your other devices.";
constexpr char16_t kDone[] = u"Done";
constexpr char16_t kPhraseHeading[] = u"Recovery phrase";
constexpr char16_t kPhraseNoneHeadline[] = u"No recovery phrase yet";
constexpr char16_t kPhraseNone[] =
    u"Without one, losing all your devices means losing what you synced. Making one takes a "
    u"minute: you write down 24 words.";
constexpr char16_t kPhraseSetHeadline[] = u"You have a recovery phrase";
constexpr char16_t kPhraseSet[] =
    u"If you lose all your devices, it gets back what you synced on a new one.";
constexpr char16_t kTurnOffDetail[] = u"Everything stays on this device; it stops syncing.";
constexpr char16_t kJoinOtherDetail[] =
    u"Leave the devices this one syncs with, then join others with their code.";
constexpr char16_t kPhraseMake[] = u"Make a recovery phrase";
constexpr char16_t kPhraseNew[] = u"Make a new phrase";
constexpr char16_t kPhraseRemove[] = u"Remove the phrase";
constexpr char16_t kPhraseOffer[] =
    u"Sync is on. Make a recovery phrase now? Without one, losing all your devices means losing "
    u"what you synced. You can make one later in Settings → Sync.";
constexpr char16_t kPhraseNewAsk[] =
    u"Make a new recovery phrase? The one you have stops working.";
constexpr char16_t kPhraseRemoveAsk[] =
    u"Remove the recovery phrase? It stops working, and losing all your devices would mean "
    u"losing what you synced.";
constexpr char16_t kPhraseWrite[] =
    u"Write these 24 words down, in order, and keep them somewhere safe. If you lose all your "
    u"devices, they get back what you synced on a new one. Anyone who has them can read it, so "
    u"don't share them or keep them on this computer.";
constexpr char16_t kPhraseReady[] = u"Your recovery phrase is ready.";
constexpr char16_t kPhraseReadyDetail[] =
    u"Its words haven't been shown yet. Write them down now: they are shown once.";
constexpr char16_t kPhraseShow[] = u"Show the words";
constexpr char16_t kPhraseWritten[] = u"I wrote them down";
constexpr char16_t kPhraseFailed[] =
    u"No recovery phrase was made. Little Browser's servers may be out of reach: try again in a "
    u"moment.";
constexpr char16_t kRestoreAsk[] = u"Lost all your devices?";
constexpr char16_t kRestore[] = u"Use a recovery phrase";
constexpr char16_t kRestoreIntro[] =
    u"Type your 24-word recovery phrase. The first four letters of each word are enough.";
constexpr char16_t kRestoreName[] = u"Recovery phrase";
constexpr char16_t kRestoreButton[] = u"Restore";
constexpr char16_t kRestoring[] = u"Restoring…";
constexpr char16_t kRestoreNotAPhrase[] =
    u"Those words aren't a recovery phrase. Check each word and its place, and try again.";
constexpr char16_t kRestoreRefused[] =
    u"That phrase doesn't open anything on Little Browser's servers. It may have been replaced by "
    u"a newer one or removed, or a device was removed from sync since.";

// Each switch's name (docs/ux.md section 15), in SyncData's order.
// Each kind's switch, by its value.
constexpr std::array<const char16_t*, 7> kDataNames = {
    u"Bookmarks", u"Spaces and pinned tabs", u"Open tabs and groups", u"Settings",
    u"Addresses", u"History (the last 30 days)",     u"Extensions"};
static_assert(kDataNames.size() == kSyncData.size());

constexpr int kWidth = 440;
// The place of the Devices tab.
constexpr size_t kDevicesTab = 1;
// The Sync tab's cards: their corners, and their icons.
constexpr int kCardRadius = 10;
constexpr int kCardIconSize = 20;
// The phrase's words, in columns of 8.
constexpr size_t kPhraseColumn = 8;

class SyncDialog;
SyncDialog* g_open_dialog = nullptr;

class SyncDialog : public BrowserModalDialog,
                   public SyncObserver,
                   public views::TabbedPaneListener {
 public:
  // `devices_note`: opens at Devices, saying it (after a notice removed the phrase or a device);
  // "" opens there with nothing said.
  explicit SyncDialog(std::optional<std::u16string> devices_note = std::nullopt) {
    g_open_dialog = this;
    if (devices_note) {
      ShowDevicesTab(*devices_note);
    }
    SetTitle(kTitle);
    SetModalType(ui::mojom::ModalType::kWindow);
    set_margins(gfx::Insets::TLBR(8, 20, 16, 20));
    set_fixed_width(kWidth);
    SetButtons(static_cast<int>(ui::mojom::DialogButton::kOk));
    SetButtonLabel(ui::mojom::DialogButton::kOk, kDone);
    auto body = std::make_unique<views::View>();
    body->SetLayoutManager(std::make_unique<views::BoxLayout>(
        views::BoxLayout::Orientation::kVertical, gfx::Insets(), 8));
    body_ = SetContentsView(std::move(body));
    SyncService::Get().AddObserver(this);
    observing_ = true;
    // Opening it is a moment to look: its list then has the devices that joined since the last
    // check.
    SyncService::Get().CheckNow();
    Show();
  }

  ~SyncDialog() override {
    StopObserving();
    if (adding_) {
      SyncService::Get().CancelAddingDevice();
    }
    if (joining_) {
      SyncService::Get().CancelJoin();
    }
    if (g_open_dialog == this) {
      g_open_dialog = nullptr;
      SyncDialogClosed();
    }
  }

  void ShowDevicesTab(const std::u16string& note) {
    tab_index_ = kDevicesTab;
    devices_note_ = note;
  }
  // It was open already: the page is drawn again there, unless it is in the middle of something.
  void GoToDevicesTab(const std::u16string& note) {
    ShowDevicesTab(note);
    OnSyncStateChanged();
  }

  // Presses "Add a device": 8 digits to type on the new device. With `demo`, the sync-offer demo:
  // it logs the digits, says yes to the device that types them and logs whether it was added.
  void AddDevice(bool demo = false) {
    if (adding_) {
      SyncService::Get().CancelAddingDevice();
    }
    adding_ = true;
    devices_note_.clear();
    demo_offer_ = demo;
    if (demo) {
      SyncService::Get().Devices(base::BindOnce(
          [](base::WeakPtr<SyncDialog> self, std::vector<SyncDeviceInfo> devices) {
            if (self) {
              self->demo_devices_before_ = devices.size();
            }
          },
          weak_.GetWeakPtr()));
    }
    digits_.clear();
    Clear();
    AddText(kMakingCode);
    // Closing ends adding, so the way out says so: Cancel, not Done.
    AddOnly(kCancel, base::BindRepeating(&SyncDialog::EndAdding, base::Unretained(this)),
            /*prominent=*/false);
    Relayout();
    SyncService::Get().StartAddingDevice(
        base::BindRepeating(&SyncDialog::OnDigits, weak_.GetWeakPtr()),
        base::BindOnce(&SyncDialog::AskToAdd, weak_.GetWeakPtr()),
        base::BindOnce(&SyncDialog::AddingDone, weak_.GetWeakPtr()));
  }


  // Joins with the code a computer of the group shows, as typed (the sync-type demo, and the
  // Join button next to the field), once the device was unlocked for it: until then, and without
  // it, the field stays.
  void JoinWithCode(std::string digits) {
    AskUnlock(UnlockReason::kJoinGroup,
              base::BindOnce(
                  [](SyncDialog* self, std::string digits, std::optional<UnlockProof> proof) {
                    if (proof) {
                      self->JoinUnlocked(*std::move(proof), std::move(digits));
                    }
                  },
                  base::Unretained(this), std::move(digits)));
  }

  void JoinUnlocked(UnlockProof proof, std::string digits) {
    if (joining_) {
      SyncService::Get().CancelJoin();
    }
    joining_ = true;
    Clear();
    AddText(kJoining);
    // Closing ends joining, so the way out says so: Cancel, not Done.
    AddOnly(kCancel, base::BindRepeating(&SyncDialog::EndJoining, base::Unretained(this)),
            /*prominent=*/false);
    Relayout();
    SyncService::Get().SetReplaceOnJoin(replace_own_);
    SyncService::Get().JoinWithCode(std::move(proof), digits, DeviceName(),
                                    base::BindOnce(&SyncDialog::JoinDone, weak_.GetWeakPtr()));
  }

  // Make a recovery phrase, offered or not. Not unlocked, nothing is made and the page is as it was.
  void PressMakePhrase() {
    AskUnlock(UnlockReason::kMakePhrase,
              base::BindOnce(
                  [](SyncDialog* self, std::optional<UnlockProof> proof) {
                    if (proof) {
                      self->MakePhrase(*std::move(proof), base::DoNothing());
                    } else {
                      self->EndAsk();
                    }
                  },
                  base::Unretained(this)));
  }

  // Makes a recovery phrase, once the device was unlocked for it: `on_words` also gets the words.
  void MakePhrase(UnlockProof proof,
                  base::OnceCallback<void(std::vector<std::string>)> on_words) {
    asking_ = true;
    offer_phrase_ = false;
    Clear();
    AddText(kLoading);
    // A moment, with nothing to press: Done would close the dialog before the words show.
    own_way_out_ = true;
    Relayout();
    SyncService::Get().MakeRecoveryPhrase(
        std::move(proof),
        base::BindOnce(&SyncDialog::ShowPhrase, weak_.GetWeakPtr(), std::move(on_words)));
  }

  // Asks for the device's unlock over the page, which stays as it is meanwhile. `done` runs unless
  // the page moved on: what it was asked for is gone then, and so is the question. Pressed again
  // while the question is up, it stays that one.
  void AskUnlock(UnlockReason reason, DeviceUnlock::Done done) {
    if (unlock_asked_) {
      return;
    }
    unlock_asked_ = true;
    AskForUnlock(reason, base::BindOnce(
                             [](base::WeakPtr<SyncDialog> self, DeviceUnlock::Done done,
                                std::optional<UnlockProof> proof) {
                               if (self) {
                                 self->unlock_asked_ = false;
                                 std::move(done).Run(std::move(proof));
                               }
                             },
                             unlock_weak_.GetWeakPtr(), std::move(done)));
  }

  void EndUnlockQuestion() {
    unlock_weak_.InvalidateWeakPtrs();
    if (unlock_asked_) {
      unlock_asked_ = false;
      CancelUnlockQuestion();
    }
  }

  // Restores with the phrase as typed (the sync-restore demo, and the Restore button), once the
  // device was unlocked for it, as for a code.
  void Restore(std::string words) {
    AskUnlock(UnlockReason::kJoinGroup,
              base::BindOnce(
                  [](SyncDialog* self, std::string words, std::optional<UnlockProof> proof) {
                    if (proof) {
                      self->RestoreUnlocked(*std::move(proof), std::move(words));
                    }
                  },
                  base::Unretained(this), std::move(words)));
  }

  void RestoreUnlocked(UnlockProof proof, std::string words) {
    if (joining_) {
      SyncService::Get().CancelJoin();
    }
    joining_ = true;
    Clear();
    AddText(kRestoring);
    AddOnly(kCancel, base::BindRepeating(&SyncDialog::EndJoining, base::Unretained(this)),
            /*prominent=*/false);
    Relayout();
    SyncService::Get().RestoreWithPhrase(
        std::move(proof), words, DeviceName(), base::BindOnce(&SyncDialog::RestoreDone, weak_.GetWeakPtr()));
  }

  // Clicks `data`'s switch (the sync-data demo): false when the dialog doesn't show it.
  bool PressData(SyncData data) {
    views::Checkbox* box = data_boxes_[static_cast<size_t>(data)];
    if (!box) {
      return false;
    }
    box->SetChecked(!box->GetChecked());
    OnDataPressed(data);
    return true;
  }

  // Presses "Join with another device" (and the sync-join demo): a device with its own data first
  // says what happens to it (AskOwnCopy), then a field for the code a device of the group shows.
  void Join() {
    replace_own_ = false;
    if (SyncService::Get().AsksAboutOwnData()) {
      AskOwnCopy();
      return;
    }
    ShowJoinField();
  }

  // Keep this device's data and add it to the group's, or replace it with the group's.
  void AskOwnCopy() {
    asking_ = true;
    Clear();
    AddText(kOwnCopyAsk);
    AddButton(kKeepOwn, base::BindRepeating(&SyncDialog::ChooseOwnCopy, base::Unretained(this),
                                            false));
    AddText(kKeepOwnDetail)->SetProperty(views::kMarginsKey, gfx::Insets::TLBR(0, 16, 0, 0));
    AddButton(kReplaceOwn,
              base::BindRepeating(&SyncDialog::AskReplaceSure, base::Unretained(this)));
    AddText(kReplaceOwnDetail)->SetProperty(views::kMarginsKey, gfx::Insets::TLBR(0, 16, 0, 0));
    AddOnly(kCancel, base::BindRepeating(&SyncDialog::EndAsk, base::Unretained(this)),
            /*prominent=*/false);
    Relayout();
  }

  void AskReplaceSure() {
    Clear();
    AddText(kReplaceSure);
    AddChoice(kReplace,
              base::BindRepeating(&SyncDialog::ChooseOwnCopy, base::Unretained(this), true),
              kBack, base::BindRepeating(&SyncDialog::AskOwnCopy, base::Unretained(this)));
    Relayout();
  }

  void ChooseOwnCopy(bool replace) {
    asking_ = false;
    replace_own_ = replace;
    ShowJoinField();
  }

  // The field for the code; the choice of what happens to this device's data stays as made.
  void ShowJoinField() {
    Clear();
    AddText(kJoinType);
    auto* field = body_->AddChildView(std::make_unique<views::Textfield>());
    field->SetPlaceholderText(kCodePlaceholder);
    field->GetViewAccessibility().SetName(std::u16string(kCodeName));
    code_field_ = field;
    AddChoice(kJoinButton,
              base::BindRepeating(&SyncDialog::PressJoinWithCode, base::Unretained(this)),
              kCancel, base::BindRepeating(&SyncDialog::Show, base::Unretained(this)));
    Relayout();
    field->RequestFocus();
  }

  // Whether the dialog shows a code field (the sync-join demo's check).
  bool ShowsCodeFieldForDemo() const { return code_field_ != nullptr; }

  // Clicks the button reading `text` on the page shown, as the mouse does (the sync-join demo):
  // false when the page has none.
  bool ClickButtonForDemo(std::u16string_view text) {
    if (views::Widget* widget = GetWidget()) {
      widget->LayoutRootViewIfNecessary();
    }
    for (views::MdTextButton* button : FindViewsForDemo<views::MdTextButton>(body_)) {
      if (button->GetText() == text) {
        ClickViewForDemo(button);
        return true;
      }
    }
    return false;
  }

  // Asks whether to remove device `id` (the sync-remove demo).
  void AskRemoveForDemo(const std::string& id, const std::u16string& name) { AskRemove(id, name); }

  // Which lines the status card drew (the sync-turn-on demo).
  const base::flat_set<SyncStatusCard::Line>& LinesDrawnForDemo() const {
    return lines_drawn_for_demo_;
  }

  // Presses "Turn on sync" (the sync-turn-on demo).
  void TurnOnForDemo() { TurnOn(); }
  // The sync-turn-on demo: renames device `id` through the Rename field and Save.
  // The sync-turn-on demo: the page's tabs, by index.
  void SelectTabForDemo(size_t index) { TabSelectedAt(static_cast<int>(index)); }
  size_t SelectedTabForDemo() const {
    for (const views::View* child : body_->children()) {
      if (const auto* tabs = views::AsViewClass<views::TabbedPane>(child)) {
        return tabs->GetSelectedTabIndex();
      }
    }
    return static_cast<size_t>(-1);  // no tabs: sync isn't on
  }

  // Whether the dialog's own Done shows, under the page.
  bool rename_had_done() const { return rename_had_done_; }

  // Opens Join another group's question and says whether its answers are one row, Cancel then
  // Leave and join, prominent, with no Done under them; then goes back to the page.
  bool JoinOtherAnswersForDemo() {
    AskJoinOther();
    const views::MdTextButton* cancel = nullptr;
    const views::MdTextButton* leave = nullptr;
    FindButtonsForDemo(body_, cancel, leave);
    const bool ok = cancel && leave && cancel->parent() == leave->parent() &&
                    cancel->x() < leave->x() &&
                    leave->GetStyle() == ui::ButtonStyle::kProminent &&
                    cancel->GetStyle() != ui::ButtonStyle::kProminent && !DoneShownForDemo();
    EndAsk();
    return ok;
  }

  static void FindButtonsForDemo(const views::View* view,
                                 const views::MdTextButton*& cancel,
                                 const views::MdTextButton*& leave) {
    for (const views::View* child : view->children()) {
      if (const auto* button = views::AsViewClass<views::MdTextButton>(child)) {
        if (button->GetText() == kCancel) {
          cancel = button;
        } else if (button->GetText() == kLeaveAndJoin) {
          leave = button;
        }
      } else {
        FindButtonsForDemo(child, cancel, leave);
      }
    }
  }
  bool rename_save_primary() const { return rename_save_primary_; }
  bool DoneShownForDemo() const {
    return buttons() & static_cast<int>(ui::mojom::DialogButton::kOk);
  }

  void RenameForDemo(const std::string& id, const std::u16string& name) {
    AskRename(id, u"");
    rename_had_done_ = DoneShownForDemo();
    rename_save_primary_ = rename_save_ && rename_cancel_ &&
                           rename_save_->GetStyle() == ui::ButtonStyle::kProminent &&
                           rename_cancel_->GetStyle() != ui::ButtonStyle::kProminent &&
                           rename_save_->parent() == rename_cancel_->parent() &&
                           rename_cancel_->x() < rename_save_->x();
    name_field_->SetText(name);
    SaveName(id);
  }
  // The sync-type demo's answer to AskOwnCopy (--lb-sync-own-copy): keep, or replace and confirm.
  void ChooseOwnCopyForDemo(bool replace) {
    if (replace) {
      AskReplaceSure();
    }
    ChooseOwnCopy(replace);
  }

  // The sync-type and sync-restore demos: `ended` runs once joining or restoring ends, however.
  void OnJoinEndedForDemo(base::OnceCallback<void(SyncJoinResult)> ended) {
    join_ended_for_demo_ = std::move(ended);
  }
  // The sync-turn-on demo: the page saying why adding didn't work, as when the code ran out;
  // Cancel under it; and Leave and join, pressed under Join another group's question.
  void ShowAddingFailedForDemo() { AddingDone(SyncJoinResult::kExpired); }
  void EndResultForDemo() { EndResult(); }
  void LeaveAndJoinForDemo() {
    AskJoinOther();
    LeaveAndJoin();
  }

  // The dialog's words as shown, labels and buttons, one a line (the demos' checks).
  std::u16string TextForDemo() const {
    std::u16string text;
    AppendTextForDemo(body_, text);
    return text;
  }

  // Every label's and button's text under `view`, in order, each on its own line.
  static void AppendTextForDemo(const views::View* view, std::u16string& text) {
    for (const views::View* child : view->children()) {
      if (const auto* label = views::AsViewClass<views::Label>(child)) {
        base::StrAppend(&text, {label->GetText(), u"\n"});
      } else if (const auto* button = views::AsViewClass<views::LabelButton>(child)) {
        base::StrAppend(&text, {button->GetText(), u"\n"});
      } else {
        AppendTextForDemo(child, text);
      }
    }
  }

 private:
  // BrowserModalDialog: its views are gone with the widget, so nothing draws into them until it is
  // deleted.
  void OnClosed() override { StopObserving(); }

  void StopObserving() {
    if (observing_) {
      SyncService::Get().RemoveObserver(this);
      observing_ = false;
    }
    weak_.InvalidateWeakPtrs();
    EndUnlockQuestion();
  }

  // SyncObserver:
  // A step of a check: the status card says how far it has got.
  void OnSyncProgress() override { DrawStatus(); }

  void OnSyncStateChanged() override {
    const SyncState state = SyncService::Get().state();
    switch (OnSyncDialogChange(DialogState(),
                               state == SyncState::kOff || SyncStopped(state))) {
      case SyncDialogOnChange::kStay:
        return;
      case SyncDialogOnChange::kRedraw:
        Show();
        return;
      case SyncDialogOnChange::kJoin:
        // Join another group: once this device has left its group, it joins the other.
        leaving_ = false;
        asking_ = false;
        Join();
        return;
    }
  }

  // What the dialog shows, for OnSyncDialogChange.
  SyncDialogState DialogState() const {
    return {.adding = adding_,
            .joining = joining_,
            .asking = asking_ || unlock_asked_,
            .showing_result = showing_result_,
            .leaving = leaving_};
  }

  void AskJoinOther() {
    asking_ = true;
    Clear();
    AddText(kJoinOtherAsk);
    AddChoice(kLeaveAndJoin, base::BindRepeating(&SyncDialog::LeaveAndJoin, base::Unretained(this)),
              kCancel, base::BindRepeating(&SyncDialog::EndAsk, base::Unretained(this)));
    Relayout();
  }

  void LeaveAndJoin() {
    leaving_ = true;
    Clear();
    AddText(kLeaving);
    // A moment, with nothing to press: Done would close the dialog once leaving had started, and
    // nothing would join.
    own_way_out_ = true;
    Relayout();
    SyncService::Get().TurnOff();
  }

  void Show() {
    switch (SyncService::Get().state()) {
      case SyncState::kOff:
        ShowOff();
        return;
      case SyncState::kLoading:
        Clear();
        AddText(kLoading);
        Relayout();
        return;
      case SyncState::kRemoved:
        ShowStopped(kRemoved);
        return;
      case SyncState::kGroupGone:
        ShowStopped(kGroupGone);
        return;
      case SyncState::kOn:
        SyncService::Get().Devices(base::BindOnce(&SyncDialog::OnDevices, weak_.GetWeakPtr()));
        return;
    }
  }

  void ShowOff() {
    Clear();
    AddText(kOffIntro);
    // Neither route is chosen for the user (docs/ux.md section 15).
    auto* servers = body_->AddChildView(std::make_unique<views::RadioButton>(kServers, 1));
    AddText(kServersDetail)->SetProperty(views::kMarginsKey, gfx::Insets::TLBR(0, 32, 0, 0));
    auto* turn_on =
        AddButton(kTurnOn, base::BindRepeating(&SyncDialog::TurnOn, base::Unretained(this)));
    turn_on->SetEnabled(false);
    servers->SetCallback(base::BindRepeating(
        [](views::MdTextButton* button) { button->SetEnabled(true); }, turn_on));
    AddText(kJoinAsk)->SetProperty(views::kMarginsKey, gfx::Insets::TLBR(10, 0, 0, 0));
    AddButton(kJoin, base::BindRepeating(&SyncDialog::Join, base::Unretained(this)));
    AddText(kRestoreAsk)->SetProperty(views::kMarginsKey, gfx::Insets::TLBR(10, 0, 0, 0));
    AddButton(kRestore, base::BindRepeating(&SyncDialog::AskPhrase, base::Unretained(this),
                                            std::u16string()));
    Relayout();
  }

  // The field for the recovery phrase, under `why` the last try didn't work, if it didn't.
  void AskPhrase(std::u16string why) {
    Clear();
    if (!why.empty()) {
      AddText(why);
      showing_result_ = true;
    }
    AddText(kRestoreIntro);
    auto* field = body_->AddChildView(std::make_unique<views::Textarea>());
    field->GetViewAccessibility().SetName(std::u16string(kRestoreName));
    field->SetPreferredSize(gfx::Size(kWidth - 40, 96));
    phrase_field_ = field;
    AddChoice(kRestoreButton, base::BindRepeating(&SyncDialog::PressRestore,
                                                  base::Unretained(this)),
              kCancel, base::BindRepeating(&SyncDialog::EndResult, base::Unretained(this)));
    Relayout();
    field->RequestFocus();
  }

  void PressRestore() {
    if (phrase_field_) {
      Restore(base::UTF16ToUTF8(phrase_field_->GetText()));
    }
  }

  void RestoreDone(SyncJoinResult result) {
    joining_ = false;
    if (join_ended_for_demo_) {
      std::move(join_ended_for_demo_).Run(result);
    }
    switch (result) {
      case SyncJoinResult::kJoined:
        Show();
        return;
      case SyncJoinResult::kNotACode:
      case SyncJoinResult::kWrongCode:
        AskPhrase(kRestoreNotAPhrase);
        return;
      case SyncJoinResult::kUnreachable:
        AskPhrase(kJoinUnreachable);
        return;
      default:
        AskPhrase(kRestoreRefused);
        return;
    }
  }

  // The words of a phrase made while no page showed it: none, and the page again, when the phrase
  // has ended meanwhile.
  void PressShowPhrase() {
    AskUnlock(UnlockReason::kShowPhrase,
              base::BindOnce(
                  [](SyncDialog* self, std::optional<UnlockProof> proof) {
                    if (!proof) {
                      self->EndAsk();
                      return;
                    }
                    self->asking_ = true;
                    SyncService::Get().PendingRecoveryPhrase(
                        *std::move(proof),
                        base::BindOnce(&SyncDialog::ShowPendingPhrase, self->weak_.GetWeakPtr()));
                  },
                  base::Unretained(this)));
  }

  void ShowPendingPhrase(std::vector<std::string> words) {
    if (words.empty()) {
      EndAsk();
    } else {
      ShowPhrase(base::DoNothing(), std::move(words));
    }
  }

  // The words to write down, or why there are none.
  void ShowPhrase(base::OnceCallback<void(std::vector<std::string>)> on_words,
                  std::vector<std::string> words) {
    Clear();
    if (words.empty()) {
      AddText(kPhraseFailed);
      AddOnly(kDone, base::BindRepeating(&SyncDialog::EndAsk, base::Unretained(this)),
              /*prominent=*/true);
      Relayout();
      std::move(on_words).Run(std::move(words));
      return;
    }
    AddText(kPhraseWrite);
    // Shown: they are no longer kept for the next time the page opens.
    SyncService::Get().RecoveryPhraseShown();
    auto* columns = body_->AddChildView(std::make_unique<views::View>());
    columns->SetLayoutManager(std::make_unique<views::BoxLayout>(
        views::BoxLayout::Orientation::kHorizontal, gfx::Insets::TLBR(4, 0, 4, 0), 24));
    for (size_t start = 0; start < words.size(); start += kPhraseColumn) {
      std::u16string column;
      for (size_t i = start; i < std::min(words.size(), start + kPhraseColumn); ++i) {
        column += base::StrCat({base::NumberToString16(i + 1), u". ", base::UTF8ToUTF16(words[i]),
                                i + 1 < start + kPhraseColumn ? u"\n" : u""});
      }
      auto* label = columns->AddChildView(std::make_unique<views::Label>(column));
      label->SetMultiLine(true);
      label->SetHorizontalAlignment(gfx::ALIGN_LEFT);
      label->SetTextStyle(views::style::STYLE_BODY_2_MEDIUM);
    }
    AddOnly(kPhraseWritten, base::BindRepeating(&SyncDialog::EndAsk, base::Unretained(this)),
            /*prominent=*/true);
    Relayout();
    std::move(on_words).Run(std::move(words));
  }

  // Making a new phrase, or removing it, asks first.
  void AskPhraseChange(bool remove) {
    asking_ = true;
    Clear();
    AddText(remove ? kPhraseRemoveAsk : kPhraseNewAsk);
    if (remove) {
      AddChoice(kPhraseRemove,
                base::BindRepeating(&SyncDialog::RemovePhrase, base::Unretained(this)), kCancel,
                base::BindRepeating(&SyncDialog::EndAsk, base::Unretained(this)));
    } else {
      AddChoice(kPhraseNew,
                base::BindRepeating(&SyncDialog::PressMakePhrase, base::Unretained(this)),
                kCancel, base::BindRepeating(&SyncDialog::EndAsk, base::Unretained(this)));
    }
    Relayout();
  }

  void RemovePhrase() {
    SyncService::Get().RemoveRecoveryPhrase();
    EndAsk();
  }

  void PressJoinWithCode() {
    if (code_field_) {
      JoinWithCode(base::UTF16ToUTF8(code_field_->GetText()));
    }
  }

  void JoinDone(SyncJoinResult result) {
    joining_ = false;
    if (join_ended_for_demo_) {
      std::move(join_ended_for_demo_).Run(result);
    }
    const char16_t* why = nullptr;
    switch (result) {
      case SyncJoinResult::kJoined:
      case SyncJoinResult::kAdded:
        Show();
        return;
      case SyncJoinResult::kExpired:
        why = kJoinExpired;
        break;
      case SyncJoinResult::kUnreachable:
        why = kJoinUnreachable;
        break;
      case SyncJoinResult::kWrongCode:
      case SyncJoinResult::kNotACode:
        why = kJoinWrongCode;
        break;
      case SyncJoinResult::kRefused:
      case SyncJoinResult::kOutdated:
        why = kJoinRefused;
        break;
    }
    Clear();
    AddText(why);
    // It stays until answered: a check ending doesn't draw the page over it.
    showing_result_ = true;
    AddChoice(kJoin, base::BindRepeating(&SyncDialog::ShowJoinField, base::Unretained(this)),
              kCancel, base::BindRepeating(&SyncDialog::EndResult, base::Unretained(this)));
    Relayout();
  }

  void TurnOn() {
    offer_phrase_ = true;
    SyncService::Get().TurnOn(DeviceName());
  }

  void OnDevices(std::vector<SyncDeviceInfo> devices) {
    SyncService::Get().RecoveryPhrase(
        base::BindOnce(&SyncDialog::ShowOn, weak_.GetWeakPtr(), std::move(devices)));
  }

  // With sync on, the page has three tabs: Sync (how it syncs, the recovery phrase, Turn off
  // and Join another group), Devices (the devices and Add a device) and What syncs. The tab shown
  // stays when the page is drawn again (after every check).
  void ShowOn(std::vector<SyncDeviceInfo> devices, std::optional<SyncPhraseInfo> phrase) {
    // Drawn only over the page: what was asked for meanwhile stays (OnSyncDialogChange).
    if (OnSyncDialogChange(DialogState(), /*in_no_group=*/false) != SyncDialogOnChange::kRedraw) {
      return;
    }
    Clear();
    auto* tabs = body_->AddChildView(std::make_unique<views::TabbedPane>(
        views::TabbedPane::Orientation::kHorizontal,
        views::TabbedPane::TabStripStyle::kBorder));
    const auto tab = [tabs](const std::u16string& title) {
      auto panel = std::make_unique<views::View>();
      panel->SetLayoutManager(std::make_unique<views::BoxLayout>(
          views::BoxLayout::Orientation::kVertical, gfx::Insets::TLBR(12, 0, 0, 0), 8));
      return tabs->AddTab(title, std::move(panel));
    };
    into_ = tab(kTitle);
    ShowSyncTab(phrase);
    into_ = tab(kDevices);
    if (!devices_note_.empty()) {
      AddText(devices_note_);
    }
    for (const SyncDeviceInfo& d : devices) {
      AddDeviceRow(d);
    }
    AddButton(kAddDevice,
              base::BindRepeating(&SyncDialog::AddDevice, base::Unretained(this), false));
    into_ = tab(kWhatSyncs);
    for (SyncData data : kSyncData) {
      const size_t i = static_cast<size_t>(data);
      auto* box = into_->AddChildView(std::make_unique<views::Checkbox>(
          kDataNames[i], base::BindRepeating(&SyncDialog::OnDataPressed, base::Unretained(this),
                                             data)));
      box->SetChecked(SyncService::Get().Syncs(data));
      data_boxes_[i] = box;
    }
    AddText(kWhatSyncsNote);
    into_ = nullptr;
    tabs->SelectTabAt(std::min(tab_index_, tabs->GetTabCount() - 1), /*animate=*/false);
    tabs->SetListener(this);
    Relayout();
  }

  // views::TabbedPaneListener:
  void TabSelectedAt(int index) override {
    tab_index_ = static_cast<size_t>(index);
    Relayout();
  }

  // The Sync tab: the status card (what sync is doing, with its progress while a check runs),
  // the recovery phrase's card, then, apart under a line, the two ways out.
  void ShowSyncTab(const std::optional<SyncPhraseInfo>& phrase) {
    // Right after Turn on sync, the tab starts with the recovery phrase, offered: closing the
    // dialog then still leaves sync on and the page seen.
    const bool offer = offer_phrase_ && !phrase;
    if (offer) {
      AddPhraseCard(phrase, /*offer=*/true);
    }
    AddStatusCard();
    if (!offer) {
      AddSectionHeading(kPhraseHeading);
      AddPhraseCard(phrase, /*offer=*/false);
    }
    Into()->AddChildView(std::make_unique<views::Separator>())
        ->SetProperty(views::kMarginsKey, gfx::Insets::TLBR(4, 0, 4, 0));
    AddWayOut(kTurnOff, kTurnOffDetail, base::BindRepeating([] { SyncService::Get().TurnOff(); }));
    AddWayOut(kJoinOther, kJoinOtherDetail,
              base::BindRepeating(&SyncDialog::AskJoinOther, base::Unretained(this)));
  }

  // A card: a rounded, outlined box with `icon` (or room for one) on the left of a column, which
  // it answers.
  views::View* AddCard(std::unique_ptr<views::View> icon) {
    auto* card = Into()->AddChildView(std::make_unique<views::View>());
    auto* layout = card->SetLayoutManager(std::make_unique<views::BoxLayout>(
        views::BoxLayout::Orientation::kHorizontal, gfx::Insets::VH(12, 14), 12));
    layout->set_cross_axis_alignment(views::BoxLayout::CrossAxisAlignment::kStart);
    card->SetBorder(views::CreateRoundedRectBorder(1, kCardRadius, ui::kColorSysNeutralOutline));
    card->SetBackground(
        views::CreateRoundedRectBackground(ui::kColorSysSurfaceContainerLowest, kCardRadius, 1));
    card->AddChildView(std::move(icon));
    auto* column = card->AddChildView(std::make_unique<views::View>());
    column->SetLayoutManager(std::make_unique<views::BoxLayout>(
        views::BoxLayout::Orientation::kVertical, gfx::Insets(), 4));
    layout->SetFlexForView(column, 1);
    return column;
  }

  static std::unique_ptr<views::ImageView> CardIcon(const gfx::VectorIcon& icon,
                                                    ui::ColorId color) {
    return std::make_unique<views::ImageView>(
        ui::ImageModel::FromVectorIcon(icon, color, kCardIconSize));
  }

  static views::Label* AddLine(views::View* into, const std::u16string& text, int style) {
    auto* label = into->AddChildView(
        std::make_unique<views::Label>(text, views::style::CONTEXT_LABEL, style));
    label->SetMultiLine(true);
    label->SetHorizontalAlignment(gfx::ALIGN_LEFT);
    return label;
  }

  void AddSectionHeading(const std::u16string& text) {
    AddLine(Into(), text, views::style::STYLE_BODY_4_MEDIUM)
        ->SetProperty(views::kMarginsKey, gfx::Insets::TLBR(4, 2, 0, 0));
  }

  // The status card: its icon (a tick, a spinner or a warning sign), headline, bar and line, set
  // by DrawStatus as each check goes, without drawing the page again.
  void AddStatusCard() {
    auto icon = std::make_unique<views::View>();
    icon->SetLayoutManager(std::make_unique<views::BoxLayout>(
        views::BoxLayout::Orientation::kHorizontal));
    icon->SetPreferredSize(gfx::Size(kCardIconSize, kCardIconSize));
    status_throbber_ = icon->AddChildView(std::make_unique<views::Throbber>(kCardIconSize));
    status_image_ = icon->AddChildView(std::make_unique<views::ImageView>());
    views::View* column = AddCard(std::move(icon));
    status_headline_ = AddLine(column, std::u16string(), views::style::STYLE_BODY_3_MEDIUM);
    status_bar_ = column->AddChildView(std::make_unique<views::ProgressBar>());
    status_bar_->SetPreferredHeight(4);
    status_bar_->SetProperty(views::kMarginsKey, gfx::Insets::TLBR(4, 0, 2, 0));
    status_line_ = AddLine(column, std::u16string(), views::style::STYLE_SECONDARY);
    status_first_ = AddLine(column, kFirstSync, views::style::STYLE_SECONDARY);
    auto* route = column->AddChildView(std::make_unique<views::View>());
    route->SetLayoutManager(std::make_unique<views::BoxLayout>(
        views::BoxLayout::Orientation::kHorizontal, gfx::Insets::TLBR(2, 0, 0, 0), 6));
    route->AddChildView(std::make_unique<views::ImageView>(ui::ImageModel::FromVectorIcon(
        vector_icons::kLockIcon, ui::kColorSysOnSurfaceSubtle, 14)));
    AddLine(route, kRoute, views::style::STYLE_SECONDARY);
    DrawStatus();
  }

  // The status card as sync's status is now (SyncService::status).
  void DrawStatus() {
    if (!status_headline_) {
      return;
    }
    const SyncStatusCard card = SyncService::Get().status();
    using Look = SyncStatusCard::Look;
    using Line = SyncStatusCard::Line;
    const bool syncing = card.look == Look::kSyncing;
    status_throbber_->SetVisible(syncing);
    if (syncing) {
      status_throbber_->Start();
    } else {
      status_throbber_->Stop();
    }
    status_image_->SetVisible(!syncing);
    if (card.look == Look::kProblem) {
      status_image_->SetImage(ui::ImageModel::FromVectorIcon(
          vector_icons::kWarningIcon, ui::kColorAlertMediumSeverityIcon, kCardIconSize));
    } else {
      status_image_->SetImage(ui::ImageModel::FromVectorIcon(
          vector_icons::kCheckCircleFilledIcon, ui::kColorSysPrimary, kCardIconSize));
    }
    switch (card.line) {
      case Line::kUnreachable:
        status_headline_->SetText(kUnreachableHeadline);
        break;
      case Line::kFull:
        status_headline_->SetText(kFullHeadline);
        break;
      default:
        status_headline_->SetText(syncing ? kSyncing : kUpToDate);
        break;
    }
    const bool bar = card.percent != SyncStatusCard::kNoBar;
    status_bar_->SetVisible(bar);
    // Outside 0–1, the bar moves (views::ProgressBar); a hidden one stays still.
    status_bar_->SetValue(!bar ? 0 : card.percent >= 0 ? card.percent / 100.0 : -1);
    std::u16string line;
    switch (card.line) {
      case Line::kLastSynced:
      case Line::kNotSyncedYet:
        line = LastSyncedText();
        break;
      case Line::kConnecting:
        line = kConnecting;
        break;
      case Line::kReceiving:
        line = card.total ? base::StrCat({kReceiving, u" · ", base::NumberToString16(card.done),
                                          kOf, base::NumberToString16(card.total)})
                          : std::u16string(kReceiving);
        break;
      case Line::kSending:
        line = kSending;
        break;
      case Line::kFinishing:
        line = kFinishing;
        break;
      case Line::kUnreachable:
        line = base::StrCat({kUnreachable, u" ", LastSyncedText(), u"."});
        break;
      case Line::kFull:
        line = base::StrCat({kFull, u" ", LastSyncedText(), u"."});
        break;
    }
    status_line_->SetText(line);
    status_first_->SetVisible(card.first);
    lines_drawn_for_demo_.insert(card.line);
    // The card grows or shrinks with its lines; the dialog follows only when its size changes.
    if (views::Widget* widget = GetWidget()) {
      const gfx::Size size = widget->non_client_view()->GetPreferredSize();
      if (size != widget->GetWindowBoundsInScreen().size()) {
        widget->SetSize(size);
      }
    }
  }

  // The recovery phrase's card: a warning sign while the group has none, with Make a recovery
  // phrase (and, right after Turn on sync, why it is worth making now); a tick once it has one,
  // where and when it was made, with Make a new phrase and Remove the phrase. One whose words no
  // page has shown yet (it closed while the phrase was made) has Show the words instead.
  void AddPhraseCard(const std::optional<SyncPhraseInfo>& phrase, bool offer) {
    const bool has_phrase = phrase.has_value();
    const bool unseen = has_phrase && SyncService::Get().HasPendingRecoveryPhrase();
    views::View* column =
        AddCard(has_phrase ? CardIcon(vector_icons::kCheckCircleFilledIcon, ui::kColorSysPrimary)
                           : CardIcon(vector_icons::kWarningIcon,
                                      ui::kColorAlertMediumSeverityIcon));
    AddLine(column,
            unseen       ? kPhraseReady
            : has_phrase ? kPhraseSetHeadline
                         : kPhraseNoneHeadline,
            views::style::STYLE_BODY_3_MEDIUM);
    AddLine(column,
            offer        ? kPhraseOffer
            : unseen     ? kPhraseReadyDetail
            : has_phrase ? kPhraseSet
                         : kPhraseNone,
            views::style::STYLE_SECONDARY);
    if (const std::u16string made = has_phrase ? PhraseMadeLine(phrase->made) : u"";
        !made.empty()) {
      AddLine(column, made, views::style::STYLE_SECONDARY);
    }
    auto* buttons = column->AddChildView(std::make_unique<views::View>());
    buttons->SetLayoutManager(std::make_unique<views::BoxLayout>(
        views::BoxLayout::Orientation::kHorizontal, gfx::Insets::TLBR(6, 0, 0, 0), 8));
    const auto button = [buttons](const std::u16string& text,
                                  views::Button::PressedCallback press, ui::ButtonStyle style) {
      buttons->AddChildView(std::make_unique<views::MdTextButton>(std::move(press), text))
          ->SetStyle(style);
    };
    if (has_phrase) {
      if (unseen) {
        button(kPhraseShow,
               base::BindRepeating(&SyncDialog::PressShowPhrase, base::Unretained(this)),
               ui::ButtonStyle::kTonal);
      } else {
        button(kPhraseNew,
               base::BindRepeating(&SyncDialog::AskPhraseChange, base::Unretained(this), false),
               ui::ButtonStyle::kTonal);
      }
      button(kPhraseRemove,
             base::BindRepeating(&SyncDialog::AskPhraseChange, base::Unretained(this), true),
             ui::ButtonStyle::kText);
    } else {
      button(kPhraseMake,
             base::BindRepeating(&SyncDialog::PressMakePhrase, base::Unretained(this)),
             ui::ButtonStyle::kTonal);
    }
  }

  // One of the rare ways out at the bottom of the Sync tab: a link, with what it does under it.
  void AddWayOut(const std::u16string& text,
                 const std::u16string& detail,
                 base::RepeatingClosure press) {
    auto* column = Into()->AddChildView(std::make_unique<views::View>());
    column->SetLayoutManager(std::make_unique<views::BoxLayout>(
        views::BoxLayout::Orientation::kVertical, gfx::Insets::TLBR(2, 2, 2, 0), 2));
    // The link on a row of its own, as wide as its text: only the words turn sync off or leave.
    auto* row = column->AddChildView(std::make_unique<views::View>());
    row->SetLayoutManager(std::make_unique<views::BoxLayout>(
        views::BoxLayout::Orientation::kHorizontal));
    auto* link = row->AddChildView(std::make_unique<views::Link>(text));
    link->SetCallback(std::move(press));
    link->SetForceUnderline(false);
    AddLine(column, detail, views::style::STYLE_SECONDARY);
  }

  // A device on one row: its name and when it last synced (and what's wrong, if anything) on the
  // left, Rename and, for another device, Remove on the right.
  void AddDeviceRow(const SyncDeviceInfo& d) {
    auto* row = into_->AddChildView(std::make_unique<views::View>());
    auto* layout = row->SetLayoutManager(std::make_unique<views::BoxLayout>(
        views::BoxLayout::Orientation::kHorizontal, gfx::Insets(), 4));
    layout->set_cross_axis_alignment(views::BoxLayout::CrossAxisAlignment::kCenter);
    auto* text = row->AddChildView(std::make_unique<views::View>());
    text->SetLayoutManager(std::make_unique<views::BoxLayout>(
        views::BoxLayout::Orientation::kVertical, gfx::Insets(), 2));
    layout->SetFlexForView(text, 1);
    const auto line = [text](const std::u16string& words, bool secondary) {
      auto* label = text->AddChildView(std::make_unique<views::Label>(
          words, views::style::CONTEXT_LABEL,
          secondary ? views::style::STYLE_SECONDARY : views::style::STYLE_PRIMARY));
      label->SetMultiLine(true);
      label->SetHorizontalAlignment(gfx::ALIGN_LEFT);
    };
    const std::u16string name =
        base::UTF8ToUTF16(d.name.empty() ? PlatformDisplayName(d.platform) : d.name);
    line(d.this_device ? base::StrCat({name, kThisDevice}) : name, false);
    // Its platform, then when it last synced: "macOS · Last synced …".
    line(DeviceStatusLine(
             d.platform,
             d.last_synced_ms
                 ? base::StrCat(
                       {kLastSynced,
                        base::TimeFormatShortDateAndTime(
                            base::Time::FromMillisecondsSinceUnixEpoch(*d.last_synced_ms))})
                 : std::u16string(kNeverSynced)),
         true);
    if (const std::u16string added = DeviceAddedLine(d.added); !added.empty()) {
      line(added, true);
    }
    if (d.inactive) {
      line(kInactive, true);
    }
    if (d.wrong_clock) {
      line(kWrongClock, true);
    }
    const auto small = [row](const std::u16string& label, views::Button::PressedCallback press) {
      auto* button =
          row->AddChildView(std::make_unique<views::MdTextButton>(std::move(press), label));
      button->SetStyle(ui::ButtonStyle::kText);
    };
    small(kRename, base::BindRepeating(&SyncDialog::AskRename, base::Unretained(this), d.id,
                                       base::UTF8ToUTF16(d.name)));
    if (!d.this_device) {
      small(kRemove,
            base::BindRepeating(&SyncDialog::AskRemove, base::Unretained(this), d.id, name));
    }
  }

  // When this device last synced, as "Last synced 5 minutes ago".
  static std::u16string LastSyncedText() {
    const base::Time last = SyncService::Get().last_synced();
    if (last.is_null()) {
      return kNeverSynced;
    }
    const base::TimeDelta ago = base::Time::Now() - last;
    if (ago < base::Minutes(1)) {
      return kSyncedJustNow;
    }
    return base::StrCat(
        {kLastSynced, ui::TimeFormat::Simple(ui::TimeFormat::FORMAT_ELAPSED,
                                             ui::TimeFormat::LENGTH_LONG, ago)});
  }

  void OnDataPressed(SyncData data) {
    if (views::Checkbox* box = data_boxes_[static_cast<size_t>(data)]) {
      SyncService::Get().SetSyncs(data, box->GetChecked());
    }
  }

  // A field with the device's name, to change it.
  void AskRename(std::string id, std::u16string name) {
    asking_ = true;
    Clear();
    AddText(kRenameAsk);
    auto* field = body_->AddChildView(std::make_unique<views::Textfield>());
    field->SetText(name);
    field->GetViewAccessibility().SetName(std::u16string(kDeviceName));
    field->SelectAll(false);
    name_field_ = field;
    auto [save, cancel] = AddChoice(
        kSave, base::BindRepeating(&SyncDialog::SaveName, base::Unretained(this), id), kCancel,
        base::BindRepeating(&SyncDialog::EndAsk, base::Unretained(this)));
    rename_save_ = save;
    rename_cancel_ = cancel;
    Relayout();
    field->RequestFocus();
  }

  // Saves the name typed; one with nothing in it once cleaned keeps the field open.
  void SaveName(std::string id) {
    if (!name_field_) {
      return;
    }
    const std::string name = base::UTF16ToUTF8(name_field_->GetText());
    if (SyncService::CleanDeviceName(name).empty()) {
      name_field_->RequestFocus();
      return;
    }
    SyncService::Get().RenameDevice(
        id, name,
        base::BindOnce([](base::WeakPtr<SyncDialog> self,
                          bool) { if (self && self->asking_) self->EndAsk(); },
                       weak_.GetWeakPtr()));
  }

  void AskRemove(std::string id, std::u16string name) {
    asking_ = true;
    Clear();
    AddText(RemoveDeviceQuestion(name));
    AddChoice(kRemove, base::BindRepeating(&SyncDialog::Remove, base::Unretained(this), id),
              kCancel, base::BindRepeating(&SyncDialog::EndAsk, base::Unretained(this)));
    Relayout();
  }

  void Remove(std::string id) {
    devices_note_.clear();  // done, or no longer the question
    SyncService::Get().RemoveDevice(id);
    EndAsk();
  }

  void EndAsk() {
    asking_ = false;
    Show();
  }

  void OnDigits(std::string digits) {
    if (demo_offer_) {
      // For the other computer's demo (--lb-sync-code).
      LOG(WARNING) << "lb demo sync-offer: code " << digits;
    }
    digits_ = std::move(digits);
    ShowCode();
  }

  // The digits to type on the new device, with a button that copies them, once made (their slot
  // costs a proof of work, so it takes a few seconds).
  void ShowCode() {
    if (!adding_) {
      return;
    }
    Clear();
    AddText(kAddType);
    auto* row = body_->AddChildView(std::make_unique<views::View>());
    row->SetLayoutManager(std::make_unique<views::BoxLayout>(
                              views::BoxLayout::Orientation::kHorizontal, gfx::Insets(), 8))
        ->set_cross_axis_alignment(views::BoxLayout::CrossAxisAlignment::kCenter);
    auto* code = row->AddChildView(std::make_unique<views::Label>(base::UTF8ToUTF16(digits_)));
    code->SetTextStyle(views::style::STYLE_HEADLINE_2);
    code->SetSelectable(true);
    copy_button_ = row->AddChildView(views::CreateVectorImageButtonWithNativeTheme(
        base::BindRepeating(&SyncDialog::CopyDigits, base::Unretained(this)), CopyIcon(), 18));
    copy_button_->SetTooltipText(kCopyCode);
    copy_button_->GetViewAccessibility().SetName(std::u16string(kCopyCode));
    copied_ = row->AddChildView(std::make_unique<views::Label>(kCopied));
    copied_->SetVisible(false);
    AddText(kAddOnce);
    AddOnly(kCancel, base::BindRepeating(&SyncDialog::EndAdding, base::Unretained(this)),
              /*prominent=*/false);
    Relayout();
    if (demo_offer_) {
      // The copy button puts the digits, as they show, on the clipboard.
      ClickViewForDemo(copy_button_);
      const bool shown = copied_->GetVisible();
      ui::Clipboard::GetForCurrentThread()->ReadText(
          ui::ClipboardBuffer::kCopyPaste, std::nullopt,
          base::BindOnce(
              [](std::u16string digits, bool shown, std::u16string text) {
                LOG(WARNING) << "lb demo sync-offer: copy "
                             << (text == digits && shown ? "PASS" : "FAIL: " +
                                                                        base::UTF16ToUTF8(text));
              },
              base::UTF8ToUTF16(digits_), shown));
    }
  }

  // Copies the digits as they show ("1234 5678"), which the Join field takes as typed.
  void CopyDigits() {
    ui::ScopedClipboardWriter(ui::ClipboardBuffer::kCopyPaste)
        .WriteText(base::UTF8ToUTF16(digits_));
    if (copied_) {
      copied_->SetVisible(true);
      copied_->GetViewAccessibility().AnnounceText(std::u16string(kCopied));
    }
  }

  // A new device typed the code: its name and platform.
  void AskToAdd(std::string name, std::string platform) {
    if (demo_offer_) {
      LOG(WARNING) << "lb demo sync-offer: Add " << name << "? Yes";
    }
    Clear();
    AddText(base::StrCat(
        {kAddAskPrefix, base::UTF8ToUTF16(name.empty() ? PlatformDisplayName(platform) : name),
         kAddAskSuffix}));
    AddChoice(kAdd, base::BindRepeating(&SyncDialog::PressAdd, base::Unretained(this)),
              kCancel, base::BindRepeating(&SyncDialog::EndAdding, base::Unretained(this)));
    Relayout();
    if (demo_offer_) {
      // Not unlocked, nobody is let in and the question stays; asked again, it is unlocked.
      DemoUnlock::SetAnswer(false);
      PressAdd();
      demo_list_timer_.Start(FROM_HERE, base::Seconds(1),
                             base::BindOnce(&SyncDialog::AddRefusedForDemo,
                                            weak_.GetWeakPtr(), TextForDemo()));
    }
  }

  void AddRefusedForDemo(std::u16string asked) {
    LOG(WARNING) << "lb demo sync-offer: adds only once unlocked "
                 << (TextForDemo() == asked && asked.contains(kAdd) ? "PASS" : "FAIL");
    DemoUnlock::SetAnswer(true);
    PressAdd();
  }

  // The sync-offer demo, once added: within 20 seconds this device's own list has the new one.
  void CheckListedForDemo() {
    SyncService::Get().Devices(base::BindOnce(
        [](base::WeakPtr<SyncDialog> self, std::vector<SyncDeviceInfo> devices) {
          if (!self) {
            return;
          }
          const bool listed = devices.size() > self->demo_devices_before_;
          if (listed || base::Time::Now() > self->demo_list_until_) {
            LOG(WARNING) << "lb demo sync-offer: lists the new device "
                         << (listed ? "PASS" : "FAIL");
            return;
          }
          self->demo_list_timer_.Start(
              FROM_HERE, base::Seconds(1),
              base::BindOnce(&SyncDialog::CheckListedForDemo, self));
        },
        weak_.GetWeakPtr()));
  }

  // Add: letting the device in takes the unlock. Without it the question stays, until the code
  // runs out.
  void PressAdd() {
    AskUnlock(UnlockReason::kAddDevice,
              base::BindOnce(
                  [](SyncDialog* self, std::optional<UnlockProof> proof) {
                    if (proof) {
                      self->ApproveAdding(*std::move(proof));
                    }
                  },
                  base::Unretained(this)));
  }

  void ApproveAdding(UnlockProof proof) {
    Clear();
    AddText(kAdding);
    // A moment, with nothing to press: Done would close the dialog and stop the adding.
    own_way_out_ = true;
    Relayout();
    SyncService::Get().ApproveAddingDevice(std::move(proof));
    if (demo_offer_) {
      LOG(WARNING) << "lb demo sync-offer: adding has no done "
                   << (DoneShownForDemo() ? "FAIL" : "PASS");
    }
  }

  void AddingDone(SyncJoinResult result) {
    adding_ = false;
    if (demo_offer_) {
      LOG(WARNING) << "lb demo sync-offer: "
                   << (result == SyncJoinResult::kAdded ? "PASS: added"
                                                        : "FAIL: " + base::NumberToString(
                                                                         static_cast<int>(result)));
      if (result == SyncJoinResult::kAdded) {
        demo_list_until_ = base::Time::Now() + base::Seconds(20);
        CheckListedForDemo();
      }
    }
    const char16_t* why = kAddFailed;
    switch (result) {
      case SyncJoinResult::kAdded:
      case SyncJoinResult::kJoined:
        Show();
        return;
      case SyncJoinResult::kWrongCode:
        why = kAddWrongCode;
        break;
      case SyncJoinResult::kExpired:
        why = kAddExpired;
        break;
      case SyncJoinResult::kOutdated:
        why = kAddOutdated;
        break;
      case SyncJoinResult::kUnreachable:
        why = kJoinUnreachable;
        break;
      case SyncJoinResult::kNotACode:
      case SyncJoinResult::kRefused:
        break;
    }
    Clear();
    AddText(why);
    // It stays until answered: a check ending doesn't draw the page over it.
    showing_result_ = true;
    AddChoice(kShowNewCode,
              base::BindRepeating(&SyncDialog::AddDevice, base::Unretained(this), false),
              kCancel, base::BindRepeating(&SyncDialog::EndResult, base::Unretained(this)));
    Relayout();
  }

  // Cancel under why adding, joining or restoring didn't work: the page shows again.
  void EndResult() {
    showing_result_ = false;
    Show();
  }

  // Cancel while joining or restoring: stops it, and the page shows again.
  void EndJoining() {
    joining_ = false;
    SyncService::Get().CancelJoin();
    Show();
  }

  void EndAdding() {
    adding_ = false;
    SyncService::Get().CancelAddingDevice();
    Show();
  }

  // Sync stopped here (removed, or the group gone): `why`, and Turn on sync, which forgets the
  // group first.
  void ShowStopped(const char16_t* why) {
    Clear();
    AddText(why);
    AddButton(kTurnOn, base::BindRepeating([] {
                // Forgets the group first; sync can then be turned on afresh.
                SyncService::Get().TurnOff();
              }));
    Relayout();
  }

  // The name other devices see: this computer's name, without a domain (macOS's ".local").
  static std::string DeviceName() { return ThisComputerDeviceName(SyncPlatformName()); }

  void Clear() {
    // The page moves on: an unlock asked for what it showed is no longer wanted.
    EndUnlockQuestion();
    code_field_ = nullptr;
    name_field_ = nullptr;
    rename_save_ = nullptr;
    rename_cancel_ = nullptr;
    copy_button_ = nullptr;
    copied_ = nullptr;
    phrase_field_ = nullptr;
    data_boxes_ = {};
    status_headline_ = nullptr;
    status_line_ = nullptr;
    status_first_ = nullptr;
    status_bar_ = nullptr;
    status_throbber_ = nullptr;
    status_image_ = nullptr;
    into_ = nullptr;
    own_way_out_ = false;
    showing_result_ = false;
    body_->RemoveAllChildViews();
  }

  views::Label* AddText(const std::u16string& text) {
    auto* label = Into()->AddChildView(std::make_unique<views::Label>(text));
    label->SetMultiLine(true);
    label->SetHorizontalAlignment(gfx::ALIGN_LEFT);
    return label;
  }

  views::MdTextButton* AddButton(const std::u16string& text,
                                 views::Button::PressedCallback callback) {
    auto* row = Into()->AddChildView(std::make_unique<views::View>());
    row->SetLayoutManager(std::make_unique<views::BoxLayout>(
        views::BoxLayout::Orientation::kHorizontal, gfx::Insets(), 0));
    return row->AddChildView(std::make_unique<views::MdTextButton>(std::move(callback), text));
  }

  // A question's answers on one row at its right end: `secondary` (such as Cancel), then
  // `primary`, the prominent one, as a dialog's own buttons are.
  std::pair<views::MdTextButton*, views::MdTextButton*> AddChoice(
      const std::u16string& primary,
      views::Button::PressedCallback on_primary,
      const std::u16string& secondary,
      views::Button::PressedCallback on_secondary) {
    views::View* row = AddAnswersRow();
    auto* second = AddAnswer(row, secondary, std::move(on_secondary), false);
    auto* first = AddAnswer(row, primary, std::move(on_primary), true);
    return {first, second};
  }

  // A page's one answer, at the right end of its row: prominent when it moves on (I've written
  // them down), not when it only leaves (Cancel).
  views::MdTextButton* AddOnly(const std::u16string& text,
                               views::Button::PressedCallback on_press,
                               bool prominent) {
    return AddAnswer(AddAnswersRow(), text, std::move(on_press), prominent);
  }

  views::View* AddAnswersRow() {
    auto* row = Into()->AddChildView(std::make_unique<views::View>());
    auto* layout = row->SetLayoutManager(std::make_unique<views::BoxLayout>(
        views::BoxLayout::Orientation::kHorizontal, gfx::Insets::TLBR(4, 0, 0, 0), 8));
    layout->set_main_axis_alignment(views::BoxLayout::MainAxisAlignment::kEnd);
    return row;
  }

  views::MdTextButton* AddAnswer(views::View* row,
                                 const std::u16string& text,
                                 views::Button::PressedCallback on_press,
                                 bool prominent) {
    auto* button =
        row->AddChildView(std::make_unique<views::MdTextButton>(std::move(on_press), text));
    if (prominent) {
      button->SetStyle(ui::ButtonStyle::kProminent);
    }
    // A page with its own way out has no Done under it as well (Relayout).
    if (text == kCancel || text == kBack || text == kDone || text == kPhraseWritten) {
      own_way_out_ = true;
    }
    return button;
  }

  // Where AddText and AddButton put things: the tab being drawn, or the page.
  views::View* Into() { return into_ ? into_.get() : body_.get(); }

  void Relayout() {
    SetButtons(own_way_out_ ? static_cast<int>(ui::mojom::DialogButton::kNone)
                            : static_cast<int>(ui::mojom::DialogButton::kOk));
    if (views::Widget* widget = GetWidget()) {
      widget->SetSize(widget->non_client_view()->GetPreferredSize());
    }
  }

  raw_ptr<views::View> body_ = nullptr;
  // While a tab of the page is drawn: that tab (Into).
  raw_ptr<views::View> into_ = nullptr;
  // Whether the page shown has its own way out, so no Done (AddButton).
  bool own_way_out_ = false;
  // The rename demo: whether Rename's question had Done under its Save and Cancel.
  bool rename_had_done_ = false;
  // And whether Save was the prominent button, right of Cancel on one row.
  bool rename_save_primary_ = false;
  // Rename's Save and Cancel, while its question shows.
  raw_ptr<views::MdTextButton> rename_save_ = nullptr;
  raw_ptr<views::MdTextButton> rename_cancel_ = nullptr;
  // The page's tab shown (Sync first), kept as the page is drawn again.
  size_t tab_index_ = 0;
  // The field for the code a device of the group shows, while it shows.
  raw_ptr<views::Textfield> code_field_ = nullptr;
  // The recovery phrase's field, while it shows.
  raw_ptr<views::Textarea> phrase_field_ = nullptr;
  // The switches of what syncs, by SyncData, while they show.
  std::array<raw_ptr<views::Checkbox>, kSyncData.size()> data_boxes_ = {};
  // Adding a device: its code, once made, and the copy button, while they show.
  bool adding_ = false;
  bool demo_offer_ = false;
  // What happens to this device's data on joining (AskOwnCopy): replaced with the group's.
  bool replace_own_ = false;
  // Rename's field, while it shows.
  raw_ptr<views::Textfield> name_field_ = nullptr;
  // Join another group: leaving this one first.
  bool leaving_ = false;
  size_t demo_devices_before_ = 0;
  base::Time demo_list_until_;
  base::OneShotTimer demo_list_timer_;
  std::string digits_;
  raw_ptr<views::ImageButton> copy_button_ = nullptr;
  raw_ptr<views::Label> copied_ = nullptr;
  bool joining_ = false;
  // Asking something, or showing a phrase: a check ending doesn't redraw the dialog.
  bool asking_ = false;
  // Why adding, joining or restoring didn't work, until answered (EndResult, or a page drawn).
  bool showing_result_ = false;
  // The sync-type and sync-restore demos: told how joining or restoring ended.
  base::OnceCallback<void(SyncJoinResult)> join_ended_for_demo_;
  // Sync was just turned on here: offer a recovery phrase once it is on.
  bool offer_phrase_ = false;
  // The status card's parts, while the Sync tab shows (DrawStatus).
  raw_ptr<views::Label> status_headline_ = nullptr;
  raw_ptr<views::Label> status_line_ = nullptr;
  raw_ptr<views::Label> status_first_ = nullptr;
  raw_ptr<views::ProgressBar> status_bar_ = nullptr;
  raw_ptr<views::Throbber> status_throbber_ = nullptr;
  raw_ptr<views::ImageView> status_image_ = nullptr;
  // Which lines the card has drawn (the sync-turn-on demo's check of its progress).
  base::flat_set<SyncStatusCard::Line> lines_drawn_for_demo_;
  // Whether it is a SyncService observer (until it closes).
  bool observing_ = false;
  // Said above the devices (GoToDevicesTab).
  std::u16string devices_note_;
  // The system's unlock dialog is up for this page.
  bool unlock_asked_ = false;
  base::WeakPtrFactory<SyncDialog> weak_{this};
  // The unlock asked for what the page shows: gone once it shows something else.
  base::WeakPtrFactory<SyncDialog> unlock_weak_{this};
};

// The sync-join, sync-type, sync-offer, sync-phrase and sync-restore demos (chromium/lb/README.md),
// once sync has loaded. sync-join (sync off) presses "Join with another device" and logs whether
// a device with data of its own first asks what happens to it, then, once Keep is clicked, whether
// it asks for the code another device shows, with no code of its own; sync-type (sync off) joins
// with --lb-sync-code's digits, and sync-restore (sync off) restores with the recovery phrase in
// it. Either way, once in the group, PASS when a check after joining finds the group's other
// device, FAIL if none does within two minutes. sync-offer (sync on) shows a code to type; the
// dialog logs it and the rest. sync-phrase turns sync on if it is off, then makes a recovery
// phrase and logs its words. sync-remove (sync on, another device in the group) removes that device.
class DialogDemo : public SyncObserver {
 public:
  DialogDemo(SyncDialogDemo demo, std::string code, Profile* profile)
      : demo_(demo),
        code_(std::move(code)),
        own_copy_(base::CommandLine::ForCurrentProcess()->GetSwitchValueASCII(
            kSyncDemoOwnCopySwitch)),
        profile_(profile) {
    SyncService::Get().AddObserver(this);
    // Not from here: a demo that is over at once deletes itself.
    base::SequencedTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE, base::BindOnce(&DialogDemo::OnSyncStateChanged, weak_.GetWeakPtr()));
  }

  ~DialogDemo() override { SyncService::Get().RemoveObserver(this); }

  // Sync on or off, or a check ended.
  void OnSyncStateChanged() override {
    if (counting_changes_) {
      ++changes_;  // sync-turn-on's later checks (CheckResultStays) look for themselves
      return;
    }
    const SyncState state = SyncService::Get().state();
    if (demo_ == SyncDialogDemo::kPhrase) {
      MakePhrase(state);
      return;
    }
    if (demo_ == SyncDialogDemo::kData) {
      TurnOffOpenTabs(state);
      return;
    }
    if (demo_ == SyncDialogDemo::kTurnOn) {
      PressTurnOn(state);
      return;
    }
    if (demo_ == SyncDialogDemo::kRemove) {
      StartRemoving(state);
      return;
    }
    if (!pressed_ && g_open_dialog && demo_ == SyncDialogDemo::kOffer && state == SyncState::kOn) {
      g_open_dialog->AddDevice(/*demo=*/true);
      // While the code is made, Cancel is the way out; Done would close the dialog and stop
      // adding.
      LOG(WARNING) << "lb demo sync-offer: making the code has cancel, no done "
                   << (g_open_dialog->TextForDemo().find(kCancel) != std::u16string::npos &&
                               !g_open_dialog->DoneShownForDemo()
                           ? "PASS"
                           : "FAIL");
      SyncService::Get().RemoveObserver(this);
      delete this;
      return;
    }
    if (!pressed_ && g_open_dialog && demo_ != SyncDialogDemo::kOffer &&
        state == SyncState::kOff) {
      pressed_ = true;
      if (demo_ == SyncDialogDemo::kType) {
        if (!own_copy_.empty()) {
          // A bookmark of its own: joining asks what happens to it.
          if (bookmarks::BookmarkModel* model = Bookmarks()) {
            model->AddURL(model->bookmark_bar_node(), 0, u"LB own copy demo",
                          GURL(kOwnBookmarkUrl));
          }
          g_open_dialog->Join();
          LOG(WARNING) << "lb demo sync-type: asks what to keep "
                       << (g_open_dialog->TextForDemo().find(kOwnCopyAsk) != std::u16string::npos
                               ? "PASS"
                               : "FAIL");
          g_open_dialog->ChooseOwnCopyForDemo(own_copy_ == "replace");
        }
        WatchJoining();
        // Not unlocked, nothing joins and the page stays; asked again, it is unlocked.
        before_joining_ = g_open_dialog->TextForDemo();
        DemoUnlock::SetAnswer(false);
        g_open_dialog->JoinWithCode(code_);
        joining_.Start(FROM_HERE, base::Seconds(1),
                       base::BindOnce(&DialogDemo::JoinRefused, base::Unretained(this)));
      } else if (demo_ == SyncDialogDemo::kRestore) {
        WatchJoining();
        before_joining_ = g_open_dialog->TextForDemo();
        DemoUnlock::SetAnswer(false);
        g_open_dialog->Restore(code_);
        joining_.Start(FROM_HERE, base::Seconds(1),
                       base::BindOnce(&DialogDemo::RestoreRefused, base::Unretained(this)));
      } else {
        g_open_dialog->Join();
        DemoChecks checks;
        // A device with data of its own first says what happens to it (ux.md §15), then asks for
        // the code; a new browser asks for the code at once.
        std::u16string text = g_open_dialog->TextForDemo();
        const bool own_data = SyncService::Get().AsksAboutOwnData();
        checks.detail += own_data ? " own_data=1:" : " own_data=0:";
        checks.Check((text.find(kOwnCopyAsk) != std::u16string::npos) == own_data,
                     "asks_about_own_data_only_if_it_has_some");
        if (own_data) {
          checks.Check(text.find(kKeepOwn) != std::u16string::npos, "keep_button");
          checks.Check(text.find(kReplaceOwn) != std::u16string::npos, "replace_button");
          checks.Check(text.find(kCancel) != std::u16string::npos, "own_data_cancel_button");
          checks.Check(text.find(kJoinType) == std::u16string::npos &&
                           !g_open_dialog->ShowsCodeFieldForDemo(),
                       "no_code_before_the_answer");
          checks.Check(g_open_dialog->ClickButtonForDemo(kKeepOwn), "keep_clicked");
          text = g_open_dialog->TextForDemo();
        }
        checks.Check(text.find(kJoinType) != std::u16string::npos, "asks_for_the_code");
        checks.Check(g_open_dialog->ShowsCodeFieldForDemo(), "code_field");
        checks.Check(text.find(kJoinButton) != std::u16string::npos, "join_button");
        checks.Check(text.find(kCancel) != std::u16string::npos, "cancel_button");
        LOG(WARNING) << "lb demo sync-join: " << (checks.ok ? "PASS" : "FAIL") << checks.detail;
        SyncService::Get().RemoveObserver(this);
        delete this;
      }
      return;
    }
    if (state != SyncState::kOn || !pressed_) {
      return;
    }
    SyncService::Get().Devices(base::BindOnce(&DialogDemo::OnDevices, weak_.GetWeakPtr()));
  }

 private:
  // sync-type and sync-restore, as Join or Restore is pressed: FAIL if joining ends without
  // joining, or if no check finds the group's other device within two minutes from now.
  void WatchJoining() {
    deadline_.Start(FROM_HERE, base::Minutes(2),
                    base::BindOnce(&DialogDemo::End, base::Unretained(this), size_t{0}));
    g_open_dialog->OnJoinEndedForDemo(
        base::BindOnce(&DialogDemo::OnJoinEnded, weak_.GetWeakPtr()));
  }

  void JoinRefused() {
    LOG(WARNING) << "lb demo sync-type: joins only once unlocked "
                 << (g_open_dialog && g_open_dialog->TextForDemo() == before_joining_ ? "PASS"
                                                                                      : "FAIL");
    DemoUnlock::SetAnswer(true);
    if (g_open_dialog) {
      g_open_dialog->JoinWithCode(code_);
    }
    joining_.Start(FROM_HERE, base::Milliseconds(300),
                   base::BindOnce(&DialogDemo::CheckWaiting, base::Unretained(this)));
  }

  void RestoreRefused() {
    LOG(WARNING) << "lb demo sync-restore: restores only once unlocked "
                 << (g_open_dialog && g_open_dialog->TextForDemo() == before_joining_ ? "PASS"
                                                                                      : "FAIL");
    DemoUnlock::SetAnswer(true);
    if (g_open_dialog) {
      g_open_dialog->Restore(code_);
    }
  }

  // While it waits, it says where to answer, with Cancel and no Done (which would close the dialog
  // and stop joining).
  void CheckWaiting() {
    const std::u16string waiting = g_open_dialog ? g_open_dialog->TextForDemo() : u"";
    LOG(WARNING) << "lb demo sync-type: waiting says where to answer "
                 << (waiting.contains(u"On your other device, choose Add") &&
                             waiting.contains(kCancel) && !g_open_dialog->DoneShownForDemo()
                         ? "PASS"
                         : "FAIL");
  }

  void OnJoinEnded(SyncJoinResult result) {
    if (result == SyncJoinResult::kJoined || result == SyncJoinResult::kAdded) {
      return;  // End, once a check lists the group's other device
    }
    LOG(WARNING) << "lb demo " << DemoName() << ": FAIL: joining ended with result "
                 << static_cast<int>(result);
    deadline_.Stop();
    SyncService::Get().RemoveObserver(this);
    // Not from inside the dialog's call.
    base::SequencedTaskRunner::GetCurrentDefault()->DeleteSoon(FROM_HERE, this);
  }

  const char* DemoName() const {
    return demo_ == SyncDialogDemo::kType ? "sync-type" : "sync-restore";
  }

  // sync-phrase: on once sync is, after the group is on the store.
  void MakePhrase(SyncState state) {
    if (pressed_ || !g_open_dialog) {
      return;
    }
    if (state == SyncState::kOff) {
      SyncService::Get().TurnOn("Sync demo");
      return;
    }
    if (state != SyncState::kOn) {
      return;
    }
    pressed_ = true;
    SyncService::Get().RemoveObserver(this);
    // Not unlocked, none is made and the page still offers it; its status may have changed.
    DemoUnlock::SetAnswer(false);
    g_open_dialog->PressMakePhrase();
    joining_.Start(FROM_HERE, base::Seconds(1),
                   base::BindOnce(&DialogDemo::MakePhraseRefused, base::Unretained(this)));
  }

  void MakePhraseRefused() {
    const std::u16string page = g_open_dialog ? g_open_dialog->TextForDemo() : u"";
    LOG(WARNING) << "lb demo sync-phrase: made only once unlocked "
                 << ((page.contains(kPhraseMake) || page.contains(kPhraseNew)) &&
                             !page.contains(kLoading) &&
                             !SyncService::Get().HasPendingRecoveryPhrase()
                         ? "PASS"
                         : "FAIL");
    DemoUnlock::SetAnswer(true);
    AskForUnlock(UnlockReason::kMakePhrase,
                 base::BindOnce(&DialogDemo::MakePhraseUnlocked, base::Unretained(this)));
  }

  void MakePhraseUnlocked(std::optional<UnlockProof> proof) {
    if (!proof || !g_open_dialog) {
      LOG(WARNING) << "lb demo sync-phrase: FAIL: not unlocked";
      delete this;
      return;
    }
    g_open_dialog->MakePhrase(*std::move(proof), base::BindOnce([](std::vector<std::string> words) {
      // For the restoring device's demo (--lb-sync-code).
      LOG(WARNING) << "lb demo sync-phrase: "
                   << (words.size() == 24 ? "PASS: words " + base::JoinString(words, " ")
                                          : std::string("FAIL: no phrase"));
      // Shown, so not kept for the page's next opening.
      LOG(WARNING) << "lb demo sync-phrase: shown words not kept "
                   << (SyncService::Get().HasPendingRecoveryPhrase() ? "FAIL" : "PASS");
    }));
    // While it is made, nothing to press: Done would close the dialog before the words show.
    LOG(WARNING) << "lb demo sync-phrase: making has no done "
                 << (g_open_dialog->DoneShownForDemo() ? "FAIL" : "PASS");
    delete this;
  }

  // sync-data: on once sync is, clicks Open tabs and groups' switch, then says whether it turned off.
  void TurnOffOpenTabs(SyncState state) {
    if (pressed_ || !g_open_dialog) {
      return;
    }
    if (state == SyncState::kOff) {
      SyncService::Get().TurnOn("Sync demo");
      return;
    }
    if (state != SyncState::kOn || !SyncService::Get().ready() ||
        SyncService::Get().last_synced().is_null()) {
      return;
    }
    if (!SyncService::Get().Syncs(SyncData::kOpenTabs)) {
      SyncService::Get().SetSyncs(SyncData::kOpenTabs, true);  // an earlier run's
      return;
    }
    pressed_ = true;
    SyncService::Get().RemoveObserver(this);
    // After the dialog has drawn the switches, which it does once it has the devices.
    deadline_.Start(FROM_HERE, base::Seconds(2),
                    base::BindOnce(&DialogDemo::PressOpenTabs, base::Unretained(this)));
  }

  void PressOpenTabs() {
    const bool pressed = g_open_dialog && g_open_dialog->PressData(SyncData::kOpenTabs);
    const bool off = !SyncService::Get().Syncs(SyncData::kOpenTabs);
    const bool others = SyncService::Get().Syncs(SyncData::kBookmarks) &&
                        SyncService::Get().Syncs(SyncData::kSpaces) &&
                        SyncService::Get().Syncs(SyncData::kSettings);
    LOG(WARNING) << "lb demo sync-data: " << (pressed && off && others ? "PASS" : "FAIL")
                 << ": open tabs " << (off ? "off" : "on") << ", the others "
                 << (others ? "on" : "not all on");
    delete this;
  }

  // sync-turn-on: with sync off, presses Turn on sync; once on, the dialog must show the Sync page
  // with the recovery phrase offered at its top, not a step in front of it.
  void PressTurnOn(SyncState state) {
    if (!g_open_dialog) {
      return;
    }
    if (!pressed_ && state == SyncState::kOff) {
      pressed_ = true;
      g_open_dialog->TurnOnForDemo();
      return;
    }
    if (!pressed_ || state != SyncState::kOn || deadline_.IsRunning()) {
      return;
    }
    SyncService::Get().RemoveObserver(this);
    // After the dialog has drawn the page, which it does once it has the devices.
    deadline_.Start(FROM_HERE, base::Seconds(3),
                    base::BindOnce(&DialogDemo::CheckTurnedOn, base::Unretained(this)));
  }

  void CheckTurnedOn() {
    const std::u16string text = g_open_dialog ? g_open_dialog->TextForDemo() : u"";
    DemoChecks checks;
    checks.Check(text.find(kPhraseOffer) != std::u16string::npos, "offers_a_phrase");
    checks.Check(text.find(kRoute) != std::u16string::npos, "shows_the_page");
    checks.Check(text.find(kAddDevice) != std::u16string::npos, "add_a_device");
    checks.Check(text.find(kJoinOther) != std::u16string::npos, "join_another_group");
    checks.Check(text.find(kPhraseOffer) < text.find(kRoute), "offer_first");
    // The status card showed the first check's progress as it went, then how it ended.
    checks.Check(g_open_dialog && g_open_dialog->LinesDrawnForDemo().contains(
                                      SyncStatusCard::Line::kSending),
                 "progress_shown");
    checks.Check(text.find(kUpToDate) != std::u16string::npos, "up_to_date");
    // The offer is taken or left as it is: there's nothing to press to decline it.
    checks.Check(text.find(u"Not now") == std::u16string::npos, "no_not_now");
    // The device is named after this computer, as its user named it, until renamed.
    checks.Check(text.find(base::UTF8ToUTF16(ThisComputerDeviceName(SyncPlatformName()))) !=
                     std::u16string::npos,
                 "named_after_the_computer");
    // Its row says its platform before when it last synced: "macOS · Last synced …".
    checks.Check(text.find(DeviceStatusLine(SyncPlatformName(), u"")) != std::u16string::npos,
                 "platform_shown");
    LOG(WARNING) << "lb demo sync-turn-on: " << (checks.ok ? "PASS" : "FAIL") << checks.detail;
    // Then names this device through Rename: the list and the page have the new name.
    SyncService::Get().Devices(
        base::BindOnce(&DialogDemo::RenameThisDevice, base::Unretained(this)));
  }

  static constexpr char16_t kDemoName[] = u"My work laptop";

  void RenameThisDevice(std::vector<SyncDeviceInfo> devices) {
    if (!g_open_dialog || devices.empty()) {
      LOG(WARNING) << "lb demo sync-turn-on: rename FAIL no device";
      delete this;
      return;
    }
    // The tab chosen stays chosen when the page is drawn again, as after renaming.
    g_open_dialog->SelectTabForDemo(2);
    g_open_dialog->RenameForDemo(devices[0].id, u"  My work   laptop ");
    deadline_.Start(FROM_HERE, base::Seconds(3),
                    base::BindOnce(&DialogDemo::CheckRenamed, base::Unretained(this)));
  }

  void CheckRenamed() {
    SyncService::Get().Devices(base::BindOnce(
        [](DialogDemo* demo, std::vector<SyncDeviceInfo> devices) {
          const std::u16string text = g_open_dialog ? g_open_dialog->TextForDemo() : u"";
          DemoChecks checks;
          checks.Check(!devices.empty() && base::UTF8ToUTF16(devices[0].name) == kDemoName,
                       "listed");
          checks.Check(text.find(kDemoName) != std::u16string::npos, "shown");
          checks.Check(g_open_dialog && g_open_dialog->SelectedTabForDemo() == 2, "keeps_the_tab");
          checks.Check(g_open_dialog && !g_open_dialog->rename_had_done(), "asking_has_no_done");
          checks.Check(g_open_dialog && g_open_dialog->DoneShownForDemo(), "page_has_done");
          checks.Check(g_open_dialog && g_open_dialog->rename_save_primary(), "save_primary");
          // Another question, Join another group's, answers the same way.
          checks.Check(g_open_dialog && g_open_dialog->JoinOtherAnswersForDemo(),
                       "join_other_answers_in_a_row");
          LOG(WARNING) << "lb demo sync-turn-on: rename " << (checks.ok ? "PASS" : "FAIL")
                       << checks.detail;
          demo->CheckResultStays();
        },
        base::Unretained(this)));
  }

  // Why adding didn't work stays after a check ends, until it is answered.
  void CheckResultStays() {
    if (!g_open_dialog) {
      LOG(WARNING) << "lb demo sync-turn-on: result stays FAIL: no dialog";
      delete this;
      return;
    }
    g_open_dialog->ShowAddingFailedForDemo();
    changes_ = 0;
    counting_changes_ = true;
    SyncService::Get().AddObserver(this);
    SyncService::Get().CheckNow();
    until_ = base::Time::Now() + base::Seconds(30);
    WaitForACheck();
  }

  void WaitForACheck() {
    if (changes_ == 0 && base::Time::Now() < until_) {
      deadline_.Start(FROM_HERE, base::Seconds(1),
                      base::BindOnce(&DialogDemo::WaitForACheck, base::Unretained(this)));
      return;
    }
    if (changes_ > 0 && !settled_) {
      // A second more, for a page drawn after the check (it asks for the devices first).
      settled_ = true;
      deadline_.Start(FROM_HERE, base::Seconds(1),
                      base::BindOnce(&DialogDemo::WaitForACheck, base::Unretained(this)));
      return;
    }
    counting_changes_ = false;
    SyncService::Get().RemoveObserver(this);
    const std::u16string text = g_open_dialog ? g_open_dialog->TextForDemo() : u"";
    DemoChecks checks;
    checks.Check(changes_ > 0, "a_check_ended");
    checks.Check(text.find(kAddExpired) != std::u16string::npos, "says_why");
    checks.Check(text.find(kShowNewCode) != std::u16string::npos, "show_a_new_code");
    LOG(WARNING) << "lb demo sync-turn-on: result stays " << (checks.ok ? "PASS" : "FAIL")
                 << checks.detail;
    if (!g_open_dialog) {
      delete this;
      return;
    }
    g_open_dialog->EndResultForDemo();
    LeaveAndJoin();
  }

  // Join another group: "Leaving…" has no Done, and once this device has left, joining asks for
  // the other group's code (or first what happens to this device's data).
  void LeaveAndJoin() {
    g_open_dialog->LeaveAndJoinForDemo();
    const std::u16string text = g_open_dialog->TextForDemo();
    leaving_ok_ =
        text.find(kLeaving) != std::u16string::npos && !g_open_dialog->DoneShownForDemo();
    until_ = base::Time::Now() + base::Seconds(60);
    WaitToJoin();
  }

  void WaitToJoin() {
    const std::u16string text = g_open_dialog ? g_open_dialog->TextForDemo() : u"";
    const bool joining = text.find(kJoinType) != std::u16string::npos ||
                         text.find(kOwnCopyAsk) != std::u16string::npos;
    if (g_open_dialog && !joining && base::Time::Now() < until_) {
      deadline_.Start(FROM_HERE, base::Seconds(1),
                      base::BindOnce(&DialogDemo::WaitToJoin, base::Unretained(this)));
      return;
    }
    DemoChecks checks;
    checks.Check(leaving_ok_, "leaving_has_no_done");
    checks.Check(joining, "joins_once_left");
    LOG(WARNING) << "lb demo sync-turn-on: leave and join " << (checks.ok ? "PASS" : "FAIL")
                 << checks.detail;
    delete this;
  }

  // sync-remove: once this device has synced, asks whether to remove another one of the group.
  void StartRemoving(SyncState state) {
    if (pressed_) {
      return;
    }
    if (!g_open_dialog || state != SyncState::kOn || !SyncService::Get().ready() ||
        SyncService::Get().last_synced().is_null()) {
      if (!deadline_.IsRunning()) {
        deadline_.Start(FROM_HERE, base::Seconds(60),
                        base::BindOnce(&DialogDemo::NeverSynced, base::Unretained(this)));
      }
      return;
    }
    deadline_.Stop();
    pressed_ = true;
    SyncService::Get().RemoveObserver(this);
    SyncService::Get().Devices(base::BindOnce(&DialogDemo::AskToRemove, base::Unretained(this)));
  }

  void NeverSynced() {
    LOG(WARNING) << "lb demo sync-remove: FAIL: sync isn't on, or didn't sync within a minute";
    delete this;
  }

  void AskToRemove(std::vector<SyncDeviceInfo> devices) {
    const auto other = std::ranges::find(devices, false, &SyncDeviceInfo::this_device);
    if (!g_open_dialog || other == devices.end()) {
      LOG(WARNING) << "lb demo sync-remove: FAIL: no other device";
      delete this;
      return;
    }
    removed_ = other->id;
    g_open_dialog->AskRemoveForDemo(other->id, base::UTF8ToUTF16(other->name));
    checks_.Check(g_open_dialog->TextForDemo().contains(
                      u"If you have a recovery phrase, it stops working"),
                  "says_the_phrase_ends");
    // Made while the question shows: no page shows its words, which wait for the next to open.
    AskForUnlock(UnlockReason::kMakePhrase,
                 base::BindOnce(
                     [](DialogDemo* demo, std::optional<UnlockProof> proof) {
                       if (!proof) {
                         demo->LookAtPhrase({});
                         return;
                       }
                       SyncService::Get().MakeRecoveryPhrase(
                           *std::move(proof),
                           base::BindOnce(&DialogDemo::LookAtPhrase, base::Unretained(demo)));
                     },
                     base::Unretained(this)));
  }

  void LookAtPhrase(std::vector<std::string> words) {
    // For the restoring device's demo (--lb-sync-code), which has to be refused.
    LOG(WARNING) << "lb demo sync-remove: words " << base::JoinString(words, " ");
    checks_.Check(words.size() == 24, "made_a_phrase");
    SyncService::Get().RecoveryPhrase(
        base::BindOnce(&DialogDemo::PressRemove, base::Unretained(this)));
  }

  void PressRemove(std::optional<SyncPhraseInfo> phrase) {
    checks_.Check(phrase && phrase->made.by == SyncCame::By::kThisDevice &&
                      SyncService::Get().HasPendingRecoveryPhrase(),
                  "unseen_words_kept");
    removed_at_ = base::Time::Now();
    checks_.Check(g_open_dialog && g_open_dialog->ClickButtonForDemo(kRemove), "remove_clicked");
    until_ = removed_at_ + base::Seconds(60);
    WaitUntilRemoved();
  }

  // Until a check has ended since the removal and the page shows again.
  void WaitUntilRemoved() {
    const std::u16string text = g_open_dialog ? g_open_dialog->TextForDemo() : u"";
    const bool synced = SyncService::Get().last_synced() > removed_at_;
    if (g_open_dialog && base::Time::Now() < until_ && (!synced || !text.contains(kRoute))) {
      deadline_.Start(FROM_HERE, base::Seconds(1),
                      base::BindOnce(&DialogDemo::WaitUntilRemoved, base::Unretained(this)));
      return;
    }
    checks_.Check(synced, "synced_after");
    checks_.Check(text.contains(kPhraseNoneHeadline), "says_there_is_no_phrase");
    checks_.Check(!text.contains(kPhraseWrite) && !SyncService::Get().HasPendingRecoveryPhrase(),
                  "ended_words_not_shown");
    SyncService::Get().Devices(base::BindOnce(&DialogDemo::EndRemoving, base::Unretained(this)));
  }

  void EndRemoving(std::vector<SyncDeviceInfo> devices) {
    // Not by their number: one that joined elsewhere may have come with the same check.
    checks_.Check(!devices.empty() && !std::ranges::contains(devices, removed_, &SyncDeviceInfo::id),
                  "device_gone");
    LOG(WARNING) << "lb demo sync-remove: " << (checks_.ok ? "PASS" : "FAIL") << checks_.detail;
    delete this;
  }

  void OnDevices(std::vector<SyncDeviceInfo> devices) {
    if (devices.size() >= 2) {
      End(devices.size());
    }
  }

  void End(size_t devices) {
    LOG(WARNING) << "lb demo " << DemoName() << ": " << (devices >= 2 ? "PASS" : "FAIL")
                 << ": syncing in a group of " << (devices ? devices : 1) << " devices";
    SyncService::Get().RemoveObserver(this);
    deadline_.Stop();
    if (devices >= 2 && !own_copy_.empty()) {
      own_until_ = base::Time::Now() + base::Seconds(30);
      CheckOwnBookmark();
      return;
    }
    delete this;
  }

  // --lb-sync-own-copy: once in the group, its own bookmark stays (keep) or goes (replace).
  void CheckOwnBookmark() {
    bookmarks::BookmarkModel* model = Bookmarks();
    const bool has = model && model->IsBookmarked(GURL(kOwnBookmarkUrl));
    const bool keep = own_copy_ != "replace";
    if (has == keep || base::Time::Now() > own_until_) {
      LOG(WARNING) << "lb demo sync-type: own bookmark " << (keep ? "kept " : "replaced ")
                   << (has == keep ? "PASS" : "FAIL");
      delete this;
      return;
    }
    deadline_.Start(FROM_HERE, base::Seconds(1),
                    base::BindOnce(&DialogDemo::CheckOwnBookmark, base::Unretained(this)));
  }

  bookmarks::BookmarkModel* Bookmarks() {
    bookmarks::BookmarkModel* model = BookmarkModelFactory::GetForBrowserContext(profile_);
    return model && model->loaded() ? model : nullptr;
  }

  static constexpr char kOwnBookmarkUrl[] = "https://example.com/lb-own-copy-demo";

  const SyncDialogDemo demo_;
  const std::string code_;
  const std::string own_copy_;
  const raw_ptr<Profile> profile_;
  base::Time own_until_;
  bool pressed_ = false;
  // sync-turn-on's last checks: the dialog's changes counted, until when to wait, and whether
  // "Leaving…" showed without Done.
  bool counting_changes_ = false;
  int changes_ = 0;
  bool settled_ = false;
  base::Time until_;
  bool leaving_ok_ = false;
  // sync-type: the page before the code was entered, and its next step.
  std::u16string before_joining_;
  base::OneShotTimer joining_;
  // sync-remove: the checks so far, the devices before and when Remove was pressed.
  DemoChecks checks_;
  decltype(SyncDeviceInfo::id) removed_{};
  base::Time removed_at_;
  base::OneShotTimer deadline_;
  base::WeakPtrFactory<DialogDemo> weak_{this};
};

}  // namespace

void ShowSyncDialog(BrowserWindowInterface* browser) {
  if (g_open_dialog) {
    if (views::Widget* widget = g_open_dialog->GetWidget()) {
      widget->Activate();
    }
    return;
  }
  BrowserModalDialog::Show(std::make_unique<SyncDialog>(), browser);
}

void ShowSyncDevices(BrowserWindowInterface* browser, const std::u16string& note) {
  if (g_open_dialog) {
    g_open_dialog->GoToDevicesTab(note);
    ShowSyncDialog(browser);  // to the front
    return;
  }
  BrowserModalDialog::Show(std::make_unique<SyncDialog>(note), browser);
}

bool IsSyncDialogOpen() {
  return g_open_dialog != nullptr;
}

void RunSyncDialogDemo(BrowserWindowInterface* browser, SyncDialogDemo demo) {
  // Nobody is there to answer the system's dialog.
  SetUnlockSystemForDemo(std::make_unique<DemoUnlock>());
  ShowSyncDialog(browser);
  if (!g_open_dialog) {
    return;
  }
  switch (demo) {
    case SyncDialogDemo::kOpen:
      return;
    case SyncDialogDemo::kAddDevice:
      g_open_dialog->AddDevice();
      return;
    case SyncDialogDemo::kJoin:
    case SyncDialogDemo::kType:
    case SyncDialogDemo::kOffer:
    case SyncDialogDemo::kPhrase:
    case SyncDialogDemo::kRestore:
    case SyncDialogDemo::kData:
    case SyncDialogDemo::kTurnOn:
    case SyncDialogDemo::kRemove:
      // Deletes itself once it is over.
      new DialogDemo(demo,
                     base::CommandLine::ForCurrentProcess()->GetSwitchValueASCII(
                         kSyncDemoCodeSwitch),
                     browser->GetProfile());
      return;
  }
}

}  // namespace lb
