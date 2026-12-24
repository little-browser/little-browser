// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UNLOCK_BOOT_CLOCK_H_
#define LB_BROWSER_UNLOCK_BOOT_CLOCK_H_

#include "base/time/time.h"

namespace lb {

// The time since the device started, its sleep included, on a clock nobody can set: what the
// browser lock counts time away on (docs/design.md §7.14). base::TimeTicks stands still in sleep.
base::TimeDelta SinceBoot();

// Moves SinceBoot on from now, for the lock's demo.
void PassTimeForDemo(base::TimeDelta time);

}  // namespace lb

#endif  // LB_BROWSER_UNLOCK_BOOT_CLOCK_H_
