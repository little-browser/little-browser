// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/address_records.h"

#include <string>
#include <string_view>

#include "base/strings/utf_string_conversions.h"
#include "components/autofill/core/browser/country_type.h"
#include "components/autofill/core/browser/field_types.h"

namespace lb {

using autofill::AutofillProfile;
using autofill::FieldType;
using autofill::VerificationStatus;

base::DictValue AddressValue(const AutofillProfile& address) {
  base::DictValue value;
  for (FieldType type : AutofillProfile::kDatabaseStoredTypes) {
    const std::u16string text = address.GetRawInfo(type);
    if (text.empty()) {
      continue;
    }
    value.Set(autofill::FieldTypeToStringView(type),
              base::ListValue()
                  .Append(base::UTF16ToUTF8(text))
                  .Append(static_cast<int>(address.GetVerificationStatus(type))));
  }
  return value;
}

std::optional<AutofillProfile> AddressFromValue(const std::string& guid, const base::Value& value) {
  const base::DictValue* fields = value.GetIfDict();
  if (!fields) {
    return std::nullopt;
  }
  const base::ListValue* country =
      fields->FindList(autofill::FieldTypeToStringView(autofill::ADDRESS_HOME_COUNTRY));
  const std::string* country_code =
      country && !country->empty() ? (*country)[0].GetIfString() : nullptr;
  AutofillProfile address(guid, AutofillProfile::RecordType::kLocalOrSyncable,
                          autofill::AddressCountryCode(country_code ? *country_code : ""));
  for (const auto [name, field] : *fields) {
    const FieldType type = autofill::TypeNameToFieldType(name);
    const base::ListValue* pair = field.GetIfList();
    if (!AutofillProfile::kDatabaseStoredTypes.contains(type) || !pair || pair->size() != 2 ||
        !(*pair)[0].is_string() || !(*pair)[1].is_int()) {
      continue;
    }
    const std::optional<VerificationStatus> status =
        autofill::ToSafeVerificationStatus((*pair)[1].GetInt());
    address.SetRawInfoWithVerificationStatus(type, base::UTF8ToUTF16((*pair)[0].GetString()),
                                             status.value_or(VerificationStatus::kObserved));
  }
  address.FinalizeAfterImport();
  return address;
}

}  // namespace lb
