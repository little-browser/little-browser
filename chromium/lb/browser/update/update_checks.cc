// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/update/update_checks.h"

namespace lb {

bool MayCheckForUpdates(Updater updater, std::string_view app_id) {
  switch (updater) {
    case Updater::kExtensions:
      return true;
    case Updater::kComponents:
      return app_id == kWidevineCdmComponentId;
    case Updater::kOther:
      return false;
  }
  return false;
}

}  // namespace lb
