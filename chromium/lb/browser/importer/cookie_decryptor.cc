// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/importer/cookie_decryptor.h"

#include <array>

#include "base/containers/span.h"
#include "base/strings/string_view_util.h"
#include "crypto/aes_cbc.h"
#include "third_party/boringssl/src/include/openssl/evp.h"

namespace lb {

namespace {

constexpr std::string_view kSalt = "saltysalt";
constexpr size_t kKeySize = 16;
constexpr uint32_t kMacIterations = 1003;
constexpr uint32_t kLinuxIterations = 1;
// The password Chromium on Linux uses without a keyring (os_crypt's "v10" there).
constexpr std::string_view kLinuxBasicPassword = "peanuts";

std::array<uint8_t, crypto::aes_cbc::kBlockSize> Iv() {
  std::array<uint8_t, crypto::aes_cbc::kBlockSize> iv;
  iv.fill(' ');
  return iv;
}

std::vector<uint8_t> DeriveKey(std::string_view password, uint32_t iterations) {
  std::vector<uint8_t> key(kKeySize);
  // BoringSSL directly: crypto::kdf's SHA-1 PBKDF2 is limited to a list of callers.
  PKCS5_PBKDF2_HMAC_SHA1(password.data(), password.size(),
                         reinterpret_cast<const uint8_t*>(kSalt.data()), kSalt.size(), iterations,
                         key.size(), key.data());
  return key;
}

}  // namespace

CookieDecryptor::CookieDecryptor(std::string_view password, CookieScheme scheme) {
  switch (scheme) {
    case CookieScheme::kMac:
      keys_.push_back({"v10", DeriveKey(password, kMacIterations)});
      break;
    case CookieScheme::kLinux:
      if (!password.empty()) {
        keys_.push_back({"v11", DeriveKey(password, kLinuxIterations)});
      }
      keys_.push_back({"v10", DeriveKey(kLinuxBasicPassword, kLinuxIterations)});
      keys_.push_back({"v11", DeriveKey("", kLinuxIterations)});
      keys_.push_back({"v10", DeriveKey("", kLinuxIterations)});
      break;
  }
}

CookieDecryptor::~CookieDecryptor() = default;

std::optional<std::vector<uint8_t>> CookieDecryptor::Decrypt(
    base::span<const uint8_t> encrypted) const {
  return Decrypt(encrypted, [](base::span<const uint8_t>) { return true; });
}

std::optional<std::vector<uint8_t>> CookieDecryptor::Decrypt(
    base::span<const uint8_t> encrypted,
    base::FunctionRef<bool(base::span<const uint8_t>)> accept) const {
  for (const Key& key : keys_) {
    if (encrypted.size() <= key.prefix.size() ||
        base::as_string_view(encrypted.first(key.prefix.size())) != key.prefix) {
      continue;
    }
    if (std::optional<std::vector<uint8_t>> plain =
            crypto::aes_cbc::Decrypt(key.key, Iv(), encrypted.subspan(key.prefix.size()));
        plain && accept(*plain)) {
      return plain;
    }
  }
  return std::nullopt;
}

std::vector<uint8_t> CookieDecryptor::EncryptForTesting(base::span<const uint8_t> plaintext,
                                                        size_t index) const {
  const Key& key = keys_.at(index);
  std::vector<uint8_t> out(key.prefix.begin(), key.prefix.end());
  std::vector<uint8_t> body = crypto::aes_cbc::Encrypt(key.key, Iv(), plaintext);
  out.insert(out.end(), body.begin(), body.end());
  return out;
}

}  // namespace lb
