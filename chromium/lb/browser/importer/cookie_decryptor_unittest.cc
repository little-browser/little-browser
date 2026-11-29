// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/importer/cookie_decryptor.h"

#include <string>
#include <vector>

#include "base/containers/span.h"
#include "base/strings/string_number_conversions.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

std::vector<uint8_t> Bytes(std::string_view s) {
  return std::vector<uint8_t>(s.begin(), s.end());
}

// "hello" encrypted the way Chrome does on macOS with the keychain password "peanuts": "v10",
// then AES-128-CBC with the PBKDF2-HMAC-SHA1 key (salt "saltysalt", 1003 rounds) and an IV of 16
// spaces. Computed outside this code, with Python's hashlib and the openssl command.
constexpr uint8_t kChromeHello[] = {'v',  '1',  '0',  0x86, 0x90, 0xa7, 0xcb, 0x3c, 0x78, 0x71,
                                    0xd1, 0xa1, 0x60, 0x24, 0x46, 0x9c, 0xe3, 0x5b, 0x43};

TEST(CookieDecryptorTest, OpensChromesValues) {
  CookieDecryptor decryptor("peanuts", CookieScheme::kMac);
  std::optional<std::vector<uint8_t>> plain = decryptor.Decrypt(kChromeHello);
  ASSERT_TRUE(plain);
  EXPECT_EQ(*plain, Bytes("hello"));
}

TEST(CookieDecryptorTest, RoundTrips) {
  CookieDecryptor decryptor("a keychain password", CookieScheme::kMac);
  const std::vector<uint8_t> value = Bytes(std::string(40, 'x') + "session=abc");
  EXPECT_EQ(decryptor.Decrypt(decryptor.EncryptForTesting(value)), value);
}

TEST(CookieDecryptorTest, RefusesWhatItCantOpen) {
  CookieDecryptor right("right", CookieScheme::kMac);
  CookieDecryptor wrong("wrong", CookieScheme::kMac);
  const std::vector<uint8_t> encrypted = right.EncryptForTesting(Bytes("secret value 123"));
  EXPECT_FALSE(wrong.Decrypt(encrypted).has_value() &&
               *wrong.Decrypt(encrypted) == Bytes("secret value 123"));
  EXPECT_FALSE(right.Decrypt(Bytes("v11abcdefghijklmnop")));  // another scheme
  EXPECT_FALSE(right.Decrypt(Bytes("v10")));
  EXPECT_FALSE(right.Decrypt(Bytes("")));
  std::vector<uint8_t> damaged = encrypted;
  damaged.pop_back();
  EXPECT_FALSE(right.Decrypt(damaged));  // not a whole block
}

// "hello" encrypted the way Chrome does on Linux: AES-128-CBC with an IV of 16 spaces and the
// PBKDF2-HMAC-SHA1 key (salt "saltysalt", 1 round) of "peanuts" (no keyring, "v10"), of the
// keyring's password "keyring secret" ("v11"), and of an empty password ("v11" written while the
// keyring wasn't there). Computed outside this code, with Python's hashlib and the openssl
// command.
constexpr uint8_t kLinuxBasicHello[] = {'v',  '1',  '0',  0xce, 0x9b, 0x84, 0x9d, 0x98, 0x4a, 0x1c,
                                        0xed, 0xb8, 0xba, 0x4e, 0xea, 0x78, 0x2c, 0x26, 0x80};
constexpr uint8_t kLinuxKeyringHello[] = {'v',  '1',  '1',  0x46, 0x76, 0xe0, 0x73,
                                          0x0f, 0xbc, 0x04, 0x10, 0x6d, 0xed, 0xbc,
                                          0xf1, 0xa9, 0x18, 0xa1, 0x4a};
constexpr uint8_t kLinuxEmptyKeyHello[] = {'v',  '1',  '1',  0xaf, 0x02, 0x59, 0xa7,
                                           0x0d, 0x19, 0xcf, 0xbd, 0xb2, 0xbd, 0x90,
                                           0xb9, 0x82, 0x08, 0x39, 0x4a};

TEST(CookieDecryptorTest, OpensChromesLinuxValuesWithTheKeyringsPassword) {
  CookieDecryptor decryptor("keyring secret", CookieScheme::kLinux);
  EXPECT_EQ(decryptor.Decrypt(kLinuxKeyringHello), Bytes("hello"));
  // A browser that once ran without a keyring keeps those values.
  EXPECT_EQ(decryptor.Decrypt(kLinuxBasicHello), Bytes("hello"));
  EXPECT_EQ(decryptor.Decrypt(kLinuxEmptyKeyHello), Bytes("hello"));
}

TEST(CookieDecryptorTest, OpensChromesLinuxValuesWithoutAKeyring) {
  // No keyring item (--password-store=basic, or none running): "v10" values still open; values
  // that need the keyring's password don't.
  CookieDecryptor decryptor("", CookieScheme::kLinux);
  EXPECT_EQ(decryptor.Decrypt(kLinuxBasicHello), Bytes("hello"));
  EXPECT_EQ(decryptor.Decrypt(kLinuxEmptyKeyHello), Bytes("hello"));
  EXPECT_FALSE(decryptor.Decrypt(kLinuxKeyringHello).has_value() &&
               *decryptor.Decrypt(kLinuxKeyringHello) == Bytes("hello"));
}

TEST(CookieDecryptorTest, LinuxAndMacKeysDiffer) {
  // macOS's 1003 rounds open neither Linux value, and Linux's keys don't open macOS's.
  CookieDecryptor mac("peanuts", CookieScheme::kMac);
  CookieDecryptor linux_keys("peanuts", CookieScheme::kLinux);
  EXPECT_FALSE(mac.Decrypt(kLinuxBasicHello).has_value() &&
               *mac.Decrypt(kLinuxBasicHello) == Bytes("hello"));
  EXPECT_FALSE(linux_keys.Decrypt(kChromeHello).has_value() &&
               *linux_keys.Decrypt(kChromeHello) == Bytes("hello"));
}

TEST(CookieDecryptorTest, LinuxRoundTripsWithTheKeyringsKey) {
  CookieDecryptor decryptor("keyring secret", CookieScheme::kLinux);
  const std::vector<uint8_t> encrypted = decryptor.EncryptForTesting(Bytes("session=abc"));
  EXPECT_EQ(std::string(encrypted.begin(), encrypted.begin() + 3), "v11");
  EXPECT_EQ(decryptor.Decrypt(encrypted), Bytes("session=abc"));
  CookieDecryptor basic("", CookieScheme::kLinux);
  const std::vector<uint8_t> v10 = basic.EncryptForTesting(Bytes("session=abc"));
  EXPECT_EQ(std::string(v10.begin(), v10.begin() + 3), "v10");
  EXPECT_EQ(decryptor.Decrypt(v10), Bytes("session=abc"));
}

TEST(CookieDecryptorTest, AcceptPicksTheKeyWhenAWrongOnesPaddingChecksOut) {
  // A value written with the empty password's key (keys_[2]) that the keyring's key, tried
  // first, also "opens": its padding checks out by chance for about one value in 256. Without
  // `accept` that garbage would be the value; the domain hash tells the right key apart.
  CookieDecryptor decryptor("keyring secret", CookieScheme::kLinux);
  const std::string hash(32, 'h');
  for (int i = 0; i < 10000; ++i) {
    const std::vector<uint8_t> plain = Bytes(hash + "value " + base::NumberToString(i));
    const std::vector<uint8_t> encrypted = decryptor.EncryptForTesting(plain, /*key=*/2);
    std::optional<std::vector<uint8_t>> first = decryptor.Decrypt(encrypted);
    ASSERT_TRUE(first);
    if (*first == plain) {
      continue;  // the keyring's key didn't open it, as for most values
    }
    EXPECT_EQ(decryptor.Decrypt(encrypted,
                                [&](base::span<const uint8_t> p) {
                                  return p.size() >= hash.size() &&
                                         std::string(p.begin(), p.begin() + hash.size()) == hash;
                                }),
              plain);
    EXPECT_FALSE(decryptor.Decrypt(encrypted, [](base::span<const uint8_t>) { return false; }));
    return;
  }
  FAIL() << "no value whose padding the wrong key passes";
}

}  // namespace
}  // namespace lb
