// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/unlock/boot_clock.h"

#include <time.h>

#include "base/check_op.h"
#include "build/build_config.h"

namespace lb {
namespace {

base::TimeDelta g_passed_for_demo;

}  // namespace

base::TimeDelta SinceBoot() {
#if BUILDFLAG(IS_APPLE)
  // mach_continuous_time, in nanoseconds.
  constexpr clockid_t kClock = CLOCK_MONOTONIC_RAW;
#else
  constexpr clockid_t kClock = CLOCK_BOOTTIME;
#endif
  timespec now;
  CHECK_EQ(clock_gettime(kClock, &now), 0);
  return base::TimeDelta::FromTimeSpec(now) + g_passed_for_demo;
}

void PassTimeForDemo(base::TimeDelta time) {
  g_passed_for_demo += time;
}

}  // namespace lb
