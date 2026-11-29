// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_IMPORTER_IMPORT_SOURCES_PLATFORM_H_
#define LB_BROWSER_IMPORTER_IMPORT_SOURCES_PLATFORM_H_

#include <cstdint>
#include <string>
#include <vector>

#include "base/files/file_path.h"

// What import_sources.cc asks of the platform: where browsers keep their data, which is the
// default browser, and their icons. macOS: import_sources_mac.cc; Linux: import_sources_linux.cc.
// Each runs on a thread that may block.
namespace lb::import_platform {

// A browser install that may have data to import, before its Local State is read.
struct Candidate {
  Candidate();
  Candidate(const Candidate&);
  Candidate& operator=(const Candidate&);
  ~Candidate();

  std::u16string name;  // as the dialog lists it
  bool is_arc = false;
  base::FilePath user_data;
  // Arc: its sidebar file (spaces, tabs).
  base::FilePath arc_sidebar;
  // Compared with DefaultBrowserAppId(): its macOS bundle id, or its Linux .desktop id.
  std::string app_id;
  // Where its cookie key is (ImportSource::keychain_service, keychain_account).
  std::string key_service;
  std::string key_account;
  // Linux: its app icon as PNG; empty where AppIconForAppId finds it.
  std::vector<uint8_t> icon_png;
};

// The folder browsers keep their data under: ~/Library/Application Support on macOS, the home
// folder on Linux.
base::FilePath DefaultImportRoot();

// The default browser's app id (bundle id, .desktop id), or empty.
std::string DefaultBrowserAppId();

// The installs under `root` that may have data, by name; `default_app_id` picks which of an
// install's ids it is compared by.
std::vector<Candidate> FindCandidates(const base::FilePath& root,
                                      const std::string& default_app_id);

// Firefox's app id, as compared with the default browser's.
std::string FirefoxAppId(const std::string& default_app_id);

// Firefox's icon as PNG where the dialog can't find it by app id (Linux), or empty.
std::vector<uint8_t> FirefoxIconPng(const std::string& app_id);

}  // namespace lb::import_platform

#endif  // LB_BROWSER_IMPORTER_IMPORT_SOURCES_PLATFORM_H_
