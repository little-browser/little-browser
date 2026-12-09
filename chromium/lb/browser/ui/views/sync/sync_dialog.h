// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_VIEWS_SYNC_SYNC_DIALOG_H_
#define LB_BROWSER_UI_VIEWS_SYNC_SYNC_DIALOG_H_

class BrowserWindowInterface;

namespace lb {

// Settings → Sync (docs/ux.md section 15) over `browser`: turning sync on, or joining a group by
// showing this device's QR code for a device of the group to scan, or by typing the code a
// computer of the group shows, or restoring a group from its recovery phrase; this group's devices
// (remove one), when this device last synced, adding a device with a QR code or a code to type
// ("Add ‹device›?" once it scanned or typed it), a switch for each kind of data, the recovery
// phrase (offered when sync is turned on; made, made again or removed later), turning sync off on
// this device, and a removed device's notice. If it is already open,
// it comes to the front.
void ShowSyncDialog(BrowserWindowInterface* browser);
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
};

// --lb-sidebar-demo=sync-dialog opens the dialog; =sync-pairing also presses "Add a device", so a
// QR code shows (sync must be on in the profile: run =sync first); =sync-join, with sync off,
// presses "Join with another device" and logs whether it asks for the code another device shows,
// with a field, Join and Cancel and no QR code of its own; =sync-offer, with sync on,
// shows a code to type, logs it, says yes to the computer that types it and logs whether it was
// added; =sync-type, with sync off, joins with the code in --lb-sync-code and logs whether it
// joined; =sync-phrase turns sync on if it is off, makes a recovery phrase and logs its words;
// =sync-restore, with sync off, restores with the recovery phrase in --lb-sync-code and logs
// whether it joined; =sync-data turns sync on if it is off, then clicks Open tabs' switch and logs
// whether open tabs turned off and the other kinds stayed on; =sync-turn-on, with sync off, presses
// Turn on sync and logs whether the Sync page then shows with the recovery phrase offered at its
// top. With --lb-ui-snapshot-dialog it is
// captured.
void RunSyncDialogDemo(BrowserWindowInterface* browser, SyncDialogDemo demo);

}  // namespace lb

#endif  // LB_BROWSER_UI_VIEWS_SYNC_SYNC_DIALOG_H_
