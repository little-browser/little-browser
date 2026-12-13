// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/settings/settings_demo.h"

#include <algorithm>
#include <map>
#include <memory>
#include <optional>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#include "base/command_line.h"
#include "base/files/file_path.h"
#include "base/files/file_util.h"
#include "base/functional/bind.h"
#include "base/memory/weak_ptr.h"
#include "base/strings/string_number_conversions.h"
#include "base/strings/string_util.h"
#include "base/strings/utf_string_conversions.h"
#include "base/time/time.h"
#include "base/values.h"
#include "chrome/app/chrome_command_ids.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/profiles/profile_attributes_entry.h"
#include "chrome/browser/profiles/profile_attributes_storage.h"
#include "chrome/browser/profiles/profile_manager.h"
#include "chrome/browser/renderer_context_menu/render_view_context_menu.h"
#include "chrome/browser/ui/browser_tabstrip.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/autofill/autofill_context_menu_utils.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface_iterator.h"
#include "chrome/browser/ui/omnibox/omnibox_pedal_implementations.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "chrome/browser/ui/toolbar/app_menu_model.h"
#include "chrome/browser/ui/views/frame/browser_view.h"
#include "chrome/common/chrome_constants.h"
#include "chrome/common/webui_url_constants.h"
#include "components/omnibox/browser/actions/omnibox_pedal_concepts.h"
#include "components/tabs/public/tab_interface.h"
#include "components/viz/common/frame_sinks/copy_output_result.h"
#include "content/public/browser/navigation_controller.h"
#include "content/public/browser/render_frame_host.h"
#include "content/public/browser/render_widget_host_view.h"
#include "content/public/browser/web_contents.h"
#include "content/public/browser/browser_thread.h"
#include "content/public/browser/context_menu_params.h"
#include "content/public/browser/webui_config_map.h"
#include "content/public/common/isolated_world_ids.h"
#include "lb/browser/demo/demo_log.h"
#include "lb/browser/demo/demo_report.h"
#include "lb/browser/spaces/archive_store.h"
#include "lb/browser/spaces/space_model.h"
#include "lb/browser/spaces/space_store.h"
#include "lb/browser/ui/views/sidebar/sidebar_controller.h"
#include "lb/browser/ui/views/sidebar/sidebar_footer_view.h"
#include "lb/browser/ui/views/sync/sync_dialog.h"
#include "ui/base/models/menu_model.h"
#include "ui/gfx/codec/png_codec.h"
#include "ui/gfx/geometry/rect.h"
#include "net/base/ip_endpoint.h"
#include "net/base/net_errors.h"
#include "net/server/http_server.h"
#include "net/server/http_server_request_info.h"
#include "net/socket/tcp_server_socket.h"
#include "net/traffic_annotation/network_traffic_annotation.h"
#include "url/gurl.h"

namespace lb {

namespace {

constexpr char kMode[] = "settings-pages";
constexpr char kProfilePage[] = "chrome://settings/people";
constexpr char kAutofillPage[] = "chrome://settings/autofill";
constexpr char kDeleteDataPage[] = "chrome://settings/clearBrowserData";
constexpr char kSafetyHubPage[] = "chrome://settings/safetyCheck";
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

// The text Delete browsing data's dialog shows, through shadow roots, leaving out what is hidden;
// "missing" until the dialog is there.
constexpr char16_t kDialogText[] =
    u"(() => {"
    u"  const find = (root) => {"
    u"    const d = root.querySelector('#deleteBrowsingDataDialog');"
    u"    if (d) { return d; }"
    u"    for (const n of root.querySelectorAll('*')) {"
    u"      if (n.shadowRoot) { const f = find(n.shadowRoot); if (f) { return f; } }"
    u"    }"
    u"    return null;"
    u"  };"
    u"  const dialog = find(document);"
    u"  if (!dialog) { return 'missing'; }"
    u"  const out = [];"
    u"  const walk = (n) => {"
    u"    if (n.nodeType === Node.TEXT_NODE) { out.push(n.nodeValue); return; }"
    u"    if (n.nodeType === Node.ELEMENT_NODE &&"
    u"        (n.hidden || getComputedStyle(n).display === 'none')) { return; }"
    u"    if (n.shadowRoot) { walk(n.shadowRoot); }"
    u"    for (const c of n.childNodes) { walk(c); }"
    u"  };"
    u"  walk(dialog);"
    u"  return out.join(' ').replace(/\\s+/g, ' ');"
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

// Whether `menu` has Chromium's password manager, or anything else about passwords.
bool HasPasswordItem(const ui::MenuModel& menu) {
  for (size_t i = 0; i < menu.GetItemCount(); ++i) {
    if (menu.GetCommandIdAt(i) == IDC_SHOW_PASSWORD_MANAGER ||
        Has(base::ToLowerASCII(base::UTF16ToUTF8(menu.GetLabelAt(i))), "password")) {
      return true;
    }
  }
  return false;
}

// Chromium's password manager is nowhere in sight (no-password-manager.patch, shared and
// desktop): the ⋮ menu's submenu is "Autofill", with no Password Manager; chrome://password-manager
// isn't served or listed on chrome://chrome-urls; the address bar has no "Manage passwords".
void CheckNoPasswordManager(BrowserWindowInterface* browser, std::map<std::string, bool>& checks) {
  BrowserView* browser_view = BrowserView::GetBrowserViewForBrowser(browser);
  checks["menu_autofill"] = false;
  checks["menu_no_passwords"] = false;
  if (browser_view) {
    AppMenuModel menu(browser_view, browser);
    menu.Init();
    const std::optional<size_t> autofill =
        menu.GetIndexOfCommandId(AppMenuModel::kPasswordsAndAutofillMenuPlaceholder);
    const ui::MenuModel* submenu = autofill ? menu.GetSubmenuModelAt(*autofill) : nullptr;
    checks["menu_autofill"] = autofill && menu.GetLabelAt(*autofill) == u"Autofill" && submenu &&
                              MenuHasForDemo(submenu, IDC_SHOW_PAYMENT_METHODS);
    checks["menu_no_passwords"] = !HasPasswordItem(menu) && submenu && !HasPasswordItem(*submenu);
  }
  checks["no_password_manager_page"] = !content::WebUIConfigMap::GetInstance().GetConfig(
      browser->GetProfile(), GURL("chrome://password-manager/settings"));
  checks["no_password_manager_url"] =
      std::ranges::none_of(chrome::ChromeURLHosts(), [](const auto& host) {
        return std::string_view(host) == "password-manager";
      });
  checks["no_manage_passwords_action"] =
      !GetPedalImplementations().contains(OmniboxPedalId::MANAGE_PASSWORDS);
}

// The menu Chromium builds for a right-click, here only built, never shown.
class DemoFieldMenu : public RenderViewContextMenu {
 public:
  using RenderViewContextMenu::RenderViewContextMenu;
  void Show() override {}
};

// A page with a password field, served over http on 127.0.0.1 from the browser's IO thread: the
// password manager works only on web pages (not data: or file: ones). Made, used and deleted on
// the IO thread.
class LoginPageServer : public net::HttpServer::Delegate {
 public:
  // The page's port, or 0 when the server couldn't listen.
  uint16_t Start() {
    auto socket = std::make_unique<net::TCPServerSocket>(nullptr, net::NetLogSource());
    if (socket->ListenWithAddressAndPort("127.0.0.1", 0, 1) != net::OK) {
      return 0;
    }
    server_ = std::make_unique<net::HttpServer>(std::move(socket), this);
    net::IPEndPoint address;
    return server_->GetLocalAddress(&address) == net::OK ? address.port() : 0;
  }

  void OnConnect(int connection_id) override {}
  void OnHttpRequest(int connection_id, const net::HttpServerRequestInfo& info) override {
    server_->Send200(connection_id,
                     "<form><input name=user><input type=password name=pass></form>",
                     "text/html", kAnnotation);
  }
  void OnWebSocketRequest(int connection_id, const net::HttpServerRequestInfo& info) override {}
  void OnWebSocketMessage(int connection_id, std::string data) override {}
  void OnClose(int connection_id) override {}

 private:
  static constexpr net::NetworkTrafficAnnotationTag kAnnotation =
      net::DefineNetworkTrafficAnnotation("lb_settings_demo_page", R"(
        semantics {
          sender: "Little Browser's settings-pages demo"
          description: "A login page the demo serves to itself on 127.0.0.1."
          trigger: "--lb-sidebar-demo=settings-pages, a developer's switch."
          data: "A fixed page."
          destination: LOCAL
        }
        policy {
          cookies_allowed: NO
          setting: "Only with the developer's switch."
          policy_exception_justification: "A developer's demo."
        })");

  std::unique_ptr<net::HttpServer> server_;
};

class SettingsDemo {
 public:
  explicit SettingsDemo(BrowserWindowInterface* browser) {
    CheckNoPasswordManager(browser, checks_);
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
    if (url_ == password_page_.spec()) {
      CheckPasswordField();
      return;
    }
    tab_->GetPrimaryMainFrame()->ExecuteJavaScriptForTests(
        url_ == kAboutPage ? kUpdateButton : url_ == kDeleteDataPage ? kDialogText : kShownText,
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
    // Settings draws its pages a moment after they load: Profiles lists the profiles (New profile).
    const bool ready = profile_page               ? Has(text, "New profile")
                       : url_ == kAutofillPage    ? Has(text, "Addresses")
                       : url_ == kDeleteDataPage  ? Has(text, "Delete browsing data")
                                                  : Has(text, "Safety at a glance");
    if (!ready && ++reads_ < 20) {
      Later();
      return;
    }
    // Delete browsing data and Safety Hub say nothing of passwords: Chromium's password manager
    // isn't there to send anyone to (no-password-manager-ui.patch).
    if (url_ == kDeleteDataPage || url_ == kSafetyHubPage) {
      const bool delete_data = url_ == kDeleteDataPage;
      checks_[delete_data ? "delete_data_no_passwords" : "safety_hub_no_passwords"] =
          ready && !Has(base::ToLowerASCII(text), "password");
      if (!checks_[delete_data ? "delete_data_no_passwords" : "safety_hub_no_passwords"]) {
        autofill_text_ += " | " + url_ + ": " + text.substr(0, 400);
      }
      if (delete_data) {
        Load(kSafetyHubPage);
        return;
      }
      server_.reset(new LoginPageServer());
      // Unretained: the server is deleted on the IO thread, after this task.
      content::GetIOThreadTaskRunner({})->PostTaskAndReplyWithResult(
          FROM_HERE, base::BindOnce(&LoginPageServer::Start, base::Unretained(server_.get())),
          base::BindOnce(&SettingsDemo::OnServer, weak_factory_.GetWeakPtr()));
      return;
    }
    if (profile_page) {
      checks_["profile_title"] = Has(text, "Profiles");
      checks_["no_you_and_google"] = !Has(text, "You and Google");
      checks_["no_google"] = !Has(text, "Google");
      // Chromium's sync rows; Settings' menu has Little Browser's Sync.
      checks_["no_chromium_sync"] =
          !Has(text, "Sync and Google services") && !Has(text, "Turn on sync");
      Load(kAutofillPage);
      return;
    }
    checks_["autofill_title"] = Has(text, "Autofill");
    checks_["no_passwords"] =
        !Has(base::ToLowerASCII(text), "password") && !Has(text, "Password Manager");
    checks_["no_related_services"] = !Has(text, "Related services");
    checks_["no_google"] = checks_["no_google"] && !Has(text, "Google");
    autofill_text_ = text.substr(0, 600);
    Load(kDeleteDataPage);
  }

  void OnServer(uint16_t port) {
    if (!port) {
      checks_["password_field_menu_offered"] = false;
      Load(kAboutPage);
      return;
    }
    password_page_ = GURL("http://127.0.0.1:" + base::NumberToString(port) + "/login");
    Load(password_page_.spec().c_str());
  }

  // A password field's right-click menu has no "Import passwords", which would open Chromium's
  // password manager (no-password-manager.patch), though the menu's password items are offered
  // for the field: there, Chromium's own menu adds it whenever it has no saved password to offer.
  void CheckPasswordField() {
    content::RenderFrameHost* frame = tab_->GetPrimaryMainFrame();
    content::ContextMenuParams params;
    params.page_url = password_page_;
    params.frame_url = password_page_;
    params.is_editable = true;
    params.form_control_type = blink::mojom::FormControlType::kInputPassword;
    const bool offered = autofill::ShouldAddPasswordsManualFallbackItem(*frame, params);
    if (!offered && ++reads_ < 20) {
      Later();  // the password manager binds to the page a moment after it loads
      return;
    }
    DemoFieldMenu menu(*frame, params, /*is_paste_enabled=*/false,
                       /*is_paste_and_match_style_enabled=*/false);
    menu.Init();
    checks_["password_field_menu_offered"] = offered;
    checks_["password_field_no_import"] =
        !menu.menu_model()
             .GetIndexOfCommandId(IDC_CONTENT_CONTEXT_AUTOFILL_FALLBACK_PASSWORDS_IMPORT_PASSWORDS)
             .has_value();
    Load(kAboutPage);
  }

  void Load(const char* url) {
    url_ = url;
    reads_ = 0;
    tab_->GetController().LoadURL(GURL(url), content::Referrer(), ui::PAGE_TRANSITION_TYPED,
                                  std::string());
    Later();
  }

  void Finish(bool pass, const std::string& detail) {
    ReportDemo(kMode, pass, detail);
    delete this;
  }

  base::WeakPtr<content::WebContents> tab_;
  std::string url_;
  GURL password_page_;
  std::unique_ptr<LoginPageServer, content::BrowserThread::DeleteOnIOThread> server_;
  int reads_ = 0;
  std::map<std::string, bool> checks_;
  std::string autofill_text_;
  base::WeakPtrFactory<SettingsDemo> weak_factory_{this};
};

// --lb-sidebar-demo=spaces-settings: Settings › Spaces and the profiles on Settings › Profiles,
// driven through the page as a person would (its controls' own events).
constexpr char kSpacesMode[] = "spaces-settings";
constexpr char kSpacesPage[] = "chrome://settings/spaces";

// Finds elements through shadow roots: lbAll(selector) lists them all.
constexpr char16_t kDeepFind[] =
    u"window.lbAll = (sel) => {"
    u"  const out = [];"
    u"  const walk = (root) => {"
    u"    out.push(...root.querySelectorAll(sel));"
    u"    for (const n of root.querySelectorAll('*')) { if (n.shadowRoot) { walk(n.shadowRoot); } }"
    u"  };"
    u"  walk(document);"
    u"  return out;"
    u"};"
    u"window.lbIn = (host, sel) => lbAll(host).flatMap("
    u"    (h) => [...h.shadowRoot.querySelectorAll(sel)]);";

// --lb-sidebar-demo=settings-sync: Sync in Settings' menu opens the sync dialog.
constexpr char kSyncMode[] = "settings-sync";

// --lb-sidebar-demo=profiles: several profiles, managed from Settings › Profiles.
constexpr char kProfilesMode[] = "profiles";
constexpr char kSettingsRoot[] = "chrome://settings/";
constexpr char kSecondProfile[] = "Clients";

class SpacesSettingsDemo {
 public:
  SpacesSettingsDemo(BrowserWindowInterface* browser, const char* mode) : mode_(mode) {
    const bool profiles = mode_ == kProfilesMode;
    content::WebContents* tab = chrome::AddAndReturnTabAt(
        browser, GURL(profiles ? kSettingsRoot : kSpacesPage), -1, /*foreground=*/true);
    tab_ = tab ? tab->GetWeakPtr() : nullptr;
    original_ = ReadSpaces(*g_browser_process->local_state(), chrome::kInitialProfile);
    if (mode_ == kSyncMode) {
      Run(u"lbAll('#lbSync .menu-label').map(n => n.textContent.trim()).join()",
          &SpacesSettingsDemo::OnSyncItem);
      return;
    }
    if (profiles) {
      Run(u"lbAll('a#people').map(a => a.hasAttribute('selected')).join() + '|' +"
          u" lbIn('settings-lb-profiles-list', '.profile:not(.new)').length",
          &SpacesSettingsDemo::OnSettingsRoot);
      return;
    }
    Run(u"lbIn('settings-lb-spaces-page', '.space').length + ':' +"
        u" lbAll('#lbSpaces .menu-label').map(n => n.textContent).join() + ':' +"
        u" lbAll('#people .menu-label').map(n => n.textContent.trim()).join()",
        &SpacesSettingsDemo::OnShown);
  }

 private:
  using Step = void (SpacesSettingsDemo::*)(const std::string&);

  // Runs `script` (with lbAll defined) once the page is loaded, and passes its result on.
  void Run(std::u16string script, Step next) {
    script_ = std::move(script);
    next_ = next;
    PostDemoTask(base::BindOnce(&SpacesSettingsDemo::RunNow, weak_factory_.GetWeakPtr()),
                 base::Milliseconds(400));
  }

  void RunNow() {
    if (!tab_) {
      return Finish("the tab closed");
    }
    if (tab_->IsLoading()) {
      return Run(script_, next_);
    }
    tab_->GetPrimaryMainFrame()->ExecuteJavaScriptForTests(
        std::u16string(kDeepFind) + u"String(" + script_ + u")",
        base::BindOnce(
            [](base::WeakPtr<SpacesSettingsDemo> demo, base::Value value) {
              if (demo) {
                (demo.get()->*(demo->next_))(value.is_string() ? value.GetString() : "");
              }
            },
            weak_factory_.GetWeakPtr()),
        content::ISOLATED_WORLD_ID_GLOBAL);
  }

  // Polls `script` until `done` says its result is what it waits for, then goes on to `next`.
  // `again`, if given, is what to run while waiting instead of the step's script (which may act on
  // the page, not only read it).
  bool Waiting(const std::string& result, bool done, const char16_t* again = nullptr) {
    if (!done && ++reads_ < 25) {
      Run(again ? std::u16string(again) : script_, next_);
      return true;
    }
    reads_ = 0;
    return false;
  }

  std::vector<Space> Spaces() {
    return ReadSpaces(*g_browser_process->local_state(), chrome::kInitialProfile);
  }

  void Expect(bool ok, const std::string& name) {
    detail_ += " " + name + "=" + (ok ? "1" : "0");
    pass_ = pass_ && ok;
  }

  // The page lists every space; the menu has Spaces, and Profiles in place of Profile.
  void OnShown(const std::string& result) {
    const std::string rows = base::NumberToString(original_.size()) + ":";
    if (Waiting(result, result.starts_with(rows) && Has(result, "Spaces"))) {
      return;
    }
    Expect(result.starts_with(rows), "a_row_per_space");
    if (!result.starts_with(rows)) {
      detail_ += " (page: " + result + ")";
    }
    Expect(Has(result, ":Spaces:"), "menu_has_spaces");
    Expect(result.ends_with(":Profiles"), "menu_says_profiles");
    if (original_.size() < 2) {
      return Finish("needs two spaces");
    }
    Snapshot("lb-ui-snapshot-spaces-settings");
    Run(u"lbIn('settings-lb-spaces-page', '#autoArchive')[0].value",
        &SpacesSettingsDemo::OnAutoArchiveShown);
  }

  // Archive unused tabs after: 7 days to start with; choosing 30 days sets the setting.
  void OnAutoArchiveShown(const std::string& result) {
    if (Waiting(result, result == "1")) {
      return;
    }
    Expect(result == "1", "archive_shows_7_days");
    Run(u"(s => (s.value = '2', s.dispatchEvent(new Event('change')), s.value))("
        u"lbIn('settings-lb-spaces-page', '#autoArchive')[0])",
        &SpacesSettingsDemo::OnAutoArchiveChosen);
  }

  void OnAutoArchiveChosen(const std::string& result) {
    PrefService& local_state = *g_browser_process->local_state();
    if (Waiting(result, GetAutoArchive(local_state) == AutoArchive::kMonth)) {
      return;
    }
    Expect(GetAutoArchive(local_state) == AutoArchive::kMonth, "archive_set_30_days");
    SetAutoArchive(local_state, AutoArchive::kWeek);
    Run(u"lbIn('settings-lb-spaces-page', '.handle')[0].dispatchEvent("
        u"new KeyboardEvent('keydown', {key: 'ArrowDown', bubbles: true})), 'pressed'",
        &SpacesSettingsDemo::OnMovedDown);
  }

  // ---- --lb-sidebar-demo=settings-sync

  // The menu has Sync, after Spaces; clicking it opens the sync dialog and Settings stays where it
  // was.
  void OnSyncItem(const std::string& result) {
    if (Waiting(result, result == "Sync")) {
      return;
    }
    Expect(result == "Sync", "menu_has_sync");
    if (result != "Sync") {
      return Finish("(menu: " + result + ")");
    }
    Snapshot("lb-ui-snapshot-spaces-settings");
    Run(u"lbAll('a#lbSync')[0].click(), 'clicked'", &SpacesSettingsDemo::OnSyncClicked);
  }

  void OnSyncClicked(const std::string&) {
    Run(u"location.pathname", &SpacesSettingsDemo::CheckSyncOpened);
  }

  void CheckSyncOpened(const std::string& result) {
    const bool open = IsSyncDialogOpen();
    if (Waiting(result, open && result == "/spaces")) {
      return;
    }
    Expect(open, "sync_dialog_opens");
    Expect(result == "/spaces", "settings_stays_on_spaces");
    if (result != "/spaces") {
      detail_ += " (path: " + result + ")";
    }
    Finish(std::string());
  }

  // Down on the first space's focused handle moves it below the second.
  void OnMovedDown(const std::string&) {
    Run(u"lbIn('settings-lb-spaces-page', '.space').map(r => r.dataset.id).join()",
        &SpacesSettingsDemo::CheckMovedDown);
  }
  void CheckMovedDown(const std::string& result) {
    const std::vector<Space> spaces = Spaces();
    const bool moved =
        spaces.size() >= 2 && spaces[1].id == original_[0].id && spaces[0].id == original_[1].id;
    if (Waiting(result, moved && result.starts_with(original_[1].id))) {
      return;
    }
    Expect(moved, "move_down_moves");
    Expect(result.starts_with(original_[1].id), "list_follows_order");
    Run(u"(() => { const i = lbIn('settings-lb-spaces-page', 'input.name')[0];"
        u" i.value = 'Renamed in Settings';"
        u" i.dispatchEvent(new Event('change')); return 'renamed'; })()",
        &SpacesSettingsDemo::CheckRenamed);
  }

  // A new name typed in the first row renames that space.
  void CheckRenamed(const std::string& result) {
    const std::vector<Space> spaces = Spaces();
    const bool renamed = !spaces.empty() && spaces[0].name == "Renamed in Settings";
    if (Waiting(result, renamed, u"'again'")) {
      return;
    }
    Expect(renamed, "rename");
    Run(u"(() => { const s = lbIn('settings-lb-spaces-page', '.space')[0]"
        u"    .querySelectorAll('.swatch')[0];"
        u" s.click(); return s.getAttribute('aria-label') + '|' + s.style.background; })()",
        &SpacesSettingsDemo::CheckColour);
  }

  // The first colour's swatch (a real colour), chosen for the first row, colours its space.
  void CheckColour(const std::string& result) {
    const std::vector<Space> spaces = Spaces();
    const bool coloured = !spaces.empty() && spaces[0].hue == SpaceColours()[0].hue;
    if (Waiting(result, coloured, u"'again'")) {
      return;
    }
    Expect(coloured, "colour");
    Expect(Has(result, "|rgb("), "swatch_is_a_colour");
    // Delete asks first; Cancel keeps the space.
    Run(u"(() => { lbIn('settings-lb-spaces-page', '.delete')[0].click();"
        u" const d = lbIn('settings-lb-spaces-page', '#confirmDelete')[0];"
        u" const open = d.open; const title = d.querySelector('[slot=title]').textContent;"
        u" lbIn('settings-lb-spaces-page', '.cancel-button')[0].click();"
        u" return open + '|' + title; })()",
        &SpacesSettingsDemo::CheckDeleteAsks);
  }

  void CheckDeleteAsks(const std::string& result) {
    if (Waiting(result, result.starts_with("true|Delete"))) {
      return;
    }
    Expect(result.starts_with("true|Delete “") && Spaces().size() == original_.size(),
           "delete_asks");
    // Put things back as they were: order, name and colour.
    SidebarController* controller = Controller();
    if (controller) {
      // The first space went second, and the second, now first, was renamed and coloured.
      controller->MoveSpace(1, 0);
      controller->RenameSpace(1, original_[1].name);
      controller->SetSpaceHue(1, original_[1].hue);
    }
    tab_->GetController().LoadURL(GURL(kProfilesPage), content::Referrer(),
                                  ui::PAGE_TRANSITION_TYPED, std::string());
    Run(u"lbIn('settings-lb-profiles-list', '.profile:not(.new)').map(r =>"
        u" r.querySelector('.name').textContent.trim() + '|' +"
        u" r.querySelector('.spaces').textContent.trim() + '|' +"
        u" (r.querySelector('.chip') ? 'current' : '')).join(';') + '#' +"
        u" lbIn('settings-lb-profiles-list', '.new').length + '#' +"
        u" lbAll('#importDataDialogTrigger').filter(n => !n.hidden).length",
        &SpacesSettingsDemo::CheckProfiles);
  }

  // Settings › Profiles lists the one profile, this window's, with its spaces counted and named,
  // and New profile; the profiles' page has no import of its own (it is each profile's).
  void CheckProfiles(const std::string& result) {
    if (Waiting(result, Has(result, "|current"))) {
      return;
    }
    Snapshot("lb-ui-snapshot-profiles-settings");
    const std::string spaces = base::NumberToString(original_.size()) + " spaces: ";
    Expect(result.starts_with("Personal|" + spaces) && Has(result, "|current#1#0"),
           "profiles_listed");
    profiles_ = result;
    Run(u"lbIn('settings-lb-profiles-list', '.profile')[0].click(), 'opened'",
        &SpacesSettingsDemo::OnProfileOpened);
  }

  // A profile's row opens its page: its name, its spaces, import into it, and neither all of its
  // settings (it is this window's) nor Delete (the only profile).
  void OnProfileOpened(const std::string&) {
    Run(u"location.pathname + location.search + '|' +"
        u" lbIn('settings-lb-profile-page', '#name').map(n => n.value).join() + '|' +"
        u" lbIn('settings-lb-profile-page', '#spaces').map(n => n.textContent.trim()).join() +"
        u" '|' + lbIn('settings-lb-profile-page', '#import').length +"
        u" lbIn('settings-lb-profile-page', '#allSettings').length +"
        u" lbIn('settings-lb-profile-page', '#delete').length + '|' +"
        u" lbAll('settings-lb-profile-page').map(e => e.dir_ + '/' +"
        u" JSON.stringify(e.profile_)).join()",
        &SpacesSettingsDemo::CheckProfilePage);
  }
  void CheckProfilePage(const std::string& result) {
    if (Waiting(result, result.starts_with("/profile?dir=Default|Personal|"))) {
      return;
    }
    Snapshot("lb-ui-snapshot-profile-settings");
    Expect(result.starts_with("/profile?dir=Default|Personal|") && Has(result, "|100|"),
           "profile_page");
    if (!pass_) {
      detail_ += " | profiles: " + profiles_ + " | page: " + result;
    }
    const std::vector<Space> spaces = Spaces();
    bool restored = spaces.size() == original_.size();
    for (size_t i = 0; restored && i < spaces.size(); ++i) {
      restored = spaces[i].id == original_[i].id && spaces[i].name == original_[i].name &&
                 spaces[i].hue == original_[i].hue;
    }
    Expect(restored, "spaces_put_back");
    Finish(std::string());
  }

  // With --<switch_name>=<png>, the page as it is now, from its own surface.
  void Snapshot(const char* switch_name) {
    const base::FilePath path =
        base::CommandLine::ForCurrentProcess()->GetSwitchValuePath(switch_name);
    content::RenderWidgetHostView* view = tab_ ? tab_->GetRenderWidgetHostView() : nullptr;
    if (path.empty() || !view) {
      return;
    }
    view->CopyFromSurface(
        gfx::Rect(), gfx::Size(), base::Seconds(5),
        base::BindOnce(
            [](base::FilePath path, const content::CopyFromSurfaceResult& result) {
              if (!result.has_value()) {
                return;
              }
              std::optional<std::vector<uint8_t>> png =
                  gfx::PNGCodec::EncodeBGRASkBitmap(result->bitmap,
                                                    /*discard_transparency=*/true);
              if (png) {
                base::WriteFile(path, *png);
              }
            },
            path));
  }

  SidebarController* Controller() {
    tabs::TabInterface* tab = tab_ ? tabs::TabInterface::MaybeGetFromContents(tab_.get()) : nullptr;
    BrowserWindowInterface* browser = tab ? tab->GetBrowserWindowInterface() : nullptr;
    return browser ? SidebarController::FromBrowser(browser) : nullptr;
  }

  void Finish(const std::string& failure) {
    if (!failure.empty()) {
      pass_ = false;
      detail_ += " " + failure;
    }
    ReportDemo(mode_, pass_, detail_);
    delete this;
  }

  // ---- --lb-sidebar-demo=profiles

  ProfileAttributesStorage& Storage() {
    return g_browser_process->profile_manager()->GetProfileAttributesStorage();
  }

  // The second profile, by its name, if it is listed.
  ProfileAttributesEntry* Second() {
    for (ProfileAttributesEntry* entry : Storage().GetAllProfilesAttributes()) {
      if (entry->GetLocalProfileName() == base::UTF8ToUTF16(second_name_) && !entry->IsOmitted()) {
        return entry;
      }
    }
    return nullptr;
  }

  bool SpaceOf(const std::string& dir) {
    for (const Space& space : Spaces()) {
      if (space.profile == dir) {
        return true;
      }
    }
    return false;
  }

  // Settings opened at its top shows Profiles, selected in its menu, with the one profile.
  void OnSettingsRoot(const std::string& result) {
    if (Waiting(result, result == "true|1")) {
      return;
    }
    Expect(result == "true|1", "root_selects_profiles");
    if (result != "true|1") {
      detail_ += " (root: " + result + ")";
    }
    second_name_ = kSecondProfile;
    // New profile, its name typed and Create chosen, as a person would.
    Run(u"(() => { lbIn('settings-lb-profiles-list', '.new')[0].click();"
        u" const n = lbIn('settings-lb-profiles-list', '#newProfileName')[0];"
        u" n.value = 'Clients';"
        u" lbIn('settings-lb-profiles-list', '#newProfile .action-button')[0].click();"
        u" return 'created'; })()",
        &SpacesSettingsDemo::OnNewProfile);
  }

  // The new profile exists, with a first space of its name.
  void OnNewProfile(const std::string& result) {
    ProfileAttributesEntry* second = Second();
    const std::string dir = second ? second->GetPath().BaseName().AsUTF8Unsafe() : "";
    const bool made = second && SpaceOf(dir);
    if (Waiting(result, made, u"'again'")) {
      return;
    }
    Expect(made, "new_profile_with_a_space");
    if (!made) {
      return Finish("no second profile");
    }
    second_dir_ = dir;
    tab_->GetController().LoadURL(GURL(kProfilesPage), content::Referrer(),
                                  ui::PAGE_TRANSITION_TYPED, std::string());
    Run(u"lbIn('settings-lb-profiles-list', '.profile:not(.new)').map(r =>"
        u" r.querySelector('.name').textContent.trim() + '|' +"
        u" r.querySelector('.spaces').textContent.trim() + '|' +"
        u" (r.querySelector('.chip') ? 'current' : '')).join(';')",
        &SpacesSettingsDemo::CheckTwoProfiles);
  }

  // Both are listed: this window's, and the new one with its one space.
  void CheckTwoProfiles(const std::string& result) {
    if (Waiting(result, Has(result, ";") && Has(result, "Clients|1 space:"))) {
      return;
    }
    Expect(Has(result, "Personal|") && Has(result, "|current") && Has(result, "Clients|1 space:") &&
               !Has(result, "Clients|1 space: 🏠"),
           "both_listed");
    profiles_ = result;
    Run(u"(() => { const r = lbIn('settings-lb-profiles-list', '.profile:not(.new)')"
        u"   .find(r => r.querySelector('.name').textContent.trim() == 'Clients');"
        u" if (!r) return 'no row'; r.click(); return 'opened'; })()",
        &SpacesSettingsDemo::OnSecondOpened);
  }

  // The other profile's page offers all of its settings and Delete; a new name renames it.
  void OnSecondOpened(const std::string& clicked) {
    clicked_ = clicked;
    Run(u"location.search + '|' +"
        u" lbIn('settings-lb-profile-page', '#import').length +"
        u" lbIn('settings-lb-profile-page', '#allSettings').length +"
        u" lbIn('settings-lb-profile-page', '#delete').length",
        &SpacesSettingsDemo::CheckSecondPage);
  }
  void CheckSecondPage(const std::string& result) {
    // The page's address names the profile's directory, its space encoded as a form does.
    std::string dir = second_dir_;
    std::replace(dir.begin(), dir.end(), ' ', '+');
    const std::string page = "?dir=" + dir + "|";
    if (Waiting(result, result == page + "111")) {
      return;
    }
    Snapshot("lb-ui-snapshot-other-profile");
    Expect(result == page + "111", "other_profile_page");
    if (result != page + "111") {
      detail_ +=
          " (page: " + result + " " + tab_->GetVisibleURL().spec() + " click: " + clicked_ + ")";
    }
    Run(u"(() => { const i = lbIn('settings-lb-profile-page', '#name')[0];"
        u" i.value = 'Clients renamed'; i.dispatchEvent(new Event('change'));"
        u" return 'renamed'; })()",
        &SpacesSettingsDemo::CheckRenamedProfile);
  }

  void CheckRenamedProfile(const std::string& result) {
    second_name_ = "Clients renamed";
    // This window's sidebar names the profile anew: its space's button says it.
    bool named = false;
    tabs::TabInterface* tab = tab_ ? tabs::TabInterface::MaybeGetFromContents(tab_.get()) : nullptr;
    BrowserWindowInterface* window = tab ? tab->GetBrowserWindowInterface() : nullptr;
    for (const std::u16string& name :
         window ? SpaceButtonNamesForDemo(window) : std::vector<std::u16string>()) {
      named = named || name.ends_with(u"(Clients renamed)");
    }
    if (Waiting(result, Second() != nullptr && named, u"'again'")) {
      return;
    }
    Expect(Second() != nullptr, "rename_profile");
    Expect(named, "sidebar_follows_profile_rename");
    Run(u"lbIn('settings-lb-profile-page', '#allSettings')[0].click(), 'opened'",
        &SpacesSettingsDemo::CheckItsSettings);
  }

  // How many windows `dir`'s profile has.
  int CountWindowsOf(const std::string& dir) {
    int count = 0;
    ForEachCurrentBrowserWindowInterfaceOrderedByActivation([&](BrowserWindowInterface* b) {
      if (b->GetProfile()->GetBaseName().AsUTF8Unsafe() == dir) {
        ++count;
      }
      return true;
    });
    return count;
  }
  bool ItsSettingsShown() {
    bool shown = false;
    ForEachCurrentBrowserWindowInterfaceOrderedByActivation([&](BrowserWindowInterface* b) {
      content::WebContents* page = b->GetTabStripModel()->GetActiveWebContents();
      if (b->GetProfile()->GetBaseName().AsUTF8Unsafe() == second_dir_ && page &&
          page->GetVisibleURL().spec().starts_with(kSettingsRoot)) {
        shown = true;
      }
      return !shown;
    });
    return shown;
  }

  // All of this profile's settings opens Settings in a window of that profile.
  void CheckItsSettings(const std::string& result) {
    if (Waiting(result, ItsSettingsShown(), u"'again'")) {
      return;
    }
    Expect(ItsSettingsShown(), "its_settings_in_its_window");
    // Delete asks first; Delete in the question deletes it.
    Run(u"(() => { lbIn('settings-lb-profile-page', '#delete')[0].click();"
        u" const d = lbIn('settings-lb-profile-page', '#confirm')[0]; const open = d.open;"
        u" lbIn('settings-lb-profile-page', '#confirmDelete')[0].click();"
        u" return String(open); })()",
        &SpacesSettingsDemo::CheckProfileDeleted);
  }

  // The profile leaves the list, with its spaces; its windows close; the page goes back to the
  // list, which has the one profile again.
  void CheckProfileDeleted(const std::string& result) {
    asked_ = asked_ || result == "true";
    const bool gone = !Second() && !SpaceOf(second_dir_) && CountWindowsOf(second_dir_) == 0;
    if (Waiting(result, gone, u"'again'")) {
      return;
    }
    Expect(asked_, "delete_profile_asks");
    Expect(gone, "profile_and_spaces_deleted");
    Run(u"location.pathname + '|' +"
        u" lbIn('settings-lb-profiles-list', '.profile:not(.new)').length",
        &SpacesSettingsDemo::CheckBackToList);
  }
  void CheckBackToList(const std::string& result) {
    if (Waiting(result, result == "/people|1")) {
      return;
    }
    Expect(result == "/people|1", "back_to_one_profile");
    if (!pass_) {
      detail_ += " | profiles: " + profiles_ + " | last: " + result;
    }
    Finish(std::string());
  }

  static constexpr char kProfilesPage[] = "chrome://settings/people";

  const std::string mode_;
  std::string second_name_;
  std::string second_dir_;
  std::string clicked_;
  bool asked_ = false;
  base::WeakPtr<content::WebContents> tab_;
  std::vector<Space> original_;
  std::string profiles_;
  std::u16string script_;
  Step next_ = nullptr;
  int reads_ = 0;
  bool pass_ = true;
  std::string detail_;
  base::WeakPtrFactory<SpacesSettingsDemo> weak_factory_{this};
};

}  // namespace

bool MaybeRunSettingsDemo(BrowserWindowInterface* browser, const std::string& mode) {
  if (mode == kSpacesMode || mode == kProfilesMode || mode == kSyncMode) {
    const char* name = mode == kSpacesMode    ? kSpacesMode
                       : mode == kSyncMode    ? kSyncMode
                                              : kProfilesMode;
    FailDemoAfter(name, base::Seconds(90));
    new SpacesSettingsDemo(browser, name);  // deletes itself once it has reported
    return true;
  }
  if (mode != kMode) {
    return false;
  }
  FailDemoAfter(kMode, base::Seconds(30));
  new SettingsDemo(browser);  // deletes itself once it has reported
  return true;
}

}  // namespace lb
