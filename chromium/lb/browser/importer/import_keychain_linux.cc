// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include <memory>
#include <optional>
#include <string>
#include <utility>

#include "base/command_line.h"
#include "base/environment.h"
#include "base/memory/scoped_refptr.h"
#include "base/message_loop/message_pump_type.h"
#include "base/nix/xdg_util.h"
#include "base/threading/thread.h"
#include "base/time/time.h"
#include "dbus/bus.h"
#include "lb/browser/importer/chromium_import.h"
#include "lb/browser/importer/import_choices.h"
#include "lb/browser/importer/import_keyring_linux.h"
#include "lb/core_bridge/lib.rs.h"

namespace lb {

namespace {

// How long the keyring's unlock prompt, or KWallet's, may stay open.
constexpr base::TimeDelta kUnlockWait = base::Minutes(2);

// What the made-up keyring of a demo's folder gives every browser.
constexpr char kMadeUpKeyringPassword[] = "lb-import";

// KDE's KWallet, where Chromium keeps its key on KDE (as its key provider picks it by desktop),
// or null elsewhere.
struct KWalletDaemon {
  const char* service;
  const char* path;
};
std::optional<KWalletDaemon> KWalletForDesktop() {
  std::unique_ptr<base::Environment> env = base::Environment::Create();
  switch (base::nix::GetDesktopEnvironment(env.get())) {
    case base::nix::DESKTOP_ENVIRONMENT_KDE6:
      return KWalletDaemon{"org.kde.kwalletd6", "/modules/kwalletd6"};
    case base::nix::DESKTOP_ENVIRONMENT_KDE5:
      return KWalletDaemon{"org.kde.kwalletd5", "/modules/kwalletd5"};
    case base::nix::DESKTOP_ENVIRONMENT_KDE3:
    case base::nix::DESKTOP_ENVIRONMENT_KDE4:
      return KWalletDaemon{"org.kde.kwalletd", "/modules/kwalletd"};
    default:
      return std::nullopt;
  }
}

}  // namespace

// Linux: `service` is the Secret Service item's `application`, which names the KWallet entry too
// (lb::core::kwallet_entry); `account` is unused. Never null: without the keyring's password the
// cookies the browser wrote without one still open (CookieScheme::kLinux).
std::optional<std::string> ReadImportKeychainPassword(const std::string& service,
                                                      const std::string& account) {
  if (ReadsMadeUpImportKeychain(*base::CommandLine::ForCurrentProcess())) {
    return kMadeUpKeyringPassword;
  }
  // A bus of its own, its calls on a D-Bus thread of its own, so the keyring's answer to its
  // prompt (a signal) comes while this blocking thread waits.
  base::Thread dbus_thread("LBImportKeyring");
  if (!dbus_thread.StartWithOptions(base::Thread::Options(base::MessagePumpType::IO, 0))) {
    return std::string();
  }
  dbus::Bus::Options options;
  options.bus_type = dbus::Bus::SESSION;
  options.connection_type = dbus::Bus::PRIVATE;
  options.dbus_task_runner = dbus_thread.task_runner();
  auto bus = base::MakeRefCounted<dbus::Bus>(std::move(options));
  std::string password = ReadKeyringPassword(bus.get(), service, kUnlockWait);
  if (password.empty()) {
    if (std::optional<KWalletDaemon> kwallet = KWalletForDesktop()) {
      password = ReadKWalletPassword(bus.get(), kwallet->service, kwallet->path,
                                     std::string(core::kwallet_folder(service)),
                                     std::string(core::kwallet_entry(service)), kUnlockWait);
    }
  }
  bus->ShutdownOnDBusThreadAndBlock();
  return password;
}

}  // namespace lb
