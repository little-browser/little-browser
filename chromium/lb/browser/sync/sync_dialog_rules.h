// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_SYNC_DIALOG_RULES_H_
#define LB_BROWSER_SYNC_SYNC_DIALOG_RULES_H_

namespace lb {

// The desktop's Settings → Sync dialog (docs/ux.md section 15; ui/views/sync/sync_dialog.cc):
// what it does when sync's state changes or a check ends, as a plain rule. Unit tested in
// sync_dialog_rules_unittest.cc.

// What the dialog shows, as far as a change of sync's state goes.
struct SyncDialogState {
  bool adding = false;   // adding a device: its code, its question, "Adding…"
  bool joining = false;  // joining with a code, or restoring with a recovery phrase
  bool asking = false;   // a question the page asks, or a recovery phrase being made or shown
  // Why adding, joining or restoring didn't work, until one of its answers is pressed.
  bool showing_result = false;
  bool leaving = false;  // Join another group: "Leaving…", until this device is in no group
};

enum class SyncDialogOnChange {
  kStay,    // what it shows stays
  kRedraw,  // the page for sync's state is drawn again
  kJoin,    // left its group: Join another group goes on to joining
};

// `in_no_group`: sync is off, or another device removed this one (either way it can join).
SyncDialogOnChange OnSyncDialogChange(const SyncDialogState& dialog, bool in_no_group);

}  // namespace lb

#endif  // LB_BROWSER_SYNC_SYNC_DIALOG_RULES_H_
