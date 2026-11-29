// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/importer/import_app_icon.h"

#include <optional>
#include <vector>

#include "testing/gtest/include/gtest/gtest.h"
#include "third_party/skia/include/core/SkBitmap.h"
#include "third_party/skia/include/core/SkColor.h"
#include "ui/gfx/codec/png_codec.h"
#include "ui/gfx/image/image_skia_rep.h"

namespace lb {
namespace {

std::vector<uint8_t> Png(int size, SkColor color) {
  SkBitmap bitmap;
  bitmap.allocN32Pixels(size, size);
  bitmap.eraseColor(color);
  std::optional<std::vector<uint8_t>> png = gfx::PNGCodec::EncodeBGRASkBitmap(
      bitmap, /*discard_transparency=*/false);
  return png.value_or(std::vector<uint8_t>());
}

TEST(ImportAppIconLinuxTest, TheSourcesPngAtTheDialogsSizeForBothScales) {
  const std::vector<uint8_t> png = Png(256, SK_ColorRED);
  ASSERT_FALSE(png.empty());
  gfx::ImageSkia icon = AppIconForAppId("google-chrome.desktop", png, 32);
  ASSERT_FALSE(icon.isNull());
  EXPECT_EQ(icon.width(), 32);
  EXPECT_EQ(icon.height(), 32);
  EXPECT_TRUE(icon.HasRepresentation(1.0f));
  EXPECT_TRUE(icon.HasRepresentation(2.0f));
  EXPECT_EQ(icon.GetRepresentation(2.0f).GetBitmap().width(), 64);
  EXPECT_EQ(icon.GetRepresentation(1.0f).GetBitmap().getColor(16, 16), SK_ColorRED);
}

TEST(ImportAppIconLinuxTest, NoPngOrABrokenOneIsNoIcon) {
  // The dialog then shows its generic icon.
  EXPECT_TRUE(AppIconForAppId("google-chrome.desktop", {}, 32).isNull());
  const std::vector<uint8_t> broken = {0x89, 'P', 'N', 'G', 0, 1, 2};
  EXPECT_TRUE(AppIconForAppId("google-chrome.desktop", broken, 32).isNull());
  EXPECT_TRUE(AppIconForAppId("x.desktop", Png(16, SK_ColorBLUE), 0).isNull());
}

}  // namespace
}  // namespace lb
