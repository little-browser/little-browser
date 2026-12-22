// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/extension_sync.h"

#include <map>
#include <memory>
#include <optional>
#include <set>
#include <string>
#include <utility>
#include <vector>

#include "base/functional/bind.h"
#include "base/memory/raw_ptr.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/one_shot_event.h"
#include "base/scoped_observation.h"
#include "base/strings/utf_string_conversions.h"
#include "base/time/time.h"
#include "base/timer/timer.h"
#include "chrome/browser/profiles/profile.h"
#include "components/crx_file/id_util.h"
#include "extensions/browser/extension_prefs.h"
#include "extensions/browser/extension_registrar.h"
#include "extensions/browser/extension_registry.h"
#include "extensions/browser/extension_registry_observer.h"
#include "extensions/browser/extension_system.h"
#include "extensions/browser/uninstall_reason.h"
#include "extensions/common/extension.h"
#include "extensions/common/extension_set.h"
#include "extensions/common/mojom/manifest.mojom-shared.h"
#include "lb/browser/importer/chromium_import.h"
#include "lb/browser/importer/extension_install.h"
#include "lb/browser/sync/keyed_sync.h"
#include "lb/browser/sync/mirror_rules.h"

namespace lb {
namespace {

using extensions::Extension;

constexpr char kKind[] = "extension";
constexpr base::TimeDelta kExportAfter = base::Seconds(2);
// An install that failed is tried again this much later.
constexpr base::TimeDelta kRetryAfter = base::Minutes(30);

// Whether `extension` is on the list: one the user installed from the Chrome Web Store.
bool Listed(const Extension& extension) {
  return extension.is_extension() && extension.from_webstore() &&
         extension.location() == extensions::mojom::ManifestLocation::kInternal &&
         !extension.was_installed_by_default();
}

class ExtensionMirror : public KeyedMirror, public extensions::ExtensionRegistryObserver {
 public:
  ExtensionMirror(Profile* profile,
                  extensions::ExtensionRegistry* registry,
                  base::OnceCallback<void(Profile*)> gone)
      : KeyedMirror(profile, kKind, SyncData::kExtensions, kExportAfter, std::move(gone)),
        registry_(registry) {
    observation_.Observe(registry);
    extensions::ExtensionSystem::Get(profile)->ready().Post(
        FROM_HERE, base::BindOnce(&ExtensionMirror::OnReady, self_weak_.GetWeakPtr()));
  }

 private:
  void OnReady() {
    ready_ = true;
    Sync();
  }

  // extensions::ExtensionRegistryObserver:
  void OnExtensionInstalled(content::BrowserContext*, const Extension* extension, bool) override {
    installs_.Forget(extension->id());
    Changed();
  }
  void OnExtensionUninstalled(content::BrowserContext*,
                              const Extension*,
                              extensions::UninstallReason) override {
    Changed();
  }
  void OnShutdown(extensions::ExtensionRegistry*) override {
    retry_timer_.Stop();
    ModelGone();
    observation_.Reset();
    registry_ = nullptr;
  }

  // KeyedMirror:
  // With extensions off (--disable-extensions), none is loaded: that is none of the user's
  // removing them.
  bool Loaded() const override {
    return ready_ && registry_ &&
           extensions::ExtensionRegistrar::Get(profile())->extensions_enabled();
  }

  // One still installed whose files couldn't be loaded this time wasn't removed.
  bool Removed(const std::string& id) override {
    return !extensions::ExtensionPrefs::Get(profile())->GetInstalledExtensionInfo(id);
  }

  std::optional<base::DictValue> Model() override {
    base::DictValue items;
    for (const scoped_refptr<const Extension>& extension :
         registry_->GenerateInstalledExtensionsSet()) {
      if (Listed(*extension)) {
        items.Set(extension->id(), base::DictValue().Set("name", extension->name()));
      }
    }
    return items;
  }

  base::DictValue Local() override {
    base::DictValue items = *Model();
    // One being installed, or whose install failed, is on the list already: it doesn't go as
    // gone (every other device would remove it).
    for (const auto& [id, name] : installs_.listed()) {
      if (!items.contains(id)) {
        items.Set(id, base::DictValue().Set("name", name));
      }
    }
    return items;
  }

  void Set(const std::string& id, const base::Value& value) override {
    if (!registry_ || registry_->GetInstalledExtension(id) || installs_.Has(id) ||
        !crx_file::id_util::IdIsValid(id)) {
      return;  // here already (its name is the store's), or on its way
    }
    const std::string* name = value.is_dict() ? value.GetDict().FindString("name") : nullptr;
    Install(id, name ? *name : std::string());
  }

  void Install(const std::string& id, const std::string& name) {
    if (!installs_.Start(id, name)) {
      return;
    }
    ExtensionToInstall install;
    install.id = id;
    install.name = base::UTF8ToUTF16(name);
    install.profile = profile()->GetWeakPtr();
    InstallExtensions({install}, base::BindOnce(&ExtensionMirror::InstallOver,
                                                self_weak_.GetWeakPtr(), id));
  }

  // A failed install keeps the extension listed (its record stays) and is tried again later.
  void InstallOver(const std::string& id, std::set<std::string> installed) {
    installs_.Ended(id, installed.contains(id));
    if (installs_.has_failed() && !retry_timer_.IsRunning() && registry_) {
      retry_timer_.Start(FROM_HERE, kRetryAfter,
                         base::BindOnce(&ExtensionMirror::Retry, base::Unretained(this)));
    }
    Changed();
  }

  void Retry() {
    if (!registry_) {
      return;
    }
    for (const auto& [id, name] : installs_.TakeFailed()) {
      if (registry_->GetInstalledExtension(id)) {
        installs_.Forget(id);
      } else {
        Install(id, name);
      }
    }
  }

  void Remove(const std::string& id) override {
    installs_.Forget(id);  // its record went: a failed install isn't tried again
    const Extension* extension = registry_ ? registry_->GetInstalledExtension(id) : nullptr;
    if (!extension || !Listed(*extension)) {
      return;
    }
    std::u16string error;
    extensions::ExtensionRegistrar::Get(profile())->UninstallExtension(
        id, extensions::UNINSTALL_REASON_SYNC, &error);
  }

  raw_ptr<extensions::ExtensionRegistry> registry_;
  bool ready_ = false;
  // Extensions from other computers being installed here, or whose install failed.
  ExtensionInstalls installs_;
  base::OneShotTimer retry_timer_;
  base::ScopedObservation<extensions::ExtensionRegistry, extensions::ExtensionRegistryObserver>
      observation_{this};
  base::WeakPtrFactory<ExtensionMirror> self_weak_{this};
};

}  // namespace

void StartExtensionSync() {
  static base::NoDestructor<KeyedMirrors> mirrors(base::BindRepeating(
      [](Profile* profile,
         base::OnceCallback<void(Profile*)> gone) -> std::unique_ptr<KeyedMirror> {
        extensions::ExtensionRegistry* registry = extensions::ExtensionRegistry::Get(profile);
        if (!registry) {
          return nullptr;
        }
        return std::make_unique<ExtensionMirror>(profile, registry, std::move(gone));
      }));
  mirrors->Start();
}

}  // namespace lb
