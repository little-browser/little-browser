// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_SPACE_SYNC_H_
#define LB_BROWSER_SYNC_SPACE_SYNC_H_

#include "base/functional/callback_forward.h"

namespace lb {

// Spaces follow sync (docs/design.md section 8.3, 8.9; docs/ux.md section 15): the spaces in Local
// State `lb.spaces` are mirrored into space records (name, icon, hue, the profile's sync id) in
// their order, and records from other devices are applied back, so every device has the same spaces
// in the same order. A space of a profile this browser doesn't have yet is left out here, and keeps
// its records.
//
// As with bookmarks, a local change exports a second later: what differs from the spaces last
// exported or applied, one removed since as a delete.
//
// Starts with sync (sync_service.cc). UI thread only.
void StartSpaceSync();

// This device's spaces meet the group's, once its profiles did and before its spaces go up
// (profile_sync.cc): each space the records have never had takes the id of the group's space with
// its name in its profile (lb-core's spaces::adopted_ids), its saved tabs and the windows showing
// it following, so the two are one space. Then `done`.
void MatchSpaces(base::OnceClosure done);

}  // namespace lb

#endif  // LB_BROWSER_SYNC_SPACE_SYNC_H_
