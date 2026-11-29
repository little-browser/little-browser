// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/settings/settings_demo.h"

#include <map>
#include <string>
#include <string_view>

#include "base/functional/bind.h"
#include "base/memory/weak_ptr.h"
#include "base/strings/string_util.h"
#include "base/time/time.h"
#include "base/values.h"
#include "chrome/browser/ui/browser_tabstrip.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "content/public/browser/navigation_controller.h"
#include "content/public/browser/render_frame_host.h"
#include "content/public/browser/web_contents.h"
#include "content/public/common/isolated_world_ids.h"
#include "lb/browser/demo/demo_log.h"
#include "url/gurl.h"

namespace lb {

namespace {

constexpr char kMode[] = "settings-pages";
constexpr char kProfilePage[] = "chrome://settings/people";
constexpr char kAutofillPage[] = "chrome://settings/autofill";
constexpr char kAboutPage[] = "chrome://settings/help";

// The About page's "Check for Updates…" button (check-for-updates-ui.patch), through shadow
// roots, and the page's flag for whether the updater runs (its loadTimeData, read once the import
// that starts on the first call is done): "missing" until both are there, then
// "<shown|hidden> <updater|no-updater> <label>".
constexpr char16_t kUpdateButton[] =
    u"(() => {"
    u"  if (window.lbUpdaterFlag === undefined) {"
    u"    window.lbUpdaterFlag = null;"
    u"    import('chrome://resources/js/load_time_data.js').then((m) => {"
    u"      window.lbUpdaterFlag = m.loadTimeData.getBoolean('lbCanCheckForUpdates');"
    u"    });"
    u"  }"
    u"  const find = (root) => {"
    u"    const b = root.querySelector('#lbCheckForUpdates');"
    u"    if (b) { return b; }"
    u"    for (const n of root.querySelectorAll('*')) {"
    u"      if (n.shadowRoot) { const f = find(n.shadowRoot); if (f) { return f; } }"
    u"    }"
    u"    return null;"
    u"  };"
    u"  const b = find(document);"
    u"  if (!b || window.lbUpdaterFlag === null) { return 'missing'; }"
    u"  return (b.hidden ? 'hidden ' : 'shown ') +"
    u"      (window.lbUpdaterFlag ? 'updater ' : 'no-updater ') + b.textContent.trim();"
    u"})()";

// The text a page shows: through shadow roots, leaving out what is hidden.
constexpr char16_t kShownText[] =
    u"(() => {"
    u"  const out = [];"
    u"  const walk = (n) => {"
    u"    if (n.nodeType === Node.TEXT_NODE) { out.push(n.nodeValue); return; }"
    u"    if (n.nodeType === Node.ELEMENT_NODE &&"
    u"        (n.hidden || getComputedStyle(n).display === 'none')) { return; }"
    u"    if (n.shadowRoot) { walk(n.shadowRoot); }"
    u"    for (const c of n.childNodes) { walk(c); }"
    u"  };"
    u"  walk(document.body);"
    u"  return out.join(' ').replace(/\\s+/g, ' ');"
    u"})()";

bool Has(std::string_view text, std::string_view part) {
  return text.find(part) != std::string_view::npos;
}

class SettingsDemo {
 public:
  explicit SettingsDemo(BrowserWindowInterface* browser) {
    content::WebContents* tab =
        chrome::AddAndReturnTabAt(browser, GURL(kProfilePage), -1, /*foreground=*/true);
    tab_ = tab ? tab->GetWeakPtr() : nullptr;
    url_ = kProfilePage;
    Later();
  }

 private:
  void Later() {
    PostDemoTask(base::BindOnce(&SettingsDemo::Read, weak_factory_.GetWeakPtr()),
                 base::Milliseconds(500));
  }

  void Read() {
    if (!tab_) {
      Finish(false, "the tab closed");
      return;
    }
    if (tab_->IsLoading()) {
      Later();
      return;
    }
    tab_->GetPrimaryMainFrame()->ExecuteJavaScriptForTests(
        url_ == kAboutPage ? kUpdateButton : kShownText,
        base::BindOnce(url_ == kAboutPage ? &SettingsDemo::OnAbout : &SettingsDemo::OnText,
                       weak_factory_.GetWeakPtr()),
        content::ISOLATED_WORLD_ID_GLOBAL);
  }

  // The About page: its "Check for Updates…" button is there, labelled, and shown exactly when
  // the updater runs (a build packaged with Sparkle), as the page's flag says.
  void OnAbout(base::Value result) {
    const std::string button = result.is_string() ? result.GetString() : std::string();
    if (button == "missing" && ++reads_ < 20) {
      Later();  // Settings draws its pages a moment after they load
      return;
    }
    checks_["update_button_labelled"] = Has(button, "Check for Updates");
    checks_["update_button_shown_with_updater"] =
        button.starts_with("shown updater ") || button.starts_with("hidden no-updater ");
    bool pass = true;
    std::string detail;
    for (const auto& [name, ok] : checks_) {
      pass = pass && ok;
      detail += " " + name + "=" + (ok ? "1" : "0");
    }
    if (!pass) {
      detail += " | update button: " + button + " | autofill page: " + autofill_text_;
    }
    Finish(pass, detail);
  }

  void OnText(base::Value result) {
    const std::string text = result.is_string() ? result.GetString() : std::string();
    const bool profile_page = url_ == kProfilePage;
    // Settings draws its pages a moment after they load.
    const bool ready = profile_page ? Has(text, "Import") : Has(text, "Addresses");
    if (!ready && ++reads_ < 20) {
      Later();
      return;
    }
    if (profile_page) {
      checks_["profile_title"] = Has(text, "Profile");
      checks_["no_you_and_google"] = !Has(text, "You and Google");
      checks_["no_google"] = !Has(text, "Google");
      checks_["no_sync"] = !Has(text, "Sync");
      url_ = kAutofillPage;
      reads_ = 0;
      tab_->GetController().LoadURL(GURL(kAutofillPage), content::Referrer(),
                                    ui::PAGE_TRANSITION_TYPED, std::string());
      Later();
      return;
    }
    checks_["autofill_title"] = Has(text, "Autofill");
    checks_["no_passwords"] =
        !Has(base::ToLowerASCII(text), "password") && !Has(text, "Password Manager");
    checks_["no_related_services"] = !Has(text, "Related services");
    checks_["no_google"] = checks_["no_google"] && !Has(text, "Google");
    autofill_text_ = text.substr(0, 600);
    url_ = kAboutPage;
    reads_ = 0;
    tab_->GetController().LoadURL(GURL(kAboutPage), content::Referrer(), ui::PAGE_TRANSITION_TYPED,
                                  std::string());
    Later();
  }

  void Finish(bool pass, const std::string& detail) {
    ReportDemo(kMode, pass, detail);
    delete this;
  }

  base::WeakPtr<content::WebContents> tab_;
  std::string url_;
  int reads_ = 0;
  std::map<std::string, bool> checks_;
  std::string autofill_text_;
  base::WeakPtrFactory<SettingsDemo> weak_factory_{this};
};

}  // namespace

bool MaybeRunSettingsDemo(BrowserWindowInterface* browser, const std::string& mode) {
  if (mode != kMode) {
    return false;
  }
  FailDemoAfter(kMode, base::Seconds(30));
  new SettingsDemo(browser);  // deletes itself once it has reported
  return true;
}

}  // namespace lb
