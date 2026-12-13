#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Builds the iOS app and runs every iOS test (docs/ios-ui.md, "Testing"): lb-core-ffi's cargo
# checks and tests, LBRules' tests on this Mac, the scripts' tests and the gate, then the app's
# unit and UI tests on an iPhone simulator. CI's ios-arm64 job runs it. It leaves a debug build of
# lb-core in ios/LBCore; run build-core.sh again for a release build.
#
#   ios/scripts/test.sh [simulator name]   default: an iPhone of the newest iOS runtime

set -euo pipefail

IOS="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

(
  cd "$IOS/lb-core-ffi"
  cargo fmt --check
  cargo clippy --locked --all-targets -- -D warnings
  cargo test --locked
)
swift test --package-path "$IOS/LBRules"
python3 -m unittest discover -s "$IOS/scripts" -p 'test_*.py'
python3 "$IOS/scripts/check_ios_tests.py"
"$IOS/scripts/build-core.sh" --debug

if [[ -n "${1:-}" ]]; then
  destination="platform=iOS Simulator,name=$1"
  echo "Testing on $1"
else
  if ! picked="$(xcrun simctl list -j devices available | python3 "$IOS/scripts/pick_simulator.py")"; then
    echo "No iPhone simulator of iOS 18 or later: install the iOS platform (xcodebuild -downloadPlatform iOS)" >&2
    exit 1
  fi
  destination="platform=iOS Simulator,id=${picked%%$'\t'*}"
  echo "Testing on ${picked#*$'\t'}"
fi
rm -rf "${IOS:?}"/build/*.xcresult
xcodebuild test \
  -project "$IOS/LittleBrowser.xcodeproj" \
  -scheme LittleBrowser \
  -destination "$destination" \
  -derivedDataPath "$IOS/build/DerivedData" \
  -resultBundlePath "$IOS/build/LittleBrowser-$(date +%Y%m%d-%H%M%S).xcresult" \
  -quiet
