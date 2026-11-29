// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include <CoreServices/CoreServices.h>

#include <string>
#include <vector>

#include "base/apple/scoped_cftyperef.h"
#include "base/files/file_util.h"
#include "base/strings/sys_string_conversions.h"
#include "base/strings/utf_string_conversions.h"
#include "lb/browser/importer/import_sources_platform.h"
#include "lb/core_bridge/lib.rs.h"

namespace lb::import_platform {

base::FilePath DefaultImportRoot() {
  return base::GetHomeDir().AppendASCII("Library").AppendASCII("Application Support");
}

// The bundle id of the Mac's default browser (the app that opens https links), or empty.
std::string DefaultBrowserAppId() {
  base::apple::ScopedCFTypeRef<CFURLRef> url(
      CFURLCreateWithString(nullptr, CFSTR("https://example.com/"), nullptr));
  base::apple::ScopedCFTypeRef<CFURLRef> app(
      LSCopyDefaultApplicationURLForURL(url.get(), kLSRolesAll, nullptr));
  if (!app) {
    return std::string();
  }
  base::apple::ScopedCFTypeRef<CFBundleRef> bundle(CFBundleCreate(nullptr, app.get()));
  CFStringRef id = bundle ? CFBundleGetIdentifier(bundle.get()) : nullptr;
  return id ? base::SysCFStringRefToUTF8(id) : std::string();
}

std::vector<Candidate> FindCandidates(const base::FilePath& root,
                                      const std::string& default_app_id) {
  std::vector<Candidate> found;
  const base::FilePath arc_sidebar = root.Append(std::string(core::arc_sidebar_file()));
  for (const core::BrowserSource& b : core::browser_sources()) {
    Candidate c;
    c.name = base::UTF8ToUTF16(std::string(b.name));
    c.is_arc = b.is_arc;
    c.user_data = root.Append(std::string(b.mac_user_data));
    c.app_id = std::string(b.mac_bundle_id);
    c.key_service = std::string(b.mac_keychain_service);
    c.key_account = std::string(b.mac_keychain_account);
    if (b.is_arc) {
      c.arc_sidebar = arc_sidebar;
    }
    // Arc counts when either its profiles or its sidebar are there.
    if (base::PathExists(c.user_data.AppendASCII("Local State")) ||
        (b.is_arc && base::PathExists(arc_sidebar))) {
      found.push_back(std::move(c));
    }
  }
  return found;
}

std::string FirefoxAppId(const std::string& default_app_id) {
  return std::string(core::firefox_bundle_id());
}

std::vector<uint8_t> FirefoxIconPng(const std::string& app_id) {
  return {};  // AppIconForAppId finds it by bundle id
}

}  // namespace lb::import_platform
