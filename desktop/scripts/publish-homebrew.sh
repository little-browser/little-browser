#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Point the Homebrew cask at a newly published macOS build: rewrite Casks/little-browser.rb on the
# main branch of our tap, github.com/little-browser/homebrew-tap, from the releases.json the
# website reads (homebrew_cask.py), and push it if it changed. CI only (the
# `homebrew-macos-<arch>` job after that build's publish job).
#
#   desktop/scripts/publish-homebrew.sh <version> <build>      e.g. 157.0.8103.78-3 macos-arm64
#
# homebrew_cask.py reads releases.json until it lists the build and offers every architecture at
# least at the version the tap already has (CloudFront can serve an older copy for a while), so
# whichever architecture's job runs last leaves both right, and a job run again changes nothing.
#
# It pushes with the tap's deploy key, an SSH key with write access to that repository only, from
# Secrets Manager (little-browser/homebrew/tap-deploy-key), which the job reads through a role
# only v* tag jobs can assume. GitHub's host key is pinned, so nothing is trusted on first use.
# While the secret has no value yet, it prints the cask and pushes nothing.
#
# Needs LB_DOWNLOADS_URL, LB_HOMEBREW_TAP_URL (the tap's git address), LB_AWS_REGION, aws with
# that role, git, ssh and python3. LB_BOT_NAME and LB_BOT_EMAIL name the commit's author, as in
# release-bot.sh. LB_DRY_RUN=1 prints the new cask and reads no key and pushes nothing.
set -euo pipefail

DESKTOP="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CHROMIUM="$(cd "$DESKTOP/../chromium" && pwd)"
# shellcheck source=../../chromium/VERSIONS
source "$CHROMIUM/VERSIONS"
# shellcheck source=../../chromium/scripts/lib.sh
source "$CHROMIUM/scripts/lib.sh"   # die, release_revision, aws_secret

[ $# -eq 2 ] || die "usage: publish-homebrew.sh <version> <build>   (build: macos-arm64 or macos-x64)"
VERSION="$1"
BUILD="$2"
release_revision "$VERSION" "$CHROMIUM_VERSION" >/dev/null   # the form CI and the builds accept
[[ "$BUILD" =~ ^macos-(arm64|x64)$ ]] || die "the build is macos-arm64 or macos-x64, not $BUILD"
DRY="${LB_DRY_RUN:-0}"
# Checked before the EXIT trap below: bash 3.2 exits 0 when a ${VAR:?} check fails under one.
required=(LB_DOWNLOADS_URL)
[ "$DRY" = 1 ] || required+=(LB_HOMEBREW_TAP_URL LB_AWS_REGION)
for v in "${required[@]}"; do
  [ -n "${!v:-}" ] || die "$v is not set"
done
BOT_NAME="${LB_BOT_NAME:-Little Browser bot}"
BOT_EMAIL="${LB_BOT_EMAIL:-bot@users.noreply.${CI_SERVER_HOST:-gitlab.com}}"
SECRET=little-browser/homebrew/tap-deploy-key
# GitHub's published ed25519 host key (https://api.github.com/meta), as the GitHub mirror pins it.
GITHUB_HOST_KEY="github.com ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIOMqqnkVzrm0SdG6UOoqKLsabgH5C9okWi0dh2l9GKJl"

TMP="$(mktemp -d)"
trap 'rm -rf "${TMP:?}"' EXIT

# cask [<tap's cask>]: the new cask on stdout, once releases.json lists the build.
cask() {
  python3 -I "$DESKTOP/scripts/homebrew_cask.py" "$LB_DOWNLOADS_URL" "$VERSION" "$BUILD" "$@"
}

if [ "$DRY" = 1 ]; then
  cask > "$TMP/little-browser.rb"
  echo "dry run: the cask would be"
  cat "$TMP/little-browser.rb"
  exit 0
fi

# ---------------------------------------------------------------------------------- the deploy key
key="$(aws_secret "$LB_AWS_REGION" "$SECRET")"
if [ -z "$key" ]; then
  cask > "$TMP/little-browser.rb"
  echo "warning: $SECRET has no value yet, so the tap isn't updated. The cask would be:" >&2
  cat "$TMP/little-browser.rb"
  exit 0
fi
(umask 077 && printf '%s\n' "$key" > "$TMP/key")
unset key
printf '%s\n' "$GITHUB_HOST_KEY" > "$TMP/known_hosts"
export GIT_SSH_COMMAND="ssh -i $TMP/key -o IdentitiesOnly=yes -o StrictHostKeyChecking=yes -o UserKnownHostsFile=$TMP/known_hosts"

# ----------------------------------------------------------------------------------- the tap's main
# Its main branch, whatever the repository's default: a new, empty tap has none yet, and the
# first push creates it.
tap="$TMP/tap"
git init --quiet "$tap"
git -C "$tap" remote add origin "$LB_HOMEBREW_TAP_URL"
heads="$(git -C "$tap" ls-remote --heads origin refs/heads/main)" || die "can't reach $LB_HOMEBREW_TAP_URL"
if [ -n "$heads" ]; then
  git -C "$tap" fetch --quiet --depth 1 origin main
  git -C "$tap" checkout --quiet -B main FETCH_HEAD
else
  git -C "$tap" symbolic-ref HEAD refs/heads/main
fi

# ------------------------------------------------------------------------------------- the push
mkdir -p "$tap/Casks"
cask "$tap/Casks/little-browser.rb" > "$TMP/little-browser.rb"
cp "$TMP/little-browser.rb" "$tap/Casks/little-browser.rb"
git -C "$tap" add Casks/little-browser.rb
if git -C "$tap" diff --cached --quiet; then
  echo "the cask already offers this; nothing to push"
  exit 0
fi
git -C "$tap" -c user.name="$BOT_NAME" -c user.email="$BOT_EMAIL" \
  commit --quiet -m "little-browser $VERSION ($BUILD)"
git -C "$tap" push --quiet origin HEAD:refs/heads/main
echo "pushed the cask for $BUILD $VERSION to $LB_HOMEBREW_TAP_URL"
