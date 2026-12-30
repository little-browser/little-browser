#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Configure and build the Android APK from the tree prepared by fetch.sh.
#
#   android/scripts/build.sh [arm64|x64]   (default arm64; x64 for Intel and AMD Chromebooks and
#                                          x64 emulators)
#
# Output: android/build/src/out/<cpu>/apks/ChromePublic.apk, signed with Chromium's public debug
# key. GN args: android/args/android.gn. Then checks the APK (check_apk.py) and runs our Java's
# tests (lb_junit_tests), showing only a failing test's own output.
# LB_NINJA_FLAGS, LB_CC_WRAPPER and LB_RELEASE work as in desktop/scripts/build.sh. A release
# (LB_RELEASE) also gets its version code (version_code.py) and the App Bundle Google Play takes,
# apks/ChromePublic.aab, which sign.sh signs with the APK. A release also needs LB_GOOGLE_API_KEY,
# the Safe Browsing key (a CI variable), which it builds in as google_api_key; other builds have none.
set -euo pipefail

ANDROID_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REPO="$(dirname "$ANDROID_DIR")"
# shellcheck source=../../chromium/VERSIONS
source "$REPO/chromium/VERSIONS"
# shellcheck source=../../chromium/scripts/lib.sh
source "$REPO/chromium/scripts/lib.sh"
SRC="$ANDROID_DIR/build/src"

CPU="${1:-arm64}"
case "$CPU" in arm64|x64) ;; *) die "usage: build.sh [arm64|x64]" ;; esac
[ -d "$SRC" ] || die "run android/scripts/fetch.sh first"
check_python
check_google_api_key   # a release stops here without its Safe Browsing key
check_tree_links "$SRC" "$REPO"
check_release_tree "$SRC"
OUT_REL="out/$CPU"
OUT="$SRC/$OUT_REL"
mkdir -p "$OUT"
export PATH="$ANDROID_DIR/third_party/depot_tools:$PATH"

write_gn_args "$OUT" "$CPU" "$ANDROID_DIR/args/android.gn"
add_google_api_key "$OUT"   # a release only: Safe Browsing's threat lists
TARGETS=(chrome_public_apk lb_junit_tests)
if [ -n "${LB_RELEASE:-}" ]; then
  CODE="$(python3 "$ANDROID_DIR/scripts/version_code.py" "$LB_RELEASE" "$CPU")" || exit 1
  echo "lb_android_version_code = \"$CODE\"" >> "$OUT/args.gn"
  TARGETS+=(chrome_public_bundle)
fi
gn_build "$SRC" "$OUT_REL" gn third_party/ninja/ninja "${TARGETS[@]}"
echo "Built: $OUT/apks/ChromePublic.apk"
if [ -n "${LB_RELEASE:-}" ]; then echo "Built: $OUT/apks/ChromePublic.aab (version code $CODE)"; fi
# What people get asks for no advertising ID or ad services, nor for foreground services it never
# runs, opens no service of the browser's own to other apps, and has none of the developer leftovers
# our patches take out (check_apk.py names the patches).
BUILT=("$OUT/apks/ChromePublic.apk")
if [ -n "${LB_RELEASE:-}" ]; then BUILT+=("$OUT/apks/ChromePublic.aab"); fi   # Google Play's
python3 "$ANDROID_DIR/scripts/check_apk.py" "$SRC" "${BUILT[@]}"

# Our Java's Robolectric tests, on this host (chromium/lb/android/BUILD.gn). Quietly: every passing
# test's logging would fill CI's job log past its limit. A failure shows the output of each test
# that didn't pass (junit_failures.py); the rest is in the raw log the runner names.
log "lb_junit_tests"
JUNIT_OUTPUT="$OUT/lb_junit_tests.txt"
if ! "$OUT/bin/run_lb_junit_tests" -q > "$JUNIT_OUTPUT" 2>&1; then
  cat "$JUNIT_OUTPUT"
  python3 "$ANDROID_DIR/scripts/junit_failures.py" "$JUNIT_OUTPUT"
  die "lb_junit_tests failed"
fi
cat "$JUNIT_OUTPUT"
