#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Add a release's signed APK to our F-Droid repository, which keeps an APK from our website up to
# date: people add https://downloads.littlebrowser.app/fdroid/repo (with the repository key's
# fingerprint) to F-Droid, or to another F-Droid client, once. CI only (the manual
# `publish-android-<cpu>` jobs on release tags), with the release role.
#
#   android/scripts/fdroid-repo.sh <version> <LittleBrowser-android-<cpu>.apk>
#
# The repository is static files under fdroid/repo/ on the downloads host: the APKs, and the
# indexes fdroidserver writes and signs (index-v1.jar, entry.jar, index-v2.json). Each run reads
# the APKs there, adds this one as app.littlebrowser.browser_<version code>.apk, keeps the newest
# two of each CPU (the version code's last digit, version_code.py), and writes it all back but
# fdroidserver's run reports (status/). fdroidserver takes the date each APK was added, which
# F-Droid shows, from the index-v2.json it wrote before, so that comes down with the APKs. The
# app's description and screenshots come from the store listing, android/listing/ (play.py sends
# the same to Google Play).
#
# The repository key is little-browser/signing/fdroid-repo (keys.sh), and must be the one
# android/signing/fdroid-repo-certificate.sha256 names: F-Droid refuses a repository whose key
# changed. A run with another release's APK stops, as one does whose version code the repository
# already has as another file. The same APK again (a publish job run after it failed part way)
# writes the indexes again around it.
#
# Needs LB_DOWNLOADS_BUCKET, LB_DOWNLOADS_DISTRIBUTION and LB_DOWNLOADS_URL, aws, jq, python3,
# keytool and fdroidserver's `fdroid` (Ubuntu's fdroidserver package). LB_DRY_RUN=1 writes the
# repository and uploads nothing.
set -euo pipefail

ANDROID_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REPO="$(dirname "$ANDROID_DIR")"
# shellcheck source=../../chromium/VERSIONS
source "$REPO/chromium/VERSIONS"
# shellcheck source=../../chromium/scripts/lib.sh
source "$REPO/chromium/scripts/lib.sh"   # die, release_revision, aws_secret
# shellcheck source=keys.sh
source "$ANDROID_DIR/scripts/keys.sh"    # load_key, certificate_sha256, pinned_certificate

PACKAGE=app.littlebrowser.browser
KEEP=2   # releases of each CPU the repository offers

[ $# -eq 2 ] || die "usage: fdroid-repo.sh <version> <LittleBrowser-android-<cpu>.apk>"
VERSION="$1" APK="$2"
release_revision "$VERSION" "$CHROMIUM_VERSION" >/dev/null
[ -f "$APK" ] || die "no such file: $APK"
[[ "$(basename "$APK")" =~ ^LittleBrowser-android-(arm64|x64)\.apk$ ]] ||
  die "$APK is not LittleBrowser-android-<arm64 or x64>.apk (sign.sh's name)"
CPU="${BASH_REMATCH[1]}"
: "${LB_DOWNLOADS_BUCKET:?}" "${LB_DOWNLOADS_DISTRIBUTION:?}" "${LB_DOWNLOADS_URL:?}"
for tool in aws jq python3 keytool fdroid; do
  command -v "$tool" >/dev/null || die "fdroid-repo.sh needs $tool on PATH"
done
DRY="${LB_DRY_RUN:-0}"
CODE="$(python3 "$ANDROID_DIR/scripts/version_code.py" "$VERSION" "$CPU")"

TMP="$(mktemp -d)"
trap 'rm -rf "${TMP:?}"' EXIT
chmod 700 "$TMP"
WORK="$TMP/fdroid"
mkdir -p "$WORK/repo" "$WORK/metadata"

# The repository key, checked against its pin before anything is written.
load_key fdroid-repo "$TMP/repo.p12"
pin="$(pinned_certificate fdroid-repo)"
got="$(keytool -list -v -keystore "$TMP/repo.p12" -storetype PKCS12 -storepass:env KEY_PASS \
  -alias "$KEY_ALIAS" | certificate_sha256)"
[ "$got" = "$pin" ] ||
  die "little-browser/signing/fdroid-repo is certificate ${got:-none}, not android/signing/fdroid-repo-certificate.sha256's"

# fdroidserver's settings: the passwords stay in the environment. fdroidserver copies repo_icon,
# read from the folder it runs in, to repo/icons/.
cat > "$WORK/config.yml" <<EOF
repo_url: $LB_DOWNLOADS_URL/fdroid/repo
repo_name: Little Browser
repo_icon: icon.png
repo_description: >-
  Little Browser's own repository: the same signed builds as on littlebrowser.app and Google Play.
archive_older: 0
keystore: $TMP/repo.p12
repo_keyalias: $KEY_ALIAS
keystorepass: {env: KEY_PASS}
keypass: {env: KEY_PASS}
keydname: CN=Little Browser, O=Little Browser
make_current_version_link: false
EOF
chmod 600 "$WORK/config.yml"
cp "$REPO/branding/exports/android/play-store-512.png" "$WORK/icon.png"

# The app's details, and its description and screenshots from the store listing.
cat > "$WORK/metadata/$PACKAGE.yml" <<'EOF'
Categories:
  - Internet
License: MPL-2.0
AuthorName: Little Browser
WebSite: https://littlebrowser.app
SourceCode: https://github.com/little-browser/little-browser
IssueTracker: https://github.com/little-browser/little-browser/issues
Changelog: https://littlebrowser.app/releases/
AutoName: Little Browser
EOF
cp -R "$ANDROID_DIR/listing" "$WORK/metadata/$PACKAGE"
mkdir -p "$WORK/metadata/$PACKAGE/en-US/images"
cp "$REPO/branding/exports/android/play-feature-graphic.png" \
  "$WORK/metadata/$PACKAGE/en-US/images/featureGraphic.png"

# The repository's APKs as they are, and its index, which holds when each was added (none the
# first time).
aws s3 sync --only-show-errors "s3://$LB_DOWNLOADS_BUCKET/fdroid/repo/" "$WORK/repo/" \
  --exclude '*' --include "${PACKAGE}_*.apk"
if aws s3api head-object --bucket "$LB_DOWNLOADS_BUCKET" --key fdroid/repo/index-v2.json >/dev/null 2>&1; then
  aws s3 cp --only-show-errors "s3://$LB_DOWNLOADS_BUCKET/fdroid/repo/index-v2.json" \
    "$WORK/repo/index-v2.json"
fi
NEW="${PACKAGE}_$CODE.apk"
if [ -e "$WORK/repo/$NEW" ]; then
  cmp -s "$APK" "$WORK/repo/$NEW" ||
    die "$NEW is already in the F-Droid repository as another file; a release is never replaced"
  echo "$NEW is already in the F-Droid repository: writing its indexes again"
else
  cp "$APK" "$WORK/repo/$NEW"
fi

# Keep the newest $KEEP of each CPU.
REMOVED=()
while IFS= read -r old; do
  [ -n "$old" ] || continue
  rm -f "$WORK/repo/$old"
  REMOVED+=("$old")
done < <(python3 - "$WORK/repo" "$PACKAGE" "$KEEP" <<'PY'
import os, re, sys
repo, package, keep = sys.argv[1], sys.argv[2], int(sys.argv[3])
codes = sorted((int(m.group(1)) for n in os.listdir(repo)
                for m in [re.fullmatch(re.escape(package) + r"_(\d+)\.apk", n)] if m), reverse=True)
by_cpu = {}
for code in codes:
    by_cpu.setdefault(code % 10, []).append(code)
for kept in by_cpu.values():
    for code in kept[keep:]:
        print(f"{package}_{code}.apk")
PY
)
[ -e "$WORK/repo/$NEW" ] || die "$NEW is older than the F-Droid repository's newest $KEEP for $CPU"

(cd "$WORK" && fdroid update --pretty)
for f in index-v1.jar index-v2.json entry.jar; do
  [ -f "$WORK/repo/$f" ] || die "fdroid update wrote no repo/$f"
done
jq -e --arg p "$PACKAGE" --argjson c "$CODE" \
  'any(.packages[$p].versions[]; .manifest.versionCode == $c)' "$WORK/repo/index-v2.json" >/dev/null ||
  die "the new index doesn't list version code $CODE: is $APK release $VERSION's $CPU build?"

echo "F-Droid repository: $NEW added${REMOVED[*]+, ${REMOVED[*]} removed}"
if [ "$DRY" = 1 ]; then
  echo "dry run: the repository would be:"
  (cd "$WORK/repo" && find . -type f -not -path './status/*' | sort)
  exit 0
fi

# The APK first, then the indexes that point at it, then the APKs nothing lists any more, once
# CloudFront serves the new indexes. Those are only clutter, so failing to delete one warns.
aws s3 cp --only-show-errors "$WORK/repo/$NEW" "s3://$LB_DOWNLOADS_BUCKET/fdroid/repo/$NEW" \
  --content-type application/vnd.android.package-archive \
  --cache-control 'public, max-age=31536000, immutable'
aws s3 sync --only-show-errors "$WORK/repo/" "s3://$LB_DOWNLOADS_BUCKET/fdroid/repo/" \
  --exclude '*.apk' --exclude 'status/*' --cache-control 'public, max-age=300'
INVALIDATION="$(aws cloudfront create-invalidation --distribution-id "$LB_DOWNLOADS_DISTRIBUTION" \
  --paths '/fdroid/repo/*' --query 'Invalidation.Id' --output text)"
aws cloudfront wait invalidation-completed --distribution-id "$LB_DOWNLOADS_DISTRIBUTION" \
  --id "$INVALIDATION" ||
  echo "warning: CloudFront's invalidation $INVALIDATION hasn't completed; it serves the new index once it does" >&2
for old in ${REMOVED[@]+"${REMOVED[@]}"}; do
  aws s3 rm --only-show-errors "s3://$LB_DOWNLOADS_BUCKET/fdroid/repo/$old" ||
    echo "warning: couldn't delete fdroid/repo/$old, which no index lists" >&2
done
echo "published $LB_DOWNLOADS_URL/fdroid/repo"
