#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Look for an ungoogled-chromium release newer than chromium/VERSIONS.
#
#   desktop/scripts/upstream.sh           print the newest usable release and whether it is newer
#   desktop/scripts/upstream.sh --write   also rewrite chromium/VERSIONS to it
#
# The release is ungoogled-chromium's newest tag "<chromium version>-<rev>". Each desktop platform's
# repo takes its newest tag for that release, "<that tag>" or "<that tag>.<platform rev>"
# (tag_is_for, chromium/scripts/lib.sh), or, while it hasn't tagged it yet, its newest tag for an
# older release: then our rebased copies of its patches that no longer apply are in
# desktop/carried/<platform> (fetch.sh, check_patches.py). No platform waits for another, and a
# newer platform tag alone also counts as an update. --write also deletes the carried copies of a
# platform whose repo has tagged the release. The Windows repo joins when its build exists.
# Tested by desktop/scripts/test_upstream.py, which gives the tags as files (LB_UPSTREAM_TAGS, one
# file per repo, named as the repo), its own VERSIONS (LB_VERSIONS) and carried folder
# (LB_CARRIED).
set -euo pipefail

DESKTOP="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSIONS="${LB_VERSIONS:-$DESKTOP/../chromium/VERSIONS}"
CARRIED="${LB_CARRIED:-$DESKTOP/carried}"
# shellcheck source=../../chromium/VERSIONS
source "$VERSIONS"
# shellcheck source=../../chromium/scripts/lib.sh
source "$DESKTOP/../chromium/scripts/lib.sh"

UG_REPO=https://github.com/ungoogled-software/ungoogled-chromium
MAC_REPO=https://github.com/ungoogled-software/ungoogled-chromium-macos
LINUX_REPO=https://github.com/ungoogled-software/ungoogled-chromium-portablelinux

WRITE=0
case "${1:-}" in
  --write) WRITE=1 ;;
  "") ;;
  *) echo "usage: upstream.sh [--write]" >&2; exit 1 ;;
esac

tags() {
  if [ -n "${LB_UPSTREAM_TAGS:-}" ]; then
    cat "$LB_UPSTREAM_TAGS/$(basename "$1")"
  else
    git ls-remote --tags --refs "$1" | sed 's#.*refs/tags/##'
  fi
}

# newest_for <ug tag> <platform tags> <pinned tag>: the platform's newest tag for that
# ungoogled-chromium release or an older one; the pinned tag if it has none.
newest_for() {
  local t
  while read -r t; do
    if tag_is_for "$t" "$1" || release_older "$t" "$1"; then echo "$t"; return; fi
  done < <(sort -V -r <<<"$2")
  echo "$3"
}

ug_tags="$(tags "$UG_REPO" | grep -E '^[0-9]+(\.[0-9]+){3}-[0-9]+$' || true)"
mac_tags="$(tags "$MAC_REPO" | grep -E '^[0-9]+(\.[0-9]+){3}-[0-9]+\.[0-9]+$' || true)"
linux_tags="$(tags "$LINUX_REPO" | grep -E '^[0-9]+(\.[0-9]+){3}-[0-9]+(\.[0-9]+)?$' || true)"
[ -n "$ug_tags" ] && [ -n "$mac_tags" ] && [ -n "$linux_tags" ] ||
  { echo "error: could not list upstream tags" >&2; exit 1; }

# tail, not sort -r | head: head stops reading after one line, and the sort still writing gets
# SIGPIPE, which pipefail turns into a silent exit 141.
new_ug="$(sort -V <<<"$ug_tags" | tail -1)"
new_mac="$(newest_for "$new_ug" "$mac_tags" "$UNGOOGLED_MACOS_TAG")"
new_linux="$(newest_for "$new_ug" "$linux_tags" "${UNGOOGLED_LINUX_TAG:-}")"
new_chromium="${new_ug%-*}"
echo "pinned:   $UNGOOGLED_TAG (macOS $UNGOOGLED_MACOS_TAG, Linux ${UNGOOGLED_LINUX_TAG:-none})"
echo "upstream: $new_ug (macOS $new_mac, Linux $new_linux)"
for platform in "macOS $new_mac" "Linux $new_linux"; do
  tag_is_for "${platform#* }" "$new_ug" ||
    echo "${platform%% *}'s repo hasn't tagged $new_ug yet: its patches that no longer apply are carried"
done

# Newer: a newer ungoogled-chromium tag, or the same one with a newer platform tag, or a
# platform's first pin (a platform joining). An upstream behind the pins (a pinned tag taken back)
# is no update.
if release_older "$new_ug" "$UNGOOGLED_TAG"; then echo "up to date"; exit 0; fi
if [ "$new_ug" = "$UNGOOGLED_TAG" ] &&
   ! release_older "$UNGOOGLED_MACOS_TAG" "$new_mac" &&
   [ -n "${UNGOOGLED_LINUX_TAG:-}" ] &&
   ! release_older "$UNGOOGLED_LINUX_TAG" "$new_linux"; then
  echo "up to date"
  exit 0
fi
echo "update available: Chromium $new_chromium"

if [ "$WRITE" = 1 ]; then
  sed -i.bak \
    -e "s/^CHROMIUM_VERSION=.*/CHROMIUM_VERSION=$new_chromium/" \
    -e "s/^UNGOOGLED_TAG=.*/UNGOOGLED_TAG=$new_ug/" \
    -e "s/^UNGOOGLED_MACOS_TAG=.*/UNGOOGLED_MACOS_TAG=$new_mac/" \
    -e "s/^UNGOOGLED_LINUX_TAG=.*/UNGOOGLED_LINUX_TAG=$new_linux/" \
    "$VERSIONS"
  rm -f "$VERSIONS.bak"
  # A pin the file doesn't have yet (a platform joining) is added at its end.
  for pin in "CHROMIUM_VERSION=$new_chromium" "UNGOOGLED_TAG=$new_ug" \
             "UNGOOGLED_MACOS_TAG=$new_mac" "UNGOOGLED_LINUX_TAG=$new_linux"; do
    grep -q "^${pin%%=*}=" "$VERSIONS" || echo "$pin" >> "$VERSIONS"
  done
  echo "wrote $VERSIONS"
  # A platform whose repo has tagged the release needs our copies of its patches no more.
  for platform in "mac $new_mac" "linux $new_linux"; do
    if tag_is_for "${platform#* }" "$new_ug" && [ -e "$CARRIED/${platform%% *}" ]; then
      rm -rf "${CARRIED:?}/${platform%% *}"
      echo "deleted $CARRIED/${platform%% *}: its repo has tagged $new_ug"
    fi
  done
fi
