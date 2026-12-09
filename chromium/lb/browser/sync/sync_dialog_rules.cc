// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/sync_dialog_rules.h"

namespace lb {

SyncDialogOnChange OnSyncDialogChange(const SyncDialogState& dialog, bool in_no_group) {
  if (dialog.leaving) {
    return in_no_group ? SyncDialogOnChange::kJoin : SyncDialogOnChange::kStay;
  }
  if (dialog.adding || dialog.joining || dialog.asking || dialog.showing_result) {
    return SyncDialogOnChange::kStay;
  }
  return SyncDialogOnChange::kRedraw;
}

}  // namespace lb
