// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/archive_sync.h"

#include <memory>
#include <string>
#include <utility>
#include <vector>

#include "base/files/file_path.h"
#include "base/functional/bind.h"
#include "base/no_destructor.h"
#include "base/time/time.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/profiles/profile.h"
#include "components/prefs/pref_change_registrar.h"
#include "components/prefs/pref_service.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "lb/browser/spaces/archive_store.h"
#include "lb/browser/sync/keyed_sync.h"

namespace lb {
namespace {

constexpr char kKind[] = "archived_tab";
constexpr base::TimeDelta kExportAfter = base::Seconds(2);

PrefService& LocalState() {
  return *g_browser_process->local_state();
}

// One profile's share of the browser-wide archive (IsArchivedTabOf).
class ArchiveMirror : public KeyedMirror {
 public:
  ArchiveMirror(Profile* profile, base::OnceCallback<void(Profile*)> gone)
      : KeyedMirror(profile, kKind, SyncData::kOpenTabs, kExportAfter, std::move(gone)),
        dir_(profile->GetBaseName().AsUTF8Unsafe()) {
    registrar_.Init(&LocalState());
    registrar_.Add(kArchivePref, base::BindRepeating(&ArchiveMirror::OnArchiveChanged,
                                                     base::Unretained(this)));
    // A space moving to another profile moves its archived tabs with it.
    registrar_.Add(kSpacesPref, base::BindRepeating(&ArchiveMirror::OnArchiveChanged,
                                                    base::Unretained(this)));
    Sync();
  }

 private:
  void OnArchiveChanged() {
    if (!applying()) {
      Changed();
    }
  }

  // KeyedMirror: Local State is there from the start.
  bool Loaded() const override { return true; }

  base::DictValue Local() override {
    return ArchiveItemsOf(LocalState(), dir_, base::Time::Now());
  }

  void Set(const std::string& id, const base::Value& value) override {
    SetAll(base::DictValue().Set(id, value.Clone()));
  }

  // At once: the order of tabs archived together shows only in all of them.
  void SetAll(const base::DictValue& items) override {
    SetArchiveItems(LocalState(), dir_, items, base::Time::Now());
  }

  void Remove(const std::string& id) override {
    for (const ArchivedTab& tab : ReadArchive(LocalState(), base::Time())) {
      if (tab.id == id) {
        RemoveFromArchive(LocalState(), {id});
        return;
      }
    }
  }

  const std::string dir_;
  PrefChangeRegistrar registrar_;
};

}  // namespace

void StartArchiveSync() {
  static base::NoDestructor<KeyedMirrors> mirrors(base::BindRepeating(
      [](Profile* profile,
         base::OnceCallback<void(Profile*)> gone) -> std::unique_ptr<KeyedMirror> {
        return std::make_unique<ArchiveMirror>(profile, std::move(gone));
      }));
  mirrors->Start();
}

}  // namespace lb
