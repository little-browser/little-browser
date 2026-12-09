// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/views/copy_icon.h"

#include "components/vector_icons/vector_icons.h"
#include "ui/base/ui_base_features.h"

namespace lb {

const gfx::VectorIcon& CopyIcon() {
  return features::IsRoundedIconsEnabled() ? vector_icons::kContentCopyIcon
                                           : vector_icons::kContentCopyOldIcon;
}

}  // namespace lb
