#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Build the sccache our Chromium builds use and install it as <bin-dir>/sccache: its crates.io
# release, checked against the pinned SHA-256, with our patches (chromium/sccache/*.patch, in name
# order), and only the S3 cache (CI's; the local disk cache needs no feature). CI's Linux build
# hosts run it (desktop/scripts/linux-build-host.sh), and so does a machine that reads CI's cache
# (android/README.md, "CI's compiler cache"). Needs cargo, Rust 1.91 or later. Tested by
# test_build_sccache.py.
#
#   chromium/scripts/build-sccache.sh <bin-dir>
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
# shellcheck source=chromium/scripts/lib.sh
source "$here/lib.sh"

SCCACHE_VERSION=0.21.0
SCCACHE_SHA256=f8c8beac42122890043ba20c1ec26cbbf38c59e3bda1734c24aeee3153f4621f

[ $# -eq 1 ] || { echo "usage: build-sccache.sh <bin-dir>" >&2; exit 1; }
bin_dir="$1"
command -v cargo >/dev/null || die "building sccache needs cargo (Rust 1.91 or later)"

tmp="$(mktemp -d)"
trap 'rm -rf "${tmp:?}"' EXIT
crate="$tmp/sccache-$SCCACHE_VERSION.crate"
download "https://static.crates.io/crates/sccache/sccache-$SCCACHE_VERSION.crate" "$crate" \
  || die "couldn't download sccache-$SCCACHE_VERSION.crate from crates.io"
[ "$(sha256_of "$crate")" = "$SCCACHE_SHA256" ] \
  || die "sccache-$SCCACHE_VERSION.crate doesn't match its pinned SHA-256"
tar -xzf "$crate" -C "$tmp"
src="$tmp/sccache-$SCCACHE_VERSION"
shopt -s nullglob
for p in "$here/../sccache/"*.patch; do
  patch -s -p1 -F 0 -d "$src" < "$p" || die "$(basename "$p") doesn't apply to sccache $SCCACHE_VERSION"
done
# Upstream's code warns without its default features: the log is shown only if the build fails.
cargo build --quiet --release --locked --no-default-features --features s3 \
  --manifest-path "$src/Cargo.toml" --target-dir "$tmp/target" 2> "$tmp/cargo.log" \
  || { cat "$tmp/cargo.log" >&2; die "sccache $SCCACHE_VERSION didn't build"; }
mkdir -p "$bin_dir"
install -m 0755 "$tmp/target/release/sccache" "$bin_dir/sccache"
"$bin_dir/sccache" --version
