#!/usr/bin/env bash
# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
#
# Make Android's signing keys, once, on a maintainer's machine (android/README.md, "Signing keys").
#
#   android/scripts/signing-keys.sh create <android-app-signing|android-upload|fdroid-repo>
#   android/scripts/signing-keys.sh play-export <pepk.jar> <encryption public key> <out.zip>
#   android/scripts/signing-keys.sh upload-certificate <out.pem>
#
# create makes the key (RSA 4096, valid 30 years) in a PKCS12 keystore with a random password,
# stores it as Secrets Manager's little-browser/signing/<name> (keystore_base64, alias, password:
# the form sign.sh and fdroid-repo.sh read), and writes its certificate's SHA-256 to
# android/signing/<app|upload|fdroid-repo>-certificate.sha256, to commit. The key never touches
# the disk outside a private temporary folder. A secret that already has a value stops it: a
# replaced app signing key would leave every installed copy without updates.
#
# play-export encrypts the app signing key for Google Play (Play App Signing, "Use your own key":
# Play Console gives pepk.jar and the encryption public key), so Play delivers the app signed with
# the same key as our APK. pepk asks for the keystore's and the key's password: both are the one
# this prints.
#
# upload-certificate writes the upload key's certificate (PEM, public), which Play Console registers
# as the upload key, so Play takes bundles signed with it. It must be the one
# android/signing/upload-certificate.sha256 names.
#
# Needs aws (with secretsmanager GetSecretValue and PutSecretValue on the secret, which the
# infrastructure repository creates), keytool, jq and python3; play-export needs java. LB_AWS_REGION
# names the region. LB_SIGNING_KEYS_DIR names a folder to write <name>.json to in place of Secrets
# Manager (tests).
set -euo pipefail

ANDROID_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
REPO="$(dirname "$ANDROID_DIR")"
# shellcheck source=../../chromium/scripts/lib.sh
source "$REPO/chromium/scripts/lib.sh"   # die, aws_secret
# shellcheck source=keys.sh
source "$ANDROID_DIR/scripts/keys.sh"    # signing_secret, load_key, certificate_sha256

usage() {
  die "usage: signing-keys.sh create <android-app-signing|android-upload|fdroid-repo>, play-export <pepk.jar> <encryption public key> <out.zip>, or upload-certificate <out.pem>"
}

TMP="$(mktemp -d)"
trap 'rm -rf "${TMP:?}"' EXIT
chmod 700 "$TMP"

create() {
  local name="$1" pin alias pass existing
  case "$name" in
    android-app-signing) pin=app ;;
    android-upload) pin=upload ;;
    fdroid-repo) pin=fdroid-repo ;;
    *) usage ;;
  esac
  # A failed read stops here (set -e), rather than reading as "no key yet".
  existing="$(signing_secret "$name")"
  [ -z "$existing" ] ||
    die "little-browser/signing/$name already holds a key; it is never replaced"
  alias="$name"
  pass="$(python3 -c 'import secrets; print(secrets.token_urlsafe(32))')"
  export LB_KEY_PASS="$pass"
  keytool -genkeypair -keystore "$TMP/key.p12" -storetype PKCS12 -storepass:env LB_KEY_PASS \
    -keypass:env LB_KEY_PASS -alias "$alias" -keyalg RSA -keysize 4096 -validity 10950 \
    -dname "CN=Little Browser, O=Little Browser" >/dev/null 2>&1 ||
    die "keytool couldn't make the key"
  python3 -c '
import base64, json, os, sys
with open(sys.argv[1], "rb") as f:
    ks = base64.b64encode(f.read()).decode()
print(json.dumps({"keystore_base64": ks, "alias": sys.argv[2], "password": os.environ["LB_KEY_PASS"]}))
' "$TMP/key.p12" "$alias" > "$TMP/secret.json"
  local sha
  sha="$(keytool -list -v -keystore "$TMP/key.p12" -storetype PKCS12 -storepass:env LB_KEY_PASS \
    -alias "$alias" | certificate_sha256)"
  [[ "$sha" =~ ^[0-9a-f]{64}$ ]] || die "can't read the new certificate's SHA-256"
  if [ -n "${LB_SIGNING_KEYS_DIR:-}" ]; then
    (umask 077 && cp "$TMP/secret.json" "$LB_SIGNING_KEYS_DIR/$name.json")
  else
    aws --region "${LB_AWS_REGION:?}" secretsmanager put-secret-value \
      --secret-id "little-browser/signing/$name" --secret-string "file://$TMP/secret.json" >/dev/null
  fi
  mkdir -p "$ANDROID_DIR/signing"
  echo "$sha" > "$ANDROID_DIR/signing/$pin-certificate.sha256"
  echo "stored little-browser/signing/$name; its certificate's SHA-256, $sha, is in android/signing/$pin-certificate.sha256: commit it"
}

play_export() {
  local pepk="$1" enc="$2" out="$3"
  [ -f "$pepk" ] || die "no such file: $pepk"
  [ -f "$enc" ] || die "no such file: $enc"
  load_key android-app-signing "$TMP/app.p12"
  echo "pepk asks for the keystore's password and the key's: both are $KEY_PASS"
  java -jar "$pepk" --keystore="$TMP/app.p12" --alias="$KEY_ALIAS" \
    --output="$out" --include-cert --rsa-aes-encryption --encryption-key-path="$enc"
  echo "upload $out in Play Console (Setup > App signing)"
}

upload_certificate() {
  local out="$1" pin got
  pin="$(pinned_certificate upload)"
  load_key android-upload "$TMP/upload.p12"
  keytool -exportcert -rfc -keystore "$TMP/upload.p12" -storetype PKCS12 -storepass:env KEY_PASS \
    -alias "$KEY_ALIAS" -file "$TMP/upload.pem" >/dev/null
  got="$(keytool -printcert -file "$TMP/upload.pem" | certificate_sha256)"
  [ "$got" = "$pin" ] ||
    die "little-browser/signing/android-upload is certificate ${got:-none}, not android/signing/upload-certificate.sha256's"
  cp "$TMP/upload.pem" "$out"
  echo "wrote $out: register it in Play Console as the upload key's certificate"
}

case "${1:-}" in
  create) [ $# -eq 2 ] || usage; create "$2" ;;
  play-export) [ $# -eq 4 ] || usage; play_export "$2" "$3" "$4" ;;
  upload-certificate) [ $# -eq 2 ] || usage; upload_certificate "$2" ;;
  *) usage ;;
esac
