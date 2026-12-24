// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_VIEWS_SYNC_SYNC_DIALOG_H_
#define LB_BROWSER_UI_VIEWS_SYNC_SYNC_DIALOG_H_

#include <string>

class BrowserWindowInterface;

namespace lb {

// Settings → Sync (docs/ux.md section 15) over `browser`: turning sync on, or joining a group by
// typing the code a device of the group shows, or restoring a group from its recovery phrase;
// this group's devices (remove one), when this device last synced, adding a device with a code to
// type ("Add ‹device›?" once it typed it), a switch for each kind of data, the recovery
// phrase (offered when sync is turned on; made, made again or removed later), turning sync off on
// this device, and the notice of a removed device or one whose group is gone. If it is already
// open, it comes to the front.
void ShowSyncDialog(BrowserWindowInterface* browser);
// The same, at its Devices, saying `note` above them ("" for nothing): after a notice
// (sync_notice_dialog.h) removed the phrase or a device, or to look at the new ones.
void ShowSyncDevices(BrowserWindowInterface* browser, const std::u16string& note);
// Whether the sync dialog is open (the settings-sync demo).
bool IsSyncDialogOpen();

enum class SyncDialogDemo {
  kOpen,
  kAddDevice,
  kJoin,
  kType,
  kOffer,
  kPhrase,
  kRestore,
  kData,
  kTurnOn,
  kRemove,
};

// --lb-sidebar-demo=sync-dialog opens the dialog; =sync-pairing also presses "Add a device", so a
// code to type shows (sync must be on in the profile: run =sync first); =sync-join, with sync off,
// presses "Join with another device", answers Keep if it first asks what happens to this
// device's data, and logs whether it then asks for the code another device shows, with a field,
// Join and Cancel; =sync-offer, with sync on,
// shows a code to type, logs it, says yes to the computer that types it and logs whether it was
// added; =sync-type, with sync off, joins with the code in --lb-sync-code and logs whether it
// joined; =sync-phrase turns sync on if it is off, makes a recovery phrase and logs its words;
// =sync-restore, with sync off, restores with the recovery phrase in --lb-sync-code and logs
// whether it joined; =sync-data turns sync on if it is off, then clicks Open tabs' switch and logs
// whether open tabs turned off and the other kinds stayed on; =sync-turn-on, with sync off, presses
// Turn on sync and logs whether the Sync page then shows with the recovery phrase offered at its
// top and this device's platform on its row, then whether why adding failed stays after a check
// ends, then leaves the group to join another and logs whether "Leaving…" had no Done and joining
// followed; =sync-remove, with sync on in a group of two or more, removes another device through
// its question and logs whether the recovery phrase ended with it, its words shown by no page.
// With --lb-ui-snapshot-dialog it is captured.
void RunSyncDialogDemo(BrowserWindowInterface* browser, SyncDialogDemo demo);

}  // namespace lb

#endif  // LB_BROWSER_UI_VIEWS_SYNC_SYNC_DIALOG_H_
