// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/unlock/boot_clock.h"

#include "base/threading/platform_thread.h"
#include "build/build_config.h"
#include "testing/gtest/include/gtest/gtest.h"

#if BUILDFLAG(IS_APPLE)
#include <mach/mach_time.h>
#endif

namespace lb {
namespace {

TEST(BootClockTest, GoesOn) {
  const base::TimeDelta before = SinceBoot();
  EXPECT_TRUE(before.is_positive());
  base::PlatformThread::Sleep(base::Milliseconds(20));
  const base::TimeDelta passed = SinceBoot() - before;
  EXPECT_GE(passed, base::Milliseconds(19));
  EXPECT_LT(passed, base::Minutes(1));
}

#if BUILDFLAG(IS_APPLE)
// A computer that sleeps with its lid shut has its user away all that time: mach_absolute_time, which
// base::TimeTicks can be, stops then.
TEST(BootClockTest, CountsTheTimeAsleep) {
  mach_timebase_info_data_t base;
  ASSERT_EQ(mach_timebase_info(&base), KERN_SUCCESS);
  const double nanoseconds =
      static_cast<double>(mach_continuous_time()) * base.numer / base.denom;
  EXPECT_LT((SinceBoot() - base::Nanoseconds(nanoseconds)).magnitude(), base::Seconds(1));
}
#endif

}  // namespace
}  // namespace lb
