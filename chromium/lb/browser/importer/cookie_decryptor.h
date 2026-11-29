// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_IMPORTER_COOKIE_DECRYPTOR_H_
#define LB_BROWSER_IMPORTER_COOKIE_DECRYPTOR_H_

#include <cstdint>
#include <optional>
#include <string_view>
#include <vector>

#include "base/containers/span.h"
#include "base/functional/function_ref.h"
#include "build/build_config.h"

namespace lb {

// How a Chrome-family browser encrypts its cookie values, as Chromium's os_crypt does on each
// platform. Either way the key is PBKDF2-HMAC-SHA1 of a password (salt "saltysalt", 16 bytes) and
// a value is a three-letter prefix followed by AES-128-CBC with an IV of 16 spaces. lb-core then
// strips the domain hash that newer files put first.
enum class CookieScheme {
  // "v10" with the key from the browser's "<name> Safe Storage" keychain password, 1003 rounds.
  kMac,
  // One round. "v11" with the key from the password the browser keeps in the desktop's keyring
  // (the Secret Service); "v10" with the key from "peanuts", which it uses when it runs without
  // a keyring (--password-store=basic). Either falls back to the key from an empty password, as
  // Chromium does for values written while the keyring wasn't there.
  kLinux,
};

// This platform's scheme.
inline constexpr CookieScheme kPlatformCookieScheme =
#if BUILDFLAG(IS_MAC)
    CookieScheme::kMac;
#else
    CookieScheme::kLinux;
#endif

class CookieDecryptor {
 public:
  // `password`: the keychain's (macOS) or the keyring's (Linux; empty when the browser keeps
  // none there, which leaves the values the other keys open).
  explicit CookieDecryptor(std::string_view password,
                           CookieScheme scheme = kPlatformCookieScheme);
  ~CookieDecryptor();

  // The plaintext of an `encrypted_value`; null when it isn't one these keys open (another
  // prefix, a wrong key, damaged data).
  std::optional<std::vector<uint8_t>> Decrypt(base::span<const uint8_t> encrypted) const;

  // The same, with the first key whose plaintext `accept` takes: a wrong key's padding checks
  // out by chance about once in 256 values, and `accept` (the domain hash) tells it apart.
  std::optional<std::vector<uint8_t>> Decrypt(
      base::span<const uint8_t> encrypted,
      base::FunctionRef<bool(base::span<const uint8_t>)> accept) const;

  // The reverse, for tests: a value as the browser writes it with the password's key.
  // `key` picks which of the keys, in the order they are tried.
  std::vector<uint8_t> EncryptForTesting(base::span<const uint8_t> plaintext,
                                         size_t key = 0) const;

 private:
  struct Key {
    std::string_view prefix;
    std::vector<uint8_t> key;
  };
  // Tried in order; the first is what EncryptForTesting writes unless told otherwise.
  std::vector<Key> keys_;
};

}  // namespace lb

#endif  // LB_BROWSER_IMPORTER_COOKIE_DECRYPTOR_H_
