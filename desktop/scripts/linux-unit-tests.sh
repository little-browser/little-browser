#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Run our unit tests (lb_unittests, lb_core_unittests) of a Linux release build, on a machine of
# that build's architecture.
#
#   LB_EXTRA_TARGETS="lb_unittests lb_core_unittests" desktop/scripts/build.sh [<arch>]
#   desktop/scripts/linux-unit-tests.sh [<arch>]   default: this machine's
#
# build.sh builds them, in the same build as the browser, so they share its compiler cache setup.
# Linux builds on x64 hosts only (desktop/platforms/linux.sh), so an arm64 build is in
# out/Default-arm64 wherever its tests run: CI builds it on an x64 runner and runs its tests on an
# arm64 one (linux-arm64-tests, with the build job's out/Default-arm64 as artifacts).
set -euo pipefail

DESKTOP="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CHROMIUM="$(cd "$DESKTOP/../chromium" && pwd)"
# shellcheck source=../../chromium/VERSIONS
source "$CHROMIUM/VERSIONS"
# shellcheck source=../../chromium/scripts/lib.sh
source "$CHROMIUM/scripts/lib.sh"
SRC="${LB_SRC:-$DESKTOP/build/src}"   # LB_SRC: a stand-in tree, for desktop/scripts/test_linux_ci.py

load_platform "$DESKTOP/platforms" linux
HOST="$(host_arch)"
ARCH="${1:-$HOST}"
check_arch "$ARCH"
[ "$ARCH" = "$HOST" ] ||
  die "the $ARCH tests run on an $ARCH machine, not this $HOST one (CI: linux-$ARCH-tests or linux-$ARCH)"
OUT="$SRC/$(out_dir Default "$ARCH" x64)"   # built on x64
TESTS=(lb_unittests lb_core_unittests)

for t in "${TESTS[@]}"; do
  [ -x "$OUT/$t" ] ||
    die "$OUT/$t isn't built: LB_EXTRA_TARGETS=\"${TESTS[*]}\" desktop/scripts/build.sh $ARCH"
done
for t in "${TESTS[@]}"; do
  log "$t ($ARCH)"
  "$OUT/$t"
done
