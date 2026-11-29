// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include <memory>
#include <string>
#include <vector>

#include "base/command_line.h"
#include "base/environment.h"
#include "base/files/file_util.h"
#include "base/process/launch.h"
#include "base/strings/cstring_view.h"
#include "base/strings/string_util.h"
#include "base/strings/utf_string_conversions.h"
#include "lb/browser/importer/import_sources_platform.h"
#include "lb/browser/importer/import_text.h"
#include "lb/core_bridge/lib.rs.h"

namespace lb::import_platform {

namespace {

// Browser icons are small; anything bigger isn't one.
constexpr int64_t kMaxIconBytes = 2 * 1024 * 1024;

// An environment variable lb-core can take, or empty: one that isn't UTF-8 names no folder it
// could read.
std::string Env(base::Environment& env, base::cstring_view name) {
  std::string value = env.GetVar(name).value_or(std::string());
  return IsCoreText(value) ? value : std::string();
}

rust::Vec<rust::String> DataDirs() {
  std::unique_ptr<base::Environment> env = base::Environment::Create();
  return core::linux_data_dirs(ToCoreText(base::GetHomeDir().value()), Env(*env, "XDG_DATA_HOME"),
                               Env(*env, "XDG_DATA_DIRS"));
}

// The PNG of the icon a .desktop file for one of `desktop_ids` names, or empty: the first file's
// icon that we find, so one that names an icon we can't show (a user's copy, say) falls back to
// the next file's.
std::vector<uint8_t> IconPng(const std::vector<std::string>& desktop_ids) {
  const rust::Vec<rust::String> dirs = DataDirs();
  for (const std::string& id : desktop_ids) {
    for (const rust::String& file : core::linux_desktop_files(id, dirs)) {
      std::string text;
      if (!base::ReadFileToStringWithMaxSize(base::FilePath(std::string(file)), &text,
                                             kMaxIconBytes)) {
        continue;
      }
      const std::string icon(core::linux_desktop_entry_icon(ToCoreText(text)));
      for (const rust::String& png : core::linux_icon_files(icon, dirs)) {
        std::string bytes;
        if (base::ReadFileToStringWithMaxSize(base::FilePath(std::string(png)), &bytes,
                                              kMaxIconBytes) &&
            !bytes.empty()) {
          return std::vector<uint8_t>(bytes.begin(), bytes.end());
        }
      }
    }
  }
  return {};
}

std::vector<std::string> ToStrings(const rust::Vec<rust::String>& v) {
  std::vector<std::string> out;
  for (const rust::String& s : v) {
    out.emplace_back(s);
  }
  return out;
}

}  // namespace

base::FilePath DefaultImportRoot() {
  return base::GetHomeDir();
}

// The .desktop id `xdg-settings` reports for the default browser, or empty.
std::string DefaultBrowserAppId() {
  std::string out;
  if (!base::GetAppOutput({"xdg-settings", "get", "default-web-browser"}, &out)) {
    return std::string();
  }
  const std::string id(base::TrimWhitespaceASCII(out, base::TRIM_ALL));
  return IsCoreText(id) ? id : std::string();
}

std::vector<Candidate> FindCandidates(const base::FilePath& root,
                                      const std::string& default_app_id) {
  rust::Vec<rust::String> present;
  for (const rust::String& folder : core::linux_user_data_folders()) {
    if (base::PathExists(root.Append(std::string(folder)).AppendASCII("Local State"))) {
      present.push_back(folder);
    }
  }
  std::vector<Candidate> found;
  for (const core::LinuxBrowserSource& s : core::linux_sources(present)) {
    Candidate c;
    c.name = base::UTF8ToUTF16(std::string(s.name));
    c.user_data = root.Append(std::string(s.user_data));
    c.app_id = std::string(core::linux_app_id(s.desktop_ids, default_app_id));
    c.key_service = std::string(s.secret_application);
    c.icon_png = IconPng(ToStrings(s.desktop_ids));
    found.push_back(std::move(c));
  }
  return found;
}

std::string FirefoxAppId(const std::string& default_app_id) {
  return std::string(core::linux_app_id(core::firefox_linux_desktop_ids(), default_app_id));
}

std::vector<uint8_t> FirefoxIconPng(const std::string& app_id) {
  std::vector<std::string> ids = ToStrings(core::firefox_linux_desktop_ids());
  // Its own .desktop file first: the one the default browser setting names, if it is Firefox.
  std::erase(ids, app_id);
  ids.insert(ids.begin(), app_id);
  return IconPng(ids);
}

}  // namespace lb::import_platform
