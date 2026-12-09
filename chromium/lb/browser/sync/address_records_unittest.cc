// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/address_records.h"

#include "base/json/json_reader.h"
#include "base/strings/utf_string_conversions.h"
#include "components/autofill/core/browser/country_type.h"
#include "components/autofill/core/browser/field_types.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

using autofill::AutofillProfile;
using autofill::VerificationStatus;

constexpr char kGuid[] = "00000000-0000-4000-8000-000000000001";

AutofillProfile Ann() {
  AutofillProfile address(kGuid, AutofillProfile::RecordType::kLocalOrSyncable,
                          autofill::AddressCountryCode("DE"));
  address.SetRawInfoWithVerificationStatus(autofill::NAME_FIRST, u"Ann",
                                           VerificationStatus::kUserVerified);
  address.SetRawInfoWithVerificationStatus(autofill::NAME_LAST, u"Lee",
                                           VerificationStatus::kUserVerified);
  address.SetRawInfoWithVerificationStatus(autofill::ADDRESS_HOME_CITY, u"Berlin",
                                           VerificationStatus::kObserved);
  address.SetRawInfoWithVerificationStatus(autofill::EMAIL_ADDRESS, u"ann@example.com",
                                           VerificationStatus::kObserved);
  address.FinalizeAfterImport();
  return address;
}

TEST(AddressRecordsTest, AnAddressIsItsStoredFieldsWithHowTheyWereVerified) {
  const base::DictValue value = AddressValue(Ann());
  const base::ListValue* first = value.FindList("NAME_FIRST");
  ASSERT_TRUE(first);
  EXPECT_EQ((*first)[0].GetString(), "Ann");
  // As Chromium has it once the address is finalized.
  EXPECT_EQ((*first)[1].GetInt(),
            static_cast<int>(Ann().GetVerificationStatus(autofill::NAME_FIRST)));
  EXPECT_EQ((*value.FindList("ADDRESS_HOME_CITY"))[0].GetString(), "Berlin");
  EXPECT_EQ((*value.FindList("ADDRESS_HOME_COUNTRY"))[0].GetString(), "DE");
  // Empty fields are left out.
  EXPECT_FALSE(value.contains("COMPANY_NAME"));
  EXPECT_FALSE(value.contains("PHONE_HOME_WHOLE_NUMBER"));
}

TEST(AddressRecordsTest, TheValueGivesTheSameAddressBackOnAnotherDevice) {
  const AutofillProfile ann = Ann();
  const std::optional<AutofillProfile> back =
      AddressFromValue(kGuid, base::Value(AddressValue(ann)));
  ASSERT_TRUE(back);
  EXPECT_EQ(back->guid(), kGuid);
  EXPECT_EQ(back->record_type(), AutofillProfile::RecordType::kLocalOrSyncable);
  EXPECT_EQ(back->GetRawInfo(autofill::NAME_FULL), u"Ann Lee");
  EXPECT_EQ(back->GetRawInfo(autofill::ADDRESS_HOME_CITY), u"Berlin");
  EXPECT_EQ(back->GetRawInfo(autofill::EMAIL_ADDRESS), u"ann@example.com");
  EXPECT_EQ(back->GetVerificationStatus(autofill::ADDRESS_HOME_CITY),
            ann.GetVerificationStatus(autofill::ADDRESS_HOME_CITY));
  // Coming back unchanged, it goes up unchanged: no edit back and forth between devices.
  EXPECT_EQ(AddressValue(*back), AddressValue(ann));
}

TEST(AddressRecordsTest, UnknownAndMalformedFieldsAreLeftOut) {
  const std::optional<base::Value> value = base::JSONReader::Read(
      R"({"NAME_FIRST": ["Bo", 4], "NOT_A_TYPE": ["x", 4], "NAME_LAST": "Kim",
          "ADDRESS_HOME_CITY": ["Oslo"], "EMAIL_ADDRESS": [1, 4],
          "ADDRESS_HOME_ZIP": ["0150", 99]})",
      base::JSON_PARSE_RFC);
  ASSERT_TRUE(value);
  const std::optional<AutofillProfile> address = AddressFromValue(kGuid, *value);
  ASSERT_TRUE(address);
  EXPECT_EQ(address->GetRawInfo(autofill::NAME_FIRST), u"Bo");
  EXPECT_TRUE(address->GetRawInfo(autofill::NAME_LAST).empty());
  EXPECT_TRUE(address->GetRawInfo(autofill::ADDRESS_HOME_CITY).empty());
  EXPECT_TRUE(address->GetRawInfo(autofill::EMAIL_ADDRESS).empty());
  // A status this version doesn't know counts as observed.
  EXPECT_EQ(address->GetRawInfo(autofill::ADDRESS_HOME_ZIP), u"0150");
  EXPECT_EQ(address->GetVerificationStatus(autofill::ADDRESS_HOME_ZIP),
            VerificationStatus::kObserved);
  EXPECT_FALSE(AddressFromValue(kGuid, base::Value("x")));
}

}  // namespace
}  // namespace lb
