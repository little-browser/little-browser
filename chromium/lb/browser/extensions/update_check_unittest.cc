// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Store extensions and the Widevine CDM update through update_client (docs/design.md section 5).
// These tests run an update check the way the extension and component updaters do, against a
// local server, and look at what goes out (patches/lb/update-checks.patch): a check for an
// extension (product id CRX) is sent and carries no pings, no install id and no hardware fields;
// the component updater (product id CHROME) sends Widevine's check alone; anything else stays
// blocked. No updater sends events (the pings that report downloads, installs and updates).

#include <memory>
#include <optional>
#include <string>
#include <vector>

#include "base/containers/to_vector.h"
#include "base/functional/bind.h"
#include "base/functional/callback_helpers.h"
#include "base/memory/scoped_refptr.h"
#include "base/run_loop.h"
#include "base/test/task_environment.h"
#include "base/test/values_test_util.h"
#include "base/values.h"
#include "base/version.h"
#include "components/prefs/testing_pref_service.h"
#include "components/update_client/crx_update_item.h"
#include "components/update_client/net/url_loader_post_interceptor.h"
#include "components/update_client/persisted_data.h"
#include "components/update_client/ping_manager.h"
#include "components/update_client/test_activity_data_service.h"
#include "components/update_client/test_configurator.h"
#include "components/update_client/update_client.h"
#include "components/update_client/update_query_params.h"
#include "lb/browser/update/update_checks.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

// The extension update_client's own tests use; any id works.
constexpr char kExtensionId[] = "jebgalgnebhfojomionfpkfelancnnkf";

class ExtensionUpdateCheckTest : public testing::Test {
 protected:
  ExtensionUpdateCheckTest() {
    update_client::RegisterPersistedDataPrefs(prefs_.registry());
    config_ = base::MakeRefCounted<update_client::TestConfigurator>(&prefs_);
    interceptor_ = std::make_unique<update_client::URLLoaderPostInterceptor>(
        config_->test_url_loader_factory());
    // Answer every request with an empty body: these tests look at requests, not replies.
    for (int i = 0; i < 4; ++i) {
      interceptor_->ExpectRequest(std::make_unique<update_client::AnyMatch>());
    }
  }

  ~ExtensionUpdateCheckTest() override {
    interceptor_.reset();
    config_ = nullptr;
    task_environment_.RunUntilIdle();
  }

  // Runs one update check for kExtensionId, with the configuration's product id set to `prod_id`.
  // Returns whether the check finished.
  bool CheckForUpdate(const std::string& prod_id) { return CheckForUpdate(prod_id, {kExtensionId}); }

  // Runs one update check for `ids`, as the component updater checks all its components at once.
  bool CheckForUpdate(const std::string& prod_id, const std::vector<std::string>& ids) {
    config_->SetProdId(prod_id);
    // Each in use, with an install id: upstream would send the id and an active-day ping.
    for (const std::string& id : ids) {
      config_->GetPersistedData()->SetInstallId(id, "{11111111-2222-3333-4444-555555555555}");
      config_->GetActivityDataService()->SetActiveBit(id, true);
    }
    scoped_refptr<update_client::UpdateClient> client = update_client::UpdateClientFactory(config_);
    bool finished = false;
    base::RunLoop run_loop;
    client->Update(
        ids,
        base::BindOnce(
            [](const std::vector<std::string>& ids,
               base::OnceCallback<void(
                   const std::vector<std::optional<update_client::CrxComponent>>&)> callback) {
              std::vector<std::optional<update_client::CrxComponent>> components;
              for (const std::string& id : ids) {
                update_client::CrxComponent component;
                component.app_id = id;
                component.pk_hash = base::ToVector(update_client::jebg_hash);
                component.version = base::Version("1.0");
                component.installer = nullptr;
                components.push_back(component);
              }
              std::move(callback).Run(components);
            }),
        base::DoNothing(), /*is_foreground=*/true,
        base::BindOnce(
            [](bool* finished, base::OnceClosure quit, update_client::Error) {
              *finished = true;
              std::move(quit).Run();
            },
            &finished, run_loop.QuitClosure()));
    // A blocked check never answers, so stop once there is nothing left to do.
    task_environment_.RunUntilIdle();
    if (!finished) {
      return false;
    }
    run_loop.Run();
    return true;
  }

  // The update check request (the one that asks for "updatecheck"), parsed.
  std::optional<base::DictValue> UpdateCheckRequest() const {
    for (int i = 0; i < interceptor_->GetCount(); ++i) {
      const std::string body = interceptor_->GetRequestBody(i);
      if (body.find("\"updatecheck\"") != std::string::npos) {
        return base::test::ParseJsonDict(body);
      }
    }
    return std::nullopt;
  }

  base::test::TaskEnvironment task_environment_{base::test::TaskEnvironment::MainThreadType::IO};
  TestingPrefServiceSimple prefs_;
  scoped_refptr<update_client::TestConfigurator> config_;
  std::unique_ptr<update_client::URLLoaderPostInterceptor> interceptor_;
};

std::string CrxProdId() {
  return update_client::UpdateQueryParams::GetProdIdString(
      update_client::UpdateQueryParams::ProdId::CRX);
}

TEST_F(ExtensionUpdateCheckTest, ExtensionChecksGoOut) {
  EXPECT_TRUE(CheckForUpdate(CrxProdId()));
  const std::optional<base::DictValue> root = UpdateCheckRequest();
  ASSERT_TRUE(root) << interceptor_->GetRequestsAsString();
  const base::ListValue* apps = root->FindListByDottedPath("request.apps");
  ASSERT_TRUE(apps && apps->size() == 1u) << *root;
  const base::DictValue& app = (*apps)[0].GetDict();
  EXPECT_EQ(app.FindString("appid") ? *app.FindString("appid") : "", kExtensionId) << *root;
  EXPECT_EQ(app.FindString("version") ? *app.FindString("version") : "", "1.0") << *root;
}

TEST_F(ExtensionUpdateCheckTest, ExtensionChecksCarryNoPingsOrInstallId) {
  ASSERT_TRUE(CheckForUpdate(CrxProdId()));
  const std::optional<base::DictValue> root = UpdateCheckRequest();
  ASSERT_TRUE(root) << interceptor_->GetRequestsAsString();
  const base::ListValue* apps = root->FindListByDottedPath("request.apps");
  ASSERT_TRUE(apps && apps->size() == 1u) << *root;
  const base::DictValue& app = (*apps)[0].GetDict();
  EXPECT_FALSE(app.contains("ping")) << *root;
  EXPECT_FALSE(app.contains("iid")) << *root;
  EXPECT_FALSE(app.contains("events")) << *root;
}

TEST_F(ExtensionUpdateCheckTest, ExtensionChecksCarryNoHardwareFields) {
  ASSERT_TRUE(CheckForUpdate(CrxProdId()));
  const std::optional<base::DictValue> root = UpdateCheckRequest();
  ASSERT_TRUE(root) << interceptor_->GetRequestsAsString();
  const base::DictValue* request = root->FindDict("request");
  ASSERT_TRUE(request) << *root;
  EXPECT_FALSE(request->contains("hw")) << *root;
  // Still what the server needs to pick the right package.
  EXPECT_TRUE(request->contains("os")) << *root;
  EXPECT_TRUE(request->contains("arch")) << *root;
  EXPECT_TRUE(request->contains("prodversion")) << *root;
}

// The ids the update check request asks about.
std::vector<std::string> AppIds(const base::DictValue& root) {
  std::vector<std::string> ids;
  if (const base::ListValue* apps = root.FindListByDottedPath("request.apps")) {
    for (const base::Value& app : *apps) {
      if (const std::string* id = app.GetDict().FindString("appid")) {
        ids.push_back(*id);
      }
    }
  }
  return ids;
}

std::string ComponentsProdId() {
  return update_client::UpdateQueryParams::GetProdIdString(
      update_client::UpdateQueryParams::ProdId::CHROME);
}

TEST_F(ExtensionUpdateCheckTest, WidevineChecksGoOut) {
  EXPECT_TRUE(CheckForUpdate(ComponentsProdId(), {kWidevineCdmComponentId}));
  const std::optional<base::DictValue> root = UpdateCheckRequest();
  ASSERT_TRUE(root) << interceptor_->GetRequestsAsString();
  EXPECT_EQ(AppIds(*root), std::vector<std::string>{kWidevineCdmComponentId}) << *root;
  const base::DictValue& app = (*root->FindListByDottedPath("request.apps"))[0].GetDict();
  EXPECT_FALSE(app.contains("ping")) << *root;
  EXPECT_FALSE(app.contains("iid")) << *root;
  EXPECT_FALSE(root->FindDict("request")->contains("hw")) << *root;
}

TEST_F(ExtensionUpdateCheckTest, ComponentChecksSendWidevineAlone) {
  // The component updater asks about all its components at once; only Widevine is sent.
  EXPECT_TRUE(CheckForUpdate(ComponentsProdId(), {kExtensionId, kWidevineCdmComponentId}));
  const std::optional<base::DictValue> root = UpdateCheckRequest();
  ASSERT_TRUE(root) << interceptor_->GetRequestsAsString();
  EXPECT_EQ(AppIds(*root), std::vector<std::string>{kWidevineCdmComponentId}) << *root;
}

TEST_F(ExtensionUpdateCheckTest, OtherComponentChecksStayBlocked) {
  EXPECT_FALSE(CheckForUpdate(ComponentsProdId(), {kExtensionId}));
  EXPECT_EQ(interceptor_->GetCount(), 0) << interceptor_->GetRequestsAsString();
}

TEST_F(ExtensionUpdateCheckTest, NoEventsAreSent) {
  // What the component updater reports after installing the Widevine CDM: a download, an install
  // and an update, each successful.
  for (const std::string& prod_id : {CrxProdId(), ComponentsProdId()}) {
    config_->SetProdId(prod_id);
    auto ping_manager = base::MakeRefCounted<update_client::PingManager>(config_);
    update_client::CrxComponent component;
    component.app_id = kWidevineCdmComponentId;
    component.version = base::Version("4.10.3112.0");
    std::vector<base::DictValue> events;
    for (int type : {14, 63, 3}) {
      events.push_back(base::DictValue().Set("eventtype", type).Set("eventresult", 1));
    }
    base::RunLoop run_loop;
    ping_manager->SendPing("{11111111-2222-3333-4444-555555555555}", component,
                           std::move(events), run_loop.QuitClosure());
    run_loop.Run();
  }
  task_environment_.RunUntilIdle();
  EXPECT_EQ(interceptor_->GetCount(), 0) << interceptor_->GetRequestsAsString();
}

TEST_F(ExtensionUpdateCheckTest, OtherChecksStayBlocked) {
  // Any other product id, even for Widevine.
  EXPECT_FALSE(CheckForUpdate("fake_prodid"));
  EXPECT_FALSE(CheckForUpdate("fake_prodid", {kWidevineCdmComponentId}));
  EXPECT_EQ(interceptor_->GetCount(), 0) << interceptor_->GetRequestsAsString();
}

}  // namespace
}  // namespace lb
