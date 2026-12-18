// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Safe Browsing is standard protection only (chromium/patches/safe-browsing-standard-only.patch),
// so no warning page offers enhanced protection or extended reporting, whatever the page's maker
// asks for. These read the data each page is drawn from, and fail if either offer comes back.

#include <memory>
#include <optional>
#include <string>

#include "base/time/time.h"
#include "base/values.h"
#include "build/build_config.h"
#include "components/security_interstitials/content/ssl_blocking_page_base.h"
#include "components/security_interstitials/core/controller_client.h"
#include "components/security_interstitials/core/metrics_helper.h"
#include "components/security_interstitials/core/safe_browsing_loud_error_ui.h"
#include "testing/gtest/include/gtest/gtest.h"
#include "ui/base/resource/resource_bundle.h"
#include "url/gurl.h"

namespace lb {
namespace {

using security_interstitials::BaseSafeBrowsingErrorUI;
using security_interstitials::ControllerClient;
using security_interstitials::MetricsHelper;
using security_interstitials::SafeBrowsingLoudErrorUI;

constexpr char kUrl[] = "https://example.com/";

// What a warning page asks of the browser around it: nothing, here.
class NoBrowser : public ControllerClient {
 public:
  NoBrowser()
      : ControllerClient(std::make_unique<MetricsHelper>(GURL(kUrl),
                                                         Report(),
                                                         /*history_service=*/nullptr)) {}

  bool CanLaunchDateAndTimeSettings() override { return false; }
  void LaunchDateAndTimeSettings() override {}
  void GoBack() override {}
  bool CanGoBack() override { return false; }
  bool CanGoBackBeforeNavigation() override { return false; }
  void GoBackAfterNavigationCommitted() override {}
  void Proceed() override {}
  void Reload() override {}
#if !BUILDFLAG(IS_ANDROID) && !BUILDFLAG(IS_IOS)
  void ShowCertificateViewer() override {}
#endif
  void OpenUrlInCurrentTab(const GURL& url) override {}
  void OpenUrlInNewForegroundTab(const GURL& url) override {}
  void OpenEnhancedProtectionSettings() override {}
#if BUILDFLAG(IS_ANDROID)
  void OpenAdvancedProtectionSettings() override {}
#endif
  PrefService* GetPrefService() override { return nullptr; }
  const std::string& GetApplicationLocale() const override { return locale_; }

 protected:
  const std::string GetExtendedReportingPrefName() const override { return std::string(); }

 private:
  // MetricsHelper wants a name for the page's histograms.
  static MetricsHelper::ReportDetails Report() {
    MetricsHelper::ReportDetails report;
    report.metric_prefix = "phishing";
    return report;
  }

  const std::string locale_ = "en";
};

// Opens up what every certificate page fills its offers with, which they keep protected.
class CertificatePage : public SSLBlockingPageBase {
 public:
  using SSLBlockingPageBase::PopulateEnhancedProtectionMessage;
};

void ExpectNoOffers(const base::DictValue& page) {
  EXPECT_EQ(page.FindBool(security_interstitials::kDisplayEnhancedProtectionMessage), false);
  EXPECT_EQ(page.FindBool(security_interstitials::kDisplayCheckBox), false);
}

class EnhancedProtectionTipTest : public testing::Test {
 private:
  // The pages take their text from the locale's strings: none here, so it is empty.
  ui::ResourceBundle resources_{nullptr};
  ui::ResourceBundle::SharedInstanceSwapperForTesting use_resources_{&resources_};
};

TEST_F(EnhancedProtectionTipTest, DangerousSitePagesOfferNothing) {
  // All a page's maker can do to get both: each asked for, in a normal window, nothing managed and
  // neither on yet.
  const BaseSafeBrowsingErrorUI::SBErrorDisplayOptions asks_for_both(
      /*is_main_frame_load_pending=*/true,
      /*is_extended_reporting_opt_in_allowed=*/true,
      /*is_off_the_record=*/false,
      /*is_extended_reporting_enabled=*/false,
      /*is_extended_reporting_policy_managed=*/false,
      /*is_enhanced_protection_enabled=*/false,
      /*is_proceed_anyway_disabled=*/false,
      /*should_open_links_in_new_tab=*/false,
      /*always_show_back_to_safety=*/true,
      /*is_enhanced_protection_message_enabled=*/true,
      /*is_safe_browsing_managed=*/false,
      /*help_center_article_link=*/std::string());
  for (auto reason :
       {BaseSafeBrowsingErrorUI::SB_REASON_MALWARE, BaseSafeBrowsingErrorUI::SB_REASON_HARMFUL,
        BaseSafeBrowsingErrorUI::SB_REASON_PHISHING, BaseSafeBrowsingErrorUI::SB_REASON_BILLING}) {
    SCOPED_TRACE(reason);
    NoBrowser browser;
    SafeBrowsingLoudErrorUI ui(GURL(kUrl), reason, asks_for_both, /*app_locale=*/"en", base::Time(),
                               &browser, /*created_prior_to_navigation=*/true);
    base::DictValue page;
    ui.PopulateStringsForHtml(page);
    ExpectNoOffers(page);
  }
}

TEST_F(EnhancedProtectionTipTest, CertificatePagesOfferNothing) {
  base::DictValue page;
  CertificatePage::PopulateEnhancedProtectionMessage(page);
  ExpectNoOffers(page);
}

}  // namespace
}  // namespace lb
