// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/address_sync.h"

#include <memory>
#include <optional>
#include <string>
#include <utility>

#include "base/functional/bind.h"
#include "base/memory/raw_ptr.h"
#include "base/no_destructor.h"
#include "base/scoped_observation.h"
#include "base/time/time.h"
#include "chrome/browser/autofill/personal_data_manager_factory.h"
#include "chrome/browser/profiles/profile.h"
#include "components/autofill/core/browser/data_manager/addresses/address_data_manager.h"
#include "components/autofill/core/browser/data_manager/personal_data_manager.h"
#include "components/autofill/core/common/autofill_prefs.h"
#include "components/prefs/pref_change_registrar.h"
#include "components/prefs/pref_service.h"
#include "lb/browser/sync/address_records.h"
#include "lb/browser/sync/keyed_sync.h"
#include "lb/browser/sync/mirror_rules.h"

namespace lb {
namespace {

using autofill::AddressDataManager;
using autofill::AutofillProfile;

constexpr char kKind[] = "address";
constexpr base::TimeDelta kExportAfter = base::Seconds(2);

class AddressMirror : public KeyedMirror, public AddressDataManager::Observer {
 public:
  AddressMirror(Profile* profile,
                AddressDataManager* addresses,
                base::OnceCallback<void(Profile*)> gone)
      : KeyedMirror(profile, kKind, SyncData::kAddresses, kExportAfter, std::move(gone)),
        addresses_(addresses) {
    observation_.Observe(addresses);
    // Turning "Save and fill addresses" on or off starts or stops the mirror.
    pref_change_registrar_.Init(profile->GetPrefs());
    pref_change_registrar_.Add(
        autofill::prefs::kAutofillProfileEnabled,
        base::BindRepeating(&AddressMirror::Sync, base::Unretained(this)));
    Sync();
  }

 private:
  // AddressDataManager::Observer:
  void OnAddressDataChanged() override {
    if (applying()) {
      return;
    }
    Sync();  // the first load
    Changed();
  }

  // KeyedMirror: only while the profile saves and fills addresses. Chromium adds no address
  // while that is off, so the mirror would find the group's addresses missing here and delete
  // them; it waits instead, and meets the records when it is turned on.
  bool Loaded() const override {
    return addresses_->has_initial_load_finished() &&
           autofill::prefs::IsAutofillProfileEnabled(profile()->GetPrefs());
  }

  std::optional<base::DictValue> Model() override {
    base::DictValue items;
    for (const AutofillProfile* address : addresses_->GetProfilesByRecordType(
             AutofillProfile::RecordType::kLocalOrSyncable)) {
      items.Set(address->guid(), AddressValue(*address));
    }
    return items;
  }

  base::DictValue Local() override {
    // Addresses are saved to a database first: what the mirror applied shows as applied until
    // they are, so the notice that follows isn't taken for an edit made here.
    return applied_.Overlay(*Model(), base::Time::Now());
  }

  void Set(const std::string& guid, const base::Value& value) override {
    std::optional<AutofillProfile> address = AddressFromValue(guid, value);
    if (!address) {
      return;
    }
    applied_.Set(guid, base::Value(AddressValue(*address)), base::Time::Now());
    if (const AutofillProfile* here = addresses_->GetProfileByGUID(guid)) {
      // What stays on this device: when it was used, and how often.
      address->usage_history() = here->usage_history();
      addresses_->UpdateProfile(*address);
    } else {
      addresses_->AddProfile(*address);
    }
  }

  void Remove(const std::string& guid) override {
    if (addresses_->GetProfileByGUID(guid)) {
      applied_.Removed(guid, base::Time::Now());
      addresses_->RemoveProfile(guid);
    }
  }

  const raw_ptr<AddressDataManager> addresses_;
  // What the mirror set or removed that the database may not have yet.
  AppliedItems applied_;
  base::ScopedObservation<AddressDataManager, AddressDataManager::Observer> observation_{this};
  PrefChangeRegistrar pref_change_registrar_;
};

}  // namespace

void StartAddressSync() {
  static base::NoDestructor<KeyedMirrors> mirrors(base::BindRepeating(
      [](Profile* profile,
         base::OnceCallback<void(Profile*)> gone) -> std::unique_ptr<KeyedMirror> {
        autofill::PersonalDataManager* data =
            autofill::PersonalDataManagerFactory::GetForBrowserContext(profile);
        if (!data) {
          return nullptr;
        }
        return std::make_unique<AddressMirror>(profile, &data->address_data_manager(),
                                               std::move(gone));
      }));
  mirrors->Start();
}

}  // namespace lb
