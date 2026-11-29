// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/importer/import_sources.h"

#include <memory>
#include <string>
#include <utility>
#include <vector>

#include "base/command_line.h"
#include "base/files/file_util.h"
#include "base/functional/bind.h"
#include "base/strings/string_number_conversions.h"
#include "base/strings/utf_string_conversions.h"
#include "base/task/sequenced_task_runner.h"
#include "base/task/thread_pool.h"
#include "build/build_config.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/importer/importer_list.h"
#include "lb/browser/importer/import_sources_platform.h"
#include "lb/browser/importer/import_text.h"
#include "lb/core_bridge/lib.rs.h"

namespace lb {

namespace {

// Arc's spaces as the dialog lists them: each with its profile's name when it isn't in Arc's
// default profile. False, with `arc.problem` saying why, when its sidebar file can't be read.
bool AddArcSpaces(const base::FilePath& sidebar,
                  const rust::Vec<core::SourceProfile>& profiles,
                  ImportSource& arc) {
  std::string text;
  if (!base::ReadFileToString(sidebar, &text)) {
    arc.problem = "Arc's spaces couldn't be read: its sidebar file is missing or unreadable";
    return false;
  }
  core::ArcResult read = core::arc_sidebar(ToCoreText(text));
  if (!read.error.empty()) {
    arc.problem = "Arc's spaces couldn't be read: " + std::string(read.error);
    return false;
  }
  for (const core::ArcSpace& space : read.spaces) {
    const std::string dir(space.profile_dir);
    std::u16string profile;
    if (!dir.empty()) {
      std::u16string name;
      for (const core::SourceProfile& p : profiles) {
        if (std::string(p.dir) == dir) {
          name = base::UTF8ToUTF16(std::string(p.name));
        }
      }
      profile = ProfileLabel(name, dir, u"");
    }
    ImportChoice choice;
    choice.id = std::string(space.id);
    choice.label = NameWithProfile(base::UTF8ToUTF16(std::string(space.name)), profile);
    arc.choices.push_back(std::move(choice));
  }
  return true;
}

// A Chrome-family browser's profiles as the dialog lists them, those that hold any data.
void AddProfiles(const base::FilePath& user_data,
                 const rust::Vec<core::SourceProfile>& profiles,
                 ImportSource& source) {
  for (const core::SourceProfile& p : profiles) {
    const std::string folder(p.dir);
    const base::FilePath dir = folder.empty() ? user_data : user_data.Append(folder);
    if (!base::PathExists(dir.AppendASCII("History")) &&
        !base::PathExists(dir.AppendASCII("Bookmarks"))) {
      continue;  // listed, but never used
    }
    ImportChoice choice;
    choice.id = folder;
    choice.label = ProfileLabel(base::UTF8ToUTF16(std::string(p.name)), folder, source.browser);
    source.choices.push_back(std::move(choice));
  }
}

struct Found {
  std::vector<ImportSource> sources;  // ours, by name
  std::string default_app_id;
  // Firefox's, found here because reading its icon may block.
  std::string firefox_app_id;
  std::vector<uint8_t> firefox_icon_png;
};

Found FindOurSources(base::FilePath root) {
  Found found;
  found.default_app_id = import_platform::DefaultBrowserAppId();
  found.firefox_app_id = import_platform::FirefoxAppId(found.default_app_id);
  found.firefox_icon_png = import_platform::FirefoxIconPng(found.firefox_app_id);
  for (const import_platform::Candidate& c :
       import_platform::FindCandidates(root, found.default_app_id)) {
    ImportSource base;
    base.browser = c.name;
    base.app_id = c.app_id;
    base.keychain_service = c.key_service;
    base.keychain_account = c.key_account;
    base.icon_png = c.icon_png;
    std::string local_state;
    const bool has_local_state =
        base::ReadFileToString(c.user_data.AppendASCII("Local State"), &local_state);
    rust::Vec<core::SourceProfile> profiles;
    if (has_local_state) {
      profiles = core::chromium_profiles(ToCoreText(local_state)).profiles;
    }
    if (c.is_arc) {
      base.kind = ImportSourceKind::kArc;
      base.path = c.user_data.DirName();
      if (AddArcSpaces(c.arc_sidebar, profiles, base)) {
        found.sources.push_back(std::move(base));
        continue;
      }
      // Its spaces can't be read: its profiles still can, as from any Chrome-family browser.
    } else if (!has_local_state) {
      continue;
    }
    base.kind = ImportSourceKind::kChromium;
    base.path = c.user_data;
    AddProfiles(c.user_data, profiles, base);
    if (!base.choices.empty()) {
      found.sources.push_back(std::move(base));
    }
  }
  return found;
}

void AddChromiumImporterSources(Found found,
                                std::unique_ptr<ImporterList> list,
                                base::OnceCallback<void(std::vector<ImportSource>)> done) {
  // Firefox once, with its profiles; then Safari.
  std::vector<ImportSource> theirs;
  ImportSource firefox;
  firefox.kind = ImportSourceKind::kFirefox;
  firefox.browser = u"Firefox";
  firefox.app_id = found.firefox_app_id;
  firefox.icon_png = found.firefox_icon_png;
  for (size_t i = 0; i < list->count(); ++i) {
    const user_data_importer::SourceProfile& p = list->GetSourceProfileAt(i);
    if (p.importer_type == user_data_importer::TYPE_FIREFOX) {
      ImportChoice choice;
      choice.id = base::NumberToString(i);
      choice.label = ProfileLabel(p.profile, std::string(), p.importer_name);
      choice.chromium_source = p;
      firefox.choices.push_back(std::move(choice));
    }
#if BUILDFLAG(IS_MAC)
    if (p.importer_type == user_data_importer::TYPE_SAFARI) {
      ImportSource safari;
      safari.kind = ImportSourceKind::kSafari;
      safari.browser = u"Safari";
      safari.app_id = std::string(core::safari_bundle_id());
      safari.chromium_source = p;
      theirs.push_back(std::move(safari));
    }
#endif
  }
  if (!firefox.choices.empty()) {
    theirs.insert(theirs.begin(), std::move(firefox));
  }
  // Ours (already in lb-core's order), then Firefox and Safari; the default browser first.
  std::vector<ImportSource> listed = std::move(found.sources);
  listed.insert(listed.end(), theirs.begin(), theirs.end());
  rust::Vec<rust::String> ids;
  rust::Vec<rust::String> app_ids;
  for (size_t i = 0; i < listed.size(); ++i) {
    ids.push_back(rust::String(base::NumberToString(i)));
    app_ids.push_back(rust::String(listed[i].app_id));
  }
  std::vector<ImportSource> all;
  for (const rust::String& id : core::default_first(ids, app_ids, found.default_app_id)) {
    size_t i = 0;
    if (base::StringToSizeT(std::string(id), &i) && i < listed.size()) {
      all.push_back(listed[i]);
    }
  }
  // Not inside its own callback: the list goes once this task is over.
  base::SequencedTaskRunner::GetCurrentDefault()->DeleteSoon(FROM_HERE, std::move(list));
  std::move(done).Run(std::move(all));
}

}  // namespace

ImportChoice::ImportChoice() = default;
ImportChoice::ImportChoice(const ImportChoice&) = default;
ImportChoice& ImportChoice::operator=(const ImportChoice&) = default;
ImportChoice::~ImportChoice() = default;

ImportSource::ImportSource() = default;
ImportSource::ImportSource(const ImportSource&) = default;
ImportSource& ImportSource::operator=(const ImportSource&) = default;
ImportSource::~ImportSource() = default;

base::FilePath ImportSupportFolder() {
  const base::CommandLine& cl = *base::CommandLine::ForCurrentProcess();
  if (cl.HasSwitch(kImportHomeSwitch)) {
    return cl.GetSwitchValuePath(kImportHomeSwitch);
  }
  return import_platform::DefaultImportRoot();
}

void FindImportSources(base::OnceCallback<void(std::vector<ImportSource>)> done) {
  base::ThreadPool::PostTaskAndReplyWithResult(
      FROM_HERE, {base::MayBlock(), base::TaskPriority::USER_VISIBLE},
      base::BindOnce(&FindOurSources, ImportSupportFolder()),
      base::BindOnce(
          [](base::OnceCallback<void(std::vector<ImportSource>)> done, Found found) {
            if (base::CommandLine::ForCurrentProcess()->HasSwitch(kImportHomeSwitch)) {
              // A demo's made-up folder: Firefox and Safari would be the user's own.
              std::move(done).Run(std::move(found.sources));
              return;
            }
            auto list = std::make_unique<ImporterList>();
            ImporterList* raw = list.get();
            raw->DetectSourceProfiles(g_browser_process->GetApplicationLocale(),
                                      /*include_interactive_profiles=*/false,
                                      base::BindOnce(&AddChromiumImporterSources, std::move(found),
                                                     std::move(list), std::move(done)));
          },
          std::move(done)));
}

}  // namespace lb
