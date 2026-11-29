// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/importer/import_app_icon.h"

#include "skia/ext/image_operations.h"
#include "third_party/skia/include/core/SkBitmap.h"
#include "ui/gfx/codec/png_codec.h"
#include "ui/gfx/image/image_skia_rep.h"

namespace lb {

gfx::ImageSkia AppIconForAppId(const std::string& app_id, base::span<const uint8_t> png, int size) {
  if (png.empty() || size <= 0) {
    return gfx::ImageSkia();
  }
  SkBitmap bitmap = gfx::PNGCodec::Decode(png);
  if (bitmap.isNull()) {
    return gfx::ImageSkia();
  }
  // Two representations, for screens at 1x and 2x, each from the theme's larger PNG.
  gfx::ImageSkia icon;
  for (float scale : {1.0f, 2.0f}) {
    const int pixels = static_cast<int>(size * scale);
    icon.AddRepresentation(gfx::ImageSkiaRep(
        skia::ImageOperations::Resize(bitmap, skia::ImageOperations::RESIZE_BEST, pixels, pixels),
        scale));
  }
  return icon;
}

}  // namespace lb
