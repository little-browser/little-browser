// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_ADDRESS_RECORDS_H_
#define LB_BROWSER_SYNC_ADDRESS_RECORDS_H_

#include <optional>
#include <string>

#include "base/values.h"
#include "components/autofill/core/browser/data_model/addresses/autofill_profile.h"

namespace lb {

// An autofill address as a sync record's value and back (docs/design.md §8.9, lb-core's
// sync/keyed.rs, kind `address`, keyed by the address's GUID), the same on every Chromium
// platform: each field Chromium stores, by its type's name, with the value and how it was
// verified, `{"NAME_FIRST": ["Ann", 4], ...}`. Empty fields are left out. When it was used and
// how often stay on each device. Unit tested in address_records_unittest.cc.

base::DictValue AddressValue(const autofill::AutofillProfile& address);

// The address `value` describes, with GUID `guid`, stored on this device only (no Google
// account). Fields of types this version doesn't store, and malformed ones, are left out;
// nullopt when `value` isn't an object.
std::optional<autofill::AutofillProfile> AddressFromValue(const std::string& guid,
                                                          const base::Value& value);

}  // namespace lb

#endif  // LB_BROWSER_SYNC_ADDRESS_RECORDS_H_
