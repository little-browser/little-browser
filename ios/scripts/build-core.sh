#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Builds lb-core for iOS (docs/ios-ui.md): ios/lb-core-ffi for arm64 devices and the arm64
# simulator, as ios/LBCore/LBCoreFFI.xcframework, and UniFFI's Swift for it as
# ios/LBCore/Sources/LBCore/LBCore.swift. The app links the LBCore package; both outputs are
# generated, never committed.
#
#   ios/scripts/build-core.sh [--debug]

set -euo pipefail

IOS="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
FFI="$IOS/lb-core-ffi"
PACKAGE="$IOS/LBCore"
TARGETS=(aarch64-apple-ios aarch64-apple-ios-sim)
# The oldest iOS the app runs on (docs/ios-ui.md); project.pbxproj says the same.
export IPHONEOS_DEPLOYMENT_TARGET=18.0
# Where library() looks, whatever target directory the developer's cargo uses.
export CARGO_TARGET_DIR="$FFI/target"

profile=release
cargo_profile=(--release)
if [[ "${1:-}" == "--debug" ]]; then
  profile=debug
  cargo_profile=()
elif [[ $# -gt 0 ]]; then
  echo "usage: $0 [--debug]" >&2
  exit 2
fi

for target in "${TARGETS[@]}"; do
  cargo build --locked --manifest-path "$FFI/Cargo.toml" --lib --target "$target" \
    ${cargo_profile[@]+"${cargo_profile[@]}"}
done

work="$FFI/target/ios"
rm -rf "${work:?}"
mkdir -p "$work/headers"
library() { echo "$FFI/target/$1/$profile/liblb_core_ffi.a"; }

# The Swift, its C header and the module map, read from the built library's metadata. The
# generator finds uniffi.toml through `cargo metadata`, which reads the current directory.
(
  cd "$FFI"
  cargo run --locked --features cli --bin uniffi-bindgen -- generate \
    --library "$(library aarch64-apple-ios-sim)" --language swift --out-dir "$work/generated"
)
cp "$work/generated/LBCoreFFI.h" "$work/headers/"
cp "$work/generated/LBCoreFFI.modulemap" "$work/headers/module.modulemap"

rm -rf "${PACKAGE:?}/LBCoreFFI.xcframework"
xcodebuild -create-xcframework \
  -library "$(library aarch64-apple-ios)" -headers "$work/headers" \
  -library "$(library aarch64-apple-ios-sim)" -headers "$work/headers" \
  -output "$PACKAGE/LBCoreFFI.xcframework"
mkdir -p "$PACKAGE/Sources/LBCore"
cp "$work/generated/LBCore.swift" "$PACKAGE/Sources/LBCore/LBCore.swift"
echo "Built $PACKAGE/LBCoreFFI.xcframework ($profile) and its Swift"
