// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/extension_sync.h"

#include <map>
#include <memory>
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
#include "chrome/browser/profiles/profile.h"
#include "components/crx_file/id_util.h"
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

namespace lb {
namespace {

using extensions::Extension;

constexpr char kKind[] = "extension";
constexpr base::TimeDelta kExportAfter = base::Seconds(2);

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
    installing_.erase(extension->id());
    Changed();
  }
  void OnExtensionUninstalled(content::BrowserContext*,
                              const Extension*,
                              extensions::UninstallReason) override {
    Changed();
  }
  void OnShutdown(extensions::ExtensionRegistry*) override {
    ModelGone();
    observation_.Reset();
    registry_ = nullptr;
  }

  // KeyedMirror:
  bool Loaded() const override { return ready_ && registry_; }

  base::DictValue Local() override {
    base::DictValue items;
    for (const scoped_refptr<const Extension>& extension :
         registry_->GenerateInstalledExtensionsSet()) {
      if (Listed(*extension)) {
        items.Set(extension->id(), base::DictValue().Set("name", extension->name()));
      }
    }
    // One being installed is on the list already: it doesn't go as gone meanwhile.
    for (const auto& [id, name] : installing_) {
      if (!items.contains(id)) {
        items.Set(id, base::DictValue().Set("name", name));
      }
    }
    return items;
  }

  void Set(const std::string& id, const base::Value& value) override {
    if (!registry_ || registry_->GetInstalledExtension(id) || installing_.contains(id) ||
        !crx_file::id_util::IdIsValid(id)) {
      return;  // here already (its name is the store's), or on its way
    }
    const std::string* name = value.is_dict() ? value.GetDict().FindString("name") : nullptr;
    installing_[id] = name ? *name : std::string();
    ExtensionToInstall install;
    install.id = id;
    install.name = base::UTF8ToUTF16(installing_[id]);
    install.profile = profile()->GetWeakPtr();
    // A failed install leaves the list as it is here, and the next change sends it up.
    InstallImportedExtensions(
        {install}, base::BindOnce(&ExtensionMirror::InstallOver, self_weak_.GetWeakPtr(), id));
  }

  void InstallOver(const std::string& id) {
    if (installing_.erase(id)) {
      Changed();
    }
  }

  void Remove(const std::string& id) override {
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
  // Extensions from other computers being installed here: their ids and names.
  std::map<std::string, std::string> installing_;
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
