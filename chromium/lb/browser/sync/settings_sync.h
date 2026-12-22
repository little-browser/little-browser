// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_SETTINGS_SYNC_H_
#define LB_BROWSER_SYNC_SETTINGS_SYNC_H_

namespace lb {

// Each profile's settings that follow sync (docs/design.md section 8.3; docs/ux.md section 15),
// as setting records whose `profile` is the profile's sync id (lb-core's sync/settings.rs): its
// default search engine (Chromium's TemplateURLService), whether sites can show ads and whether
// playing videos pop out when the user switches away, with the sites where the user allowed or
// blocked each (the "ads" and "auto-picture-in-picture" content settings' defaults and the user's
// own exceptions). One the policy or an extension sets isn't synced, and one nobody chose doesn't
// go up.
//
// When sync is turned on, a setting the records have takes their value here and the others go up;
// after that a change here goes up a second later and one from another device is applied, a
// site's ads choice removed elsewhere being removed here.
//
// Starts with sync (sync_service.cc). UI thread only.
void StartSettingsSync();

}  // namespace lb

#endif  // LB_BROWSER_SYNC_SETTINGS_SYNC_H_
