# This Source Code Form is subject to the terms of the Mozilla Public
# License, v. 2.0. If a copy of the MPL was not distributed with this
# file, You can obtain one at https://mozilla.org/MPL/2.0/.
# shellcheck shell=bash
#
# Android's signing keys, for the scripts that use them (sign.sh, fdroid-repo.sh, signing-keys.sh):
# source it after chromium/scripts/lib.sh, with ANDROID_DIR set.
#
# A key is Secrets Manager's little-browser/signing/<name> (LB_AWS_REGION), a JSON object with
# keystore_base64 (a PKCS12 keystore), alias and password (the keystore's and the key's), or
# <name>.json in LB_SIGNING_KEYS_DIR when that names a folder (CI's copy, fetch-secrets.sh; tests).
# Its certificate's SHA-256 is pinned in android/signing/<pin>-certificate.sha256.

# signing_secret <name>: the key's JSON, or nothing while it has none. A failed read stops the
# run, so call it in an assignment of its own, never inside a test or another command's argument.
signing_secret() {
  if [ -n "${LB_SIGNING_KEYS_DIR:-}" ]; then
    cat "$LB_SIGNING_KEYS_DIR/$1.json" 2>/dev/null || true
  else
    aws_secret "${LB_AWS_REGION:?}" "little-browser/signing/$1"
  fi
}

# load_key <name> <keystore file>: the key's keystore decoded to <keystore file>, readable only by
# its owner, and its alias and password in KEY_ALIAS and KEY_PASS (exported, so the tools read it
# from the environment, never from their command line).
load_key() {
  local json
  json="$(signing_secret "$1")"
  [ -n "$json" ] || die "little-browser/signing/$1 has no key yet (android/README.md, \"Signing keys\")"
  jq -e '.keystore_base64 and .alias and .password' <<<"$json" >/dev/null 2>&1 ||
    die "little-browser/signing/$1 isn't a JSON object with keystore_base64, alias and password"
  (umask 077 && jq -r .keystore_base64 <<<"$json" | python3 -c '
import base64, sys
sys.stdout.buffer.write(base64.b64decode(sys.stdin.read()))' > "$2")
  KEY_ALIAS="$(jq -r .alias <<<"$json")"
  KEY_PASS="$(jq -r .password <<<"$json")"
  export KEY_ALIAS KEY_PASS
}

# certificate_sha256: the first certificate SHA-256 in keytool's output on stdin (-list -v,
# -printcert), as 64 lowercase hex digits.
certificate_sha256() {
  sed -n 's/^[[:space:]]*SHA256: //p' | head -1 | tr -d ' :' | tr 'A-F' 'a-f'
}

# pinned_certificate <pin>: the SHA-256 android/signing/<pin>-certificate.sha256 names.
pinned_certificate() {
  local file="$ANDROID_DIR/signing/$1-certificate.sha256" pin
  pin="$(tr -d ' :\n' < "$file" 2>/dev/null | tr 'A-F' 'a-f' || true)"
  [[ "$pin" =~ ^[0-9a-f]{64}$ ]] || die "$file doesn't hold a certificate's SHA-256 (signing-keys.sh writes it)"
  echo "$pin"
}
