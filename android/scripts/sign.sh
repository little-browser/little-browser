#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Sign a release's Android build: the APK with our app signing key, for downloads.littlebrowser.app
# and our F-Droid repository, and the App Bundle with our upload key, for Google Play, which
# re-signs what it delivers with its copy of the app signing key (Play App Signing). CI only (the
# `android-<cpu>-package` job on release tags).
#
#   android/scripts/sign.sh <cpu> <release> <out dir>
#
# Reads android/build/src/out/<cpu>/apks/ChromePublic.apk and .aab, as build.sh makes them for a
# release, and writes <out dir>/LittleBrowser-android-<cpu>.apk and .aab.
#
# The keys are little-browser/signing/android-app-signing and android-upload (keys.sh says where they come
# from: Secrets Manager, or LB_SIGNING_KEYS_DIR); signing-keys.sh makes them. A signed file must
# carry the certificate android/signing/<app|upload>-certificate.sha256 names, so a wrong key in a
# secret stops the release. A secret without a value stops it too: a release
# is never published with Chromium's public debug key.
#
# Needs aws, jq, apksigner, jarsigner, keytool and python3.
set -euo pipefail

ANDROID_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REPO="$(dirname "$ANDROID_DIR")"
# shellcheck source=../../chromium/VERSIONS
source "$REPO/chromium/VERSIONS"
# shellcheck source=../../chromium/scripts/lib.sh
source "$REPO/chromium/scripts/lib.sh"   # die, release_revision, aws_secret
# shellcheck source=keys.sh
source "$ANDROID_DIR/scripts/keys.sh"    # load_key, certificate_sha256, pinned_certificate

[ $# -eq 3 ] || die "usage: sign.sh <arm64|x64> <release> <out dir>"
CPU="$1" RELEASE="$2" OUT="$3"
case "$CPU" in arm64|x64) ;; *) die "usage: sign.sh <arm64|x64> <release> <out dir>" ;; esac
release_revision "$RELEASE" "$CHROMIUM_VERSION" >/dev/null
APKS="$ANDROID_DIR/build/src/out/$CPU/apks"
for f in ChromePublic.apk ChromePublic.aab; do
  [ -f "$APKS/$f" ] || die "no $APKS/$f: build.sh $CPU with LB_RELEASE=$RELEASE makes it"
done
for tool in apksigner jarsigner keytool jq python3; do
  command -v "$tool" >/dev/null || die "sign.sh needs $tool on PATH"
done

TMP="$(mktemp -d)"
trap 'rm -rf "${TMP:?}"' EXIT
chmod 700 "$TMP"

# The APK: apksigner replaces Chromium's debug signature with ours. For Chromium's oldest Android,
# 10 (API 29), it writes the v3 scheme alone, which every Android from 9 reads.
mkdir -p "$OUT"
APK="$OUT/LittleBrowser-android-$CPU.apk"
load_key android-app-signing "$TMP/android-app-signing.p12"
pin="$(pinned_certificate app)"
apksigner sign --ks "$TMP/android-app-signing.p12" --ks-type PKCS12 --ks-key-alias "$KEY_ALIAS" \
  --ks-pass env:KEY_PASS --key-pass env:KEY_PASS --v1-signing-enabled false \
  --v2-signing-enabled true --v3-signing-enabled true --min-sdk-version 29 --out "$APK" "$APKS/ChromePublic.apk"
rm -f "$APK.idsig"
# Each signer's certificate, one line each however apksigner names its signers ("Signer #1",
# or "V3.0 Signer:" from build-tools 37): one, the pinned one.
got="$(apksigner verify --min-sdk-version 29 --print-certs "$APK" |
  sed -nE 's/^(Signer #[0-9]+|V[0-9.]+ Signer:) certificate SHA-256 digest: //p' |
  tr -d ' :' | tr 'A-F' 'a-f' | sort -u)"
[ "$got" = "$pin" ] ||
  die "$APK is signed with certificate ${got:-none}, not android/signing/app-certificate.sha256's"

# The bundle: a JAR signature (Play reads no other on a bundle), on a copy without Chromium's.
AAB="$OUT/LittleBrowser-android-$CPU.aab"
python3 - "$APKS/ChromePublic.aab" "$TMP/unsigned.aab" <<'PY'
import re, sys, zipfile
signature = re.compile(r"META-INF/([^/]+\.(SF|RSA|DSA|EC)|MANIFEST\.MF)$", re.I)
with zipfile.ZipFile(sys.argv[1]) as src, zipfile.ZipFile(sys.argv[2], "w") as dst:
    for info in src.infolist():
        if not signature.fullmatch(info.filename):
            dst.writestr(info, src.read(info.filename))
PY
load_key android-upload "$TMP/android-upload.p12"
pin="$(pinned_certificate upload)"
jarsigner -keystore "$TMP/android-upload.p12" -storetype PKCS12 -storepass:env KEY_PASS \
  -keypass:env KEY_PASS -sigalg SHA256withRSA -digestalg SHA-256 -signedjar "$AAB" \
  "$TMP/unsigned.aab" "$KEY_ALIAS" >/dev/null
got="$(keytool -printcert -jarfile "$AAB" | certificate_sha256)"
[ "$got" = "$pin" ] ||
  die "$AAB is signed with certificate ${got:-none}, not android/signing/upload-certificate.sha256's"

echo "signed: $APK"
echo "signed: $AAB"
