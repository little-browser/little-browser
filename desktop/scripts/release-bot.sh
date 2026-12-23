#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# CI release automation. Runs in GitLab CI as the project's bot.
#
#   desktop/scripts/release-bot.sh bump   new upstream release? push
#                                         bump/<ungoogled tag>-macos-<macOS tag>-linux-<Linux tag>,
#                                         with our patches' line numbers refreshed for it, and open
#                                         a merge request
#   desktop/scripts/release-bot.sh tag    tag the release for the Chromium version in VERSIONS, when
#                                         its pins differ from the previous commit's
#
# Needs LB_BOT_TOKEN: the bot user's access token (role Maintainer, scope write_repository), which
# GitLab gives only to jobs of the release-bot environment (.bot in .gitlab-ci.yml). Pushes made
# with CI_JOB_TOKEN can't be used: GitLab doesn't let it push, and its pushes start no pipelines.
# LB_DRY_RUN=1 prints the push instead of running it.
set -euo pipefail

DESKTOP="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CHROMIUM="$(cd "$DESKTOP/../chromium" && pwd)"
# shellcheck source=../../chromium/scripts/lib.sh
source "$CHROMIUM/scripts/lib.sh"

: "${CI_SERVER_HOST:?run in GitLab CI}" "${CI_PROJECT_PATH:?}" "${CI_DEFAULT_BRANCH:?}"
[ "${LB_DRY_RUN:-0}" = 1 ] || : "${LB_BOT_TOKEN:?set the LB_BOT_TOKEN CI/CD variable}"
REMOTE="https://lb-bot:${LB_BOT_TOKEN:-dry-run}@${CI_SERVER_HOST}/${CI_PROJECT_PATH}.git"

git config user.name "${LB_BOT_NAME:-Little Browser bot}"
git config user.email "${LB_BOT_EMAIL:-bot@users.noreply.$CI_SERVER_HOST}"

push() {
  if [ "${LB_DRY_RUN:-0}" = 1 ]; then echo "dry run: git push <remote> $*"; else git push "$REMOTE" "$@"; fi
}

# fetch_tarball: the pinned Chromium tarball, where check_patches.py reads it, its SHA-256 checked
# against the one published next to it.
fetch_tarball() {
  local cache="$DESKTOP/build/download_cache" file="chromium-$CHROMIUM_VERSION-lite.tar.xz" url want
  url="https://commondatastorage.googleapis.com/chromium-browser-official/$file"
  mkdir -p "$cache" && download "$url.hashes" "$cache/$file.hashes" && download "$url" "$cache/$file" || return 1
  want="$(awk '$1 == "sha256" { print $2 }' "$cache/$file.hashes")"
  if [ -z "$want" ] || [ "$(sha256_of "$cache/$file")" != "$want" ]; then
    rm -f "${cache:?}/$file"
    echo "$file doesn't match its published checksum" >&2
    return 1
  fi
}

# refresh_patches: rewrite the line numbers of our patches' hunks that moved (check_patches.py
# --refresh), for each desktop platform. A patch that needs more than that, or anything that can't
# be fetched, is left for the merge request's patch check to report: the bump goes ahead. Only
# clones and downloads, so no one else's script runs in the job that holds LB_BOT_TOKEN.
refresh_patches() {
  local entry name
  # shellcheck source=../../chromium/VERSIONS
  source "$CHROMIUM/VERSIONS"
  mkdir -p "$DESKTOP/third_party"
  if ! (clone_at https://github.com/ungoogled-software/ungoogled-chromium "$UNGOOGLED_TAG" \
      "$DESKTOP/third_party/ungoogled-chromium" && fetch_tarball); then
    echo "patches not refreshed: couldn't fetch Chromium $CHROMIUM_VERSION" >&2
    return 0
  fi
  for entry in "$DESKTOP"/platforms/*.sh; do
    name="$(basename "$entry" .sh)"
    (load_platform "$DESKTOP/platforms" "$name" &&
      clone_at "$PLATFORM_REPO_URL" "$PLATFORM_TAG" "$DESKTOP/third_party/$PLATFORM_REPO" &&
      python3 -I "$CHROMIUM/scripts/check_patches.py" --platform "$name" --refresh) ||
      echo "$name's patches need a person" >&2
  done
}

# pin_value <key> <pins>: the key's value in version_pins' output.
pin_value() {
  sed -n "s/^$1=//p" <<<"$2"
}

# moved_pins <old pins>: the ungoogled-chromium and platform repo tags that differ from the old
# pins' (version_pins' output), as "<repo> <old> to <new>", or "<repo> at <new>" for a pin the old
# file didn't have, comma-separated. For a bump that keeps the Chromium version, whose title names
# these rather than a Chromium version every platform already builds.
moved_pins() {
  local old="$1" pin key name was joined=""
  for pin in UNGOOGLED_TAG:ungoogled-chromium UNGOOGLED_MACOS_TAG:"macOS repo" \
      UNGOOGLED_LINUX_TAG:"Linux repo"; do
    key="${pin%%:*}" name="${pin#*:}"
    was="$(pin_value "$key" "$old")"
    if [ -z "$was" ]; then
      joined+="$name at ${!key}, "
    elif [ "$was" != "${!key}" ]; then
      joined+="$name $was to ${!key}, "
    fi
  done
  printf '%s' "${joined%, }"
}

bump() {
  # The pins before the bump, read as the build scripts read them.
  local old_pins
  old_pins="$(version_pins "$CHROMIUM/VERSIONS")"
  "$DESKTOP/scripts/upstream.sh" --write
  if git diff --quiet -- "$CHROMIUM/VERSIONS"; then return 0; fi
  local old_chromium old_released
  old_chromium="$(pin_value CHROMIUM_VERSION "$old_pins")"
  old_released="$(grep -E "$RELEASED_PINS" <<<"$old_pins" || true)"
  # shellcheck source=../../chromium/VERSIONS
  source "$CHROMIUM/VERSIONS"
  local branch="bump/$UNGOOGLED_TAG-macos-$UNGOOGLED_MACOS_TAG-linux-$UNGOOGLED_LINUX_TAG" behind=""
  # The branch exists while its merge request is open; once merged, VERSIONS on main is current.
  if git ls-remote --exit-code --heads "$REMOTE" "refs/heads/$branch" >/dev/null 2>&1; then
    echo "$branch already exists; nothing to do"
    return 0
  fi
  refresh_patches
  # A platform repo that hasn't tagged the release yet: its patches that no longer apply need our
  # rebased copies in desktop/carried/<platform> before this merges (its patch check says which).
  # A new Chromium version: the title leads with it, then names each such repo and the older tag
  # it stays on, so that tag doesn't read as the platform's Chromium version. Any other bump keeps
  # the Chromium version (a new ungoogled-chromium revision, or a platform repo tagging a newer
  # release or catching up): the title names the tags that move, the Chromium version only as what
  # stays, and the repos still behind it.
  local title="Chromium $CHROMIUM_VERSION" stale=() joined same="" mac_at="at $UNGOOGLED_MACOS_TAG"
  local linux_at="at $UNGOOGLED_LINUX_TAG"
  if [ "$old_chromium" = "$CHROMIUM_VERSION" ]; then
    same=1 mac_at=behind linux_at=behind
    title="$(moved_pins "$old_pins"), on Chromium $CHROMIUM_VERSION"
  fi
  tag_is_for "$UNGOOGLED_MACOS_TAG" "$UNGOOGLED_TAG" ||
    { behind+=" macOS"; stale+=("macOS repo still $mac_at"); }
  tag_is_for "$UNGOOGLED_LINUX_TAG" "$UNGOOGLED_TAG" ||
    { behind+=" Linux"; stale+=("Linux repo still $linux_at"); }
  if [ ${#stale[@]} -gt 0 ]; then
    printf -v joined '%s, ' "${stale[@]}"
    title+=" (${joined%, })"
  fi
  # upstream.sh deletes the carried copies of a platform that has caught up.
  git add -A -- "$CHROMIUM/VERSIONS"
  if git ls-files --error-unmatch -- "$DESKTOP/carried" >/dev/null 2>&1; then
    git add -A -- "$DESKTOP/carried"
  fi
  # Merging tags a release when a released pin moves (as `tag` decides): a new Chromium version
  # tags its first release, any other its next one; a bump of unreleased platforms' pins tags none.
  local note="Opened by the upstream-watch job. Merging it tags the release."
  if [ "$old_released" = "$(released_pins "$CHROMIUM/VERSIONS")" ]; then
    note="Opened by the upstream-watch job. Merging it tags no release: only pins of platforms with no releases yet move."
  elif [ -n "$same" ]; then
    note="Opened by the upstream-watch job. Merging it tags the next release of Chromium $CHROMIUM_VERSION."
  fi
  note+=$'\n\n'"Chromium $CHROMIUM_VERSION, built on every platform with ungoogled-chromium $UNGOOGLED_TAG."
  note+=$'\n'"Platform repos (build scripts and platform patches): macOS $UNGOOGLED_MACOS_TAG, Linux $UNGOOGLED_LINUX_TAG."
  if ! git diff --quiet -- "$CHROMIUM/patches" "$DESKTOP/patches"; then
    git add -u -- "$CHROMIUM/patches" "$DESKTOP/patches"
    note+=$'\n\n'"Our patches' hunks that moved have their line numbers refreshed"
    note+=$'\n'"(chromium/scripts/check_patches.py --refresh)."
  fi
  if [ -n "$behind" ]; then
    note+=$'\n\n'"Not tagged by its platform's repo yet:$behind. Rebase that platform's patches that"
    note+=$'\n'"no longer apply into desktop/carried/<platform>/patches (chromium/scripts/check_patches.py"
    note+=$'\n'"--platform <name> says which), with its pinned tag in desktop/carried/<platform>/TAG."
  fi
  # Carried copies made for another tag than the one this bump pins (a repo still behind moved to
  # a newer tag): its patches and series may have changed, and fetch.sh stops until they're checked.
  local entry platform tag made_for
  for entry in "$DESKTOP"/platforms/*.sh; do
    platform="$(basename "$entry" .sh)"
    [ -e "$DESKTOP/carried/$platform" ] || continue
    tag="$(load_platform "$DESKTOP/platforms" "$platform" && printf '%s' "$PLATFORM_TAG")"
    made_for="$(carried_tag "$DESKTOP/carried/$platform")"
    [ "$made_for" != "$tag" ] || continue
    note+=$'\n\n'"desktop/carried/$platform was made for its repo's tag ${made_for:-(none: no TAG file)}, not $tag:"
    note+=$'\n'"check its copies and series against $tag, rebase what changed, then write $tag to"
    note+=$'\n'"desktop/carried/$platform/TAG."
  done
  git commit -s -q -m "desktop: $title" -m "$note"
  push "HEAD:refs/heads/$branch" \
    -o merge_request.create \
    -o "merge_request.target=$CI_DEFAULT_BRANCH" \
    -o "merge_request.title=$title" \
    -o merge_request.label=chromium-bump \
    -o merge_request.remove_source_branch
}

# The pins a release is built from: Chromium's and those of the platforms whose builds are
# released (macOS). A pin of a platform with no releases yet (Linux) makes no release; its pin
# joins this list when its builds are released.
RELEASED_PINS='^(CHROMIUM_VERSION|UNGOOGLED_TAG|UNGOOGLED_MACOS_TAG)='

# released_pins <VERSIONS file>: its pins (version_pins) that RELEASED_PINS names.
released_pins() {
  version_pins "$1" | grep -E "$RELEASED_PINS" || true
}

# pins_changed <commit>: whether VERSIONS' released pins differ from those at <commit> (fetched;
# the job clones one commit deep). A comment, the file moving, or a pin of a platform with no
# releases changes none. A commit without the file counts as changed.
pins_changed() {
  local before="$1" old
  git fetch -q --depth=1 origin "$before" || die "can't fetch the previous commit $before"
  old="$(git show "$before:chromium/VERSIONS" 2>/dev/null ||
    git show "$before:desktop/VERSIONS" 2>/dev/null || true)"
  [ -n "$old" ] || return 0
  [ "$(released_pins <(printf '%s\n' "$old"))" != "$(released_pins "$CHROMIUM/VERSIONS")" ]
}

# v<CHROMIUM_VERSION>-<revision>: -1 for a new Chromium version, else the next free revision. Past
# the last revision release_revision takes (10) it tags nothing and fails: the release needs a
# Chromium version of its own.
tag() {
  # shellcheck source=../../chromium/VERSIONS
  source "$CHROMIUM/VERSIONS"
  if [ -n "${CI_COMMIT_BEFORE_SHA:-}" ] && ! pins_changed "$CI_COMMIT_BEFORE_SHA"; then
    echo "VERSIONS' pins are as at $CI_COMMIT_BEFORE_SHA; no release"
    return 0
  fi
  local tags last next
  tags="$(git ls-remote --tags --refs "$REMOTE")" || die "can't list the release tags"
  last="$(printf '%s\n' "$tags" | sed 's#.*refs/tags/##' |
    grep -E "^v${CHROMIUM_VERSION//./\\.}-[0-9]+$" | sed 's/.*-//' | sort -n | tail -1 || true)"
  next="v$CHROMIUM_VERSION-$(( ${last:-0} + 1 ))"
  (release_revision "${next#v}" "$CHROMIUM_VERSION") >/dev/null 2>&1 ||
    die "$CHROMIUM_VERSION has no free revision left after -$last"
  # -f: a run whose push failed leaves its tag in the checkout, which the next one may reuse. The
  # push isn't forced, so a published tag never moves.
  git tag -f -a "$next" -m "Little Browser $next (ungoogled-chromium $UNGOOGLED_TAG; macOS $UNGOOGLED_MACOS_TAG, Linux $UNGOOGLED_LINUX_TAG)"
  push "refs/tags/$next"
  echo "tagged $next"
}

case "${1:-}" in
  bump) bump ;;
  tag) tag ;;
  *) echo "usage: release-bot.sh bump|tag" >&2; exit 1 ;;
esac
