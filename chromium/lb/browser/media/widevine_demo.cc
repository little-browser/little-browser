// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/media/widevine_demo.h"

#include <string>

#include "base/functional/bind.h"
#include "base/functional/callback_helpers.h"
#include "base/memory/weak_ptr.h"
#include "base/time/time.h"
#include "base/values.h"
#include "build/build_config.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "content/public/browser/navigation_controller.h"
#include "content/public/browser/render_frame_host.h"
#include "content/public/browser/web_contents.h"
#include "content/public/common/isolated_world_ids.h"
#include "lb/browser/demo/demo_report.h"
#include "ui/base/page_transition_types.h"
#include "url/gurl.h"

#if BUILDFLAG(IS_MAC)
#include "base/files/file_path.h"
#include "base/process/process_handle.h"
#include "base/strings/string_util.h"
#include "content/public/browser/service_process_host.h"
#include "content/public/browser/service_process_info.h"
#include "lb/browser/media/cdm_helper.h"
#include "media/mojo/mojom/cdm_service.mojom.h"
#endif

namespace lb {

namespace {

constexpr char kMode[] = "widevine";
// Any https page: encrypted media needs a secure context.
constexpr char kPage[] = "https://example.com/";

// Asks for Widevine as a player does (software-level decryption, H.264 and AAC), then for its
// MediaKeys, which starts the CDM's process and loads the CDM there; keeps them, as a player does,
// so the process stays while the page is up. The answer lands in a global the probe reads: 'ok',
// or 'FAIL <error>', also when the request itself throws (no secure context: an error page).
constexpr char16_t kAsk[] =
    u"(() => { window.__lbWidevine = 'pending';"
    u"  try {"
    u"    navigator.requestMediaKeySystemAccess('com.widevine.alpha', [{"
    u"      initDataTypes: ['cenc'],"
    u"      videoCapabilities: [{contentType: 'video/mp4; codecs=\"avc1.42E01E\"',"
    u"                           robustness: 'SW_SECURE_DECODE'}],"
    u"      audioCapabilities: [{contentType: 'audio/mp4; codecs=\"mp4a.40.2\"',"
    u"                           robustness: 'SW_SECURE_CRYPTO'}]}])"
    u"    .then(access => access.createMediaKeys())"
    u"    .then(keys => { window.__lbMediaKeys = keys; window.__lbWidevine = 'ok'; },"
    u"          e => { window.__lbWidevine = 'FAIL ' + e.name + ': ' + e.message; });"
    u"  } catch (e) { window.__lbWidevine = 'FAIL ' + e; }"
    u"  return true; })()";
constexpr char16_t kProbe[] = u"window.__lbWidevine || 'missing'";

// The CDM arrives through the component updater, which a fresh profile starts fetching it at
// startup: asked again while it fails, until the demo's deadline.
constexpr base::TimeDelta kRetry = base::Seconds(5);
constexpr base::TimeDelta kGiveUp = base::Seconds(50);

std::string AsString(const base::Value& value) {
  return value.is_string() ? value.GetString() : "?";
}

#if BUILDFLAG(IS_MAC)
// The executable the CDM's process runs, by name, or what is there instead. MediaKeys alone
// don't prove the process is in the helper without library validation: while nothing is signed
// with the hardened runtime (a dev build, an ad-hoc package) an ordinary helper loads the CDM too.
std::string CdmProcessExecutable() {
  for (const content::ServiceProcessInfo& info :
       content::ServiceProcessHost::GetRunningProcessInfo()) {
    if (!info.IsService<media::mojom::CdmServiceBroker>()) {
      continue;
    }
    base::FilePath path = base::GetProcessExecutablePath(info.GetProcess().Handle());
    return path.empty() ? "a process with no known executable" : path.BaseName().value();
  }
  return "not running";
}
#endif

class Demo {
 public:
  explicit Demo(BrowserWindowInterface* browser) : browser_(browser->GetWeakPtr()) {}

  void Start() {
    content::WebContents* contents = ActiveContentsForDemo(browser_.get());
    if (!contents) {
      Finish(false, "no tab");
      return;
    }
    contents->GetController().LoadURL(GURL(kPage), content::Referrer(), ui::PAGE_TRANSITION_TYPED,
                                      std::string());
    After(base::Seconds(3), &Demo::Ask);
    After(kGiveUp, &Demo::GiveUp);
  }

 private:
  void After(base::TimeDelta delay, void (Demo::*step)()) {
    PostDemoTask(base::BindOnce(step, weak_.GetWeakPtr()), delay);
  }

  content::RenderFrameHost* MainFrame() {
    content::WebContents* contents = ActiveContentsForDemo(browser_.get());
    return contents ? contents->GetPrimaryMainFrame() : nullptr;
  }

  void Ask() {
    content::RenderFrameHost* frame = MainFrame();
    if (!frame) {
      Finish(false, "the tab went away");
      return;
    }
    ++asked_;
    frame->ExecuteJavaScriptForTests(kAsk, base::DoNothing(), content::ISOLATED_WORLD_ID_GLOBAL);
    After(base::Seconds(2), &Demo::Probe);
  }

  void Probe() {
    content::RenderFrameHost* frame = MainFrame();
    if (!frame) {
      Finish(false, "the tab went away");
      return;
    }
    frame->ExecuteJavaScriptForTests(kProbe, base::BindOnce(&Demo::OnProbe, weak_.GetWeakPtr()),
                                     content::ISOLATED_WORLD_ID_GLOBAL);
  }

  void OnProbe(base::Value result) {
    last_ = AsString(result);
    if (last_ == "ok") {
      std::string detail = "Widevine MediaKeys after " + std::to_string(asked_) + " request(s)";
#if BUILDFLAG(IS_MAC)
      std::string executable = CdmProcessExecutable();
      if (!base::EndsWith(executable, kCdmHelperSuffix)) {
        Finish(false, detail + ", but the CDM's process is " + executable +
                          ", not the helper without library validation");
        return;
      }
      detail += ", the CDM in " + executable;
#endif
      Finish(true, detail);
      return;
    }
    if (last_ == "pending") {
      After(base::Seconds(1), &Demo::Probe);
      return;
    }
    // Not there yet (still downloading), or refused (the CDM didn't load): ask again.
    After(kRetry, &Demo::Ask);
  }

  void GiveUp() {
    Finish(false, "after " + std::to_string(asked_) + " request(s): " + last_);
  }

  void Finish(bool pass, const std::string& detail) {
    ReportDemo(kMode, pass, detail);
    delete this;
  }

  base::WeakPtr<BrowserWindowInterface> browser_;
  int asked_ = 0;
  std::string last_ = "not asked";
  base::WeakPtrFactory<Demo> weak_{this};
};

}  // namespace

void RunWidevineDemo(BrowserWindowInterface* browser) {
  FailDemoAfter(kMode, base::Seconds(60));
  (new Demo(browser))->Start();
}

}  // namespace lb
