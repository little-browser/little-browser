#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Pack a release build for signing on another Mac (package-macos.sh --input): a gzipped tarball
# of out/Default's Little Browser.app (out/Default-<arch> for another architecture than this
# Mac's), the args.gn it was built with, whose release revision package-macos.sh checks, and the
# entitlements of the tree it was built in, which the app and Chromium's helpers are signed with
# (the Widevine CDM's helper's are the signing Mac's checkout's, desktop/entitlements).
#
#   desktop/scripts/pack-macos-build.sh <arch> <tarball>
#
# CI's x64 build packs its app this way, and the Apple silicon Mac signs it (docs/design.md §13).
set -euo pipefail

DESKTOP="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CHROMIUM="$(cd "$DESKTOP/../chromium" && pwd)"
# shellcheck source=../../chromium/scripts/lib.sh
source "$CHROMIUM/scripts/lib.sh"   # die, host_arch, out_dir
PLATFORM_REPO="$(sed -n 's/^PLATFORM_REPO="\(.*\)"$/\1/p' "$DESKTOP/platforms/mac.sh")"

[ $# -eq 2 ] || die "usage: pack-macos-build.sh <arch> <tarball>"
ARCH="$1"
TARBALL="$2"
OUT="$DESKTOP/build/src/$(out_dir Default "$ARCH" "$(host_arch)")"
ENT="$DESKTOP/third_party/$PLATFORM_REPO/entitlements"
[ -d "$OUT/Little Browser.app" ] || die "no release build at $OUT/Little Browser.app"
[ -f "$OUT/args.gn" ] || die "no args.gn in $OUT"
[ -d "$ENT" ] || die "no entitlements in $ENT: run desktop/scripts/fetch.sh first"

mkdir -p "$(dirname "$TARBALL")"
# Symbolic links stay links: the framework's Versions/Current and its top-level links are some.
tar -czf "$TARBALL.part" -C "$OUT" "Little Browser.app" args.gn -C "$(dirname "$ENT")" entitlements
mv "$TARBALL.part" "$TARBALL"
echo "packed $OUT for signing elsewhere: $TARBALL ($(du -h "$TARBALL" | cut -f1))"
