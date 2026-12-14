// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UPDATE_UPDATE_CHECKS_H_
#define LB_BROWSER_UPDATE_UPDATE_CHECKS_H_

#include <string_view>

namespace lb {

// The Widevine CDM's component id (chrome/browser/component_updater/
// widevine_cdm_component_installer.cc).
inline constexpr char kWidevineCdmComponentId[] = "oimompecagnajdejgnnjijobebaeigek";

// Which updater asks for an update check, told apart by its product id
// (components/update_client/update_query_params.h).
enum class Updater {
  kExtensions,  // the Chrome Web Store's extensions (product id CRX)
  kComponents,  // Chromium's component updater (product id CHROME)
  kOther,
};

// Whether an update check for `app_id` may reach an update server (docs/design.md section 5).
// ungoogled-chromium stops every update_client check; desktop/patches/lb/update-checks.patch
// asks this instead. Extensions check the Chrome Web Store; of the component updater's
// components only the Widevine CDM is fetched and kept up to date, so that sites with protected
// media play; nothing else checks.
bool MayCheckForUpdates(Updater updater, std::string_view app_id);

}  // namespace lb

#endif  // LB_BROWSER_UPDATE_UPDATE_CHECKS_H_
