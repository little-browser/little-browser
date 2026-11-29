// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#import <Cocoa/Cocoa.h>

#include "lb/browser/importer/import_app_icon.h"

#include "base/strings/sys_string_conversions.h"
#include "ui/gfx/image/image_skia_util_mac.h"

namespace lb {

gfx::ImageSkia AppIconForAppId(const std::string& app_id, base::span<const uint8_t> png, int size) {
  if (app_id.empty()) {
    return gfx::ImageSkia();
  }
  NSURL* app = [NSWorkspace.sharedWorkspace
      URLForApplicationWithBundleIdentifier:base::SysUTF8ToNSString(app_id)];
  if (!app) {
    return gfx::ImageSkia();
  }
  NSImage* icon = [NSWorkspace.sharedWorkspace iconForFile:app.path];
  if (!icon) {
    return gfx::ImageSkia();
  }
  return gfx::ImageSkiaFromResizedNSImage(icon, NSMakeSize(size, size));
}

}  // namespace lb
