// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/importer/import_keyring_linux.h"

#include <algorithm>
#include <functional>
#include <map>
#include <memory>
#include <string>
#include <utility>
#include <vector>

#include "base/containers/span.h"
#include "base/memory/scoped_refptr.h"
#include "base/time/time.h"
#include "dbus/error.h"
#include "dbus/message.h"
#include "dbus/mock_bus.h"
#include "dbus/mock_object_proxy.h"
#include "dbus/object_path.h"
#include "testing/gmock/include/gmock/gmock.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

using ::testing::_;
using ::testing::DoAll;
using ::testing::Invoke;
using ::testing::Return;
using ::testing::SaveArg;

constexpr char kService[] = "org.freedesktop.secrets";
const dbus::ObjectPath kServicePath("/org/freedesktop/secrets");
const dbus::ObjectPath kSession("/org/freedesktop/secrets/session/1");
const dbus::ObjectPath kItem("/org/freedesktop/secrets/collection/login/7");
const dbus::ObjectPath kPrompt("/org/freedesktop/secrets/prompt/3");

// A Secret Service as gnome-keyring answers, holding one item for `application_` (Chromium's
// os_crypt item), locked or not. Records the calls made to it.
class FakeSecretService {
 public:
  bool running = true;
  bool has_item = true;
  bool locked = false;
  // Unlock answers with a prompt, which the user accepts after this many more searches (-1:
  // never).
  bool unlock_prompts = false;
  int searches_until_unlocked = 1;
  // How the prompt answers, as a signal: not at all, the user dismissing it, or accepting it.
  enum class Answer { kNone, kDismissed, kAccepted };
  Answer prompt_answer = Answer::kNone;
  std::function<void(bool dismissed)> emit_completed;
  std::string application = "chrome";
  std::string secret = "c2VjcmV0IGtleQ==";
  std::vector<std::string> calls;
  std::map<std::string, std::string> searched;

  base::expected<std::unique_ptr<dbus::Response>, dbus::Error> Respond(dbus::MethodCall* call,
                                                                       int) {
    calls.push_back(call->GetMember());
    if (!running) {
      return base::unexpected(dbus::Error("org.freedesktop.DBus.Error.ServiceUnknown", "none"));
    }
    call->SetSerial(1);
    std::unique_ptr<dbus::Response> response = dbus::Response::FromMethodCall(call);
    dbus::MessageWriter w(response.get());
    dbus::MessageReader r(call);
    const std::string member = call->GetMember();
    if (member == "OpenSession") {
      w.AppendVariantOfString("");
      w.AppendObjectPath(kSession);
    } else if (member == "SearchItems") {
      dbus::MessageReader dict(nullptr);
      r.PopArray(&dict);
      while (dict.HasMoreData()) {
        dbus::MessageReader entry(nullptr);
        std::string key, value;
        dict.PopDictEntry(&entry);
        entry.PopString(&key);
        entry.PopString(&value);
        searched[key] = value;
      }
      if (locked && unlock_prompts && prompted_ && searches_until_unlocked >= 0 &&
          --searches_until_unlocked < 0) {
        locked = false;
      }
      const bool match = has_item && searched["application"] == application;
      std::vector<dbus::ObjectPath> none;
      std::vector<dbus::ObjectPath> item = {kItem};
      w.AppendArrayOfObjectPaths(match && !locked ? item : none);
      w.AppendArrayOfObjectPaths(match && locked ? item : none);
    } else if (member == "Unlock") {
      if (unlock_prompts) {
        w.AppendArrayOfObjectPaths({});
        w.AppendObjectPath(kPrompt);
      } else {
        locked = false;
        w.AppendArrayOfObjectPaths({kItem});
        w.AppendObjectPath(dbus::ObjectPath("/"));
      }
    } else if (member == "Prompt") {
      prompted_ = true;
      if (prompt_answer == Answer::kDismissed) {
        emit_completed(/*dismissed=*/true);
      } else if (prompt_answer == Answer::kAccepted) {
        locked = false;
        emit_completed(/*dismissed=*/false);
      }
    } else if (member == "GetSecrets") {
      std::vector<dbus::ObjectPath> items;
      dbus::ObjectPath session;
      r.PopArrayOfObjectPaths(&items);
      r.PopObjectPath(&session);
      requested_items = items;
      requested_session = session;
      dbus::MessageWriter dict(nullptr);
      w.OpenArray("{o(oayays)}", &dict);
      dbus::MessageWriter entry(nullptr);
      dict.OpenDictEntry(&entry);
      entry.AppendObjectPath(kItem);
      dbus::MessageWriter value(nullptr);
      entry.OpenStruct(&value);
      value.AppendObjectPath(kSession);
      value.AppendArrayOfBytes({});
      value.AppendArrayOfBytes(base::as_byte_span(secret));
      value.AppendString("text/plain");
      entry.CloseContainer(&value);
      dict.CloseContainer(&entry);
      w.CloseContainer(&dict);
    }
    return response;
  }

  std::vector<dbus::ObjectPath> requested_items;
  dbus::ObjectPath requested_session;

 private:
  bool prompted_ = false;
};

// KWallet as kwalletd answers, holding the network wallet "kdewallet" with one entry.
class FakeKWallet {
 public:
  bool running = true;
  bool enabled = true;
  int32_t handle = 7;  // -1: the user declines to open the wallet
  std::string folder = "Chrome Keys";
  std::string entry = "Chrome Safe Storage";
  std::string password = "a2V5";
  std::vector<std::string> calls;
  std::string opened_wallet;
  std::string read_folder;
  std::string read_entry;

  base::expected<std::unique_ptr<dbus::Response>, dbus::Error> Respond(dbus::MethodCall* call,
                                                                       int) {
    calls.push_back(call->GetMember());
    if (!running) {
      return base::unexpected(dbus::Error("org.freedesktop.DBus.Error.ServiceUnknown", "none"));
    }
    call->SetSerial(1);
    std::unique_ptr<dbus::Response> response = dbus::Response::FromMethodCall(call);
    dbus::MessageWriter w(response.get());
    dbus::MessageReader r(call);
    const std::string member = call->GetMember();
    int32_t asked_handle = 0;
    std::string asked_folder, asked_entry;
    if (member == "isEnabled") {
      w.AppendBool(enabled);
    } else if (member == "networkWallet") {
      w.AppendString("kdewallet");
    } else if (member == "open") {
      r.PopString(&opened_wallet);
      w.AppendInt32(handle);
    } else if (member == "hasEntry" || member == "readPassword") {
      r.PopInt32(&asked_handle);
      r.PopString(&asked_folder);
      r.PopString(&asked_entry);
      const bool has = asked_handle == handle && asked_folder == folder && asked_entry == entry;
      if (member == "hasEntry") {
        w.AppendBool(has);
      } else {
        read_folder = asked_folder;
        read_entry = asked_entry;
        w.AppendString(has ? password : "");
      }
    } else if (member == "close") {
      w.AppendInt32(0);
    }
    return response;
  }
};

class ImportKeyringTest : public testing::Test {
 protected:
  ImportKeyringTest() {
    dbus::Bus::Options options;
    bus_ = base::MakeRefCounted<dbus::MockBus>(std::move(options));
    // No D-Bus thread: the calls run on this one, and the prompt's signal comes as the fake
    // answers.
    EXPECT_CALL(*bus_, HasDBusThread()).WillRepeatedly(Return(false));
    EXPECT_CALL(*bus_, Connect()).WillRepeatedly(Return(true));
    EXPECT_CALL(*bus_, IsConnected()).WillRepeatedly(Return(true));
    EXPECT_CALL(*bus_, AddFilterFunction(_, _))
        .WillRepeatedly(DoAll(SaveArg<0>(&filter_), SaveArg<1>(&filter_data_)));
    EXPECT_CALL(*bus_, AddMatch(_, _)).WillRepeatedly(SaveArg<0>(&match_));
    EXPECT_CALL(*bus_, RemoveFilterFunction(_, _)).WillRepeatedly(Invoke([this](auto, auto) {
      filter_removed_ = true;
    }));
    EXPECT_CALL(*bus_, RemoveMatch(_, _)).WillRepeatedly(Return(true));
    service_.emit_completed = [this](bool dismissed) { EmitCompleted(dismissed); };
    for (const dbus::ObjectPath& path : {kServicePath, kSession, kPrompt}) {
      auto proxy = base::MakeRefCounted<dbus::MockObjectProxy>(bus_.get(), kService, path);
      EXPECT_CALL(*bus_, GetObjectProxy(kService, path)).WillRepeatedly(Return(proxy.get()));
      EXPECT_CALL(*proxy, CallMethodAndBlock(_, _))
          .WillRepeatedly(Invoke(&service_, &FakeSecretService::Respond));
      proxies_.push_back(proxy);
    }
    const dbus::ObjectPath kwallet_path("/modules/kwalletd6");
    auto kwallet = base::MakeRefCounted<dbus::MockObjectProxy>(bus_.get(), "org.kde.kwalletd6",
                                                               kwallet_path);
    EXPECT_CALL(*bus_, GetObjectProxy("org.kde.kwalletd6", kwallet_path))
        .WillRepeatedly(Return(kwallet.get()));
    EXPECT_CALL(*kwallet, CallMethodAndBlock(_, _))
        .WillRepeatedly(Invoke(&kwallet_, &FakeKWallet::Respond));
    proxies_.push_back(kwallet);
  }

  // The prompt's Completed signal, as the bus hands it to its filters.
  void EmitCompleted(bool dismissed) {
    ASSERT_TRUE(filter_);
    dbus::Signal signal("org.freedesktop.Secret.Prompt", "Completed");
    ASSERT_TRUE(signal.SetPath(kPrompt));
    dbus::MessageWriter w(&signal);
    w.AppendBool(dismissed);
    w.AppendVariantOfString("");
    filter_(nullptr, signal.raw_message(), filter_data_);
  }

  std::string ReadKWallet() {
    return ReadKWalletPassword(bus_.get(), "org.kde.kwalletd6", "/modules/kwalletd6",
                               "Chrome Keys", "Chrome Safe Storage", base::Seconds(5));
  }

  std::string Read(const std::string& application = "chrome",
                   base::TimeDelta wait = base::Seconds(5)) {
    return ReadKeyringPassword(bus_.get(), application, wait);
  }

  FakeSecretService service_;
  FakeKWallet kwallet_;
  scoped_refptr<dbus::MockBus> bus_;
  DBusHandleMessageFunction filter_ = nullptr;
  void* filter_data_ = nullptr;
  std::string match_;
  bool filter_removed_ = false;
  std::vector<scoped_refptr<dbus::MockObjectProxy>> proxies_;
};

TEST_F(ImportKeyringTest, ReadsTheBrowsersItem) {
  EXPECT_EQ(Read(), "c2VjcmV0IGtleQ==");
  EXPECT_EQ(service_.searched["application"], "chrome");
  EXPECT_EQ(service_.searched["xdg:schema"], "chrome_libsecret_os_crypt_password_v2");
  EXPECT_EQ(service_.requested_items, std::vector<dbus::ObjectPath>{kItem});
  EXPECT_EQ(service_.requested_session, kSession);
  // Only reads, and closes its session.
  EXPECT_EQ(service_.calls,
            (std::vector<std::string>{"OpenSession", "SearchItems", "GetSecrets", "Close"}));
}

TEST_F(ImportKeyringTest, AnotherBrowsersItemIsNotRead) {
  EXPECT_EQ(Read("brave"), "");
  EXPECT_EQ(service_.searched["application"], "brave");
  EXPECT_FALSE(std::ranges::contains(service_.calls, "GetSecrets"));
}

TEST_F(ImportKeyringTest, NoItemIsAnEmptyPasswordAndNothingIsCreated) {
  // A browser run with --password-store=basic keeps none.
  service_.has_item = false;
  EXPECT_EQ(Read(), "");
  EXPECT_EQ(service_.calls, (std::vector<std::string>{"OpenSession", "SearchItems", "Close"}));
}

TEST_F(ImportKeyringTest, NoKeyringIsAnEmptyPassword) {
  service_.running = false;
  EXPECT_EQ(Read(), "");
  EXPECT_EQ(service_.calls, std::vector<std::string>{"OpenSession"});
}

TEST_F(ImportKeyringTest, ALockedItemIsUnlockedFirst) {
  service_.locked = true;
  EXPECT_EQ(Read(), "c2VjcmV0IGtleQ==");
  EXPECT_EQ(service_.calls, (std::vector<std::string>{"OpenSession", "SearchItems", "Unlock",
                                                      "GetSecrets", "Close"}));
}

TEST_F(ImportKeyringTest, TheKeyringsPromptIsShownAndWaitedFor) {
  service_.locked = true;
  service_.unlock_prompts = true;
  service_.searches_until_unlocked = 2;
  EXPECT_EQ(Read(), "c2VjcmV0IGtleQ==");
  EXPECT_EQ(service_.calls,
            (std::vector<std::string>{"OpenSession", "SearchItems", "Unlock", "Prompt",
                                      "SearchItems", "SearchItems", "SearchItems", "GetSecrets",
                                      "Close"}));
}

TEST_F(ImportKeyringTest, AnItemLeftLockedIsAnEmptyPassword) {
  // The user dismisses the prompt: the wait ends, and the session is still closed.
  service_.locked = true;
  service_.unlock_prompts = true;
  service_.searches_until_unlocked = -1;
  EXPECT_EQ(Read("chrome", base::Milliseconds(600)), "");
  EXPECT_FALSE(std::ranges::contains(service_.calls, "GetSecrets"));
  EXPECT_EQ(service_.calls.back(), "Close");
}

TEST_F(ImportKeyringTest, ADismissedPromptEndsTheWaitAtOnce) {
  service_.locked = true;
  service_.unlock_prompts = true;
  service_.searches_until_unlocked = -1;
  service_.prompt_answer = FakeSecretService::Answer::kDismissed;
  const base::TimeTicks start = base::TimeTicks::Now();
  EXPECT_EQ(Read("chrome", base::Minutes(2)), "");
  EXPECT_LT(base::TimeTicks::Now() - start, base::Seconds(5));
  // No search after the answer, and the listening ends with the session.
  EXPECT_EQ(service_.calls, (std::vector<std::string>{"OpenSession", "SearchItems", "Unlock",
                                                      "Prompt", "Close"}));
  EXPECT_EQ(match_,
            "type='signal',interface='org.freedesktop.Secret.Prompt',member='Completed',"
            "path='/org/freedesktop/secrets/prompt/3'");
  EXPECT_TRUE(filter_removed_);
}

TEST_F(ImportKeyringTest, AnAcceptedPromptReadsTheItemAtOnce) {
  service_.locked = true;
  service_.unlock_prompts = true;
  service_.searches_until_unlocked = -1;
  service_.prompt_answer = FakeSecretService::Answer::kAccepted;
  EXPECT_EQ(Read("chrome", base::Minutes(2)), "c2VjcmV0IGtleQ==");
  EXPECT_EQ(service_.calls,
            (std::vector<std::string>{"OpenSession", "SearchItems", "Unlock", "Prompt",
                                      "SearchItems", "GetSecrets", "Close"}));
}

TEST_F(ImportKeyringTest, ReadsTheBrowsersKWalletEntry) {
  EXPECT_EQ(ReadKWallet(), "a2V5");
  EXPECT_EQ(kwallet_.opened_wallet, "kdewallet");
  EXPECT_EQ(kwallet_.read_folder, "Chrome Keys");
  EXPECT_EQ(kwallet_.read_entry, "Chrome Safe Storage");
  // Only reads, and closes the wallet.
  EXPECT_EQ(kwallet_.calls, (std::vector<std::string>{"isEnabled", "networkWallet", "open",
                                                      "hasEntry", "readPassword", "close"}));
}

TEST_F(ImportKeyringTest, NoKWalletEntryIsAnEmptyPasswordAndNothingIsCreated) {
  kwallet_.entry = "Brave Safe Storage";
  EXPECT_EQ(ReadKWallet(), "");
  EXPECT_EQ(kwallet_.calls, (std::vector<std::string>{"isEnabled", "networkWallet", "open",
                                                      "hasEntry", "close"}));
}

TEST_F(ImportKeyringTest, ADeclinedOrMissingKWalletIsAnEmptyPassword) {
  kwallet_.handle = -1;  // the user declines to open it
  EXPECT_EQ(ReadKWallet(), "");
  EXPECT_EQ(kwallet_.calls.back(), "open");
  kwallet_.calls.clear();
  kwallet_.enabled = false;
  EXPECT_EQ(ReadKWallet(), "");
  EXPECT_EQ(kwallet_.calls, std::vector<std::string>{"isEnabled"});
  kwallet_.calls.clear();
  kwallet_.running = false;
  EXPECT_EQ(ReadKWallet(), "");
  EXPECT_EQ(kwallet_.calls, std::vector<std::string>{"isEnabled"});
}

}  // namespace
}  // namespace lb
