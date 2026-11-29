// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_IMPORTER_IMPORT_APP_ICON_H_
#define LB_BROWSER_IMPORTER_IMPORT_APP_ICON_H_

#include <cstdint>
#include <string>

#include "base/containers/span.h"
#include "ui/gfx/image/image_skia.h"

namespace lb {

// A browser's app icon for the import dialog, sized to `size` DIP square, or an empty image when
// there is none (the dialog then shows a generic icon). macOS: the icon of the installed app with
// the bundle id `app_id` (`png` is unused); Linux: `png`, the icon read with the source
// (ImportSource::icon_png). macOS: import_app_icon.mm; Linux: import_app_icon_linux.cc.
gfx::ImageSkia AppIconForAppId(const std::string& app_id, base::span<const uint8_t> png, int size);

}  // namespace lb

#endif  // LB_BROWSER_IMPORTER_IMPORT_APP_ICON_H_
